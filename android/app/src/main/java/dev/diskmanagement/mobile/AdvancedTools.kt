package dev.diskmanagement.mobile

import android.content.ContentUris
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.StatFs
import android.os.storage.StorageManager
import android.provider.MediaStore
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

internal data class StorageVolumeItem(
    val id: String,
    val label: String,
    val rootDir: File,
    val totalBytes: Long,
    val freeBytes: Long
) {
    val usedBytes: Long get() = (totalBytes - freeBytes).coerceAtLeast(0L)
}

internal data class SimilarPhotoGroup(
    val files: List<Entry>,
    val reclaimableBytes: Long
)

internal data class SimilarProgress(
    val percent: Float = 0f,
    val checked: Int = 0,
    val total: Int = 0,
    val currentName: String = ""
)

internal data class ShrinkOutcome(
    val outputFile: File,
    val originalBytes: Long,
    val newBytes: Long
)

internal fun listStorageVolumes(context: Context): List<StorageVolumeItem> {
    val found = linkedMapOf<String, StorageVolumeItem>()
    val sm = context.getSystemService(Context.STORAGE_SERVICE) as? StorageManager

    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && sm != null) {
        sm.storageVolumes.forEach { vol ->
            val dir = vol.directory
            if (dir != null && dir.exists()) {
                val canon = runCatching { dir.canonicalPath }.getOrElse { dir.absolutePath }
                val stat = runCatching { StatFs(dir.path) }.getOrNull()
                val label = when {
                    vol.isPrimary -> "Internal Storage"
                    !vol.getDescription(context).isNullOrBlank() -> vol.getDescription(context)!!
                    else -> dir.name.ifBlank { "External Storage" }
                }
                found[canon] = StorageVolumeItem(
                    id = canon,
                    label = label,
                    rootDir = dir,
                    totalBytes = stat?.totalBytes ?: 0L,
                    freeBytes = stat?.availableBytes ?: 0L
                )
            }
        }
    }

    if (found.isEmpty()) {
        val primary = Environment.getExternalStorageDirectory()
        val stat = runCatching { StatFs(primary.path) }.getOrNull()
        found[primary.absolutePath] = StorageVolumeItem(
            id = primary.absolutePath,
            label = "Internal Storage",
            rootDir = primary,
            totalBytes = stat?.totalBytes ?: 0L,
            freeBytes = stat?.availableBytes ?: 0L
        )
        context.getExternalFilesDirs(null).drop(1).forEachIndexed { idx, appDir ->
            if (appDir != null) {
                val rootPath = appDir.absolutePath.substringBefore("/Android/data", "")
                if (rootPath.isNotEmpty()) {
                    val f = File(rootPath)
                    if (f.exists() && !found.containsKey(rootPath)) {
                        val st = runCatching { StatFs(f.path) }.getOrNull()
                        found[rootPath] = StorageVolumeItem(
                            id = rootPath,
                            label = "SD / External ${idx + 1}",
                            rootDir = f,
                            totalBytes = st?.totalBytes ?: 0L,
                            freeBytes = st?.availableBytes ?: 0L
                        )
                    }
                }
            }
        }
    }
    return found.values.toList()
}

private fun computeDHash(file: File): Long? = runCatching {
    val opts = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(file.absolutePath, opts)
    if (opts.outWidth <= 0 || opts.outHeight <= 0) return@runCatching null
    val maxDim = maxOf(opts.outWidth, opts.outHeight)
    var sample = 1
    while (maxDim / sample > 128) sample *= 2
    val bmp = BitmapFactory.decodeFile(
        file.absolutePath,
        BitmapFactory.Options().apply { inSampleSize = sample }
    ) ?: return@runCatching null
    val scaled = Bitmap.createScaledBitmap(bmp, 9, 8, true)
    if (scaled !== bmp) bmp.recycle()
    var hash = 0L
    var bit = 0
    for (y in 0 until 8) {
        for (x in 0 until 8) {
            val p1 = scaled.getPixel(x, y)
            val p2 = scaled.getPixel(x + 1, y)
            val l1 = ((p1 shr 16) and 0xFF) * 30 + ((p1 shr 8) and 0xFF) * 59 + (p1 and 0xFF) * 11
            val l2 = ((p2 shr 16) and 0xFF) * 30 + ((p2 shr 8) and 0xFF) * 59 + (p2 and 0xFF) * 11
            if (l1 > l2) hash = hash or (1L shl bit)
            bit++
        }
    }
    scaled.recycle()
    hash
}.getOrNull()

internal suspend fun scanSimilarPhotos(
    scan: Scan,
    maxHamming: Int = 6,
    progress: (SimilarProgress) -> Unit
): List<SimilarPhotoGroup> {
    val candidates = scan.entries
        .filter { !it.folder && !it.isProtected && it.path != null && (it.size ?: 0L) >= 32L * 1024L }
        .filter {
            val ext = it.name.substringAfterLast('.', "").lowercase(Locale.US)
            ext in setOf("jpg", "jpeg", "png", "webp", "bmp")
        }
        .sortedByDescending { it.total }
        .take(500)
    if (candidates.isEmpty()) return emptyList()

    val hashed = ArrayList<Pair<Entry, Long>>(candidates.size)
    var lastEmit = 0L
    candidates.forEachIndexed { idx, entry ->
        currentCoroutineContext().ensureActive()
        val h = computeDHash(File(entry.path!!))
        if (h != null) hashed += entry to h
        val now = System.currentTimeMillis()
        if (now - lastEmit >= 70L || idx == candidates.lastIndex) {
            lastEmit = now
            progress(
                SimilarProgress(
                    percent = ((idx + 1).toFloat() / candidates.size.toFloat()).coerceIn(0.02f, 1f),
                    checked = idx + 1,
                    total = candidates.size,
                    currentName = entry.name
                )
            )
        }
    }

    val used = BooleanArray(hashed.size)
    val groups = ArrayList<SimilarPhotoGroup>()
    for (i in hashed.indices) {
        if (used[i]) continue
        val (anchor, anchorHash) = hashed[i]
        val cluster = arrayListOf(anchor)
        used[i] = true
        for (j in (i + 1) until hashed.size) {
            if (!used[j]) {
                val dist = java.lang.Long.bitCount(anchorHash xor hashed[j].second)
                if (dist <= maxHamming) {
                    used[j] = true
                    cluster += hashed[j].first
                }
            }
        }
        if (cluster.size >= 2) {
            val sorted = cluster.sortedByDescending { it.total }
            val wasted = sorted.drop(1).sumOf { it.total }
            groups += SimilarPhotoGroup(sorted, wasted)
        }
    }
    return groups.sortedByDescending { it.reclaimableBytes }
}

internal fun shrinkImageFile(file: File): ShrinkOutcome? = runCatching {
    if (!file.isFile || !file.canRead()) return@runCatching null
    val origBytes = file.length()
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(file.absolutePath, bounds)
    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return@runCatching null

    val maxDim = maxOf(bounds.outWidth, bounds.outHeight)
    var sample = 1
    while (maxDim / sample > 2048) sample *= 2
    val decoded = BitmapFactory.decodeFile(
        file.absolutePath,
        BitmapFactory.Options().apply { inSampleSize = sample }
    ) ?: return@runCatching null

    val curMax = maxOf(decoded.width, decoded.height)
    val bitmap = if (curMax > 2048) {
        val ratio = 2048f / curMax.toFloat()
        val w = (decoded.width * ratio).toInt().coerceAtLeast(1)
        val h = (decoded.height * ratio).toInt().coerceAtLeast(1)
        Bitmap.createScaledBitmap(decoded, w, h, true).also {
            if (it !== decoded) decoded.recycle()
        }
    } else decoded

    val isWebpSupported = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
    val extOut = if (isWebpSupported) "webp" else "jpg"
    val format = if (isWebpSupported) Bitmap.CompressFormat.WEBP_LOSSY else Bitmap.CompressFormat.JPEG
    val outFile = File(file.parentFile, "${file.nameWithoutExtension}_shrunk.$extOut")
    FileOutputStream(outFile).use { fos ->
        bitmap.compress(format, 80, fos)
    }
    bitmap.recycle()
    ShrinkOutcome(outFile, origBytes, outFile.length())
}.getOrNull()

private fun csvEsc(s: String): String =
    if (s.contains(',') || s.contains('"') || s.contains('\n')) "\"${s.replace("\"", "\"\"")}\"" else s

internal fun exportAuditReport(
    context: Context,
    scan: Scan?,
    duplicates: List<List<Entry>>?
): File? = runCatching {
    val downloads = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
    val reportDir = File(downloads, "DiskManagement").apply {
        if (!exists() && !mkdirs()) {
            return@runCatching null
        }
    }
    val targetDir = if (reportDir.canWrite()) reportDir else (context.getExternalFilesDir(null) ?: context.filesDir)
    val stamp = SimpleDateFormat("yyyyMMdd-HHmmss", Locale.US).format(Date())
    val csvFile = File(targetDir, "DiskManagement-Report-$stamp.csv")
    val jsonFile = File(targetDir, "DiskManagement-Report-$stamp.json")

    val sb = StringBuilder("Section,Name,SizeBytes,Modified,Path\n")
    scan?.entries?.filter { !it.folder && !it.isProtected }
        ?.sortedByDescending { it.total }
        ?.take(200)
        ?.forEach { e ->
            sb.append("HeavyFile,${csvEsc(e.name)},${e.total},${csvEsc(fmtDate(e.modifiedMillis))},${csvEsc(e.path ?: e.id)}\n")
        }
    duplicates.orEmpty().forEachIndexed { idx, grp ->
        grp.forEachIndexed { copyIdx, e ->
            sb.append("Duplicate#${idx + 1}_${if (copyIdx == 0) "Newest" else "Copy"},${csvEsc(e.name)},${e.total},${csvEsc(fmtDate(e.modifiedMillis))},${csvEsc(e.path ?: e.id)}\n")
        }
    }
    csvFile.writeText(sb.toString())

    val jsonObj = JSONObject().apply {
        put("generatedAt", stamp)
        put("totalItemsScanned", scan?.entries?.size ?: 0)
        put("totalMeasuredBytes", scan?.entries?.firstOrNull()?.total ?: 0L)
        put("topFolders", JSONArray().apply {
            scan?.entries?.filter { it.parent == 0 }?.sortedByDescending { it.total }?.take(12)?.forEach { f ->
                put(JSONObject().apply {
                    put("name", f.name)
                    put("bytes", f.total)
                    put("protected", f.isProtected)
                })
            }
        })
        put("duplicateGroupCount", duplicates?.size ?: 0)
    }
    jsonFile.writeText(jsonObj.toString(2))
    csvFile
}.getOrNull()

internal fun resolveMediaStoreUri(context: Context, file: File): Uri? = runCatching {
    val path = file.absolutePath
    val ext = file.extension.lowercase(Locale.US)
    val contentUri = when (ext) {
        "png", "jpg", "jpeg", "webp", "gif", "bmp", "heic", "dng" -> MediaStore.Images.Media.EXTERNAL_CONTENT_URI
        "mp4", "mkv", "mov", "avi", "webm", "3gp", "m4v", "ts" -> MediaStore.Video.Media.EXTERNAL_CONTENT_URI
        "mp3", "wav", "flac", "ogg", "m4a", "aac", "opus", "wma" -> MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
        else -> return@runCatching null
    }
    val proj = arrayOf(MediaStore.MediaColumns._ID)
    @Suppress("DEPRECATION")
    val sel = "${MediaStore.MediaColumns.DATA}=?"
    context.contentResolver.query(contentUri, proj, sel, arrayOf(path), null)?.use { cursor ->
        if (cursor.moveToFirst()) {
            val id = cursor.getLong(0)
            return@runCatching ContentUris.withAppendedId(contentUri, id)
        }
    }
    null
}.getOrNull()

internal fun findOrphanAppFolders(context: Context, scan: Scan): List<Entry> {
    val installedPkgs = runCatching {
        context.packageManager.getInstalledApplications(0).map { it.packageName.lowercase(Locale.US) }.toSet()
    }.getOrDefault(emptySet())
    if (installedPkgs.isEmpty()) return emptyList()

    val mediaRoots = listOf("/android/media/", "/android/obb/")
    val out = arrayListOf<Entry>()
    val seen = hashSetOf<String>()
    for (i in 1 until scan.entries.size) {
        val e = scan.entries[i]
        if (!e.folder || e.isProtected || e.total < 1024L * 1024L) continue
        val p = e.path?.replace('\\', '/') ?: continue
        val lower = p.lowercase(Locale.US)
        val matchedPrefix = mediaRoots.firstOrNull { lower.contains(it) } ?: continue
        val tail = lower.substringAfter(matchedPrefix)
        if ('/' in tail || !tail.contains('.')) continue
        if (tail !in installedPkgs && seen.add(p)) {
            out += e
        }
    }
    return out.sortedByDescending { it.total }.take(40)
}

internal fun isCorruptMediaHeader(file: File): Boolean = runCatching {
    if (!file.isFile || !file.canRead()) return@runCatching false
    val ext = file.extension.lowercase(Locale.US)
    if (ext !in setOf("jpg", "jpeg", "png", "webp", "mp4", "mov", "pdf")) return@runCatching false
    val head = ByteArray(16)
    val n = file.inputStream().use { it.read(head) }
    if (n < 8) return@runCatching true
    when (ext) {
        "jpg", "jpeg" -> head[0] != 0xFF.toByte() || head[1] != 0xD8.toByte()
        "png" -> !(head[0] == 0x89.toByte() && head[1] == 'P'.code.toByte() && head[2] == 'N'.code.toByte() && head[3] == 'G'.code.toByte())
        "webp" -> n < 12 || head.copyOfRange(0, 4).decodeToString() != "RIFF" || head.copyOfRange(8, 12).decodeToString() != "WEBP"
        "mp4", "mov" -> n < 8 || head.copyOfRange(4, 8).decodeToString() != "ftyp"
        "pdf" -> !head.copyOfRange(0, 5).decodeToString().startsWith("%PDF-")
        else -> false
    }
}.getOrDefault(false)

internal fun shredFileSecure(file: File): Boolean = runCatching {
    val norm = file.canonicalPath.replace('\\', '/').lowercase(Locale.US)
    if (!file.isFile || file.canonicalPath != file.absolutePath ||
        norm.contains("/android/data/") || norm.contains("/android/obb/") || norm.contains("/.android_secure")
    ) return@runCatching false
    val len = file.length()
    if (len > 0L) {
        java.io.RandomAccessFile(file, "rw").use { raf ->
            val rnd = java.security.SecureRandom()
            val buf = ByteArray(65536)
            var rem = len
            raf.seek(0L)
            while (rem > 0L) {
                val n = minOf(rem, buf.size.toLong()).toInt()
                rnd.nextBytes(buf)
                raf.write(buf, 0, n)
                rem -= n.toLong()
            }
            raf.fd.sync()

            buf.fill(0)
            raf.seek(0L)
            var remZ = len
            while (remZ > 0L) {
                val n = minOf(remZ, buf.size.toLong()).toInt()
                raf.write(buf, 0, n)
                remZ -= n.toLong()
            }
            raf.fd.sync()
        }
    }
    file.delete()
}.getOrDefault(false)

package dev.diskmanagement.mobile

import android.Manifest
import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.os.BatteryManager
import android.os.Build
import android.os.Environment
import android.os.PowerManager
import android.os.StatFs
import android.provider.Settings
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlin.math.roundToInt

internal object NativeCore {
    private val loaded = runCatching {
        System.loadLibrary("disk_mobile_core")
        true
    }.getOrDefault(false)

    fun sha256Hex(path: String): String? = if (loaded) runCatching { sha256File(path) }.getOrNull() else null

    @JvmStatic external fun sha256File(path: String): String?
    @JvmStatic external fun walkDirTsv(root: String, maxEntries: Int): String?
}

internal data class DeviceTelemetry(
    val totalBytes: Long,
    val freeBytes: Long,
    val usedBytes: Long,
    val ramTotalBytes: Long,
    val ramAvailBytes: Long,
    val ramUsedBytes: Long,
    val batteryPercent: Int,
    val tempCelsius: Float,
    val cpuCores: Int,
    val androidVersion: String,
    val deviceModel: String,
    val rootPath: String,
    val lowMemory: Boolean? = null,
    val batteryHealth: Int? = null,
    val batteryReadingAvailable: Boolean = false,
    val batteryTemperatureAvailable: Boolean = false,
    val deviceThermalStatus: Int? = null
)

internal data class ScanProgress(
    val percent: Float = 0f,
    val items: Int = 0,
    val measuredBytes: Long = 0L,
    val targetBytes: Long = 0L,
    val filesPerSec: Int = 0,
    val etaSeconds: Int? = null,
    val currentName: String = ""
)

internal data class DuplicateProgress(
    val percent: Float = 0f,
    val checked: Int = 0,
    val total: Int = 0,
    val currentName: String = ""
)

internal enum class CleanupRisk { SAFE, REVIEW }

internal data class CleanupCategory(
    val id: String,
    val title: String,
    val description: String,
    val risk: CleanupRisk,
    val items: List<Entry>
) {
    val totalBytes: Long get() = items.sumOf { it.total }
}

internal data class SnapshotRecord(
    val dateIso: String,
    val usedBytes: Long,
    val totalBytes: Long,
    val topFolders: Map<String, Long>
)

internal data class BloatSpike(
    val folderName: String,
    val deltaBytes: Long,
    val currentBytes: Long
)

internal data class ActionHistoryRecord(
    val timestampMillis: Long,
    val action: String,
    val itemCount: Int,
    val freedBytes: Long
)

internal data class InstalledAppInfo(
    val name: String,
    val packageName: String,
    val apkBytes: Long,
    val isSystem: Boolean
)

internal object StorageAccess {
    fun hasAllFilesAccess(context: Context): Boolean =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Environment.isExternalStorageManager()
        } else {
            context.checkSelfPermission(Manifest.permission.READ_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED
        }

    fun allFilesAccessIntent(packageName: String): Intent =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:$packageName"))
        } else {
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName"))
        }

    fun fallbackAllFilesIntent(): Intent =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION)
        } else {
            Intent(Settings.ACTION_SETTINGS)
        }
}

internal fun readDeviceTelemetry(
    context: Context,
    root: File = Environment.getExternalStorageDirectory()
): DeviceTelemetry {
    val stat = runCatching { StatFs(root.path) }.getOrNull()
    val total = stat?.totalBytes ?: 0L
    val free = stat?.availableBytes ?: 0L
    val used = (total - free).coerceAtLeast(0L)

    val am = context.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager
    val memInfo = ActivityManager.MemoryInfo()
    am?.getMemoryInfo(memInfo)
    val ramTotal = memInfo.totalMem.coerceAtLeast(1L)
    val ramAvail = memInfo.availMem.coerceAtMost(ramTotal)
    val ramUsed = (ramTotal - ramAvail).coerceAtLeast(0L)

    val battery = context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
    val level = battery?.getIntExtra(BatteryManager.EXTRA_LEVEL, -1) ?: -1
    val scale = battery?.getIntExtra(BatteryManager.EXTRA_SCALE, 100)?.takeIf { it > 0 } ?: 100
    val pct = if (level >= 0) ((level * 100f) / scale).toInt().coerceIn(0, 100) else 0
    val tempDeci = battery?.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, 0) ?: 0

    return DeviceTelemetry(
        totalBytes = total,
        freeBytes = free,
        usedBytes = used,
        ramTotalBytes = ramTotal,
        ramAvailBytes = ramAvail,
        ramUsedBytes = ramUsed,
        batteryPercent = pct,
        tempCelsius = tempDeci / 10f,
        cpuCores = Runtime.getRuntime().availableProcessors(),
        androidVersion = Build.VERSION.RELEASE ?: "?",
        deviceModel = "${Build.MANUFACTURER} ${Build.MODEL}".trim(),
        rootPath = root.absolutePath,
        lowMemory = am?.let { memInfo.lowMemory },
        batteryHealth = battery?.getIntExtra(BatteryManager.EXTRA_HEALTH, BatteryManager.BATTERY_HEALTH_UNKNOWN),
        batteryReadingAvailable = level >= 0,
        batteryTemperatureAvailable = battery?.hasExtra(BatteryManager.EXTRA_TEMPERATURE) == true,
        deviceThermalStatus = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            context.getSystemService(PowerManager::class.java)?.currentThermalStatus
        } else null
    )
}

internal class LocalStorageScanner(private val rootDir: File) {
    private val canonicalRoot: String = runCatching { rootDir.canonicalPath }.getOrElse { rootDir.absolutePath }

    fun isProtectedPath(file: File): Boolean {
        val norm = file.absolutePath.replace('\\', '/').trimEnd('/')
        val rootNorm = canonicalRoot.replace('\\', '/').trimEnd('/')
        if (norm != rootNorm && !norm.startsWith("$rootNorm/")) return true
        val rel = norm.removePrefix(rootNorm).trimStart('/').lowercase()
        return rel == "android/data" || rel.startsWith("android/data/") ||
            rel == "android/obb" || rel.startsWith("android/obb/") ||
            rel == ".android_secure" || rel.startsWith(".android_secure/")
    }

    suspend fun scan(targetUsedBytes: Long = 0L, progress: (ScanProgress) -> Unit): Scan {
        val startedMs = System.currentTimeMillis()
        var lastEmitMs = 0L

        val entries = arrayListOf(
            Entry(
                id = rootDir.absolutePath,
                parent = -1,
                name = "Internal Storage (${rootDir.absolutePath})",
                folder = true,
                size = null,
                path = rootDir.absolutePath,
                isProtected = false,
                modifiedMillis = rootDir.lastModified()
            )
        )
        val visited = hashSetOf(canonicalRoot)
        var partial = false
        var unknown = 0
        var measuredBytes = 0L
        var index = 0

        fun emit(currentName: String, force: Boolean = false) {
            val now = System.currentTimeMillis()
            if (!force && now - lastEmitMs < 80L) return
            lastEmitMs = now
            val elapsedSec = ((now - startedMs).coerceAtLeast(1L)) / 1000.0
            val count = (entries.size - 1).coerceAtLeast(0)
            val fps = (count / elapsedSec).roundToInt().coerceAtLeast(0)
            val ratio = if (targetUsedBytes > 0L) {
                (measuredBytes.toFloat() / targetUsedBytes.toFloat()).coerceIn(0.02f, 0.99f)
            } else {
                (index.toFloat() / entries.size.coerceAtLeast(1).toFloat()).coerceIn(0.02f, 0.99f)
            }
            val bytesPerSec = measuredBytes / elapsedSec
            val eta = if (targetUsedBytes > measuredBytes && elapsedSec >= 0.5 && bytesPerSec > 1024.0) {
                ((targetUsedBytes - measuredBytes) / bytesPerSec).roundToInt().coerceAtLeast(1)
            } else null
            progress(ScanProgress(ratio, count, measuredBytes, targetUsedBytes, fps, eta, currentName))
        }

        emit(rootDir.name, force = true)

        while (index < entries.size) {
            currentCoroutineContext().ensureActive()
            val parent = entries[index]
            if (parent.folder && !parent.isProtected) {
                val dir = File(parent.path ?: parent.id)
                val children = dir.listFiles()
                if (children == null) {
                    if (index == 0 && !dir.canRead()) {
                        error("Storage permission denied")
                    }
                    partial = true
                } else {
                    for (child in children) {
                        currentCoroutineContext().ensureActive()
                        if (entries.size >= ENTRY_LIMIT) {
                            partial = true
                            break
                        }
                        val canon = runCatching { child.canonicalPath }.getOrNull() ?: continue
                        if (!visited.add(canon)) continue
                        val isDir = child.isDirectory
                        val prot = isDir && isProtectedPath(child)
                        val fileSize = if (isDir) null else runCatching { child.length() }.getOrNull()?.takeIf { it >= 0 }
                        val mod = runCatching { child.lastModified() }.getOrDefault(0L)
                        if (!isDir && fileSize == null) unknown++
                        if (fileSize != null) measuredBytes += fileSize
                        if (prot) partial = true
                        entries += Entry(
                            id = child.absolutePath,
                            parent = index,
                            name = child.name.ifEmpty { child.absolutePath },
                            folder = isDir,
                            size = fileSize,
                            path = child.absolutePath,
                            isProtected = prot,
                            modifiedMillis = mod
                        )
                        emit(child.name)
                    }
                }
            }
            index++
            emit(parent.name)
            if (entries.size >= ENTRY_LIMIT) {
                partial = true
                break
            }
        }

        for (i in entries.lastIndex downTo 1) {
            val child = entries[i]
            val parent = entries[child.parent]
            parent.total += minOf(Long.MAX_VALUE - parent.total, child.total)
        }
        val elapsedSec = ((System.currentTimeMillis() - startedMs).coerceAtLeast(1L)) / 1000.0
        val count = (entries.size - 1).coerceAtLeast(0)
        progress(
            ScanProgress(
                percent = 1f,
                items = count,
                measuredBytes = entries.first().total,
                targetBytes = targetUsedBytes,
                filesPerSec = (count / elapsedSec).roundToInt().coerceAtLeast(0),
                etaSeconds = 0,
                currentName = rootDir.name
            )
        )
        return Scan(entries, partial, unknown)
    }

    suspend fun duplicates(
        scan: Scan,
        minSizeBytes: Long = 1024L * 1024L,
        progress: (DuplicateProgress) -> Unit
    ): Pair<List<List<Entry>>, Int> {
        val groups = scan.entries
            .filter { !it.folder && !it.isProtected && (it.size ?: 0L) >= minSizeBytes && it.path != null }
            .groupBy { it.size }.values.filter { it.size > 1 }
        val totalCandidates = groups.sumOf { it.size }.coerceAtLeast(1)
        val result = arrayListOf<List<Entry>>()
        val buffer = ByteArray(64 * 1024)
        var checked = 0
        var skipped = 0
        var lastEmitMs = 0L

        progress(DuplicateProgress(0.02f, 0, totalCandidates, "Prefiltering..."))

        for (group in groups) {
            val matching = linkedMapOf<String, MutableList<Entry>>()
            for (entry in group) {
                currentCoroutineContext().ensureActive()
                try {
                    val file = File(entry.path!!)
                    val hash = if (file.isFile && (entry.size == null || file.length() == entry.size)) {
                        NativeCore.sha256Hex(file.absolutePath) ?: run {
                            val digest = MessageDigest.getInstance("SHA-256")
                            var bytes = 0L
                            file.inputStream().use { input ->
                                while (true) {
                                    currentCoroutineContext().ensureActive()
                                    val count = input.read(buffer)
                                    if (count < 0) break
                                    digest.update(buffer, 0, count)
                                    bytes += count
                                }
                            }
                            if (entry.size != null && bytes != entry.size) null
                            else android.util.Base64.encodeToString(digest.digest(), android.util.Base64.NO_WRAP)
                        }
                    } else null
                    if (hash != null) {
                        matching.getOrPut(hash) { arrayListOf() }.add(entry)
                    } else skipped++
                } catch (_: Exception) {
                    currentCoroutineContext().ensureActive()
                    skipped++
                }
                checked++
                val now = System.currentTimeMillis()
                if (now - lastEmitMs >= 60L || checked == totalCandidates) {
                    lastEmitMs = now
                    progress(
                        DuplicateProgress(
                            percent = (checked.toFloat() / totalCandidates.toFloat()).coerceIn(0.02f, 1f),
                            checked = checked,
                            total = totalCandidates,
                            currentName = entry.name
                        )
                    )
                }
            }
            matching.values.filter { it.size > 1 }.forEach { dupList ->
                result += dupList.sortedByDescending { it.modifiedMillis }
            }
        }
        progress(DuplicateProgress(1f, totalCandidates, totalCandidates, "Done"))
        return result.sortedByDescending { it.first().total * (it.size - 1) } to skipped
    }

    fun scanCleanupTargets(scan: Scan): List<CleanupCategory> {
        val parentCounts = IntArray(scan.entries.size)
        for (i in 1 until scan.entries.size) {
            val p = scan.entries[i].parent
            if (p in parentCounts.indices) parentCounts[p]++
        }

        val thumbs = mutableListOf<Entry>()
        val apks = mutableListOf<Entry>()
        val temps = mutableListOf<Entry>()
        val emptyDirs = mutableListOf<Entry>()
        val bigDownloads = mutableListOf<Entry>()
        val whatsappMedia = mutableListOf<Entry>()
        val telegramMedia = mutableListOf<Entry>()
        val oldScreenshots = mutableListOf<Entry>()
        val brokenFiles = mutableListOf<Entry>()
        val cutoff30dMs = System.currentTimeMillis() - (30L * 86_400_000L)

        for (i in 1 until scan.entries.size) {
            val e = scan.entries[i]
            val p = e.path?.replace('\\', '/') ?: continue
            if (e.isProtected || isProtectedPath(File(p))) continue
            val lowerPath = p.lowercase()
            val lowerName = e.name.lowercase()

            if (e.folder) {
                if (parentCounts[i] == 0 && lowerName != "download" && lowerName != "dcim" && lowerName != "documents") {
                    emptyDirs += e
                }
                continue
            }

            val fileLen = e.size ?: 0L
            when {
                fileLen == 0L && brokenFiles.size < 80 -> brokenFiles += e
                fileLen in 1L..16_777_216L && brokenFiles.size < 80 && isCorruptMediaHeader(File(p)) -> brokenFiles += e
                lowerPath.contains("/.thumbnails/") -> thumbs += e
                lowerPath.contains("com.whatsapp/") && (
                    lowerPath.contains("/sent/") || lowerPath.contains("/.statuses/") ||
                        lowerPath.contains("/whatsapp voice notes/")
                    ) -> whatsappMedia += e
                lowerPath.contains("/telegram/") && (
                    lowerPath.contains("/telegram video/") || lowerPath.contains("/telegram images/") ||
                        lowerPath.contains("/telegram documents/")
                    ) -> telegramMedia += e
                lowerPath.contains("/screenshots/") && e.modifiedMillis in 1L..cutoff30dMs -> oldScreenshots += e
                lowerName.endsWith(".apk") || lowerName.endsWith(".apks") || lowerName.endsWith(".xapk") -> apks += e
                lowerName.endsWith(".tmp") || lowerName.endsWith(".temp") || lowerName.endsWith(".log") ||
                    lowerName.endsWith(".bak") || lowerName.endsWith(".cache") -> temps += e
                lowerPath.contains("/download/") && fileLen >= 50L * 1024L * 1024L -> bigDownloads += e
            }
        }

        return listOf(
            CleanupCategory(
                id = "thumbs",
                title = "Thumbnails & Media Cache",
                description = "Cached image thumbnails rebuilt automatically by Gallery/MediaStore.",
                risk = CleanupRisk.SAFE,
                items = thumbs.sortedByDescending { it.total }
            ),
            CleanupCategory(
                id = "whatsapp",
                title = "WhatsApp Sent & Media Cache",
                description = "Duplicate Sent copies, .statuses, and old voice notes in Android/media/WhatsApp.",
                risk = CleanupRisk.REVIEW,
                items = whatsappMedia.sortedByDescending { it.total }
            ),
            CleanupCategory(
                id = "telegram",
                title = "Telegram Cached Media",
                description = "Downloaded Telegram videos, images, and documents (can be re-fetched from cloud).",
                risk = CleanupRisk.REVIEW,
                items = telegramMedia.sortedByDescending { it.total }
            ),
            CleanupCategory(
                id = "screenshots_old",
                title = "Old Screenshots (> 30d)",
                description = "Screenshots untouched for over 30 days. Tap any item to preview before removing.",
                risk = CleanupRisk.REVIEW,
                items = oldScreenshots.sortedByDescending { it.total }
            ),
            CleanupCategory(
                id = "apks",
                title = "APK Installer Packages",
                description = "Downloaded .apk / .xapk packages kept after installation.",
                risk = CleanupRisk.SAFE,
                items = apks.sortedByDescending { it.total }
            ),
            CleanupCategory(
                id = "temps",
                title = "Temp & Log Files",
                description = "Transient .tmp, .log, .bak, and .cache files across storage.",
                risk = CleanupRisk.SAFE,
                items = temps.sortedByDescending { it.total }
            ),
            CleanupCategory(
                id = "empty",
                title = "Empty Directories",
                description = "0-byte leftover folders with no files or subdirectories.",
                risk = CleanupRisk.SAFE,
                items = emptyDirs
            ),
            CleanupCategory(
                id = "broken",
                title = "Broken & 0-Byte Files",
                description = "0-byte leftovers and images/videos/PDFs with corrupted headers.",
                risk = CleanupRisk.REVIEW,
                items = brokenFiles.sortedByDescending { it.total }
            ),
            CleanupCategory(
                id = "downloads",
                title = "Large Downloads (> 50 MB)",
                description = "Review files in Download before deleting permanently.",
                risk = CleanupRisk.REVIEW,
                items = bigDownloads.sortedByDescending { it.total }
            )
        ).filter { it.items.isNotEmpty() }
    }

    fun stillMatches(first: Entry, second: Entry): Boolean = runCatching {
        fun hash(entry: Entry): ByteArray {
            val file = File(requireNotNull(entry.path))
            require(!entry.isProtected && !isProtectedPath(file) && file.canonicalPath == file.absolutePath &&
                file.isFile && file.length() == entry.size &&
                (entry.modifiedMillis <= 0 || file.lastModified() == entry.modifiedMillis))
            val digest = java.security.MessageDigest.getInstance("SHA-256")
            file.inputStream().use { input ->
                val buffer = ByteArray(64 * 1024)
                while (true) {
                    val count = input.read(buffer)
                    if (count < 0) break
                    digest.update(buffer, 0, count)
                }
            }
            return digest.digest()
        }
        hash(first).contentEquals(hash(second))
    }.getOrDefault(false)

    fun deleteEntry(entry: Entry, trash: MobileTrash? = null): Boolean {
        val raw = entry.path ?: return false
        val file = File(raw)
        if (entry.isProtected || isProtectedPath(file)) return false
        val canon = runCatching { file.canonicalPath }.getOrNull() ?: return false
        if (canon != file.absolutePath || canon == canonicalRoot || !canon.startsWith("$canonicalRoot${File.separator}")) return false
        if (file.isDirectory != entry.folder || (!entry.folder && entry.size != null && file.length() != entry.size) ||
            (entry.modifiedMillis > 0 && file.lastModified() != entry.modifiedMillis)) return false
        return runCatching {
            if (file.isDirectory) {
                if (file.walkTopDown().onFail { _, error -> throw error }.any {
                    it.canonicalPath != it.absolutePath || isProtectedPath(it)
                }) return false
            }
            if (trash != null) trash.move(file)
            else if (file.isDirectory) file.deleteRecursively() else file.delete()
        }.getOrDefault(false)
    }

    companion object {
        private const val ENTRY_LIMIT = 500_000
    }
}

internal data class PrunedScan(val scan: Scan, val indexMap: IntArray)

internal fun pruneDeletedFromScan(current: Scan, deletedIds: Set<String>): PrunedScan {
    val entries = current.entries
    val indexMap = IntArray(entries.size) { -1 }
    if (entries.isEmpty()) return PrunedScan(current, indexMap)

    val removed = BooleanArray(entries.size)
    for (i in 1 until entries.size) {
        val e = entries[i]
        val parentIdx = e.parent
        val parentRemoved = parentIdx !in entries.indices || (parentIdx > 0 && removed[parentIdx])
        if (parentRemoved || e.id in deletedIds) {
            removed[i] = true
        }
    }

    val newEntries = ArrayList<Entry>(entries.size)
    entries.forEachIndexed { oldIdx, old ->
        if (oldIdx == 0 || !removed[oldIdx]) {
            val newIdx = newEntries.size
            indexMap[oldIdx] = newIdx
            val mappedParent = if (oldIdx == 0) -1 else indexMap[old.parent].coerceAtLeast(0)
            newEntries += old.copy(
                parent = mappedParent,
                total = if (old.folder) 0L else (old.size ?: 0L)
            )
        }
    }

    for (i in newEntries.lastIndex downTo 1) {
        val child = newEntries[i]
        val parent = newEntries[child.parent]
        parent.total += minOf(Long.MAX_VALUE - parent.total, child.total)
    }

    return PrunedScan(Scan(newEntries, current.partial, current.unknownSizes), indexMap)
}

internal fun List<SnapshotRecord>.inGrowthRange(days: Int, today: java.time.LocalDate = java.time.LocalDate.now()): List<SnapshotRecord> {
    val first = today.minusDays((days - 1).toLong()).toString()
    return filter { it.dateIso >= first && it.dateIso <= today.toString() }.sortedBy { it.dateIso }
}

internal class StorageSnapshotStore(private val filesDir: File) {
    private val file = File(filesDir, "snapshots.json")

    fun loadAll(): List<SnapshotRecord> = runCatching {
        if (!file.exists()) return emptyList()
        val arr = JSONArray(file.readText())
        (0 until arr.length()).map { i ->
            val obj = arr.getJSONObject(i)
            val foldersObj = obj.optJSONObject("topFolders") ?: JSONObject()
            val folders = buildMap {
                foldersObj.keys().forEach { k -> put(k, foldersObj.optLong(k, 0L)) }
            }
            SnapshotRecord(
                dateIso = obj.getString("dateIso"),
                usedBytes = obj.getLong("usedBytes"),
                totalBytes = obj.getLong("totalBytes"),
                topFolders = folders
            )
        }.sortedBy { it.dateIso }
    }.getOrDefault(emptyList())

    fun recordToday(telemetry: DeviceTelemetry, scan: Scan?): List<SnapshotRecord> {
        val today = SimpleDateFormat("yyyy-MM-dd", Locale.US).format(Date())
        val topFolders = buildMap {
            scan?.entries?.filter { it.parent == 0 && !it.isProtected }
                ?.sortedByDescending { it.total }
                ?.take(12)
                ?.forEach { put(it.name, it.total) }
        }
        val list = loadAll().filterNot { it.dateIso == today }.toMutableList()
        list += SnapshotRecord(today, telemetry.usedBytes, telemetry.totalBytes, topFolders)
        val trimmed = list.takeLast(365)
        runCatching {
            val arr = JSONArray()
            trimmed.forEach { rec ->
                arr.put(JSONObject().apply {
                    put("dateIso", rec.dateIso)
                    put("usedBytes", rec.usedBytes)
                    put("totalBytes", rec.totalBytes)
                    put("topFolders", JSONObject().apply {
                        rec.topFolders.forEach { (k, v) -> put(k, v) }
                    })
                })
            }
            file.writeText(arr.toString())
        }
        return trimmed
    }

    fun detectBloatSpikes(snapshots: List<SnapshotRecord>): List<BloatSpike> {
        if (snapshots.size < 2) return emptyList()
        val prev = snapshots[snapshots.size - 2]
        val curr = snapshots.last()
        return curr.topFolders.mapNotNull { (name, curBytes) ->
            val oldBytes = prev.topFolders[name] ?: return@mapNotNull null
            val delta = curBytes - oldBytes
            val pct = if (oldBytes > 0L) delta.toDouble() / oldBytes.toDouble() else 0.0
            if (delta >= 50L * 1024L * 1024L || (delta >= 10L * 1024L * 1024L && pct >= 0.15)) {
                BloatSpike(name, delta, curBytes)
            } else null
        }.sortedByDescending { it.deltaBytes }
    }
}

internal class ActionHistoryStore(private val filesDir: File) {
    private val file = File(filesDir, "history.json")

    fun loadAll(): List<ActionHistoryRecord> = runCatching {
        if (!file.exists()) return emptyList()
        val arr = JSONArray(file.readText())
        (0 until arr.length()).map { i ->
            val obj = arr.getJSONObject(i)
            ActionHistoryRecord(
                timestampMillis = obj.getLong("ts"),
                action = obj.getString("action"),
                itemCount = obj.getInt("items"),
                freedBytes = obj.getLong("freed")
            )
        }.sortedByDescending { it.timestampMillis }
    }.getOrDefault(emptyList())

    fun append(action: String, itemCount: Int, freedBytes: Long): List<ActionHistoryRecord> {
        val next = (listOf(ActionHistoryRecord(System.currentTimeMillis(), action, itemCount, freedBytes)) + loadAll()).take(200)
        runCatching {
            val arr = JSONArray()
            next.forEach { r ->
                arr.put(JSONObject().apply {
                    put("ts", r.timestampMillis)
                    put("action", r.action)
                    put("items", r.itemCount)
                    put("freed", r.freedBytes)
                })
            }
            file.writeText(arr.toString())
        }
        return next
    }
}

internal fun loadInstalledApps(context: Context): List<InstalledAppInfo> {
    val pm = context.packageManager
    val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
    val resolved = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        pm.queryIntentActivities(intent, PackageManager.ResolveInfoFlags.of(0))
    } else {
        @Suppress("DEPRECATION")
        pm.queryIntentActivities(intent, 0)
    }
    val seen = hashSetOf<String>()
    return resolved.mapNotNull { info ->
        val appInfo = info.activityInfo?.applicationInfo ?: return@mapNotNull null
        if (!seen.add(appInfo.packageName)) return@mapNotNull null
        val label = runCatching { pm.getApplicationLabel(appInfo).toString() }.getOrDefault(appInfo.packageName)
        val apkSize = runCatching { File(appInfo.sourceDir).length() }.getOrDefault(0L)
        val isSys = (appInfo.flags and ApplicationInfo.FLAG_SYSTEM) != 0
        InstalledAppInfo(label, appInfo.packageName, apkSize, isSys)
    }.sortedByDescending { it.apkBytes }
}

internal fun openAppInfoSettings(context: Context, packageName: String) {
    val intent = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName"))
    runCatching { context.startActivity(intent) }
}

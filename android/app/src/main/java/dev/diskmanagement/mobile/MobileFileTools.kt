package dev.diskmanagement.mobile

import android.app.Activity
import android.content.ContentResolver
import android.content.ContentUris
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.MediaStore
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import android.content.Context
import android.os.Environment
import org.json.JSONObject
import java.io.File
import java.nio.file.Files
import java.util.UUID
import net.lingala.zip4j.ZipFile
import net.lingala.zip4j.io.outputstream.ZipOutputStream
import net.lingala.zip4j.model.ZipParameters
import net.lingala.zip4j.model.enums.EncryptionMethod
import net.lingala.zip4j.model.enums.AesKeyStrength
import androidx.compose.ui.text.input.PasswordVisualTransformation

internal data class TrashRecord(val payload: File, val original: File, val name: String) {
    fun preview() = Entry(payload.path, -1, name, payload.isDirectory, payload.length(), path = payload.path)
}

internal class MobileTrash(private val directory: File?) {
    constructor(context: Context) : this(context.getExternalFilesDir("trash"))

    @Synchronized
    fun move(file: File): Boolean = runCatching {
        val root = requireNotNull(directory)
        val slot = File(root, UUID.randomUUID().toString())
        check(slot.mkdirs())
        val payload = File(slot, "item")
        try {
            File(slot, "original.json").writeText(JSONObject().put("path", file.absolutePath).toString())
            check(file.renameTo(payload)) { "Trash is unavailable on this volume." }
            true
        } catch (error: Exception) {
            if (!payload.exists()) {
                File(slot, "original.json").delete()
                slot.delete()
            }
            throw error
        }
    }.getOrDefault(false)

    fun entries(): List<TrashRecord> = directory?.listFiles().orEmpty().mapNotNull { slot ->
        runCatching {
            val payload = File(slot, "item")
            if (!payload.exists()) return@mapNotNull null
            val original = File(JSONObject(File(slot, "original.json").readText()).getString("path"))
            TrashRecord(payload, original, original.name)
        }.getOrNull()
    }.sortedByDescending { it.payload.parentFile?.lastModified() }

    fun purge(record: TrashRecord): Boolean {
        val slot = record.payload.parentFile ?: return false
        if (directory == null || slot.canonicalFile.parentFile != directory.canonicalFile) return false
        return record.payload.deleteRecursively() && slot.deleteRecursively()
    }

    @Synchronized
    fun restore(record: TrashRecord, shared: File = Environment.getExternalStorageDirectory()): Boolean = runCatching {
        val target = record.original
        val parent = requireNotNull(target.parentFile)
        check(target.canonicalPath == target.absolutePath)
        check(target.path.startsWith(shared.canonicalPath + File.separator))
        check(!LocalStorageScanner(shared).isProtectedPath(target))
        check(parent.isDirectory)
        Files.move(record.payload.toPath(), target.toPath())
        record.payload.parentFile?.let { slot ->
            File(slot, "original.json").delete()
            slot.delete()
        }
        true
    }.getOrDefault(false)
}

internal fun extractZip(archive: File, destination: File, password: CharArray = charArrayOf()): Int {
    require(destination.mkdir()) { "Choose a new output folder." }
    try {
        var bytes = 0L
        var count = 0
        ZipFile(archive, password).use { zip ->
            for (entry in zip.fileHeaders) {
                check(++count <= 20_000) { "ZIP has too many entries." }
                check(entry.fileName.isNotBlank() && !entry.fileName.startsWith("/") &&
                    '\\' !in entry.fileName && ':' !in entry.fileName && ".." !in entry.fileName.split('/')) {
                    "Unsafe ZIP entry path."
                }
                val output = File(destination, entry.fileName)
                check(output.canonicalPath.startsWith(destination.canonicalPath + File.separator)) {
                    "Unsafe ZIP entry path."
                }
                if (entry.isDirectory) {
                    check(output.mkdirs() || output.isDirectory)
                } else {
                    check(output.parentFile?.let { it.mkdirs() || it.isDirectory } == true)
                    zip.getInputStream(entry).buffered().use { input ->
                        Files.newOutputStream(output.toPath(), java.nio.file.StandardOpenOption.CREATE_NEW,
                            java.nio.file.StandardOpenOption.WRITE).buffered().use { stream ->
                            val buffer = ByteArray(64 * 1024)
                            while (true) {
                                val read = input.read(buffer)
                                if (read < 0) break
                                bytes += read
                                check(bytes <= 4L * 1024 * 1024 * 1024) { "ZIP exceeds the 4 GiB extraction limit." }
                                stream.write(buffer, 0, read)
                            }
                        }
                    }
                }
            }
        }
        return count
    } catch (error: Exception) {
        destination.deleteRecursively()
        throw error
    }
}
internal data class SystemTrashItem(val uri: Uri, val name: String, val mime: String)

internal fun systemTrash(resolver: ContentResolver): List<SystemTrashItem> {
    if (Build.VERSION.SDK_INT < 30) return emptyList()
    val collection = MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL)
    val columns = arrayOf("_id", "_display_name", "mime_type", "volume_name")
    val options = Bundle().apply {
        putInt(MediaStore.QUERY_ARG_MATCH_TRASHED, MediaStore.MATCH_ONLY)
        putString(ContentResolver.QUERY_ARG_SQL_SORT_ORDER, "date_modified DESC")
    }
    return resolver.query(collection, columns, options, null)?.use { cursor ->
        buildList {
            while (cursor.moveToNext()) {
                val volume = cursor.getString(3) ?: continue
                val id = cursor.getLong(0)
                val mime = cursor.getString(2) ?: continue
                val items = when {
                    mime.startsWith("image/") -> MediaStore.Images.Media.getContentUri(volume)
                    mime.startsWith("video/") -> MediaStore.Video.Media.getContentUri(volume)
                    mime.startsWith("audio/") -> MediaStore.Audio.Media.getContentUri(volume)
                    else -> continue
                }
                add(SystemTrashItem(ContentUris.withAppendedId(items, id), cursor.getString(1) ?: "Media", mime))
            }
        }
    }.orEmpty()
}

@Composable
internal fun TrashScreen() {
    val context = LocalContext.current
    val trash = remember(context) { MobileTrash(context) }
    val scope = rememberCoroutineScope()
    var rows by remember { mutableStateOf<List<TrashRecord>?>(null) }
    var selected by remember { mutableStateOf<TrashRecord?>(null) }
    var status by remember { mutableStateOf("") }
    var working by remember { mutableStateOf(false) }
    var confirmPurge by remember { mutableStateOf(false) }
    var systemRows by remember { mutableStateOf<List<SystemTrashItem>>(emptyList()) }
    var selectedSystem by remember { mutableStateOf<SystemTrashItem?>(null) }
    var refreshSystem by remember { mutableIntStateOf(0) }
    var systemError by remember { mutableStateOf(false) }
    val restoreMedia = rememberLauncherForActivityResult(ActivityResultContracts.StartIntentSenderForResult()) { result ->
        if (result.resultCode == Activity.RESULT_OK) {
            status = "Media restored. Scan again to update Disk Usage."
            selectedSystem = null
            refreshSystem++
        }
    }
    LaunchedEffect(trash) {
        rows = withContext(Dispatchers.IO) { trash.entries() }
    }
    LaunchedEffect(refreshSystem) {
        val result = withContext(Dispatchers.IO) { runCatching { systemTrash(context.contentResolver) } }
        systemRows = result.getOrDefault(emptyList())
        systemError = result.isFailure
    }
    Column {
        if (status.isNotEmpty()) Text(status)
        LazyColumn(Modifier.weight(1f)) {
            item { Text("App Trash", style = MaterialTheme.typography.titleMedium) }
            if (rows == null) item { CircularProgressIndicator() }
            else if (rows.orEmpty().isEmpty()) item { Text("App Trash is empty.") }
            items(rows.orEmpty(), key = { it.payload.path }) { item ->
                ListItem(
                    headlineContent = { Text(item.name) },
                    supportingContent = { Text(item.original.path) },
                    leadingContent = { MediaThumbnail(item.preview()) },
                    modifier = Modifier.clickable(enabled = !working) { selected = item }
                )
            }
            if (Build.VERSION.SDK_INT >= 30) {
                item {
                    Spacer(Modifier.height(12.dp))
                    Text("System Trash", style = MaterialTheme.typography.titleMedium)
                    if (systemRows.isEmpty()) Text(if (systemError) "System Trash is unavailable." else "No trashed media accessible to this app.")
                }
                items(systemRows, key = { it.uri.toString() }) { item ->
                    ListItem(headlineContent = { Text(item.name) },
                        modifier = Modifier.clickable { selectedSystem = item })
                }
            }
        }
    }
    selectedSystem?.let { item ->
        AlertDialog(
            onDismissRequest = { selectedSystem = null },
            title = { Text(item.name) },
            text = {
                Column {
                    Text("Android will ask for permission to restore this file.")
                    TextButton(onClick = {
                        status = runCatching {
                            context.startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(item.uri, item.mime)
                                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
                            ""
                        }.getOrDefault("No viewer could open this media.")
                    }) { Text("Open file") }
                }
            },
            confirmButton = {
                if (Build.VERSION.SDK_INT >= 30) TextButton(onClick = {
                    runCatching {
                        val sender = MediaStore.createTrashRequest(context.contentResolver, listOf(item.uri), false).intentSender
                        restoreMedia.launch(IntentSenderRequest.Builder(sender).build())
                    }.onFailure { status = "Could not request restore."; selectedSystem = null }
                }) { Text("Restore") }
            },
            dismissButton = { TextButton(onClick = { selectedSystem = null }) { Text("Close") } }
        )
    }
    selected?.let { item ->
        AlertDialog(
            onDismissRequest = { if (!working) selected = null },
            title = { Text(item.name) },
            text = { Column { MediaThumbnail(item.preview(), Modifier.fillMaxWidth().height(150.dp), 480)
                Text(item.original.path)
                PreviewActions(item.preview())
                TextButton(enabled = !working, onClick = { confirmPurge = true }) {
                    Text("Delete permanently", color = MaterialTheme.colorScheme.error)
                }
            } },
            confirmButton = {
                TextButton(enabled = !working, onClick = {
                    working = true
                    scope.launch {
                        val restored = withContext(Dispatchers.IO) { trash.restore(item) }
                        rows = withContext(Dispatchers.IO) { trash.entries() }
                        status = if (restored) "Restored to the original location. Scan again to update Disk Usage."
                            else "Could not restore. Check the original folder and conflicting files."
                        selected = null
                        working = false
                    }
                }) { Text("Restore") }
            },
            dismissButton = { TextButton(enabled = !working, onClick = { selected = null }) { Text("Close") } }
        )
    }
    if (confirmPurge) selected?.let { item ->
        AlertDialog(
            onDismissRequest = { confirmPurge = false },
            title = { Text("Delete permanently?") },
            text = { Text("${item.name} will be removed from Trash.") },
            confirmButton = {
                TextButton(onClick = {
                    confirmPurge = false
                    working = true
                    scope.launch {
                        val purged = withContext(Dispatchers.IO) { trash.purge(item) }
                        rows = withContext(Dispatchers.IO) { trash.entries() }
                        status = if (purged) "Removed from Trash." else "Could not remove this item."
                        selected = null
                        working = false
                    }
                }) { Text("Delete permanently", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { confirmPurge = false }) { Text("Cancel") } }
        )
    }

}


@Composable
internal fun ZipBrowser(name: String, local: () -> File?, document: Uri?, onClose: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var files by remember { mutableStateOf<List<String>>(emptyList()) }
    var source by remember { mutableStateOf<File?>(null) }
    var destination by remember { mutableStateOf<File?>(null) }
    var working by remember { mutableStateOf(true) }
    var status by remember { mutableStateOf("Reading ZIP…") }
    var extracted by remember { mutableStateOf(false) }
    var listed by remember { mutableStateOf(false) }
    var encrypted by remember { mutableStateOf(false) }
    var password by remember { mutableStateOf("") }
    DisposableEffect(Unit) {
        onDispose { source?.takeIf { document != null }?.delete() }
    }
    LaunchedEffect(Unit) {
        try {
            withContext(Dispatchers.IO) {
                val direct = local()
                val archive = direct ?: run {
                    val uri = requireNotNull(document) { "ZIP is unavailable." }
                    val temp = File.createTempFile("preview-", ".zip", context.cacheDir)
                    try {
                        requireNotNull(context.contentResolver.openInputStream(uri)).use { input ->
                            temp.outputStream().buffered().use { output ->
                                var total = 0L
                                val buffer = ByteArray(64 * 1024)
                                while (true) {
                                    val read = input.read(buffer)
                                    if (read < 0) break
                                    total += read
                                    check(total <= 1024L * 1024 * 1024) { "Folder-access ZIP preview is limited to 1 GiB." }
                                    output.write(buffer, 0, read)
                                }
                            }
                        }
                        temp
                    } catch (error: Exception) {
                        temp.delete()
                        throw error
                    }
                }
                source = archive
                val trash = context.getExternalFilesDir("trash")?.canonicalFile
                val parent = if (direct == null || direct.parentFile?.parentFile == trash) {
                    Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
                } else requireNotNull(direct.parentFile)
                val base = File(name).name.substringBeforeLast('.').take(100).ifBlank { "Archive" }
                destination = generateSequence(1) { it + 1 }.map {
                    File(parent, if (it == 1) "$base (extracted)" else "$base (extracted $it)")
                }.first { !it.exists() }
                ZipFile(archive).use { zip ->
                    val headers = zip.fileHeaders
                    encrypted = zip.isEncrypted
                    files = headers.take(200).map { it.fileName }
                    listed = true
                    status = "${headers.size} entries" + if (encrypted) " · Password protected" else ""
                }
            }
        } catch (error: java.io.IOException) {
            status = "Could not read ZIP: ${error.message}"
        } catch (error: IllegalArgumentException) {
            status = error.message ?: "Could not read ZIP."
        } catch (error: IllegalStateException) {
            status = error.message ?: "Could not read ZIP."
        } catch (_: SecurityException) {
            status = "Storage access is unavailable."
        } finally {
            working = false
        }
    }
    AlertDialog(
        onDismissRequest = { if (!working) onClose() },
        title = { Text(name) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(status)
                if (working) LinearProgressIndicator(Modifier.fillMaxWidth())
                if (encrypted && !working && !extracted) OutlinedTextField(
                    password, { password = it }, label = { Text("ZIP password") },
                    visualTransformation = PasswordVisualTransformation(), singleLine = true
                )
                if (listed) destination?.let { Text(it.path, style = MaterialTheme.typography.bodySmall) }
                if (files.isNotEmpty()) LazyColumn(Modifier.heightIn(max = 200.dp)) {
                    items(files) { Text(it, Modifier.padding(vertical = 4.dp)) }
                }
            }
        },
        confirmButton = {
            if (listed && !extracted) TextButton(enabled = !working && (!encrypted || password.isNotEmpty()), onClick = {
                val archive = source ?: return@TextButton
                val folder = destination ?: return@TextButton
                working = true
                status = "Extracting ZIP…"
                val secret = password.toCharArray()
                password = ""
                scope.launch {
                    val result = withContext(Dispatchers.IO) {
                        try { runCatching { extractZip(archive, folder, secret) } }
                        finally { secret.fill('\u0000') }
                    }
                    extracted = result.isSuccess
                    status = result.fold(
                        { "Extracted $it entries. Scan again to update Disk Usage." },
                        { "Could not extract ZIP: ${it.message}" }
                    )
                    working = false
                }
            }) { Text("Extract") }
        },
        dismissButton = { TextButton(enabled = !working, onClick = onClose) { Text("Close") } }
    )
}

internal fun createZip(source: File, password: CharArray): File {
    val parent = requireNotNull(source.parentFile)
    check(source.canonicalFile == source.absoluteFile && source.exists()) { "Source unavailable." }
    val output = (1..100).asSequence().map {
        File(parent, if (it == 1) "${source.name}.zip" else "${source.name} ($it).zip")
    }.firstOrNull { it.createNewFile() } ?: error("No unused ZIP name available.")
    try {
        val files = source.walkTopDown().onFail { _, error -> throw error }
            .onEnter { directory ->
                check(directory.canonicalFile == directory.absoluteFile) { "Linked folders cannot be archived." }
                true
            }
        ZipOutputStream(output.outputStream().buffered(), password).use { zip ->
            files.forEachIndexed { index, file ->
                check(index < 20_000) { "ZIP exceeds the 20,000-entry limit." }
                check(file.canonicalFile == file.absoluteFile) { "Linked files cannot be archived." }
                val params = ZipParameters().apply {
                    fileNameInZip = file.relativeTo(parent).invariantSeparatorsPath + if (file.isDirectory) "/" else ""
                    if (!file.isDirectory && password.isNotEmpty()) {
                        isEncryptFiles = true
                        encryptionMethod = EncryptionMethod.AES
                        aesKeyStrength = AesKeyStrength.KEY_STRENGTH_256
                    }
                }
                zip.putNextEntry(params)
                if (!file.isDirectory) file.inputStream().buffered().use { it.copyTo(zip, 64 * 1024) }
                zip.closeEntry()
            }
        }
    } catch (error: Exception) {
        output.delete()
        throw error
    }
    return output
}

@Composable
internal fun CreateZipAction(entry: Entry, fromMenu: Boolean = false, onClose: () -> Unit = {}) {
    val path = entry.path ?: return
    if (entry.isProtected || entry.parent < 0 || fileExtension(entry.name) == ".zip" && !entry.folder) return
    var open by remember(entry.id, fromMenu) { mutableStateOf(fromMenu) }
    var password by remember(entry.id) { mutableStateOf("") }
    var confirm by remember(entry.id) { mutableStateOf("") }
    var busy by remember(entry.id) { mutableStateOf(false) }
    var result by remember(entry.id) { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    if (!fromMenu) TextButton(onClick = { open = true; result = null }) { Text("Create ZIP") }
    if (open) AlertDialog(
        onDismissRequest = { if (!busy) { open = false; password = ""; confirm = ""; onClose() } },
        title = { Text("Create ZIP") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Save a ZIP next to ${entry.name}.")
                if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
                result?.let { Text(it) }
                if (!busy) {
                    OutlinedTextField(password, { password = it }, label = { Text("Password (optional)") },
                        visualTransformation = PasswordVisualTransformation(), singleLine = true)
                    if (password.isNotEmpty()) OutlinedTextField(confirm, { confirm = it }, label = { Text("Confirm password") },
                        visualTransformation = PasswordVisualTransformation(), singleLine = true)
                }
            }
        },
        confirmButton = {
            TextButton(enabled = !busy && password == confirm, onClick = {
                busy = true
                val secret = password.toCharArray()
                password = ""
                confirm = ""
                scope.launch {
                    val created = withContext(Dispatchers.IO) {
                        try {
                            runCatching {
                                val source = File(path)
                                val root = Environment.getExternalStorageDirectory()
                                check(!LocalStorageScanner(root).isProtectedPath(source)) { "Protected source." }
                                createZip(source, secret)
                            }
                        } finally { secret.fill('\u0000') }
                    }
                    result = created.fold({ "Created ${it.name}. Scan again to show it in Disk Usage." },
                        { "Could not create ZIP: ${it.message}" })
                    busy = false
                }
            }) { Text("Create") }
        },
        dismissButton = { TextButton(enabled = !busy, onClick = { open = false; password = ""; confirm = ""; onClose() }) { Text("Close") } }
    )
}

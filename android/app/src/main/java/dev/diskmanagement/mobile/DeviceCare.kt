package dev.diskmanagement.mobile

import android.content.Intent
import android.provider.Settings
import android.text.format.Formatter
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import java.io.File
import java.nio.file.Files
import java.nio.file.LinkOption
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private fun ComponentActivity.carePage(content: @Composable () -> Unit) {
    val light = getSharedPreferences("storage", android.content.Context.MODE_PRIVATE).getBoolean("light_mode", false)
    setContent {
        DiskManagementTheme(lightMode = light) {
            Surface(Modifier.fillMaxSize()) {
                Column(Modifier.safeDrawingPadding()) {
                    TextButton(onClick = { finish() }) { Text("Back") }
                    content()
                }
            }
        }
    }
}

class GameCenterActivity : ComponentActivity() {
    override fun onCreate(state: android.os.Bundle?) {
        super.onCreate(state)
        carePage { GameCenter() }
    }
}

internal data class PreviewEntry(val file: File, val size: Long, val modified: Long)

internal fun oldPreviews(dir: File, now: Long): List<PreviewEntry> {
    if (Files.isSymbolicLink(dir.toPath())) return emptyList()
    val pattern = Regex("preview-[0-9]+\\.zip")
    return dir.listFiles().orEmpty().mapNotNull { file ->
        if (!pattern.matches(file.name) || !Files.isRegularFile(file.toPath(), LinkOption.NOFOLLOW_LINKS)) return@mapNotNull null
        val modified = file.lastModified()
        if (modified in 1..(now - 86_400_000L)) PreviewEntry(file, file.length(), modified) else null
    }
}

internal fun movePreviews(source: File, dest: File, approved: List<PreviewEntry>): Int {
    if (dest.parentFile != source && source.parentFile != dest) return 0
    if (Files.isSymbolicLink(dest.toPath()) || (!dest.isDirectory && !dest.mkdir())) return 0
    val current = oldPreviews(source, System.currentTimeMillis()).toSet()
    return approved.count { entry ->
        entry in current && runCatching {
            Files.move(entry.file.toPath(), File(dest, entry.file.name).toPath())
        }.isSuccess
    }
}

class SafeCleanActivity : ComponentActivity() {
    override fun onCreate(state: android.os.Bundle?) {
        super.onCreate(state)
        carePage { Review() }
    }

    @Composable private fun Review() {
        val cache = remember { cacheDir }
        val bin = remember { File(cache, "preview-recovery") }
        val scope = rememberCoroutineScope()
        var active by remember { mutableStateOf(emptyList<PreviewEntry>()) }
        var saved by remember { mutableStateOf(emptyList<PreviewEntry>()) }
        var busy by remember { mutableStateOf(true) }
        var status by remember { mutableStateOf("") }
        var confirm by remember { mutableStateOf(false) }
        suspend fun refresh() {
            val now = System.currentTimeMillis()
            val result = withContext(Dispatchers.IO) { oldPreviews(cache, now) to oldPreviews(bin, now) }
            active = result.first; saved = result.second; busy = false
        }
        LaunchedEffect(Unit) { refresh() }
        fun move(restore: Boolean) {
            if (busy) return
            busy = true
            val entries = if (restore) saved else active
            scope.launch {
                val count = withContext(Dispatchers.IO) {
                    if (restore) movePreviews(bin, cache, entries) else movePreviews(cache, bin, entries)
                }
                status = "${if (restore) "Restored" else "Moved to recovery"}: $count of ${entries.size}."
                refresh()
            }
        }
        val size = Formatter.formatFileSize(this, active.sumOf { it.size })
        Column(Modifier.verticalScroll(rememberScrollState()).padding(20.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Text("Safe Clean", style = MaterialTheme.typography.headlineMedium)
            Text(if (busy) "Checking previews…" else "${active.size} old previews · $size", style = MaterialTheme.typography.titleLarge)
            Text("Only DiskManagement temporary ZIP previews older than 24 hours. No game files, updates or personal documents.")
            active.take(5).forEach { Text(it.file.name) }
            Text("Moving files to recovery does not free space. Android can reclaim cached files, including recovery copies, at any time.")
            Button({ confirm = true }, enabled = !busy && active.isNotEmpty()) { Text("Review cleanup") }
            OutlinedButton({ move(true) }, enabled = !busy && saved.isNotEmpty()) { Text("Restore previews (${saved.size})") }
            if (status.isNotEmpty()) Text(status)
            OutlinedButton({
                runCatching { startActivity(Intent(Settings.ACTION_INTERNAL_STORAGE_SETTINGS)) }
                    .onFailure { status = "Open Android Settings > Storage to free space." }
            }) { Text("Free space in Android settings") }
        }
        if (confirm) AlertDialog(onDismissRequest = { confirm = false }, title = { Text("Move ${active.size} previews ($size) to recovery?") },
            confirmButton = { TextButton({ confirm = false; move(false) }) { Text("Move") } },
            dismissButton = { TextButton({ confirm = false }) { Text("Cancel") } })
    }
}

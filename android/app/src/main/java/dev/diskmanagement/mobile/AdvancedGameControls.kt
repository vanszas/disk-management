// Ivan Susendra (vanszas)
package dev.diskmanagement.mobile

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.pm.ApplicationInfo
import android.os.Build
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.TextButton
import androidx.compose.ui.Alignment
import androidx.compose.ui.semantics.Role
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import java.util.Locale

/** Exports commands only. The user must execute and verify them on the target device. */
@Composable
internal fun AdvancedGameControls(packageName: String, fps: Int, scalePercent: Int) {
    val context = LocalContext.current
    val validName = remember(packageName) {
        packageName.length <= 255 && Regex("[A-Za-z][A-Za-z0-9_]*(\\.[A-Za-z][A-Za-z0-9_]*)+").matches(packageName)
    }
    val game = remember(packageName, validName) {
        validName && runCatching {
            @Suppress("DEPRECATION")
            context.packageManager.getApplicationInfo(packageName, 0).category == ApplicationInfo.CATEGORY_GAME
        }.getOrDefault(false)
    }
    val validValues = fps in listOf(0, 30, 40, 45, 60, 90, 120) && scalePercent in 70..100
    var backup by remember(packageName) { mutableStateOf("") }
    var originalMode by remember(packageName) { mutableStateOf("") }
    var offline by remember(packageName) { mutableStateOf(false) }
    var risk by remember(packageName) { mutableStateOf(false) }
    var saved by remember(packageName) { mutableStateOf(false) }
    var action by remember(packageName) { mutableStateOf<String?>(null) }
    val ready = Build.VERSION.SDK_INT >= 33 && game && validValues
    val backupValid = backup.length in 1..4096 && Regex("[A-Za-z0-9_=.,:-]+").matches(backup)
    val modeValid = originalMode in listOf("standard", "performance", "battery")
    fun copy(text: String) {
        val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        clipboard.setPrimaryClip(ClipData.newPlainText("Game Mode ADB commands", text))
    }
    val c = LocalDmColors.current
    Column(Modifier.fillMaxWidth().padding(top = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("Game Mode via ADB", style = MaterialTheme.typography.titleMedium)
        Text("Offline single-player only. Rule violations risk bans. No anti-cheat bypass. Nothing runs automatically.",
            style = MaterialTheme.typography.bodyMedium)
        Text("Requires USB debugging and a computer with ADB. The device or game may block changes. FPS caps cannot raise FPS.",
            style = MaterialTheme.typography.bodyMedium, color = c.muted)
        if (!ready) Text("Requires Android 13+, a visible installed game, FPS 0/30/40/45/60/90/120 and scale 70-100%.",
            style = MaterialTheme.typography.bodyMedium)
        if (ready) {
            val readCommands = "adb shell device_config get game_overlay $packageName\nadb shell cmd game list-modes $packageName"
            Text("1. Back up current settings", style = MaterialTheme.typography.titleSmall)
            Text("Connect only the intended device. Run the read-only commands. Save the exact overlay and mode externally before each change. Stop if the mode is unknown.",
                style = MaterialTheme.typography.bodyMedium)
            OutlinedButton(onClick = { copy(readCommands) }, modifier = Modifier.fillMaxWidth()) { Text("Copy backup commands") }
            OutlinedTextField(value = backup, onValueChange = { backup = it; saved = false },
                modifier = Modifier.fillMaxWidth(), label = { Text("Exact overlay or null") }, singleLine = true)
            OutlinedTextField(value = originalMode, onValueChange = { originalMode = it; saved = false },
                modifier = Modifier.fillMaxWidth(), label = { Text("Original mode") }, singleLine = true,
                supportingText = { Text("standard, performance or battery") })
            Text("2. Confirm offline use", style = MaterialTheme.typography.titleSmall)
            Text("The override replaces the entire overlay for this game, including OEM settings. Other modes and settings may be lost until restore. Restore uses your exact entries. 'null' deletes the override.",
                style = MaterialTheme.typography.bodyMedium)
            GameConsent("I saved the exact original overlay and mode externally", saved) { saved = it }
            GameConsent("I will use this only offline and single-player", offline) { offline = it }
            GameConsent("I understand rule violations and ban risk", risk) { risk = it }
            val canExport = backupValid && modeValid && saved && offline && risk
            Button(enabled = canExport, modifier = Modifier.fillMaxWidth(), onClick = { action = "apply" }) { Text("Review change commands") }
            OutlinedButton(enabled = canExport, modifier = Modifier.fillMaxWidth(), onClick = { action = "restore" }) { Text("Review restore commands") }
            Text("Never switch ADB devices. Run one command at a time. Stop on errors. Restart the game. Readback shows configuration only. Verify with an FPS counter or Perfetto. Restore and verify before online play.",
                style = MaterialTheme.typography.bodyMedium)
        }
    }
    if (action != null && ready) {
        val restoring = action == "restore"
        AlertDialog(
            onDismissRequest = { action = null },
            title = { Text(if (restoring) "Confirm restore export" else "Confirm change export") },
            text = { Text("Offline single-player only. The game may prohibit these settings and your account could be banned. Commands affect only $packageName. Export does not apply or verify anything. Continue?") },
            confirmButton = {
                Button(onClick = {
                    val overlay = if (restoring) backup else "mode=2,downscaleFactor=${String.format(Locale.US, "%.2f", scalePercent / 100.0)},fps=$fps"
                    val write = if (restoring && overlay == "null") {
                        "adb shell device_config delete game_overlay $packageName"
                    } else {
                        // Quoting is interpreted by the remote Android shell; restrict the payload to printable ASCII above.
                        "adb shell device_config put game_overlay $packageName " + "'" + overlay.replace("'", "'\\''") + "'"
                    }
                    val mode = if (restoring) originalMode else "performance"
                    copy("$write\nadb shell cmd game mode $mode $packageName\nadb shell device_config get game_overlay $packageName\nadb shell cmd game list-modes $packageName")
                    action = null
                    offline = false
                    risk = false
                    saved = false
                }) { Text("Confirm and copy") }
            },
            dismissButton = { TextButton(onClick = { action = null }) { Text("Cancel") } }
        )
    }
}

@Composable
private fun GameConsent(label: String, checked: Boolean, update: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().toggleable(value = checked, role = Role.Checkbox, onValueChange = update)
        .heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Checkbox(checked = checked, onCheckedChange = null)
        Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
    }
}

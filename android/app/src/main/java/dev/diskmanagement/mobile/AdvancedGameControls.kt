// Ivan Susendra (vanszas)
package dev.diskmanagement.mobile

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.pm.ApplicationInfo
import android.os.Build
import androidx.compose.foundation.layout.Column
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
    Column {
        Text("Advanced Game Mode (optional, ADB only)")
        Text("Offline single-player only. Changes may violate game rules and risk bans. No anti-cheat bypass. Nothing runs automatically.")
        Text("Requires Android 13+, an installed game visible to this app, USB debugging and a computer with ADB. OEM or game opt-out may prevent interventions. FPS caps cannot increase FPS.")
        if (!ready) Text("Unavailable: target must be a visible installed game on Android 13+, FPS 0/30/40/45/60/90/120 and scale 70–100%.")
        if (ready) {
            val readCommands = "adb shell device_config get game_overlay $packageName\nadb shell cmd game list-modes $packageName"
            Text("1. Connect only the intended device. Copy and run these read-only commands. Save the exact overlay output and current mode externally before every change; stop if the mode cannot be determined.")
            Button(onClick = { copy(readCommands) }) { Text("Copy backup/read commands") }
            OutlinedTextField(value = backup, onValueChange = { backup = it; saved = false }, label = { Text("Exact overlay output (or null)") }, singleLine = true)
            OutlinedTextField(value = originalMode, onValueChange = { originalMode = it; saved = false }, label = { Text("Original mode: standard, performance, battery") }, singleLine = true)
            Text("2. Preserve the original values externally. The override replaces this package's entire overlay, including any OEM settings. Restore uses the exact values entered here; 'null' deletes the override. Other modes and settings may be lost until restore.")
            androidx.compose.foundation.layout.Row { Checkbox(checked = saved, onCheckedChange = { saved = it }); Text("I saved the exact original overlay and mode externally") }
            androidx.compose.foundation.layout.Row { Checkbox(checked = offline, onCheckedChange = { offline = it }); Text("I will use this only offline and single-player") }
            androidx.compose.foundation.layout.Row { Checkbox(checked = risk, onCheckedChange = { risk = it }); Text("I understand rule violations and ban risk") }
            val canExport = backupValid && modeValid && saved && offline && risk
            Button(enabled = canExport, onClick = { action = "apply" }) { Text("Review change commands") }
            Button(enabled = canExport, onClick = { action = "restore" }) { Text("Review restore commands") }
            Text("Run one command at a time and stop on errors. Restart the game. Readback shows configuration only, not whether the intervention actually works; verify with FPS counter or Perfetto. Restore and verify before online play. Never select a different ADB device.")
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
            dismissButton = { Button(onClick = { action = null }) { Text("Cancel") } }
        )
    }
}

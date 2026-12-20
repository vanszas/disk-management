package dev.diskmanagement.mobile

import android.content.Intent
import android.content.pm.ApplicationInfo
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import org.json.JSONObject

private data class LaunchableGame(val packageName: String, val label: String)

@Composable
internal fun GameCenter() {
    val context = LocalContext.current
    val prefs = remember { context.getSharedPreferences("game_center", 0) }
    val games = remember {
        val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        @Suppress("DEPRECATION")
        context.packageManager.queryIntentActivities(intent, 0).mapNotNull { info ->
            val app = info.activityInfo?.applicationInfo ?: return@mapNotNull null
            // Android's game category is advisory, not a guarantee of offline operation.
            if (app.category != ApplicationInfo.CATEGORY_GAME) return@mapNotNull null
            LaunchableGame(app.packageName, info.loadLabel(context.packageManager).toString())
        }.distinctBy { it.packageName }.sortedBy { it.label.lowercase() }
    }
    var selected by remember { mutableStateOf<LaunchableGame?>(null) }
    var profile by remember { mutableStateOf(GameProfile()) }
    var profileSlot by remember { mutableIntStateOf(0) }
    var profileCount by remember { mutableIntStateOf(1) }
    var favorites by remember { mutableStateOf(prefs.getStringSet("favorites", emptySet())?.toSet() ?: emptySet()) }
    var message by remember { mutableStateOf("") }
    var manipulation by remember { mutableStateOf(false) }
    var confirmManipulation by remember { mutableStateOf(false) }
    var pendingExport by remember { mutableStateOf("") }
    fun save(p: GameProfile) {
        val game = selected ?: return
        if (p.valid()) {
            profile = p
            prefs.edit().putString("profile:${game.packageName}:$profileSlot", p.json().toString()).apply()
        }
    }
    val importer = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) try {
            val text = context.contentResolver.openInputStream(uri)?.bufferedReader()?.use { reader ->
                val chars = CharArray(16385)
                val result = StringBuilder()
                while (result.length < chars.size) {
                    val count = reader.read(chars, result.length, chars.size - result.length)
                    if (count < 0) break
                    result.append(chars, result.length, count)
                }
                require(result.length <= 16384)
                result.toString()
            } ?: error("Cannot open file")
            save(GameProfile.parse(JSONObject(text)))
            message = "Profile imported. Settings are advice only."
        } catch (_: Exception) { message = "Invalid or unreadable profile; nothing changed." }
    }
    val exporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/json")) { uri ->
        if (uri != null) try {
            val stream = context.contentResolver.openOutputStream(uri) ?: error("Cannot open file")
            stream.bufferedWriter().use { it.write(pendingExport) }
            message = "Profile exported."
        } catch (_: Exception) { message = "Could not export profile." }
    }
    fun open(intent: Intent) {
        try { context.startActivity(intent) } catch (_: Exception) { message = "This action is not supported on this device." }
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("Game Center", style = MaterialTheme.typography.headlineMedium)
        Text(if (manipulation) "Manipulasi · offline only" else "Safe mode")
        if (message.isNotEmpty()) Text(message)
        if (selected == null) {
            Text("Installed games (Android game category). Availability depends on launcher visibility.")
            if (games.isEmpty()) Text("No categorized launchable games found.")
            games.sortedByDescending { it.packageName in favorites }.forEach { game ->
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    Text(game.label, Modifier.weight(1f).clickable {
                        selected = game
                        manipulation = false
                        profileSlot = 0
                        profileCount = prefs.getInt("count:${game.packageName}", 1).coerceIn(1, 50)
                        profile = try { GameProfile.parse(JSONObject(prefs.getString("profile:${game.packageName}:0", null) ?: "{}")) } catch (_: Exception) { GameProfile() }
                    }.padding(8.dp))
                    TextButton(onClick = {
                        favorites = if (game.packageName in favorites) favorites - game.packageName else favorites + game.packageName
                        prefs.edit().putStringSet("favorites", favorites).apply()
                    }) { Text(if (game.packageName in favorites) "Unpin" else "Pin") }
                }
            }
        } else {
            val game = selected!!
            TextButton(onClick = { selected = null; manipulation = false }) { Text("← Games") }
            Text(game.label, style = MaterialTheme.typography.titleLarge)
            Text(game.packageName)
            Button(onClick = {
                val launch = context.packageManager.getLaunchIntentForPackage(game.packageName)
                if (launch == null) message = "Game is no longer launchable." else open(launch)
            }) { Text("Launch game") }
            OutlinedButton(onClick = { open(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${game.packageName}"))) }) { Text("Android app settings") }
            Text("Graphics profile is a manual advisor. Apply these values inside the game; saving does not change game settings.")
            Text("Profile ${profileSlot + 1} of $profileCount")
            Row {
                TextButton(enabled = profileSlot > 0, onClick = {
                    profileSlot--
                    profile = try { GameProfile.parse(JSONObject(prefs.getString("profile:${game.packageName}:$profileSlot", null) ?: "{}")) } catch (_: Exception) { GameProfile() }
                }) { Text("Previous") }
                TextButton(enabled = profileSlot + 1 < profileCount, onClick = {
                    profileSlot++
                    profile = try { GameProfile.parse(JSONObject(prefs.getString("profile:${game.packageName}:$profileSlot", null) ?: "{}")) } catch (_: Exception) { GameProfile() }
                }) { Text("Next") }
                TextButton(enabled = profileCount < 50, onClick = {
                    val copy = profile.copy(name = (profile.name.take(75) + " copy"))
                    profileSlot = profileCount
                    profileCount++
                    prefs.edit().putInt("count:${game.packageName}", profileCount).apply()
                    save(copy)
                }) { Text("Duplicate") }
            }
            GameName(profile.name) { save(profile.copy(name = it)) }
            GameProfile.presets(profile.name).entries.chunked(2).forEach { pair ->
                Row { pair.forEach { (title, preset) -> TextButton({ save(preset) }, Modifier.weight(1f)) { Text(title) } } }
            }
            GameNumber("FPS", profile.fps, 15..240) { save(profile.copy(fps = it)) }
            GameNumber("Resolution scale %", profile.scalePercent, 25..100) { save(profile.copy(scalePercent = it)) }
            GameLevel("Texture", profile.texture) { save(profile.copy(texture = it)) }
            GameLevel("Shadow", profile.shadow) { save(profile.copy(shadow = it)) }
            GameLevel("Effects", profile.effects) { save(profile.copy(effects = it)) }
            var more by remember(game.packageName) { mutableStateOf(false) }
            OutlinedButton({ more = !more }) { Text(if (more) "Hide graphics" else "More graphics (manual)") }
            if (more) GameProfile.graphics.forEach { (label, choices) ->
                var expanded by remember { mutableStateOf(false) }
                Box {
                    TextButton({ expanded = true }) { Text("$label: ${profile.options[label] ?: "Default"}") }
                    DropdownMenu(expanded, { expanded = false }) {
                        (listOf("Default") + choices).forEach { choice ->
                            DropdownMenuItem(text = { Text(choice) }, onClick = {
                                save(profile.copy(options = if (choice == "Default") profile.options - label else profile.options + (label to choice)))
                                expanded = false
                            })
                        }
                    }
                }
            }
            Row {
                TextButton(onClick = { pendingExport = profile.json().toString(2); exporter.launch("game-profile.json") }) { Text("Export") }
                TextButton(onClick = { importer.launch(arrayOf("application/json", "text/plain")) }) { Text("Import") }
                TextButton(onClick = { save(GameProfile()); message = "Profile reset." }) { Text("Reset") }
            }
            Text("Offline Manipulasi mode is off by default. Online games are prohibited. Advanced actions may violate game rules and cause bans. No game files are edited by this screen.")
            if (!manipulation) {
                OutlinedButton(onClick = { confirmManipulation = true }) { Text("Enable offline Manipulasi") }
            } else {
                OutlinedButton(onClick = { manipulation = false }) { Text("Disable Manipulasi") }
                AdvancedGameControls(game.packageName, profile.fps, profile.scalePercent)
            }
        }
    }
    if (confirmManipulation) AlertDialog(
        onDismissRequest = { confirmManipulation = false },
        title = { Text("Offline games only") },
        text = { Text("Advanced actions may cause bans. Only continue for an offline game, never an online game. You are responsible for complying with its rules.") },
        confirmButton = { TextButton(onClick = { manipulation = true; confirmManipulation = false }) { Text("I confirm offline use") } },
        dismissButton = { TextButton(onClick = { confirmManipulation = false }) { Text("Cancel") } }
    )
}

@Composable
private fun GameName(value: String, onChange: (String) -> Unit) {
    var input by remember(value) { mutableStateOf(value) }
    OutlinedTextField(value = input, onValueChange = { input = it; if (it.isNotBlank() && it.length <= 80) onChange(it) }, label = { Text("Profile name") }, singleLine = true)
}

@Composable
private fun GameNumber(label: String, value: Int, range: IntRange, onChange: (Int) -> Unit) {
    var input by remember(label, value) { mutableStateOf(value.toString()) }
    OutlinedTextField(value = input, onValueChange = { input = it; it.toIntOrNull()?.takeIf { n -> n in range }?.let(onChange) }, label = { Text("$label (${range.first}–${range.last})") }, singleLine = true)
}

@Composable
private fun GameLevel(label: String, value: String, onChange: (String) -> Unit) {
    Text("$label: $value")
    GameProfile.levels.filterNot { label == "Texture" && it == "Off" }.chunked(3).forEach { group ->
        Row { group.forEach { level -> TextButton(onClick = { onChange(level) }) { Text(level) } } }
    }
}

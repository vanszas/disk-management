package dev.diskmanagement.mobile

import android.content.Intent
import android.content.pm.ApplicationInfo
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.ui.Alignment
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.text.style.TextOverflow
import androidx.core.graphics.drawable.toBitmap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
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

@OptIn(ExperimentalLayoutApi::class)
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
    fun loadProfile(game: LaunchableGame, slot: Int) {
        profileSlot = slot
        profile = runCatching {
            val raw = prefs.getString("profile:${game.packageName}:$slot", null)
            if (raw == null) GameProfile() else GameProfile.parse(JSONObject(raw))
        }.getOrDefault(GameProfile())
        message = ""
    }

    val c = LocalDmColors.current
    val libraryState = rememberLazyListState()
    val game = selected
    Column(Modifier.fillMaxSize().imePadding().padding(horizontal = 14.dp)) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.Center) {
            Text("Game Center", style = MaterialTheme.typography.headlineSmall)
            Surface(
                shape = MaterialTheme.shapes.large,
                color = if (manipulation) c.warn.copy(alpha = 0.14f) else c.primarySubtle
            ) {
                Text(if (manipulation) "Manipulasi: offline only" else "Safe mode",
                    Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                    style = MaterialTheme.typography.labelLarge, color = c.fg)
            }
        }
        Spacer(Modifier.height(10.dp))
        if (game == null) {
            val sorted = remember(games, favorites) { games.sortedByDescending { it.packageName in favorites } }
            LazyColumn(state = libraryState, verticalArrangement = Arrangement.spacedBy(8.dp),
                contentPadding = PaddingValues(bottom = 16.dp)) {
                if (games.isEmpty()) {
                    item {
                        BentoCard(Modifier.fillMaxWidth()) {
                            Text("No games found", style = MaterialTheme.typography.titleMedium)
                            Text("Only visible launcher apps marked as games by Android appear here.",
                                color = c.muted, style = MaterialTheme.typography.bodyMedium)
                        }
                    }
                    item {
                        var preview by remember { mutableStateOf(GameProfile()) }
                        GamePresets(preview, previewOnly = true) { preview = it }
                    }
                } else {
                    item { Text("Library (${games.size})", style = MaterialTheme.typography.titleMedium) }
                    items(sorted, key = { it.packageName }) { entry ->
                        val pinned = entry.packageName in favorites
                        BentoCard(Modifier.fillMaxWidth(), contentPadding = PaddingValues(0.dp)) {
                            Row(Modifier.fillMaxWidth().clickable(onClickLabel = "Open profile") {
                                selected = entry
                                manipulation = false
                                profileCount = prefs.getInt("count:${entry.packageName}", 1).coerceIn(1, 50)
                                loadProfile(entry, 0)
                            }.padding(horizontal = 12.dp, vertical = 8.dp),
                                verticalAlignment = Alignment.CenterVertically) {
                                GameIdentity(entry, Modifier.weight(1f))
                                TextButton(onClick = {
                                    favorites = if (pinned) favorites - entry.packageName else favorites + entry.packageName
                                    prefs.edit().putStringSet("favorites", favorites).apply()
                                    if (pinned) {
                                        val widget = context.getSharedPreferences("health_widget", 0)
                                        if (widget.getString("game", "") == entry.packageName) {
                                            widget.edit().remove("game").apply()
                                            DiskWidgetProvider.refresh(context)
                                        }
                                    }
                                }) { Text(if (pinned) "Unpin" else "Pin") }
                            }
                        }
                    }
                }
            }
        } else {
            Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(10.dp)) {
                BentoCard(Modifier.fillMaxWidth(), contentPadding = PaddingValues(12.dp)) {
                    GameIdentity(game, Modifier.fillMaxWidth())
                    FlowRow {
                        TextButton(onClick = { selected = null; manipulation = false; message = "" }) { Text("Library") }
                        TextButton(onClick = {
                            open(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${game.packageName}")))
                        }) { Text("App settings") }
                    }
                }
                GamePresets(profile, previewOnly = false) { save(it) }
                key(game.packageName, profileSlot) {
                    GameGraphics(profile) { save(it) }
                    BentoCard(Modifier.fillMaxWidth()) {
                        Text("Profile ${profileSlot + 1} of $profileCount", style = MaterialTheme.typography.titleMedium)
                        FlowRow {
                            TextButton(enabled = profileSlot > 0, onClick = { loadProfile(game, profileSlot - 1) }) { Text("Previous") }
                            TextButton(enabled = profileSlot + 1 < profileCount, onClick = { loadProfile(game, profileSlot + 1) }) { Text("Next") }
                            TextButton(enabled = profileCount < 50, onClick = {
                                val copy = profile.copy(name = profile.name.take(75) + " copy")
                                profileSlot = profileCount
                                profileCount++
                                prefs.edit().putInt("count:${game.packageName}", profileCount).apply()
                                save(copy)
                            }) { Text("Duplicate") }
                        }
                        GameName(profile.name) { save(profile.copy(name = it)) }
                        FlowRow {
                            TextButton(onClick = { pendingExport = profile.json().toString(2); exporter.launch("game-profile.json") }) { Text("Export") }
                            TextButton(onClick = { importer.launch(arrayOf("application/json", "text/plain")) }) { Text("Import") }
                            TextButton(onClick = { save(GameProfile()); message = "Profile reset." }) { Text("Reset") }
                        }
                    }
                }
                BentoCard(Modifier.fillMaxWidth()) {
                    Text("Offline Manipulasi", style = MaterialTheme.typography.titleMedium)
                    Text("Off by default. Never use online. Advanced actions may break game rules and cause bans. No game files are edited.",
                        style = MaterialTheme.typography.bodyMedium)
                    Spacer(Modifier.height(8.dp))
                    if (!manipulation) {
                        OutlinedButton(onClick = { confirmManipulation = true }) { Text("Enable offline Manipulasi") }
                    } else {
                        OutlinedButton(onClick = { manipulation = false }) { Text("Disable Manipulasi") }
                        AdvancedGameControls(game.packageName, profile.fps, profile.scalePercent)
                    }
                }
                Spacer(Modifier.height(16.dp))
            }
            if (message.isNotEmpty()) Text(message, style = MaterialTheme.typography.bodyMedium)
            Button(modifier = Modifier.fillMaxWidth().padding(vertical = 8.dp).heightIn(min = 48.dp), onClick = {
                val launch = context.packageManager.getLaunchIntentForPackage(game.packageName)
                if (launch == null) message = "Game is no longer launchable." else open(launch)
            }) { Text("Play") }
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
    OutlinedTextField(modifier = Modifier.fillMaxWidth(), value = input, onValueChange = { input = it; if (it.isNotBlank() && it.length <= 80) onChange(it) }, label = { Text("Profile name") }, singleLine = true)
}

@Composable
private fun GameIdentity(game: LaunchableGame, modifier: Modifier) {
    val pm = LocalContext.current.packageManager
    val icon by produceState<ImageBitmap?>(null, game.packageName) {
        value = withContext(Dispatchers.IO) {
            runCatching { pm.getApplicationIcon(game.packageName).toBitmap(128, 128).asImageBitmap() }.getOrNull()
        }
    }
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Box(Modifier.size(44.dp)) {
            icon?.let { Image(it, contentDescription = null, modifier = Modifier.fillMaxSize()) }
        }
        Column(Modifier.weight(1f)) {
            Text(game.label, style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(game.packageName, style = MaterialTheme.typography.bodySmall, color = LocalDmColors.current.muted,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

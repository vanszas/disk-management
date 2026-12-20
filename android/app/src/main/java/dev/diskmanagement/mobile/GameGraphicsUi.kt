package dev.diskmanagement.mobile

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun GamePresets(profile: GameProfile, previewOnly: Boolean, select: (GameProfile) -> Unit) {
    val c = LocalDmColors.current
    val presets = remember(profile.name) { GameProfile.presets(profile.name) }
    val current = presets.entries.firstOrNull { it.value == profile }?.key ?: "Custom"
    BentoCard(Modifier.fillMaxWidth()) {
        Text(if (previewOnly) "Preset preview" else "Graphics preset", style = MaterialTheme.typography.titleMedium)
        Text(if (previewOnly) "Try a preset. Nothing is saved or applied." else "Apply these settings manually in the game.",
            style = MaterialTheme.typography.bodyMedium, color = c.muted)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            presets.forEach { (title, preset) ->
                FilterChip(selected = title == current, onClick = { select(preset) }, label = { Text(title) },
                    colors = FilterChipDefaults.filterChipColors(
                        containerColor = c.elevated, labelColor = c.fg,
                        selectedContainerColor = c.primary, selectedLabelColor = MaterialTheme.colorScheme.onPrimary
                    ))
            }
        }
        Surface(color = c.primarySubtle, shape = MaterialTheme.shapes.medium, modifier = Modifier.fillMaxWidth()) {
            Column(Modifier.padding(12.dp)) {
                Text("$current: ${profile.fps} FPS at ${profile.scalePercent}% scale", color = c.fg,
                    style = MaterialTheme.typography.titleSmall)
                Text("Texture: ${profile.texture}, shadows: ${profile.shadow}, effects: ${profile.effects}",
                    color = c.fg, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

@Composable
internal fun GameGraphics(profile: GameProfile, save: (GameProfile) -> Unit) {
    BentoCard(Modifier.fillMaxWidth(), contentPadding = PaddingValues(horizontal = 14.dp, vertical = 4.dp)) {
        fun option(label: String, choice: String) {
            val updated = if (choice == "Default") profile.options - label else profile.options + (label to choice)
            save(profile.copy(options = updated))
        }
        GraphicsGroup("Display and performance") {
            GameNumber("FPS", profile.fps, 15..240) { save(profile.copy(fps = it)) }
            GameNumber("Scale %", profile.scalePercent, 25..100) { save(profile.copy(scalePercent = it)) }
            GameOptions(profile, listOf("Refresh rate", "Frame pacing", "Renderer", "Dynamic resolution", "Upscaling"), ::option)
        }
        GraphicsGroup("Textures and detail") {
            GameChoice("Texture", profile.texture, GameProfile.levels.drop(1)) { save(profile.copy(texture = it)) }
            GameOptions(profile, listOf("View distance", "Foliage", "LOD bias", "Anisotropic filtering", "Anti-aliasing"), ::option)
        }
        GraphicsGroup("Lighting and shadows") {
            GameChoice("Shadow", profile.shadow, GameProfile.levels) { save(profile.copy(shadow = it)) }
            GameOptions(profile, listOf("Shadow distance", "Ambient occlusion", "Reflections"), ::option)
        }
        GraphicsGroup("Effects and motion") {
            GameChoice("Effects", profile.effects, GameProfile.levels) { save(profile.copy(effects = it)) }
            GameOptions(profile, listOf("Post processing", "Motion blur", "Bloom"), ::option)
        }
    }
}

@Composable
private fun GraphicsGroup(title: String, content: @Composable () -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().clickable(role = Role.Button) { expanded = !expanded }.heightIn(min = 52.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(title, Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
        Text(if (expanded) "Hide" else "Edit", color = LocalDmColors.current.primary, style = MaterialTheme.typography.labelLarge)
    }
    if (expanded) Column(Modifier.fillMaxWidth().padding(bottom = 8.dp)) { content() }
}

@Composable
private fun GameOptions(profile: GameProfile, labels: List<String>, change: (String, String) -> Unit) {
    labels.forEach { label ->
        GameChoice(label, profile.options[label] ?: "Default", listOf("Default") + GameProfile.graphics.getValue(label)) {
            change(label, it)
        }
    }
}

@Composable
private fun GameChoice(label: String, value: String, choices: List<String>, change: (String) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().clickable(role = Role.Button) { expanded = true }.heightIn(min = 48.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        Box {
            Text(value, color = LocalDmColors.current.primary, style = MaterialTheme.typography.labelLarge)
            DropdownMenu(expanded, { expanded = false }) {
                choices.forEach { choice ->
                    DropdownMenuItem(text = { Text(choice) }, onClick = { change(choice); expanded = false })
                }
            }
        }
    }
}

@Composable
private fun GameNumber(label: String, value: Int, range: IntRange, onChange: (Int) -> Unit) {
    var input by remember(value) { mutableStateOf(value.toString()) }
    OutlinedTextField(
        modifier = Modifier.fillMaxWidth(), value = input, singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
        label = { Text("$label (${range.first}-${range.last})") },
        isError = input.toIntOrNull()?.let { it in range } != true,
        onValueChange = { text ->
            input = text
            text.toIntOrNull()?.takeIf { it in range }?.let(onChange)
        }
    )
}

// Ivan Susendra (vanszas)
package dev.diskmanagement.mobile

import android.content.Context
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp

internal fun widgetFavorites(context: Context) = context.getSharedPreferences("game_center", 0)
    .getStringSet("favorites", emptySet()).orEmpty().filter { context.packageManager.getLaunchIntentForPackage(it) != null }

internal fun widgetGameLabel(context: Context, name: String) = runCatching {
    context.packageManager.run { getApplicationLabel(getApplicationInfo(name, 0)).toString() }
}.getOrDefault(name)

@Composable
internal fun WidgetAppearance() {
    val context = LocalContext.current
    val games = remember { widgetFavorites(context).sorted() }
    Text("Appearance", style = MaterialTheme.typography.titleMedium)
    WidgetChoice("Theme", "theme", listOf("Dark", "Light", "System")) { it }
    WidgetChoice("Opacity", "opacity", listOf("100", "85", "70", "50", "25", "0")) { "$it%" }
    WidgetChoice("Refresh", "interval", listOf("30", "60", "180", "0")) { if (it == "0") "Manual" else "$it min" }
    WidgetChoice("Minimal metric", "minimal_metric", WidgetPreferences.sections) { it }
    WidgetChoice("Game Booster", "game", listOf("") + games) { if (it.isEmpty()) "Game Center" else widgetGameLabel(context, it) }
    Text("Tap Quick Monitor or Minimal to refresh. Device Health opens Overview. Add Storage Cleaner for Safe Clean or Game Booster for Game Center or a pinned game. Android may delay updates.",
        style = MaterialTheme.typography.bodySmall)
    Spacer(Modifier.height(12.dp))
}

@Composable
private fun WidgetChoice(title: String, key: String, options: List<String>, label: (String) -> String) {
    val context = LocalContext.current
    val prefs = remember { context.getSharedPreferences("health_widget", 0) }
    var value by remember { mutableStateOf(prefs.getString(key, null)?.takeIf { it in options } ?: options.first()) }
    var expanded by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(title, Modifier.weight(0.4f))
        Box(Modifier.weight(0.6f), contentAlignment = Alignment.CenterEnd) {
            TextButton({ expanded = true }) { Text(label(value), maxLines = 2) }
            DropdownMenu(expanded, { expanded = false }) {
                options.forEach { option ->
                    DropdownMenuItem(text = { Text(label(option)) }, onClick = {
                        expanded = false
                        value = option
                        prefs.edit().putString(key, option).apply()
                        DiskWidgetProvider.refresh(context)
                    })
                }
            }
        }
    }
}

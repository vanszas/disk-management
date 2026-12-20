@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package dev.diskmanagement.mobile

import android.appwidget.AppWidgetManager
import android.content.ComponentName
import android.content.Intent
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
internal fun HardwareHealthCard(telemetry: DeviceTelemetry, onRefresh: () -> Unit) {
    val context = LocalContext.current
    val colors = LocalDmColors.current
    var revision by remember { mutableIntStateOf(0) }
    var configure by remember { mutableStateOf(false) }
    val readings = remember(telemetry, revision) { HealthReadings.collect(context, telemetry) }
    fun updateWidgets() {
        val manager = AppWidgetManager.getInstance(context)
        val ids = manager.getAppWidgetIds(ComponentName(context, DiskWidgetProvider::class.java))
        ids.forEach { DiskWidgetProvider.updateWidget(context, manager, it) }
    }
    BentoCard(modifier = Modifier.fillMaxWidth()) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Hardware Health", color = colors.fg, fontSize = 18.sp, fontWeight = FontWeight.Bold)
            OutlinedButton(onClick = { revision++; onRefresh() }) { Text("Refresh") }
            OutlinedButton(onClick = { configure = !configure }) { Text("Widget settings") }
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(onClick = { context.startActivity(Intent(context, GameCenterActivity::class.java)) }) { Text("Game Mode") }
            OutlinedButton(onClick = { context.startActivity(Intent(context, SafeCleanActivity::class.java)) }) { Text("Safe Clean") }
        }
        if (configure) {
            Text("Widget sections and order (applies to all widgets)", color = colors.fg, fontWeight = FontWeight.Bold)
            val order = remember(revision) { WidgetPreferences.order(context) }
            order.forEachIndexed { index, section ->
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    Row(modifier = Modifier.weight(1f)) {
                        Checkbox(checked = WidgetPreferences.enabled(context, section), onCheckedChange = {
                            WidgetPreferences.setEnabled(context, section, it); revision++; updateWidgets()
                        })
                        Text(section, color = colors.fg, modifier = Modifier.padding(top = 14.dp))
                    }
                    TextButton(enabled = index > 0, onClick = {
                        val changed = order.toMutableList(); java.util.Collections.swap(changed, index, index - 1)
                        WidgetPreferences.setOrder(context, changed); revision++; updateWidgets()
                    }) { Text("↑") }
                    TextButton(enabled = index < order.lastIndex, onClick = {
                        val changed = order.toMutableList(); java.util.Collections.swap(changed, index, index + 1)
                        WidgetPreferences.setOrder(context, changed); revision++; updateWidgets()
                    }) { Text("↓") }
                }
            }
        }
        readings.forEach { (label, value) ->
            Column(modifier = Modifier.fillMaxWidth().padding(vertical = 5.dp)) {
                Text(label, color = colors.muted, fontSize = 12.sp)
                Text(value, color = colors.fg, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
            }
        }
    }
}

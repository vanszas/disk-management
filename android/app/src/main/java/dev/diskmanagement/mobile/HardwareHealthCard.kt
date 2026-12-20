@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

// Ivan Susendra (vanszas)
package dev.diskmanagement.mobile

import android.content.Intent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
internal fun HardwareHealthCard(telemetry: DeviceTelemetry, onRefresh: () -> Unit) {
    val context = LocalContext.current
    val colors = LocalDmColors.current
    var revision by remember { mutableIntStateOf(0) }
    var configure by rememberSaveable { mutableStateOf(false) }
    var expanded by rememberSaveable { mutableStateOf(false) }
    val readings = remember(telemetry, revision) { HealthReadings.collect(context, telemetry) }
    val hot = (telemetry.deviceThermalStatus ?: 0) >= 3
    val padding = PaddingValues(horizontal = 10.dp, vertical = 6.dp)
    val shortcutColors = ButtonDefaults.buttonColors(containerColor = colors.primarySubtle, contentColor = colors.primary)
    BentoCard(modifier = Modifier.fillMaxWidth()) {
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text("Hardware Health", Modifier.align(Alignment.CenterVertically), color = colors.fg,
                fontSize = 17.sp, fontWeight = FontWeight.Bold)
            TextButton(onClick = { revision++; onRefresh() }, contentPadding = padding) {
                Text("Refresh", color = colors.primary, fontSize = 13.sp)
            }
        }
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { context.startActivity(Intent(context, GameCenterActivity::class.java)) },
                colors = shortcutColors, contentPadding = padding) { Text("Game Mode", fontSize = 13.sp) }
            Button(onClick = { context.startActivity(Intent(context, SafeCleanActivity::class.java)) },
                colors = shortcutColors, contentPadding = padding) { Text("Safe Clean", fontSize = 13.sp) }
        }
        Spacer(Modifier.height(6.dp))
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            val columns = if (maxWidth >= 236.dp * LocalDensity.current.fontScale) 2 else 1
            FlowRow(Modifier.fillMaxWidth(), maxItemsInEachRow = columns,
                horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                HealthTile("CPU", "${telemetry.cpuCores} cores", Modifier.weight(1f))
                HealthTile("Memory", if (telemetry.ramTotalBytes > 0) "${fmtGb(telemetry.ramAvailBytes)} free" else "Unavailable", Modifier.weight(1f))
                HealthTile("Storage", if (telemetry.totalBytes > 0) "${fmtGb(telemetry.freeBytes)} free" else "Unavailable", Modifier.weight(1f))
                HealthTile("Battery", if (telemetry.batteryReadingAvailable) "${telemetry.batteryPercent}%" else "Unavailable", Modifier.weight(1f))
            }
        }
        FlowRow(Modifier.fillMaxWidth().padding(top = 10.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (telemetry.batteryTemperatureAvailable) {
                Text("Battery ${telemetry.tempCelsius.toInt()}°C", color = colors.fg, fontSize = 13.sp)
            }
            Text("Thermal", color = colors.muted, fontSize = 13.sp)
            Text(readings.getValue("Thermal"), color = if (hot) colors.destructive else colors.fg,
                fontSize = 13.sp, fontWeight = FontWeight.Bold)
        }
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            TextButton(onClick = { expanded = !expanded }, contentPadding = padding) {
                Text(if (expanded) "Hide details" else "Details", color = colors.primary, fontSize = 13.sp)
            }
            TextButton(onClick = { configure = true }, contentPadding = padding) {
                Text("Widget settings", color = colors.primary, fontSize = 13.sp)
            }
        }
        val advice = readings.getValue("Advice")
        if (advice != "No warnings reported" || expanded) {
            Text(advice, color = if (advice == "No warnings reported") colors.muted else colors.warn,
                fontSize = 13.sp, lineHeight = 18.sp)
        }
        if (expanded) {
            readings.forEach { (label, value) ->
                if (label != "Thermal" && label != "Advice") {
                    Text("$label details", Modifier.padding(top = 10.dp), color = colors.muted, fontSize = 12.sp)
                    Text(value, color = colors.fg, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
                }
            }
        }
    }
    if (configure) WidgetSettingsDialog { configure = false }
}

@Composable
private fun HealthTile(label: String, value: String, modifier: Modifier) {
    val colors = LocalDmColors.current
    Column(modifier.background(colors.elevated, RoundedCornerShape(10.dp)).padding(10.dp)) {
        Text(label, color = colors.muted, fontSize = 12.sp)
        Text(value, color = colors.fg, fontSize = 15.sp, fontWeight = FontWeight.Bold)
    }
}

@Composable
private fun WidgetSettingsDialog(onDismiss: () -> Unit) {
    val context = LocalContext.current
    val colors = LocalDmColors.current
    var order by remember { mutableStateOf(WidgetPreferences.order(context)) }
    fun updateWidgets() {
        DiskWidgetProvider.refresh(context)
    }
    fun move(index: Int, target: Int) {
        val changed = order.toMutableList()
        java.util.Collections.swap(changed, index, target)
        WidgetPreferences.setOrder(context, changed)
        order = changed
        updateWidgets()
    }
    Dialog(onDismissRequest = onDismiss) {
        BentoCard(Modifier.fillMaxWidth()) {
            Text("Widget settings", color = colors.fg, fontWeight = FontWeight.Bold, fontSize = 18.sp)
            Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState())) {
                WidgetAppearance()
                Text("Widget sections and order (applies to all widgets)",
                    Modifier.padding(vertical = 8.dp), color = colors.fg, fontWeight = FontWeight.Bold)
                order.forEachIndexed { index, section ->
                    key(section) {
                        var enabled by remember { mutableStateOf(WidgetPreferences.enabled(context, section)) }
                        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                            Row(Modifier.heightIn(min = 48.dp).toggleable(enabled, role = Role.Checkbox) {
                                enabled = it
                                WidgetPreferences.setEnabled(context, section, it)
                                updateWidgets()
                            }, verticalAlignment = Alignment.CenterVertically) {
                                Checkbox(checked = enabled, onCheckedChange = null)
                                Text(section, Modifier.padding(start = 8.dp), color = colors.fg, fontSize = 14.sp)
                            }
                            Row {
                                IconButton(onClick = { move(index, index - 1) }, enabled = index > 0,
                                    modifier = Modifier.semantics { contentDescription = "Move $section up" }) {
                                    Text("Up", color = if (index > 0) colors.primary else colors.dim, fontSize = 12.sp)
                                }
                                IconButton(onClick = { move(index, index + 1) }, enabled = index < order.lastIndex,
                                    modifier = Modifier.semantics { contentDescription = "Move $section down" }) {
                                    Text("Down", color = if (index < order.lastIndex) colors.primary else colors.dim, fontSize = 12.sp)
                                }
                            }
                        }
                    }
                }
            }
            TextButton(onClick = onDismiss, modifier = Modifier.align(Alignment.End)) {
                Text("Done", color = colors.primary)
            }
        }
    }
}

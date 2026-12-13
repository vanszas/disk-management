@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package dev.diskmanagement.mobile

import android.os.BatteryManager
import android.os.PowerManager
import androidx.compose.foundation.layout.*
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.util.Locale

@Composable
internal fun HardwareHealthCard(telemetry: DeviceTelemetry, onRefresh: () -> Unit) {
    val c = LocalDmColors.current
    val batteryStatus = when (telemetry.batteryHealth) {
        BatteryManager.BATTERY_HEALTH_GOOD -> "Normal"
        BatteryManager.BATTERY_HEALTH_OVERHEAT -> "Overheating"
        BatteryManager.BATTERY_HEALTH_DEAD -> "Failed"
        BatteryManager.BATTERY_HEALTH_OVER_VOLTAGE -> "Overvoltage"
        BatteryManager.BATTERY_HEALTH_COLD -> "Too cold"
        BatteryManager.BATTERY_HEALTH_UNSPECIFIED_FAILURE -> "Battery fault"
        else -> "Unavailable"
    }
    val thermalStatus = when (telemetry.deviceThermalStatus) {
        PowerManager.THERMAL_STATUS_NONE -> "Normal"
        PowerManager.THERMAL_STATUS_LIGHT -> "Light"
        PowerManager.THERMAL_STATUS_MODERATE -> "Moderate"
        PowerManager.THERMAL_STATUS_SEVERE -> "Severe"
        PowerManager.THERMAL_STATUS_CRITICAL -> "Critical"
        PowerManager.THERMAL_STATUS_EMERGENCY -> "Emergency"
        PowerManager.THERMAL_STATUS_SHUTDOWN -> "Shutdown"
        else -> "Unavailable"
    }

    BentoCard(modifier = Modifier.fillMaxWidth()) {
        FlowRow(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            Text("Hardware Monitor", color = c.fg, fontSize = 16.sp, fontWeight = FontWeight.Bold)
            OutlinedButton(onClick = onRefresh, modifier = Modifier.heightIn(min = 48.dp)) {
                Text("Refresh")
            }
        }
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            HardwareReading("Storage", if (telemetry.totalBytes > 0) {
                "${fmtGb(telemetry.freeBytes)} free of ${fmtGb(telemetry.totalBytes)}"
            } else "Unavailable", c.fg)
            val ram = if (telemetry.lowMemory == null) "Unavailable"
            else "${fmtGb(telemetry.ramUsedBytes)} in use of ${fmtGb(telemetry.ramTotalBytes)}"
            HardwareReading(
                "RAM",
                if (telemetry.lowMemory == true) "$ram · Low memory" else ram,
                if (telemetry.lowMemory == true) c.warn else c.fg
            )
            val batteryDetails = buildList {
                if (telemetry.batteryReadingAvailable) add("${telemetry.batteryPercent}% charge")
                if (telemetry.batteryTemperatureAvailable) {
                    add(String.format(Locale.US, "%.1f °C battery", telemetry.tempCelsius))
                }
                add(batteryStatus)
            }
            HardwareReading("Battery", batteryDetails.joinToString(" · "), when (batteryStatus) {
                "Normal" -> c.primary
                "Unavailable" -> c.muted
                else -> c.warn
            })
            HardwareReading("Device thermal status", thermalStatus, when {
                thermalStatus == "Unavailable" -> c.muted
                telemetry.deviceThermalStatus == PowerManager.THERMAL_STATUS_NONE -> c.primary
                (telemetry.deviceThermalStatus ?: 0) >= PowerManager.THERMAL_STATUS_SEVERE -> c.destructive
                else -> c.warn
            })
            Text(
                "Android ${telemetry.androidVersion} · ${telemetry.cpuCores} logical processors",
                color = c.muted,
                fontSize = 12.sp
            )
        }
    }
}

@Composable
private fun HardwareReading(label: String, value: String, color: Color) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(label, color = LocalDmColors.current.muted, fontSize = 12.sp)
        Text(value, color = color, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
    }
}

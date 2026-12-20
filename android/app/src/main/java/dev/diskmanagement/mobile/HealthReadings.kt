package dev.diskmanagement.mobile

import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.TrafficStats
import android.os.BatteryManager
import android.os.Build
import android.os.SystemClock
import java.io.File
import java.util.Locale

internal object HealthReadings {
    private fun read(path: String): String? = runCatching { File(path).readText().trim().takeIf { it.isNotEmpty() } }.getOrNull()
    private fun number(path: String): Long? = read(path)?.toLongOrNull()?.takeIf { it > 0 }

    fun collect(context: Context, t: DeviceTelemetry): LinkedHashMap<String, String> {
        val battery = context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        val bm = context.getSystemService(Context.BATTERY_SERVICE) as BatteryManager
        val details = mutableListOf<String>()
        if (t.batteryReadingAvailable) details.add("${t.batteryPercent}% charge")
        if (t.batteryTemperatureAvailable) details.add(String.format(Locale.US, "%.1f °C", t.tempCelsius))
        battery?.getIntExtra(BatteryManager.EXTRA_VOLTAGE, -1)?.takeIf { it > 0 }?.let { details.add("$it mV") }
        val current = bm.getIntProperty(BatteryManager.BATTERY_PROPERTY_CURRENT_NOW)
        if (current != Int.MIN_VALUE) details.add(String.format(Locale.US, "%+.0f mA (signed)", current / 1000.0))
        if (Build.VERSION.SDK_INT >= 34) battery?.getIntExtra("android.os.extra.CYCLE_COUNT", -1)?.takeIf { it >= 0 }?.let { details.add("$it cycles") }
        val health = when (t.batteryHealth) {
            BatteryManager.BATTERY_HEALTH_GOOD -> "Normal"
            BatteryManager.BATTERY_HEALTH_OVERHEAT -> "Overheating"
            BatteryManager.BATTERY_HEALTH_DEAD -> "Failed"
            BatteryManager.BATTERY_HEALTH_OVER_VOLTAGE -> "Overvoltage"
            BatteryManager.BATTERY_HEALTH_COLD -> "Too cold"
            BatteryManager.BATTERY_HEALTH_UNSPECIFIED_FAILURE -> "Fault"
            else -> "Unavailable"
        }
        details.add("Health: $health")
        val model = if (Build.VERSION.SDK_INT >= 31) Build.SOC_MODEL.takeUnless { it.isNullOrBlank() || it.equals("unknown", true) } else null
        val frequencies = (0 until t.cpuCores).mapNotNull { number("/sys/devices/system/cpu/cpu$it/cpufreq/scaling_cur_freq") }
        val cpu = listOfNotNull(model ?: "Model unavailable", "${t.cpuCores} logical cores", frequencies.takeIf { it.isNotEmpty() }?.let {
            String.format(Locale.US, "%.2f–%.2f GHz current (%d cores readable)", it.min() / 1_000_000.0, it.max() / 1_000_000.0, it.size)
        }).joinToString(" · ")
        val gpu = read("/sys/class/kgsl/kgsl-3d0/gpu_model") ?: "Unavailable"
        val thermal = when (t.deviceThermalStatus) {
            0 -> "Normal"; 1 -> "Light"; 2 -> "Moderate"; 3 -> "Severe"; 4 -> "Critical"; 5 -> "Emergency"; 6 -> "Shutdown"; else -> "Unavailable"
        }
        val warnings = mutableListOf<String>()
        if ((t.deviceThermalStatus ?: 0) >= 3 || t.batteryHealth == BatteryManager.BATTERY_HEALTH_OVERHEAT) warnings.add("Device is hot. Pause intensive work and let it cool.")
        if (t.lowMemory == true) warnings.add("Memory is low. Close unused apps.")
        if (t.totalBytes > 0 && t.freeBytes.toDouble() / t.totalBytes < 0.1) warnings.add("Storage is low. Review files before deleting.")
        if (t.batteryHealth != null && t.batteryHealth !in listOf(BatteryManager.BATTERY_HEALTH_GOOD, BatteryManager.BATTERY_HEALTH_UNKNOWN)) warnings.add("Check battery condition.")
        return linkedMapOf(
            "Battery" to details.joinToString(" · "),
            "CPU" to cpu,
            "Memory" to if (t.ramTotalBytes > 0) "${fmtGb(t.ramAvailBytes)} available of ${fmtGb(t.ramTotalBytes)}" else "Unavailable",
            "GPU" to gpu,
            "Storage" to if (t.totalBytes > 0) "${fmtGb(t.freeBytes)} free of ${fmtGb(t.totalBytes)}" else "Unavailable",
            "Thermal" to thermal,
            "Network" to networkRate(context),
            "Advice" to if (warnings.isEmpty()) "No warnings reported" else warnings.joinToString(" ")
        )
    }

    // Counters are device-wide; first sample or counter resets have no rate.
    private fun networkRate(context: Context): String {
        val rx = TrafficStats.getTotalRxBytes(); val tx = TrafficStats.getTotalTxBytes()
        if (rx < 0 || tx < 0) return "Unavailable"
        val prefs = context.getSharedPreferences("health_network_sample", Context.MODE_PRIVATE)
        val now = SystemClock.elapsedRealtime(); val before = prefs.getLong("time", 0)
        val oldRx = prefs.getLong("rx", -1); val oldTx = prefs.getLong("tx", -1)
        if (before == 0L || now - before >= 1000 || now < before) prefs.edit().putLong("time", now).putLong("rx", rx).putLong("tx", tx).apply()
        val seconds = (now - before) / 1000.0
        if (before == 0L || seconds < 1 || rx < oldRx || tx < oldTx) return "Unavailable (refresh to sample)"
        return String.format(Locale.US, "↓ %.1f · ↑ %.1f KiB/s (device total)", (rx - oldRx) / seconds / 1024, (tx - oldTx) / seconds / 1024)
    }
}

internal object WidgetPreferences {
    val sections = listOf("Battery", "CPU", "Memory", "GPU", "Storage", "Thermal", "Network", "Advice")
    private fun prefs(context: Context) = context.getSharedPreferences("health_widget", Context.MODE_PRIVATE)
    fun order(context: Context): List<String> {
        val saved = prefs(context).getString("order", "")!!.split('|').filter { it in sections }.distinct()
        return saved + sections.filterNot { it in saved }
    }
    fun enabled(context: Context, section: String): Boolean = prefs(context).getBoolean("show_$section", section in listOf("Battery", "Memory", "Storage", "Thermal"))
    fun setEnabled(context: Context, section: String, enabled: Boolean) { prefs(context).edit().putBoolean("show_$section", enabled).apply() }
    fun setOrder(context: Context, order: List<String>) { prefs(context).edit().putString("order", order.joinToString("|")).apply() }
}

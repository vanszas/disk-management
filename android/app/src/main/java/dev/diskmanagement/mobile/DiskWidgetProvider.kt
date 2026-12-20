// Ivan Susendra (vanszas)
package dev.diskmanagement.mobile

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.os.Bundle
import android.widget.RemoteViews

class DeviceHealthWidgetProvider : DiskWidgetProvider()
class MinimalWidgetProvider : DiskWidgetProvider()
class GameBoosterWidgetProvider : DiskWidgetProvider()
class StorageCleanerWidgetProvider : DiskWidgetProvider()

open class DiskWidgetProvider : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, widgetIds: IntArray) {
        refresh(context, manager, widgetIds, scheduled = true)
    }

    override fun onAppWidgetOptionsChanged(context: Context, manager: AppWidgetManager, id: Int, options: Bundle) {
        updateWidget(context, manager, id)
    }

    override fun onDeleted(context: Context, ids: IntArray) {
        val editor = context.getSharedPreferences("health_widget", 0).edit()
        ids.forEach { editor.remove("last_$it") }
        editor.apply()
    }

    override fun onReceive(context: Context, intent: Intent) {
        super.onReceive(context, intent)
        if (intent.action == ACTION_REFRESH) refresh(context)
    }

    companion object {
        private const val ACTION_REFRESH = "dev.diskmanagement.mobile.ACTION_WIDGET_REFRESH"
        internal fun updateWidget(context: Context, manager: AppWidgetManager, widgetId: Int) =
            refresh(context, manager, intArrayOf(widgetId))

        private val providers = mapOf(
            DiskWidgetProvider::class.java to "Quick Monitor",
            DeviceHealthWidgetProvider::class.java to "Device Health",
            MinimalWidgetProvider::class.java to "Minimal",
            GameBoosterWidgetProvider::class.java to "Game Booster",
            StorageCleanerWidgetProvider::class.java to "Storage Cleaner"
        )

        // The watchdog can supply only Quick Monitor IDs. Scheduled passes cover every
        // installed provider, sharing a sample and serializing with taps and resizes.
        @Synchronized
        internal fun refresh(context: Context, manager: AppWidgetManager = AppWidgetManager.getInstance(context),
                             ids: IntArray? = null, scheduled: Boolean = false) {
            val prefs = context.getSharedPreferences("health_widget", 0)
            val minutes = prefs.getString("interval", "30")?.toLongOrNull() ?: 30L
            val now = System.currentTimeMillis()
            val snapshot by lazy { WidgetSnapshot(context) }
            for ((provider, mode) in providers) {
                for (id in manager.getAppWidgetIds(ComponentName(context, provider))) {
                    if (!scheduled && ids != null && id !in ids) continue
                    val last = prefs.getLong("last_$id", 0)
                    if (scheduled && last > 0 && now >= last &&
                        (minutes <= 0 || now - last < minutes * 60000 - 60000)) continue
                    val opts = manager.getAppWidgetOptions(id)
                    val portrait = snapshot.render(opts.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH, 240),
                        opts.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT, 110), mode)
                    val landscape = snapshot.render(opts.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_WIDTH, 240),
                        opts.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT, 48), mode)
                    manager.updateAppWidget(id, RemoteViews(landscape, portrait))
                    prefs.edit().putLong("last_$id", now).apply()
                }
            }
        }

        internal class WidgetSnapshot(private val context: Context) {
            private val prefs = context.getSharedPreferences("health_widget", 0)
            private val light = when (prefs.getString("theme", "Dark")) {
                "Light" -> true
                "Dark" -> false
                else -> context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_NO
            }
            private val opacity = (prefs.getString("opacity", "100")?.toIntOrNull() ?: 100).coerceIn(0, 100)
            private val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            private val game = prefs.getString("game", "")?.takeIf { it in widgetFavorites(context) }
            private val launch = game?.let { context.packageManager.getLaunchIntentForPackage(it) }
            private val keys = WidgetPreferences.order(context).filter { WidgetPreferences.enabled(context, it) }
            private val gameLabel = if (launch != null && game != null) widgetGameLabel(context, game) else ""
            private val minimal = prefs.getString("minimal_metric", null)?.takeIf { it in WidgetPreferences.sections }
                ?: WidgetPreferences.sections.first()
            private val telemetry = readDeviceTelemetry(context)
            private val extras by lazy { HealthReadings.collect(context, telemetry) }
            private fun metrics(keys: List<String>): List<Pair<String, String>> = with(telemetry) {
                fun used(part: Long, total: Long) = if (total > 0) "${(part * 100.0 / total).toInt().coerceIn(0, 100)}%" else "N/A"
                buildList {
                    for (key in keys) add(when (key) {
                        "Battery" -> key to if (batteryReadingAvailable) "$batteryPercent%" else "N/A"
                        "Memory" -> "RAM" to used(ramUsedBytes, ramTotalBytes)
                        "Storage" -> "Disk" to used(usedBytes, totalBytes)
                        "CPU" -> "Cores" to cpuCores.toString()
                        "Thermal" -> "Thermal" to (listOf("Normal", "Light", "Moderate", "Severe", "Critical", "Emergency", "Shutdown").getOrNull(deviceThermalStatus ?: -1) ?: "N/A")
                        "Advice" -> "Health" to if (extras[key] == "No warnings reported") "OK" else "Review"
                        "Network" -> "KiB/s in" to (extras[key]?.substringAfter("↓ ", "")?.substringBefore(' ')?.ifBlank { "N/A" } ?: "N/A")
                        else -> key to (extras[key]?.takeUnless { it == "Unavailable" } ?: "N/A")
                    })
                    if ("Thermal" in keys && batteryTemperatureAvailable) add("Batt temp" to "${tempCelsius.toInt()}°C")
                    if (isEmpty()) add("Monitor" to "Settings")
                }
            }

            private val values by lazy { metrics(keys) }
            private val single by lazy { metrics(listOf(minimal)).take(1) }
            private val history by lazy {
                val sample = (if (minimal == "Network") single else values)
                    .firstOrNull { it.first == "KiB/s in" }?.second?.toFloatOrNull()
                    ?.takeIf { it.isFinite() && it >= 0f }
                val previous = prefs.getString("rx_history", "").orEmpty().split(',')
                    .mapNotNull { it.toFloatOrNull()?.takeIf { rate -> rate.isFinite() && rate >= 0f } }
                if (sample == null) previous.takeLast(24) else (previous + sample).takeLast(24).also {
                    prefs.edit().putString("rx_history", it.joinToString(",")).apply()
                }
            }

            fun render(width: Int, height: Int, mode: String = "Quick Monitor"): RemoteViews =
                RemoteViews(context.packageName, R.layout.widget_disk_monitor).apply {
                    val visible = if (mode == "Minimal") single else values
                    val rates = if (visible.any { it.first == "KiB/s in" }) history else emptyList()
                    setImageViewBitmap(R.id.widget_art, widgetArt(context, width, height, mode, visible,
                        light, opacity, gameLabel, rates))
                    val target = when (mode) {
                        "Device Health" -> Intent(context, MainActivity::class.java)
                        "Game Booster" -> launch?.takeIf { gameLabel.isNotBlank() } ?: Intent(context, GameCenterActivity::class.java)
                        "Storage Cleaner" -> Intent(context, SafeCleanActivity::class.java)
                        else -> null
                    }
                    val tap = if (target != null) PendingIntent.getActivity(context, 0, target, flags)
                        else PendingIntent.getBroadcast(context, 1,
                            Intent(context, DiskWidgetProvider::class.java).setAction(ACTION_REFRESH), flags)
                    setOnClickPendingIntent(R.id.widget_root, tap)
                    val description = when (mode) {
                        "Game Booster" -> gameLabel.ifBlank { "Game Center" }
                        "Storage Cleaner" -> "Safe Clean"
                        else -> visible.joinToString { "${it.first}: ${it.second}" }
                    }
                    setContentDescription(R.id.widget_root, "$mode, $description")
                }
        }
    }
}

package dev.diskmanagement.mobile

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.widget.RemoteViews
import kotlin.math.roundToInt

class DiskWidgetProvider : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, widgetIds: IntArray) {
        widgetIds.forEach { id -> updateWidget(context, manager, id) }
    }

    override fun onReceive(context: Context, intent: Intent) {
        super.onReceive(context, intent)
        if (intent.action == ACTION_REFRESH) {
            val manager = AppWidgetManager.getInstance(context)
            val ids = manager.getAppWidgetIds(ComponentName(context, DiskWidgetProvider::class.java))
            onUpdate(context, manager, ids)
        }
    }

    companion object {
        private const val ACTION_REFRESH = "dev.diskmanagement.mobile.ACTION_WIDGET_REFRESH"

        internal fun updateWidget(context: Context, manager: AppWidgetManager, widgetId: Int) {
            val t = readDeviceTelemetry(context)
            val usedPct = if (t.totalBytes > 0L) ((t.usedBytes * 100f) / t.totalBytes).roundToInt().coerceIn(0, 100) else 0
            val ramPct = ((t.ramUsedBytes * 100f) / t.ramTotalBytes.coerceAtLeast(1L)).roundToInt().coerceIn(0, 100)

            val launchIntent = Intent(context, MainActivity::class.java)
            val openPending = PendingIntent.getActivity(
                context, 0, launchIntent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            )
            val refreshIntent = Intent(context, DiskWidgetProvider::class.java).apply { action = ACTION_REFRESH }
            val refreshPending = PendingIntent.getBroadcast(
                context, 1, refreshIntent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            )

            val views = RemoteViews(context.packageName, R.layout.widget_disk_monitor).apply {
                setTextViewText(R.id.widget_storage_label, "Storage: $usedPct% used · ${fmtGb(t.freeBytes)} free")
                setProgressBar(R.id.widget_storage_bar, 100, usedPct, false)
                setTextViewText(R.id.widget_ram_label, "RAM: $ramPct% · ${fmtGb(t.ramAvailBytes)} avail")
                setProgressBar(R.id.widget_ram_bar, 100, ramPct, false)
                setOnClickPendingIntent(R.id.widget_root, openPending)
                setOnClickPendingIntent(R.id.widget_refresh, refreshPending)
            }
            manager.updateAppWidget(widgetId, views)
        }
    }
}

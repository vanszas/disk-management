package dev.diskmanagement.mobile

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.widget.RemoteViews

class DiskWidgetProvider : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, widgetIds: IntArray) {
        widgetIds.forEach { updateWidget(context, manager, it) }
    }

    override fun onReceive(context: Context, intent: Intent) {
        super.onReceive(context, intent)
        if (intent.action == ACTION_REFRESH) {
            val manager = AppWidgetManager.getInstance(context)
            onUpdate(context, manager, manager.getAppWidgetIds(ComponentName(context, DiskWidgetProvider::class.java)))
        }
    }

    companion object {
        private const val ACTION_REFRESH = "dev.diskmanagement.mobile.ACTION_WIDGET_REFRESH"
        internal fun updateWidget(context: Context, manager: AppWidgetManager, widgetId: Int) {
            val readings = HealthReadings.collect(context, readDeviceTelemetry(context))
            val lines = WidgetPreferences.order(context).filter { WidgetPreferences.enabled(context, it) }
                .mapNotNull { key -> readings[key]?.let { "$key: $it" } }
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            val views = RemoteViews(context.packageName, R.layout.widget_disk_monitor).apply {
                setTextViewText(R.id.widget_readings, lines.ifEmpty { listOf("Choose sections in Hardware Health") }.joinToString("\n"))
                setOnClickPendingIntent(R.id.widget_root, PendingIntent.getActivity(context, 0, Intent(context, MainActivity::class.java), flags))
                setOnClickPendingIntent(R.id.widget_refresh, PendingIntent.getBroadcast(context, 1, Intent(context, DiskWidgetProvider::class.java).setAction(ACTION_REFRESH), flags))
                setOnClickPendingIntent(R.id.widget_game, PendingIntent.getActivity(context, 2, Intent(context, GameCenterActivity::class.java), flags))
                setOnClickPendingIntent(R.id.widget_clean, PendingIntent.getActivity(context, 3, Intent(context, SafeCleanActivity::class.java), flags))
            }
            manager.updateAppWidget(widgetId, views)
        }
    }
}

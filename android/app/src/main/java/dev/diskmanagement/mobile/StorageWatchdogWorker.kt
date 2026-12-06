package dev.diskmanagement.mobile

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import java.util.concurrent.TimeUnit
import kotlin.math.roundToInt

class StorageWatchdogWorker(
    appContext: Context,
    workerParams: WorkerParameters
) : CoroutineWorker(appContext, workerParams) {

    override suspend fun doWork(): Result {
        val ctx = applicationContext
        val telemetry = readDeviceTelemetry(ctx)
        val manager = AppWidgetManager.getInstance(ctx)
        val ids = manager.getAppWidgetIds(ComponentName(ctx, DiskWidgetProvider::class.java))
        if (ids.isNotEmpty()) {
            ids.forEach { id -> DiskWidgetProvider.updateWidget(ctx, manager, id) }
        }

        val prefs = ctx.getSharedPreferences("storage", Context.MODE_PRIVATE)
        if (!prefs.getBoolean(KEY_WATCHDOG_ENABLED, false)) {
            return Result.success()
        }

        val freePct = if (telemetry.totalBytes > 0L) {
            (telemetry.freeBytes.toDouble() * 100.0 / telemetry.totalBytes.toDouble()).toFloat()
        } else {
            100f
        }
        val store = StorageSnapshotStore(ctx.filesDir)
        val spikes = store.detectBloatSpikes(store.loadAll())
        val bigSpike = spikes.firstOrNull { it.deltaBytes >= 500L * 1024L * 1024L }

        val alertTitle: String?
        val alertBody: String?
        when {
            freePct < 15f -> {
                alertTitle = "Low Storage Warning (${freePct.roundToInt()}% free)"
                alertBody = "${fmtBytes(telemetry.freeBytes)} remaining on ${telemetry.deviceModel}. Tap to review cleanup targets."
            }
            bigSpike != null -> {
                alertTitle = "Bloat Spike Detected: ${bigSpike.folderName}"
                alertBody = "Grew by +${fmtBytes(bigSpike.deltaBytes)} (now ${fmtBytes(bigSpike.currentBytes)}). Tap to inspect."
            }
            else -> {
                alertTitle = null
                alertBody = null
            }
        }

        if (alertTitle != null && alertBody != null) {
            postWatchdogNotification(ctx, alertTitle, alertBody)
        }
        return Result.success()
    }

    private fun postWatchdogNotification(ctx: Context, title: String, body: String) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val granted = ContextCompat.checkSelfPermission(ctx, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
            if (!granted) return
        }
        val nm = ctx.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return
        val channel = NotificationChannel(
            CHANNEL_ID,
            "Storage Watchdog Alerts",
            NotificationManager.IMPORTANCE_DEFAULT
        ).apply {
            description = "Alerts when free storage drops below 15% or a large folder grows suddenly."
        }
        nm.createNotificationChannel(channel)

        val tapIntent = Intent(ctx, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val tapPending = PendingIntent.getActivity(
            ctx,
            401,
            tapIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val notif = NotificationCompat.Builder(ctx, CHANNEL_ID)
            .setSmallIcon(R.mipmap.ic_launcher)
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setPriority(NotificationCompat.PRIORITY_DEFAULT)
            .setAutoCancel(true)
            .setContentIntent(tapPending)
            .build()
        nm.notify(NOTIF_ID, notif)
    }

    companion object {
        private const val WORK_NAME = "dm_daily_watchdog"
        private const val CHANNEL_ID = "disk_watchdog_alerts"
        private const val NOTIF_ID = 3201
        internal const val KEY_WATCHDOG_ENABLED = "watchdog_enabled"

        internal fun scheduleDailyWatchdog(context: Context, enabled: Boolean) {
            val wm = WorkManager.getInstance(context)
            if (enabled) {
                val req = PeriodicWorkRequestBuilder<StorageWatchdogWorker>(24, TimeUnit.HOURS).build()
                wm.enqueueUniquePeriodicWork(WORK_NAME, ExistingPeriodicWorkPolicy.UPDATE, req)
            } else {
                wm.cancelUniqueWork(WORK_NAME)
            }
        }

        internal fun runWatchdogCheckNow(context: Context) {
            val req = OneTimeWorkRequestBuilder<StorageWatchdogWorker>().build()
            WorkManager.getInstance(context).enqueue(req)
        }
    }
}

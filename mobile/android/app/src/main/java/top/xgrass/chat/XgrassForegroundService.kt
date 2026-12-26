package top.xgrass.chat

import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager

/**
 * Foreground data-sync service used only after the user explicitly enables
 * background reminders. Keeps the process alive for the active node SSE stream;
 * it does not bypass Android background/force-stop limits and stops on timeout.
 */
class XgrassForegroundService : Service() {
    private var wakeLock: PowerManager.WakeLock? = null
    private var title: String = "Xgrass Chat"
    private var body: String = ""

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        val notifications = NativeNotifications(applicationContext)
        notifications.ensureChannels()
        startForegroundCompat(notifications.buildServiceNotification(title, body))
        runCatching {
            val power = getSystemService(Context.POWER_SERVICE) as PowerManager
            wakeLock = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "xgrass:event-stream").apply {
                setReferenceCounted(false)
                acquire(WAKELOCK_TIMEOUT_MS)
            }
        }
    }

    private fun startForegroundCompat(notification: android.app.Notification) {
        runCatching {
            if (Build.VERSION.SDK_INT >= 34) {
                startForeground(
                    NativeNotifications.SERVICE_NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
                )
            } else {
                startForeground(NativeNotifications.SERVICE_NOTIFICATION_ID, notification)
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val nextTitle = intent?.getStringExtra(EXTRA_TITLE)
        val nextBody = intent?.getStringExtra(EXTRA_BODY)
        if (!nextTitle.isNullOrEmpty()) title = nextTitle
        if (nextBody != null) body = nextBody
        val notifications = NativeNotifications(applicationContext)
        notifications.ensureChannels()
        startForegroundCompat(notifications.buildServiceNotification(title, body))
        return START_STICKY
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        stopSelf()
    }

    override fun onDestroy() {
        runCatching { stopForeground(STOP_FOREGROUND_REMOVE) }
        runCatching {
            if (wakeLock?.isHeld == true) wakeLock?.release()
        }
        wakeLock = null
        super.onDestroy()
    }

    companion object {
        private const val EXTRA_TITLE = "xgrass.service.title"
        private const val EXTRA_BODY = "xgrass.service.body"
        private const val WAKELOCK_TIMEOUT_MS = 6 * 60 * 60 * 1000L

        fun start(context: Context, title: String, body: String) {
            val intent = Intent(context, XgrassForegroundService::class.java)
                .putExtra(EXTRA_TITLE, title)
                .putExtra(EXTRA_BODY, body)
            runCatching { context.startForegroundService(intent) }
                .onFailure { context.startService(intent) }
        }

        fun stop(context: Context) {
            runCatching { context.stopService(Intent(context, XgrassForegroundService::class.java)) }
        }
    }
}

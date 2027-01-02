package com.xgrass.chat.live

import android.app.Notification
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import com.xgrass.chat.MainActivity
import com.xgrass.chat.R
import com.xgrass.chat.XgrassApplication
import com.xgrass.chat.node.NodeHostService

/**
 * Non-exported, non-sticky microphone + mediaProjection foreground service.
 * Capture tokens are never reused across shares; stop always closes locally
 * before tearing down the network.
 */
class LiveAssistService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val container = (application as XgrassApplication).container
        val epoch = intent?.getLongExtra(EXTRA_LIVE_EPOCH, -1L) ?: -1L
        when (intent?.action) {
            ACTION_STOP -> {
                if (epochMatches(container, epoch)) container.liveOrchestrator.stop("notification_stop")
                stopSelf()
                return START_NOT_STICKY
            }
            ACTION_PAUSE -> {
                if (epochMatches(container, epoch)) container.liveOrchestrator.pause("notification_pause")
            }
        }
        startForegroundNotification(
            container.liveSession.state.value,
            intent?.getBooleanExtra(EXTRA_USE_PROJECTION, false) == true,
        )
        return START_NOT_STICKY
    }

    private fun epochMatches(container: com.xgrass.chat.AppContainer, epoch: Long): Boolean {
        if (epoch < 0L) return false
        return container.liveSession.state.value.liveEpoch == epoch
    }

    private fun startForegroundNotification(state: LiveSessionState, useProjection: Boolean) {
        val stop = pending(ACTION_STOP, state.liveEpoch, 3101)
        val pause = pending(ACTION_PAUSE, state.liveEpoch, 3102)
        val open = PendingIntent.getActivity(
            this, 3100,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val notification: Notification = NotificationCompat.Builder(this, NodeHostService.CHANNEL_NODE)
            .setSmallIcon(R.drawable.ic_stat_brand)
            .setContentTitle("实时协助进行中")
            .setContentText("麦克风与画面仅在本次限时授权内发送")
            .setContentIntent(open)
            .setOngoing(true)
            .addAction(R.drawable.ic_stat_brand, "暂停", pause)
            .addAction(R.drawable.ic_stat_brand, "停止", stop)
            .build()
        if (Build.VERSION.SDK_INT >= 29) {
            var types = ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
            if (useProjection) types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
            startForeground(NOTIFICATION_ID, notification, types)
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
    }

    private fun pending(action: String, epoch: Long, requestCode: Int): PendingIntent {
        val intent = Intent(this, LiveAssistService::class.java)
            .setAction(action)
            .putExtra(EXTRA_LIVE_EPOCH, epoch)
        return PendingIntent.getService(
            this, requestCode, intent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
    }

    companion object {
        const val ACTION_START = "com.xgrass.chat.live.START"
        const val ACTION_STOP = "com.xgrass.chat.live.STOP"
        const val ACTION_PAUSE = "com.xgrass.chat.live.PAUSE"
        const val EXTRA_LIVE_EPOCH = "liveEpoch"
        const val NOTIFICATION_ID = 3109

        const val EXTRA_USE_PROJECTION = "useProjection"

        fun start(context: Context, liveEpoch: Long, useProjection: Boolean = false) {
            val intent = Intent(context, LiveAssistService::class.java)
                .setAction(ACTION_START)
                .putExtra(EXTRA_LIVE_EPOCH, liveEpoch)
                .putExtra(EXTRA_USE_PROJECTION, useProjection)
            context.startForegroundService(intent)
        }

        fun stop(context: Context, liveEpoch: Long) {
            val intent = Intent(context, LiveAssistService::class.java)
                .setAction(ACTION_STOP)
                .putExtra(EXTRA_LIVE_EPOCH, liveEpoch)
            context.startService(intent)
        }
    }
}

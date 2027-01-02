package com.xgrass.chat.voice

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

/** Keeps the ASR→chat→TTS call alive while the user leaves the app for phone control. */
class VoiceCallService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val container = (application as XgrassApplication).container
        when (intent?.action) {
            ACTION_STOP -> {
                container.voiceCall.stop()
                stopSelf()
                return START_NOT_STICKY
            }
            ACTION_MUTE -> container.voiceCall.setMicMuted(true)
            ACTION_UNMUTE -> container.voiceCall.setMicMuted(false)
        }
        startForegroundNotification(container.voiceCall.state.value.micMuted)
        return START_NOT_STICKY
    }

    private fun startForegroundNotification(muted: Boolean) {
        val open = PendingIntent.getActivity(
            this, 3200,
            Intent(this, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
                .putExtra(EXTRA_OPEN_CALL, true),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val stop = pending(ACTION_STOP, 3201)
        val mute = pending(if (muted) ACTION_UNMUTE else ACTION_MUTE, 3202)
        val notification: Notification = NotificationCompat.Builder(this, NodeHostService.CHANNEL_NODE)
            .setSmallIcon(R.drawable.ic_stat_brand)
            .setContentTitle("语音通话进行中")
            .setContentText(if (muted) "已静音 · 点按返回通话" else "正在听你说 · 点按返回通话")
            .setContentIntent(open)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .addAction(R.drawable.ic_stat_brand, if (muted) "取消静音" else "静音", mute)
            .addAction(R.drawable.ic_stat_brand, "挂断", stop)
            .build()
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
    }

    private fun pending(action: String, requestCode: Int): PendingIntent =
        PendingIntent.getService(
            this, requestCode,
            Intent(this, VoiceCallService::class.java).setAction(action),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )

    companion object {
        const val ACTION_START = "com.xgrass.chat.voice.START"
        const val ACTION_STOP = "com.xgrass.chat.voice.STOP"
        const val ACTION_MUTE = "com.xgrass.chat.voice.MUTE"
        const val ACTION_UNMUTE = "com.xgrass.chat.voice.UNMUTE"
        const val EXTRA_OPEN_CALL = "com.xgrass.chat.voice.OPEN"
        const val NOTIFICATION_ID = 3110

        fun start(context: Context) {
            val intent = Intent(context, VoiceCallService::class.java).setAction(ACTION_START)
            if (Build.VERSION.SDK_INT >= 26) context.startForegroundService(intent) else context.startService(intent)
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, VoiceCallService::class.java))
        }

        fun refresh(context: Context) {
            context.startService(Intent(context, VoiceCallService::class.java).setAction(ACTION_START))
        }
    }
}

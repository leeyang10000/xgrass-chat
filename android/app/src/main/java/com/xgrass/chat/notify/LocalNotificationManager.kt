package com.xgrass.chat.notify

import android.Manifest
import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import com.xgrass.chat.MainActivity
import com.xgrass.chat.R
import com.xgrass.chat.data.SecureStore
import java.util.concurrent.ConcurrentHashMap

/** Local Android notification channels, permission checks, foreground suppression and dedupe. */
class LocalNotificationManager(
    context: Context,
    private val store: SecureStore,
) {
    private val appContext = context.applicationContext
    private val manager = appContext.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    private val seen = ConcurrentHashMap<String, Long>()

    @Volatile
    private var focusedHarnessId: String? = null
    @Volatile
    private var appFocused = false

    init {
        createChannels()
    }

    private fun createChannels() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val channels = listOf(
            NotificationChannel(CHANNEL_DONE, "回复完成", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = "后台时回复完成提醒"
            },
            NotificationChannel(CHANNEL_REMINDER, "提醒到期", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "计划提醒到期通知"
            },
            NotificationChannel(CHANNEL_APPROVAL, "等待审批", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "节点等待你的审批或回答"
            },
            NotificationChannel(CHANNEL_SERVICE, "后台连接", NotificationManager.IMPORTANCE_LOW).apply {
                description = "保持与节点的通知连接"
                setShowBadge(false)
            },
        )
        channels.forEach { manager.createNotificationChannel(it) }
    }

    fun hasPermission(): Boolean {
        if (Build.VERSION.SDK_INT < 33) return true
        return ContextCompat.checkSelfPermission(appContext, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
    }

    fun permissionDenied(): Boolean = !hasPermission()

    fun setChatFocused(harnessId: String?, focused: Boolean) {
        focusedHarnessId = if (focused) harnessId else null
        appFocused = focused
    }

    fun setAppFocused(focused: Boolean) {
        appFocused = focused
        if (!focused) focusedHarnessId = null
    }

    fun masterEnabled(): Boolean = store.getPref(KEY_ENABLED, "1") != "0"

    fun setMasterEnabled(enabled: Boolean) = store.setPref(KEY_ENABLED, if (enabled) "1" else "0")

    fun enabled(kind: String): Boolean {
        if (!masterEnabled()) return false
        val key = when (kind) {
            "chat_done" -> KEY_DONE
            "schedule_reminder" -> KEY_REMINDER
            "approval_ask" -> KEY_APPROVAL
            else -> return false
        }
        return store.getPref(key, "1") != "0"
    }

    fun setEnabled(kind: String, enabled: Boolean) {
        val key = when (kind) {
            "chat_done" -> KEY_DONE
            "schedule_reminder" -> KEY_REMINDER
            "approval_ask" -> KEY_APPROVAL
            else -> return
        }
        store.setPref(key, if (enabled) "1" else "0")
    }

    fun backgroundEnabled(): Boolean = store.getPref(KEY_BACKGROUND, "0") == "1"

    fun setBackgroundEnabled(enabled: Boolean) = store.setPref(KEY_BACKGROUND, if (enabled) "1" else "0")

    fun isChatFocused(): Boolean = appFocused && focusedHarnessId != null

    /** Returns true when a notification was posted. Never throws when permission is denied. */
    @SuppressLint("MissingPermission")
    fun notify(kind: String, harnessId: String, eventId: String, nodeLabel: String): Boolean {
        if (!enabled(kind)) return false
        if (appFocused && focusedHarnessId == harnessId) return false
        if (Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(appContext, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) return false
        if (!hasPermission()) return false
        val dedupeKey = "$harnessId:$kind:$eventId"
        val now = System.currentTimeMillis()
        // Prune entries older than 10 minutes.
        seen.entries.removeIf { now - it.value > 10 * 60 * 1000L }
        if (seen.putIfAbsent(dedupeKey, now) != null) return false
        val channel = when (kind) {
            "chat_done" -> CHANNEL_DONE
            "schedule_reminder" -> CHANNEL_REMINDER
            "approval_ask" -> CHANNEL_APPROVAL
            else -> CHANNEL_DONE
        }
        val body = when (kind) {
            "chat_done" -> "回复已完成"
            "schedule_reminder" -> "有一条提醒已到期"
            "approval_ask" -> "等待审批"
            else -> "有新的节点消息"
        }
        val intent = Intent(appContext, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            putExtra(EXTRA_NOTIFY_HARNESS_ID, harnessId)
            putExtra(EXTRA_NOTIFY_NODE_LABEL, nodeLabel)
            putExtra(EXTRA_NOTIFY_KIND, kind)
        }
        val pending = PendingIntent.getActivity(
            appContext,
            dedupeKey.hashCode(),
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val notification = NotificationCompat.Builder(appContext, channel)
            .setSmallIcon(R.drawable.ic_stat_brand)
            .setContentTitle("芽 Xgrass Chat")
            .setContentText(body)
            .setSubText(if (kind == "approval_ask") "等待审批" else nodeLabel)
            .setAutoCancel(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(pending)
            .build()
        runCatching {
            NotificationManagerCompat.from(appContext).notify(dedupeKey.hashCode() and 0x7fffffff, notification)
        }.onFailure { return false }
        return true
    }

    fun buildServiceNotification(nodeLabel: String): Notification {
        val intent = Intent(appContext, MainActivity::class.java)
        val pending = PendingIntent.getActivity(appContext, 1, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        return NotificationCompat.Builder(appContext, CHANNEL_SERVICE)
            .setSmallIcon(R.drawable.ic_stat_brand)
            .setContentTitle("芽 Xgrass Chat")
            .setContentText("正在接收 $nodeLabel 的通知")
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(pending)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .build()
    }

    companion object {
        const val CHANNEL_DONE = "xgrass_done"
        const val CHANNEL_REMINDER = "xgrass_reminder"
        const val CHANNEL_APPROVAL = "xgrass_approval"
        const val CHANNEL_SERVICE = "xgrass_service"
        const val KEY_ENABLED = "notify_enabled"
        const val KEY_DONE = "notify_done"
        const val KEY_REMINDER = "notify_reminder"
        const val KEY_APPROVAL = "notify_approval"
        const val KEY_BACKGROUND = "notify_background"
        const val EXTRA_NOTIFY_HARNESS_ID = "xgrass.notify.harness_id"
        const val EXTRA_NOTIFY_NODE_LABEL = "xgrass.notify.node_label"
        const val EXTRA_NOTIFY_KIND = "xgrass.notify.kind"
    }
}

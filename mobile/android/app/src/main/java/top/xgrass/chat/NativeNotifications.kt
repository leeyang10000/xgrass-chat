package top.xgrass.chat

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.provider.Settings
import org.json.JSONObject
import java.util.Locale
import java.util.concurrent.ConcurrentHashMap

/** Local notification channels, permission checks, 10-minute dedupe and tap payloads. */
class NativeNotifications(private val context: Context) {
    private val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    private val seen = ConcurrentHashMap<String, Long>()
    private val prefs = context.getSharedPreferences("xgrass_native", Context.MODE_PRIVATE)

    init {
        ensureChannels()
    }

    private fun isZh(): Boolean = Locale.getDefault().language.lowercase().startsWith("zh")

    fun ensureChannels() {
        val zh = isZh()
        val channels = listOf(
            Triple(CHANNEL_DONE, if (zh) "回复完成" else "Chat replies", if (zh) "后台时回复完成的提醒" else "Reminders when a reply finishes in background"),
            Triple(CHANNEL_REMINDER, if (zh) "提醒到期" else "Reminders", if (zh) "计划提醒到期通知" else "Scheduled reminder notifications"),
            Triple(CHANNEL_APPROVAL, if (zh) "等待审批" else "Approval waiting", if (zh) "节点等待确认与审批" else "Node is waiting for your approval"),
            Triple(CHANNEL_SERVICE, if (zh) "后台连接" else "Background connection", if (zh) "保持与节点的通知连接" else "Keeps the event connection to the node"),
        )
        for ((id, name, description) in channels) {
            val channel = NotificationChannel(
                id,
                name,
                if (id == CHANNEL_SERVICE) NotificationManager.IMPORTANCE_LOW else NotificationManager.IMPORTANCE_DEFAULT,
            )
            channel.description = description
            if (id == CHANNEL_SERVICE) channel.setShowBadge(false)
            manager.createNotificationChannel(channel)
        }
    }

    fun hasPermission(): Boolean {
        if (Build.VERSION.SDK_INT >= 33) {
            return context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
        }
        return manager.areNotificationsEnabled()
    }

    fun permissionStatus(): String {
        if (hasPermission()) return "granted"
        if (Build.VERSION.SDK_INT >= 33) {
            return if (prefs.getBoolean("notif_requested", false)) "denied" else "not_determined"
        }
        return "denied"
    }

    fun markPermissionRequested() {
        prefs.edit().putBoolean("notif_requested", true).apply()
    }

    fun openSettings(activity: android.app.Activity?) {
        val intent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
        } else {
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS)
                .setData(android.net.Uri.parse("package:${context.packageName}"))
        }
        if (activity != null) {
            activity.startActivity(intent)
        } else {
            context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }
    }

    private fun notificationId(id: String): Int = id.hashCode() and 0x7fffffff

    private fun channelId(channel: String): String = when (channel) {
        "done" -> CHANNEL_DONE
        "reminder" -> CHANNEL_REMINDER
        "approval" -> CHANNEL_APPROVAL
        else -> when (channel) {
            "chat_done" -> CHANNEL_DONE
            "schedule_reminder" -> CHANNEL_REMINDER
            "approval_ask" -> CHANNEL_APPROVAL
            else -> CHANNEL_DONE
        }
    }

    fun showLocal(payloadJson: String): Boolean {
        val payload = JSONObject(payloadJson)
        val id = payload.optString("id")
        val kind = payload.optString("kind", "chat_done")
        val harnessId = payload.optString("harnessId")
        val eventId = payload.optString("eventId")
        val channel = payload.optString("channel", "done")
        val title = payload.optString("title", "Xgrass Chat")
        val body = payload.optString("body", "")
        if (id.isEmpty() || harnessId.isEmpty() || eventId.isEmpty()) return false
        if (!hasPermission()) return false
        val now = System.currentTimeMillis()
        val entries = seen.entries.iterator()
        while (entries.hasNext()) {
            val entry = entries.next()
            if (now - entry.value > DEDUPE_WINDOW_MS) entries.remove()
        }
        val key = "$harnessId:$kind:$eventId"
        if (seen.putIfAbsent(key, now) != null) return false
        val intent = Intent(context, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            putExtra(EXTRA_HARNESS_ID, harnessId)
            putExtra(EXTRA_KIND, kind)
            putExtra(EXTRA_EVENT_ID, eventId)
            putExtra(EXTRA_TITLE, title)
        }
        val pending = PendingIntent.getActivity(
            context,
            notificationId(id),
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val builder = Notification.Builder(context, channelId(channel))
            .setSmallIcon(R.drawable.ic_stat_brand)
            .setContentTitle(title)
            .setContentText(body)
            .setAutoCancel(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(pending)
        if (kind == "approval_ask") builder.setCategory(Notification.CATEGORY_MESSAGE)
        return runCatching {
            manager.notify(notificationId(id), builder.build())
            true
        }.getOrDefault(false)
    }

    fun cancelLocal(id: String) {
        manager.cancel(notificationId(id))
    }

    fun buildServiceNotification(title: String, body: String): Notification {
        val intent = Intent(context, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val pending = PendingIntent.getActivity(
            context,
            SERVICE_NOTIFICATION_ID,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return Notification.Builder(context, CHANNEL_SERVICE)
            .setSmallIcon(R.drawable.ic_stat_brand)
            .setContentTitle(title.ifEmpty { "Xgrass Chat" })
            .setContentText(body)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(pending)
            .setPriority(Notification.PRIORITY_LOW)
            .build()
    }

    companion object {
        const val CHANNEL_DONE = "xgrass_done"
        const val CHANNEL_REMINDER = "xgrass_reminder"
        const val CHANNEL_APPROVAL = "xgrass_approval"
        const val CHANNEL_SERVICE = "xgrass_service"
        const val SERVICE_NOTIFICATION_ID = 4100
        const val DEDUPE_WINDOW_MS = 10 * 60 * 1000L
        const val EXTRA_HARNESS_ID = "xgrass.notify.harness_id"
        const val EXTRA_KIND = "xgrass.notify.kind"
        const val EXTRA_EVENT_ID = "xgrass.notify.event_id"
        const val EXTRA_TITLE = "xgrass.notify.title"
    }
}

package com.xgrass.chat.node

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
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
import com.xgrass.chat.cua.ControlProjection
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

/**
 * Foreground service for the user-started embedded phone node. It is never
 * exported, never auto-started, and its notification exposes immutable explicit
 * actions to stop control (immediately revoking the grant) and stop the node.
 */
class NodeHostService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var observeJob: Job? = null
    private var tickerJob: Job? = null

    private val container get() = (application as XgrassApplication).container

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        createChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val action = intent?.action ?: ACTION_START
        when (action) {
            ACTION_STOP_CONTROL -> {
                // Revoke first; then make sure the foreground notification reflects it.
                container.controlSession.revoke("notification_stop")
                container.controlExecutor.invalidateForGrantChange()
                ensureForeground()
                observe()
                return START_NOT_STICKY
            }
            ACTION_STOP_NODE -> {
                container.controlSession.revoke("notification_node_stop")
                container.controlExecutor.invalidateForGrantChange()
                container.nodeHost.stop()
                ensureForeground()
                observe()
                return START_NOT_STICKY
            }
            ACTION_START -> {
                ensureForeground()
                observe()
                container.nodeHost.start()
                return START_NOT_STICKY
            }
            else -> {
                ensureForeground()
                observe()
                return START_NOT_STICKY
            }
        }
    }

    private fun ensureForeground() {
        val notification = buildNotification(container.nodeHost.state.value)
        runCatching {
            if (Build.VERSION.SDK_INT >= 34) {
                startForeground(
                    NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE,
                )
            } else {
                startForeground(NOTIFICATION_ID, notification)
            }
        }
    }

    private fun observe() {
        if (observeJob?.isActive == true) return
        observeJob = scope.launch {
            container.nodeHost.state.collectLatest { state ->
                if (state.phase == NodePhase.STOPPED || state.phase == NodePhase.FAILED) {
                    stopForeground(STOP_FOREGROUND_REMOVE)
                    stopSelf()
                    return@collectLatest
                }
                updateNotification()
            }
        }
        scope.launch {
            container.controlSession.state.collectLatest {
                updateNotification()
            }
        }
        tickerJob = scope.launch {
            while (true) {
                val active = container.controlSession.state.value.state == ControlProjection.STATE_ACTIVE
                if (active) {
                    container.controlSession.tick()
                    updateNotification()
                }
                kotlinx.coroutines.delay(if (active) 1_000L else 2_000L)
            }
        }
    }

    private fun updateNotification() {
        val manager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        runCatching { manager.notify(NOTIFICATION_ID, buildNotification(container.nodeHost.state.value)) }
    }

    private fun buildNotification(state: NodeHostState): Notification {
        val projection = container.controlSession.tick()
        val nodeLine = when (state.phase) {
            NodePhase.STARTING -> "正在启动本机节点…"
            NodePhase.RUNNING -> "本机节点运行中${state.harnessId?.let { " · $it" }.orEmpty()}"
            NodePhase.STOPPING -> "正在停止本机节点…"
            NodePhase.FAILED -> "启动失败：${state.error ?: "未知错误"}"
            NodePhase.STOPPED -> "本机节点已停止"
        }
        val controlLine = if (projection.isActive) {
            val seconds = ((projection.remainingMs ?: 0L) / 1000L).coerceAtLeast(0L)
            val minutes = seconds / 60
            val rem = seconds % 60
            "手机控制：剩余 %d:%02d · %d 个应用".format(minutes, rem, projection.packages.size)
        } else {
            "手机控制：未开启"
        }
        val openIntent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val openPending = PendingIntent.getActivity(
            this,
            2100,
            openIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val builder = NotificationCompat.Builder(this, CHANNEL_NODE)
            .setSmallIcon(R.drawable.ic_stat_brand)
            .setContentTitle("Xgrass 本机节点")
            .setContentText(nodeLine)
            .setStyle(NotificationCompat.BigTextStyle().bigText("$nodeLine\n$controlLine"))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(openPending)
            .setPriority(NotificationCompat.PRIORITY_LOW)
        if (projection.isActive) {
            val stopControl = PendingIntent.getService(
                this,
                2101,
                Intent(this, NodeHostService::class.java).setAction(ACTION_STOP_CONTROL),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
            builder.addAction(R.drawable.ic_stat_brand, "停止控制", stopControl)
        }
        val stopNode = PendingIntent.getService(
            this,
            2102,
            Intent(this, NodeHostService::class.java).setAction(ACTION_STOP_NODE),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        builder.addAction(R.drawable.ic_stat_brand, "停止节点", stopNode)
        return builder.build()
    }

    private fun createChannel() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val manager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        val channel = NotificationChannel(
            CHANNEL_NODE,
            "本机节点与手机控制",
            NotificationManager.IMPORTANCE_LOW,
        ).apply {
            description = "显示用户启动的本机节点状态与限时手机控制的剩余时间"
            setShowBadge(false)
        }
        manager.createNotificationChannel(channel)
    }

    override fun onDestroy() {
        // Invalidate authorization before releasing native resources.
        runCatching { container.controlSession.invalidateForNodeStop() }
        runCatching { container.controlExecutor.invalidateForGrantChange() }
        runCatching { container.nodeHost.requestStopNow() }
        observeJob?.cancel()
        tickerJob?.cancel()
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        const val NOTIFICATION_ID = 4200
        const val CHANNEL_NODE = "xgrass_node_host"
        const val ACTION_START = "com.xgrass.chat.node.START"
        const val ACTION_STOP_NODE = "com.xgrass.chat.node.STOP_NODE"
        const val ACTION_STOP_CONTROL = "com.xgrass.chat.node.STOP_CONTROL"

        fun start(context: Context) {
            runCatching {
                val intent = Intent(context, NodeHostService::class.java).setAction(ACTION_START)
                if (Build.VERSION.SDK_INT >= 26) context.startForegroundService(intent) else context.startService(intent)
            }
        }

        fun stopNode(context: Context) {
            runCatching {
                val intent = Intent(context, NodeHostService::class.java).setAction(ACTION_STOP_NODE)
                context.startService(intent)
            }
        }

        fun stopControl(context: Context) {
            runCatching {
                val intent = Intent(context, NodeHostService::class.java).setAction(ACTION_STOP_CONTROL)
                context.startService(intent)
            }
        }
    }
}

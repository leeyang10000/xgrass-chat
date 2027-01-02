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
import com.xgrass.chat.cua.ControlOverlayController
import com.xgrass.chat.cua.ControlPolicy
import com.xgrass.chat.cua.ControlProjection
import com.xgrass.chat.cua.ControlTaskProgress
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

/**
 * Foreground service for the embedded phone node. It is never exported. The
 * holder starts it from the node page, and startup restore starts it again
 * when the last connection was this phone. Its notification exposes immutable
 * explicit actions to stop control (immediately revoking the grant) and stop
 * the node.
 */
class NodeHostService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var observeJob: Job? = null
    private var controlObserverJob: Job? = null
    private var tickerJob: Job? = null
    private var overlayJob: Job? = null
    private var previewObserverJob: Job? = null
    private var lastNotificationFingerprint: String? = null
    private lateinit var overlay: ControlOverlayController

    private val container get() = (application as XgrassApplication).container

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        createChannel()
        overlay = ControlOverlayController(
            context = this,
            session = container.controlSession,
            appearance = container.appearance.state,
            previewState = container.controlPreview.state,
            onPreviewOutletChanged = { visible ->
                container.controlPreview.setOverlayVisible(visible)
            },
            onOpenChat = {
                runCatching {
                    startActivity(
                        Intent(this, MainActivity::class.java).apply {
                            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
                        },
                    )
                }
            },
        )
    }

    private fun notificationEpochMatches(intent: Intent?): Boolean {
        val expected = intent?.getLongExtra(EXTRA_GRANT_EPOCH, -1L) ?: -1L
        if (expected < 0L) return true
        return container.controlSession.state.value.grantEpoch == expected
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val action = intent?.action ?: ACTION_START
        when (action) {
            ACTION_STOP_CONTROL -> {
                // Old notifications from a previous grant generation must not
                // revoke the phone holder's newer authorization.
                if (notificationEpochMatches(intent)) {
                    container.controlSession.revoke("notification_stop")
                    container.controlExecutor.invalidateForGrantChange()
                }
                ensureForeground()
                observe()
                refreshOverlay()
                return START_NOT_STICKY
            }
            ACTION_PAUSE_CONTROL -> {
                if (notificationEpochMatches(intent) &&
                    container.controlSession.state.value.state == ControlProjection.STATE_ACTIVE
                ) {
                    container.controlSession.pause("notification_pause")
                }
                ensureForeground()
                observe()
                refreshOverlay()
                return START_NOT_STICKY
            }
            ACTION_RESUME_CONTROL -> {
                if (notificationEpochMatches(intent) &&
                    container.controlSession.state.value.state == ControlProjection.STATE_PAUSED
                ) {
                    container.controlSession.resume(container.controlSession.ownerTaskId())
                }
                ensureForeground()
                observe()
                refreshOverlay()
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
                container.nodeHost.start()
                observe()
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
        if (observeJob?.isActive != true) {
            observeJob = scope.launch {
                var seenLive = isLiveNodeHostPhase(container.nodeHost.state.value.phase)
                container.nodeHost.state.collectLatest { state ->
                    if (isLiveNodeHostPhase(state.phase)) seenLive = true
                    if (shouldStopNodeHostService(state.phase, seenLive)) {
                        stopForeground(STOP_FOREGROUND_REMOVE)
                        stopSelf()
                        return@collectLatest
                    }
                    updateNotification()
                }
            }
        }
        if (controlObserverJob?.isActive != true) {
            controlObserverJob = scope.launch {
                container.controlSession.state.collectLatest {
                    updateNotification()
                    refreshOverlay()
                }
            }
        }
        if (overlayJob?.isActive != true) {
            overlayJob = scope.launch {
                container.controlSession.taskProgress.collectLatest {
                    updateNotification()
                    refreshOverlay()
                }
            }
        }
        if (previewObserverJob?.isActive != true) {
            previewObserverJob = scope.launch {
                container.controlPreview.state.collectLatest {
                    refreshOverlay()
                }
            }
        }
        if (tickerJob?.isActive != true) {
            tickerJob = scope.launch {
                while (true) {
                    val granted = container.controlSession.state.value.state == ControlProjection.STATE_ACTIVE ||
                        container.controlSession.state.value.state == ControlProjection.STATE_PAUSED
                    if (granted) {
                        // Remaining-ms publish drives collectLatest; do not notify here.
                        container.controlSession.tick()
                    }
                    delay(if (granted) 1_000L else 2_000L)
                }
            }
        }
    }

    private fun refreshOverlay() {
        overlay.render(
            container.controlSession.state.value,
            container.controlSession.taskProgress.value,
        )
    }

    private fun notificationFingerprint(
        state: NodeHostState,
        projection: ControlProjection,
        task: ControlTaskProgress?,
    ): String {
        val remainingKey = if (projection.unlimited) "unlimited" else ((projection.remainingMs ?: 0L) / 1000L).coerceAtLeast(0L).toString()
        return listOf(
            state.phase.name,
            state.harnessId.orEmpty(),
            state.error.orEmpty(),
            projection.state,
            projection.grantEpoch.toString(),
            remainingKey,
            task?.phase.orEmpty(),
            (task?.steps ?: 0).toString(),
            task?.packageName.orEmpty(),
        ).joinToString("|")
    }

    private fun updateNotification() {
        val state = container.nodeHost.state.value
        val projection = container.controlSession.state.value
        val task = container.controlSession.taskProgress.value
        val fingerprint = notificationFingerprint(state, projection, task)
        if (fingerprint == lastNotificationFingerprint) return
        lastNotificationFingerprint = fingerprint
        val manager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        runCatching { manager.notify(NOTIFICATION_ID, buildNotification(state)) }
    }

    private fun pendingServiceAction(action: String, requestCode: Int, grantEpoch: Long?): PendingIntent =
        PendingIntent.getService(
            this,
            requestCode,
            Intent(this, NodeHostService::class.java).setAction(action).apply {
                if (grantEpoch != null) putExtra(EXTRA_GRANT_EPOCH, grantEpoch)
            },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

    private fun buildNotification(state: NodeHostState): Notification {
        val projection = container.controlSession.state.value
        val nodeLine = when (state.phase) {
            NodePhase.STARTING -> "正在启动本机节点…"
            NodePhase.RUNNING -> "本机节点运行中${state.harnessId?.let { " · $it" }.orEmpty()}"
            NodePhase.STOPPING -> "正在停止本机节点…"
            NodePhase.FAILED -> "启动失败：${state.error ?: "未知错误"}"
            NodePhase.STOPPED -> "本机节点已停止"
        }
        val paused = projection.state == ControlProjection.STATE_PAUSED
        val grantActive = projection.isActive || paused
        val task = container.controlSession.taskProgress.value
        val remaining = projection.remainingPhrase()
        val taskLine = if (grantActive && task != null) {
            val app = task.appLabel.ifBlank { task.packageName.ifBlank { "手机" } }
            val phase = when {
                paused && projection.reason == "sensitive_ui" -> "等待你接管"
                paused -> "已暂停"
                task.phase == ControlTaskProgress.PHASE_ACTING -> "正在操作"
                else -> "正在查看"
            }
            val steps = if (task.steps > 0) " · 已执行 ${task.steps} 步" else ""
            "$app · $phase$steps"
        } else ""
        val controlLine = if (grantActive) {
            val stateLabel = if (paused) "已暂停" else remaining
            val appsLabel = if (ControlPolicy.allowsAllEligible(projection)) "全部应用" else "${projection.packages.size} 个应用"
            if (!paused) "手机控制：$stateLabel · $appsLabel"
            else "手机控制：已暂停 · $remaining · $appsLabel"
        } else {
            "手机控制：未开启"
        }
        val fullText = if (taskLine.isNotBlank()) "$nodeLine\n$taskLine\n$controlLine" else "$nodeLine\n$controlLine"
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
            .setContentText(if (taskLine.isNotBlank()) taskLine else nodeLine)
            .setStyle(NotificationCompat.BigTextStyle().bigText(fullText))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(openPending)
            .setPriority(NotificationCompat.PRIORITY_LOW)
        if (grantActive) {
            if (paused) {
                val resume = pendingServiceAction(ACTION_RESUME_CONTROL, 2103, projection.grantEpoch)
                builder.addAction(R.drawable.ic_stat_brand, "继续控制", resume)
            } else {
                val pause = pendingServiceAction(ACTION_PAUSE_CONTROL, 2104, projection.grantEpoch)
                builder.addAction(R.drawable.ic_stat_brand, "暂停控制", pause)
            }
            val stopControl = pendingServiceAction(ACTION_STOP_CONTROL, 2101, projection.grantEpoch)
            builder.addAction(R.drawable.ic_stat_brand, "停止控制", stopControl)
        }
        val stopNode = pendingServiceAction(ACTION_STOP_NODE, 2102, projection.grantEpoch)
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
        runCatching { overlay.hide() }
        runCatching { container.controlSession.invalidateForNodeStop() }
        runCatching { container.controlExecutor.invalidateForGrantChange() }
        runCatching { container.nodeHost.requestStopNow() }
        runCatching { container.controlPreview.clearFrame() }
        observeJob?.cancel()
        controlObserverJob?.cancel()
        overlayJob?.cancel()
        previewObserverJob?.cancel()
        tickerJob?.cancel()
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        const val NOTIFICATION_ID = 4200
        const val CHANNEL_NODE = "xgrass_node_host"
        const val EXTRA_GRANT_EPOCH = "com.xgrass.chat.node.GRANT_EPOCH"
        const val ACTION_START = "com.xgrass.chat.node.START"
        const val ACTION_STOP_NODE = "com.xgrass.chat.node.STOP_NODE"
        const val ACTION_STOP_CONTROL = "com.xgrass.chat.node.STOP_CONTROL"
        const val ACTION_PAUSE_CONTROL = "com.xgrass.chat.node.PAUSE_CONTROL"
        const val ACTION_RESUME_CONTROL = "com.xgrass.chat.node.RESUME_CONTROL"

        fun start(context: Context) {
            val app = context.applicationContext
            if (app is XgrassApplication) {
                app.containerOrNull()?.let { graph ->
                    graph.nodeHost.retainForRetry()
                    graph.nodeHost.start()
                }
            }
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

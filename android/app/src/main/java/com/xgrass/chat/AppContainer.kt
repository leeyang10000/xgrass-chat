package com.xgrass.chat

import android.app.Application
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.SystemClock
import androidx.core.content.ContextCompat
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import com.xgrass.chat.cua.AccessibilityPlatform
import com.xgrass.chat.cua.ControlExecutor
import com.xgrass.chat.cua.ControlPlatform
import com.xgrass.chat.cua.ControlResponse
import com.xgrass.chat.cua.ControlSession
import com.xgrass.chat.cua.XgrassAccessibilityService
import com.xgrass.chat.data.AndroidSecureStore
import com.xgrass.chat.data.AppearanceController
import com.xgrass.chat.data.AppsController
import com.xgrass.chat.data.AppsRepository
import com.xgrass.chat.data.ChatController
import com.xgrass.chat.data.ConnectionController
import com.xgrass.chat.data.LanDiscoveryManager
import com.xgrass.chat.data.NodeSessionManager
import com.xgrass.chat.data.PreviewRepository
import com.xgrass.chat.data.SecureStore
import com.xgrass.chat.data.SettingsRepository
import com.xgrass.chat.data.TaskRepository
import com.xgrass.chat.node.NativeHostBridge
import com.xgrass.chat.node.NodeControlHandler
import com.xgrass.chat.node.NodeHostController
import com.xgrass.chat.node.NodePhase
import com.xgrass.chat.notify.EventForegroundService
import com.xgrass.chat.notify.LocalNotificationManager
import com.xgrass.chat.ui.apps.AndroidAppViewHost
import com.xgrass.chat.ui.apps.createAppLogoLoader
import androidx.compose.ui.graphics.ImageBitmap
import com.xgrass.chat.data.AppLogoLoader
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch

data class NotificationTarget(
    val harnessId: String,
    val nodeLabel: String,
    val kind: String,
)

/** Application-scoped graph shared by Compose UI and the foreground notification service. */
class AppContainer(private val application: Application) {
    val store: SecureStore = AndroidSecureStore(application)
    val notifications = LocalNotificationManager(application, store)
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    val nodeManager: NodeSessionManager
    val previewRepository: PreviewRepository
    val chatController: ChatController
    val lanDiscovery: LanDiscoveryManager
    val connections: ConnectionController
    val settingsRepository: SettingsRepository
    val taskRepository: TaskRepository
    val appearance: AppearanceController
    val appsViewHost: AndroidAppViewHost
    val appsRepository: AppsRepository
    val appsController: AppsController
    val appLogoLoader: AppLogoLoader<ImageBitmap>
    val controlSession: ControlSession
    val controlExecutor: ControlExecutor
    val nodeHost: NodeHostController

    val pendingNotification = MutableStateFlow<NotificationTarget?>(null)

    init {
        controlSession = ControlSession(clock = { SystemClock.elapsedRealtime() })
        controlExecutor = ControlExecutor(
            session = controlSession,
            platform = AccessibilityPlatform,
            hostEpochProvider = { nodeHost.currentHostEpoch() },
            clock = { SystemClock.elapsedRealtime() },
        )
        nodeHost = NodeHostController(
            application,
            beforeStop = {
                controlSession.invalidateForNodeStop()
                controlExecutor.invalidateForGrantChange()
            },
        )
        controlSession.setInvalidationListener { _, _ ->
            controlExecutor.invalidateForGrantChange()
            dispatchControlProjection()
        }
        nodeHost.controlHandler = object : NodeControlHandler {
            override fun onControlRequest(hostEpoch: String, requestId: String, requestJson: String) {
                scope.launch {
                    val expected = nodeHost.currentHostEpoch()
                    val response: ControlResponse = if (expected == null || expected != hostEpoch) {
                        ControlResponse(
                            requestId,
                            """{"version":1,"requestId":"$requestId","ok":false,"code":"CONTROL_NOT_GRANTED","message":"node is not running","data":null}""",
                        )
                    } else {
                        controlExecutor.handleRequest(expected, requestJson)
                    }
                    if (nodeHost.currentHostEpoch() == hostEpoch) {
                        NativeHostBridge.onActionResult(
                            hostEpoch,
                            response.requestId.ifBlank { requestId },
                            response.resultJson,
                            response.image,
                        )
                    }
                }
            }

            override fun onControlRevoked(hostEpoch: String) {
                if (nodeHost.currentHostEpoch() != hostEpoch) return
                controlSession.revoke("remote_revoke")
                controlExecutor.invalidateForGrantChange()
                dispatchControlProjection()
            }

            override fun onReleaseTask(hostEpoch: String, grantEpoch: Long, taskId: Long) {
                if (nodeHost.currentHostEpoch() != hostEpoch) return
                controlExecutor.releaseTask(taskId, grantEpoch)
            }
        }

        nodeManager = NodeSessionManager { generation ->
            previewRepository.onSessionReset()
            chatController.handleSessionReset(generation)
            appsController.onSessionReset(generation)
            appLogoLoader.reset()
            settingsRepository.onSessionReset()
            if (nodeManager.current() != null) {
                scope.launch { runCatching { settingsRepository.getSettings() } }
            }
        }
        appLogoLoader = createAppLogoLoader(nodeManager)
        previewRepository = PreviewRepository(application, store, nodeManager)
        chatController = ChatController(nodeManager, store)
        lanDiscovery = LanDiscoveryManager(application)
        settingsRepository = SettingsRepository(nodeManager)
        taskRepository = TaskRepository(nodeManager)
        appearance = AppearanceController(store)
        appsViewHost = AndroidAppViewHost(application)
        appsRepository = AppsRepository(relayWebOrigin = BuildConfig.RELAY_WEB_ORIGIN)
        appsController = AppsController(nodeManager, appsRepository, appsViewHost)

        // Single app-level consumer for worker app-open events (same SSE stream).
        scope.launch {
            chatController.events.collect { (generation, event) ->
                appsController.onChatEvent(generation, event)
            }
        }

        scope.launch {
            nodeManager.info.collect { info ->
                if (info != null) {
                    EventForegroundService.start(application)
                } else {
                    EventForegroundService.stop(application)
                }
            }
        }
        // ConnectionController may restore a node immediately and invoke the reset callback.
        connections = ConnectionController(
            store, nodeManager, previewRepository, lanDiscovery,
            { notifications.hasPermission() },
            nodeHost,
        )
        scope.launch {
            nodeHost.state.collect { state ->
                if (state.phase == NodePhase.RUNNING && state.hostEpoch != null) {
                    controlSession.setHostEpoch(state.hostEpoch)
                    lanDiscovery.setLocalHarnessId(state.harnessId)
                    pushCurrentControlProjection()
                } else if (state.phase == NodePhase.STOPPED || state.phase == NodePhase.FAILED) {
                    lanDiscovery.setLocalHarnessId(null)
                    // Only tear down a session that points at this embedded node;
                    // an active remote session continues unaffected.
                    val current = nodeManager.current()
                    if (current != null && current.source == "embedded") {
                        nodeManager.disconnect()
                    }
                }
            }
        }
        scope.launch {
            controlSession.state.collect { projection ->
                val epoch = nodeHost.currentHostEpoch() ?: return@collect
                if (projection.hostEpoch == epoch) {
                    nodeHost.pushControlState(epoch, projection.toJson().toString())
                }
            }
        }
        val screenOffReceiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context?, intent: Intent?) {
                if (intent?.action == Intent.ACTION_SCREEN_OFF) {
                    controlSession.revoke("screen_off")
                    controlExecutor.invalidateForGrantChange()
                    dispatchControlProjection()
                }
            }
        }
        runCatching {
            ContextCompat.registerReceiver(
                application,
                screenOffReceiver,
                IntentFilter(Intent.ACTION_SCREEN_OFF),
                ContextCompat.RECEIVER_NOT_EXPORTED,
            )
        }
        chatController.onNotification = { kind, harnessId, eventId ->
            val info = nodeManager.info.value
            if (info != null && info.harnessId == harnessId) {
                val claimed = info.source == "relay" || info.source.startsWith("account-")
                // Claimed nodes with remote FCM own the banner; skip the SSE duplicate.
                if (connections.notificationState.value.provider != "fcm" || !claimed) {
                    notifications.notify(kind, harnessId, eventId, info.label)
                }
            }
        }
        ProcessLifecycleOwner.get().lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) {
                connections.onAppForeground()
                chatController.onAppForeground()
            }

            override fun onStop(owner: LifecycleOwner) {
                connections.onAppBackground()
            }
        })
    }

    fun syncForegroundService() {
        if (nodeManager.info.value != null) {
            EventForegroundService.start(application)
        } else {
            EventForegroundService.stop(application)
        }
    }

    fun handleNotificationIntent(intent: Intent?) {
        val harnessId = intent?.getStringExtra(LocalNotificationManager.EXTRA_NOTIFY_HARNESS_ID) ?: return
        val label = intent.getStringExtra(LocalNotificationManager.EXTRA_NOTIFY_NODE_LABEL).orEmpty()
        val kind = intent.getStringExtra(LocalNotificationManager.EXTRA_NOTIFY_KIND).orEmpty()
        pendingNotification.value = NotificationTarget(harnessId, label, kind)
    }

    fun consumeNotificationTarget() {
        pendingNotification.value = null
    }

    /** Re-check the real Android binding after returning from system settings. */
    fun refreshAccessibilityState() {
        val bound = XgrassAccessibilityService.isConnected() &&
            XgrassAccessibilityService.instance.get()?.accessibilityBound() == true
        controlSession.refreshAccessibility(bound)
        pushCurrentControlProjection()
    }

    fun dispatchControlProjection() {
        scope.launch { pushCurrentControlProjection() }
    }

    fun pushCurrentControlProjection() {
        val epoch = nodeHost.currentHostEpoch() ?: return
        val projection = controlSession.tick()
        if (projection.hostEpoch == epoch) {
            nodeHost.pushControlState(epoch, projection.toJson().toString())
        }
    }
}

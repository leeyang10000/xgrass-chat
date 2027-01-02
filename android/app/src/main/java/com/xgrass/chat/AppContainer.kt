package com.xgrass.chat

import android.app.Application
import android.app.KeyguardManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import com.xgrass.chat.cua.AccessibilityDisplayPlatform
import com.xgrass.chat.cua.AccessibilityPlatform
import com.xgrass.chat.cua.AndroidAdbShell
import com.xgrass.chat.cua.AndroidShizukuShell
import com.xgrass.chat.cua.AndroidVirtualDisplayFactory
import com.xgrass.chat.cua.AdbControlPlatform
import com.xgrass.chat.cua.BackgroundScreenSession
import com.xgrass.chat.cua.ControlBackendRegistry
import com.xgrass.chat.cua.ControlExecutor
import com.xgrass.chat.cua.ControlPreviewController
import com.xgrass.chat.cua.ControlResponse
import com.xgrass.chat.cua.ControlSession
import com.xgrass.chat.cua.MlKitWindowTextRecognizer
import com.xgrass.chat.cua.AdbPrivilegedTransport
import com.xgrass.chat.cua.BackendResolution
import com.xgrass.chat.cua.ControlPolicy
import com.xgrass.chat.cua.ControlProjection
import com.xgrass.chat.cua.GrantResult
import com.xgrass.chat.cua.ShizukuControlPlatform
import com.xgrass.chat.cua.ShizukuPrivilegedTransport
import com.xgrass.chat.cua.XgrassAccessibilityService
import com.xgrass.chat.live.AndroidRealtimePeer
import com.xgrass.chat.live.CaptureCandidate
import com.xgrass.chat.live.FrameScheduler
import com.xgrass.chat.live.GatewayTransport
import com.xgrass.chat.live.LiveAssistService
import com.xgrass.chat.live.LiveCredentials
import com.xgrass.chat.live.LiveCuaClient
import com.xgrass.chat.live.LiveGrant
import com.xgrass.chat.live.LiveOrchestrator
import com.xgrass.chat.live.LiveSessionController
import com.xgrass.chat.live.LiveUiState
import com.xgrass.chat.live.OpenAiRealtimeTransport
import com.xgrass.chat.live.LiveSessionPhase
import com.xgrass.chat.live.SafeFrameSource
import com.xgrass.chat.voice.AndroidVoiceCallPlatform
import com.xgrass.chat.voice.VoiceCallService
import com.xgrass.chat.voice.VoiceCallSession
import com.xgrass.chat.voice.VoiceWorkerHost
import rikka.shizuku.Shizuku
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
import com.xgrass.chat.data.VoiceEnsure
import com.xgrass.chat.data.TaskRepository
import com.xgrass.chat.data.TtsPlayer
import com.xgrass.chat.node.NativeHostBridge
import com.xgrass.chat.node.NodeControlHandler
import com.xgrass.chat.node.NodeHostController
import com.xgrass.chat.node.NodeHostService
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
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

private data class ControlEnvelope(
    val hostEpoch: String,
    val requestId: String,
    val requestJson: String,
)

private fun controlFailureJson(requestId: String, code: String, message: String): String =
    """{"version":1,"requestId":"${'$'}{requestId.replace("\"", "")}","ok":false,"code":"${'$'}code","message":"${'$'}{message.replace("\"", "'")}","data":null}"""

/** Kotlin-only local preview preference; never projected to Rust or synced. */
const val PREF_CONTROL_PREVIEW_ENABLED = "control_preview_enabled"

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
    val backgroundScreen: BackgroundScreenSession
    val controlBackends: ControlBackendRegistry
    val shizukuControl: ShizukuControlPlatform
    val adbControl: AdbControlPlatform
    val controlExecutor: ControlExecutor
    val controlPreview: ControlPreviewController
    val liveSession: LiveSessionController
    val liveCredentials: LiveCredentials
    val liveOrchestrator: LiveOrchestrator
    val liveUi = MutableStateFlow(LiveUiState())
    lateinit var voiceCall: VoiceCallSession
        private set
    lateinit var voiceWorker: VoiceWorkerHost
        private set
    private val shizukuTransport: ShizukuPrivilegedTransport
    private val adbTransport: AdbPrivilegedTransport
    private val liveFrames: FrameScheduler
    private val liveSafeFrames: SafeFrameSource
    val nodeHost: NodeHostController

    val pendingNotification = MutableStateFlow<NotificationTarget?>(null)

    init {
        controlSession = ControlSession(clock = { SystemClock.elapsedRealtime() })
        val adbShell = AndroidAdbShell(application.filesDir)
        backgroundScreen = BackgroundScreenSession(
            apiLevel = { Build.VERSION.SDK_INT },
            shizuku = AndroidShizukuShell(),
            adb = adbShell,
            displayFactory = AndroidVirtualDisplayFactory(application),
            platformFactory = { displayId, frames -> AccessibilityDisplayPlatform(displayId, frames) },
        )
        shizukuTransport = ShizukuPrivilegedTransport(
            context = application,
            clock = { SystemClock.elapsedRealtime() },
        )
        adbTransport = AdbPrivilegedTransport(
            context = application,
            adb = adbShell,
            clock = { SystemClock.elapsedRealtime() },
        )
        shizukuControl = ShizukuControlPlatform(
            transport = shizukuTransport,
            clock = { SystemClock.elapsedRealtime() },
        )
        adbControl = AdbControlPlatform(
            transport = adbTransport,
            clock = { SystemClock.elapsedRealtime() },
        )
        controlBackends = ControlBackendRegistry().apply {
            register(
                com.xgrass.chat.cua.ControlProjection.BACKEND_ACCESSIBILITY,
                com.xgrass.chat.cua.ControlProjection.ROUTE_MAIN,
                ready = { AccessibilityPlatform.ready() },
                platform = { AccessibilityPlatform },
            )
            register(
                com.xgrass.chat.cua.ControlProjection.BACKEND_ACCESSIBILITY,
                com.xgrass.chat.cua.ControlProjection.ROUTE_BACKGROUND,
                ready = { backgroundScreen.controlPlatform()?.ready() == true },
                platform = { backgroundScreen.controlPlatform() },
            )
            register(
                com.xgrass.chat.cua.ControlProjection.BACKEND_SHIZUKU,
                com.xgrass.chat.cua.ControlProjection.ROUTE_MAIN,
                epoch = { shizukuControl.backendEpoch() },
                ready = { shizukuControl.ready() },
                platform = { shizukuControl },
            )
            register(
                com.xgrass.chat.cua.ControlProjection.BACKEND_WIRELESS_ADB,
                com.xgrass.chat.cua.ControlProjection.ROUTE_MAIN,
                epoch = { adbControl.backendEpoch() },
                ready = { adbControl.ready() },
                platform = { adbControl },
            )
        }
        liveSession = LiveSessionController(clock = { SystemClock.elapsedRealtime() })
        liveCredentials = LiveCredentials(store)
        liveFrames = FrameScheduler(clock = { SystemClock.elapsedRealtime() })
        liveSafeFrames = SafeFrameSource(clock = { SystemClock.elapsedRealtime() })
        runCatching {
            Shizuku.addRequestPermissionResultListener { requestCode, grantResult ->
                if (requestCode == AndroidShizukuShell.REQUEST_CODE) {
                    backgroundScreen.onShizukuPermissionResult(
                        grantResult == PackageManager.PERMISSION_GRANTED,
                    )
                }
            }
            Shizuku.addBinderReceivedListenerSticky {
                backgroundScreen.refresh()
            }
            Shizuku.addBinderDeadListener {
                shizukuControl.disconnect()
                val currentControl = controlSession.state.value
                if (currentControl.backend == com.xgrass.chat.cua.ControlProjection.BACKEND_SHIZUKU) {
                    controlSession.refreshBackend(
                        com.xgrass.chat.cua.ControlProjection.BACKEND_SHIZUKU,
                        currentControl.backendEpoch,
                        ready = false,
                        reason = "shizuku_dead",
                    )
                }
                if (liveSession.state.value.grant?.backend == com.xgrass.chat.cua.ControlProjection.BACKEND_SHIZUKU) {
                    liveSession.stop("shizuku_dead")
                }
                if (backgroundScreen.state.value.channel == com.xgrass.chat.cua.BackgroundScreenState.CHANNEL_SHIZUKU) {
                    backgroundScreen.release("shizuku_dead")
                    if (controlSession.state.value.route == com.xgrass.chat.cua.ControlProjection.ROUTE_BACKGROUND) {
                        controlSession.revoke("background_channel_lost")
                    }
                }
            }
        }
        controlExecutor = ControlExecutor(
            session = controlSession,
            platform = AccessibilityPlatform,
            hostEpochProvider = { nodeHost.currentHostEpoch() },
            clock = { SystemClock.elapsedRealtime() },
            recognizer = MlKitWindowTextRecognizer,
            backgroundPlatform = { backgroundScreen.controlPlatform() },
            backendRegistry = controlBackends,
            yieldHost = {
                if (this::voiceCall.isInitialized) voiceCall.hideUi()
            },
        )
        controlPreview = ControlPreviewController(
            session = controlSession,
            platform = AccessibilityPlatform,
            scope = scope,
            initialEnabled = store.getPref(PREF_CONTROL_PREVIEW_ENABLED, "1") != "0",
            onPreferenceChange = { enabled ->
                store.setPref(PREF_CONTROL_PREVIEW_ENABLED, if (enabled) "1" else "0")
            },
            backgroundPlatform = { backgroundScreen.controlPlatform() },
            backendRegistry = controlBackends,
        )
        nodeHost = NodeHostController(
            application,
            beforeStop = {
                liveSession.stop("node_stopped")
                if (this::voiceCall.isInitialized) voiceCall.stop()
                if (this::voiceWorker.isInitialized) voiceWorker.close()
                controlSession.invalidateForNodeStop()
                controlExecutor.invalidateForGrantChange()
                shizukuControl.disconnect()
                adbControl.disconnect()
                backgroundScreen.release("node_stop")
            },
        )
        controlSession.setInvalidationListener { _, reason ->
            if (reason != "replaced") liveSession.stop(reason)
            controlExecutor.invalidateForGrantChange()
            if (reason != "replaced") backgroundScreen.release(reason)
            dispatchControlProjection()
        }
        controlSession.setPauseListener { _, _ ->
            liveSession.pause("control_paused")
            controlExecutor.pauseForGrant()
            dispatchControlProjection()
        }
        val liveCua = LiveCuaClient { nodeHost.currentHostEpoch() }
        liveOrchestrator = LiveOrchestrator(
            session = liveSession,
            control = controlSession,
            cua = liveCua,
            frames = liveFrames,
            safeFrames = liveSafeFrames,
            clock = { SystemClock.elapsedRealtime() },
            transportFactory = { grant, emit ->
                val peer = { AndroidRealtimePeer.create(application) }
                when (grant.destination) {
                    LiveGrant.DESTINATION_GATEWAY -> GatewayTransport(peerFactory = peer, emit = emit)
                    else -> OpenAiRealtimeTransport(peerFactory = peer, emit = emit)
                }
            },
            onUi = { liveUi.value = it },
        )
        scope.launch {
            while (isActive) {
                delay(400)
                runCatching { pumpLiveCapture() }
            }
        }
        val controlQueue = Channel<ControlEnvelope>(capacity = 16)
        nodeHost.controlHandler = object : NodeControlHandler {
            override fun onControlRequest(hostEpoch: String, requestId: String, requestJson: String) {
                val queued = controlQueue.trySend(ControlEnvelope(hostEpoch, requestId, requestJson))
                if (queued.isFailure) {
                    if (nodeHost.currentHostEpoch() == hostEpoch) {
                        NativeHostBridge.onActionResult(
                            hostEpoch,
                            requestId,
                            controlFailureJson(requestId, "CONTROL_BUSY", "phone control queue is full; observe again"),
                            null,
                        )
                    }
                }
            }

            override fun onControlCancel(hostEpoch: String, requestId: String) {
                if (nodeHost.currentHostEpoch() != hostEpoch) return
                controlExecutor.cancelRequest(requestId)
            }

            override fun onControlRevoked(hostEpoch: String) {
                if (nodeHost.currentHostEpoch() != hostEpoch) return
                liveSession.stop("remote_revoke")
                controlSession.revoke("remote_revoke")
                controlExecutor.invalidateForGrantChange()
                dispatchControlProjection()
            }

            override fun onReleaseTask(hostEpoch: String, grantEpoch: Long, taskId: Long) {
                if (nodeHost.currentHostEpoch() != hostEpoch) return
                controlExecutor.releaseTask(taskId, grantEpoch)
            }
        }
        // Bounded serial execution queue; revocation/cancel never waits behind it.
        scope.launch {
            for (envelope in controlQueue) {
                val expected = nodeHost.currentHostEpoch()
                val response: ControlResponse = if (expected == null || expected != envelope.hostEpoch) {
                    ControlResponse(
                        envelope.requestId,
                        controlFailureJson(envelope.requestId, "CONTROL_NOT_GRANTED", "node is not running"),
                    )
                } else {
                    controlExecutor.handleRequest(expected, envelope.requestJson)
                }
                if (nodeHost.currentHostEpoch() == envelope.hostEpoch) {
                    NativeHostBridge.onActionResult(
                        envelope.hostEpoch,
                        response.requestId.ifBlank { envelope.requestId },
                        response.resultJson,
                        response.image,
                    )
                }
            }
        }

        nodeManager = NodeSessionManager { generation ->
            previewRepository.onSessionReset()
            chatController.handleSessionReset(generation)
            appsController.onSessionReset(generation)
            appLogoLoader.reset()
            settingsRepository.onSessionReset()
            val session = nodeManager.current()
            if (session != null) {
                scope.launch {
                    runCatching { settingsRepository.getSettings() }
                    val en = appearance.state.value.locale == "en"
                    VoiceEnsure.autoStart(session.api, settingsRepository.voicePrefs.value, en)
                }
            }
        }
        appLogoLoader = createAppLogoLoader(nodeManager)
        previewRepository = PreviewRepository(application, store, nodeManager)
        chatController = ChatController(nodeManager, store)
        lanDiscovery = LanDiscoveryManager(application)
        settingsRepository = SettingsRepository(nodeManager, store)
        chatController.voicePrefs = { settingsRepository.voicePrefs.value }
        taskRepository = TaskRepository(nodeManager)
        appearance = AppearanceController(store)
        voiceWorker = VoiceWorkerHost(this, scope)
        voiceCall = VoiceCallSession(
            platform = AndroidVoiceCallPlatform(application),
            sendUtterance = { voiceWorker.send(it) },
            chatState = voiceWorker.transcript,
            scope = scope,
            clock = { SystemClock.elapsedRealtime() },
            liveActive = { liveBlocksVoice() },
            sessionAlive = { nodeManager.current() != null },
            chinese = { appearance.state.value.locale != "en" },
        )
        scope.launch {
            var lastActive = false
            var lastMuted = false
            voiceCall.state.collect { snap ->
                if (snap.active && !lastActive) VoiceCallService.start(application)
                else if (!snap.active && lastActive) VoiceCallService.stop(application)
                else if (snap.active && snap.micMuted != lastMuted) VoiceCallService.refresh(application)
                lastActive = snap.active
                lastMuted = snap.micMuted
            }
        }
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
                if (this@AppContainer::voiceCall.isInitialized) voiceCall.stop()
                if (this@AppContainer::voiceWorker.isInitialized) voiceWorker.close()
            }
            }
        }
        // ConnectionController may restore a node immediately and invoke the reset callback.
        connections = ConnectionController(
            store, nodeManager, previewRepository, lanDiscovery,
            { notifications.hasPermission() },
            nodeHost,
            startEmbeddedNode = {
                nodeHost.retainForRetry()
                nodeHost.start()
                Handler(Looper.getMainLooper()).post {
                    NodeHostService.start(application)
                }
            },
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
                if (projection.isActive) {
                    when (projection.backend) {
                        com.xgrass.chat.cua.ControlProjection.BACKEND_SHIZUKU ->
                            shizukuControl.bind(projection.backendEpoch)
                        com.xgrass.chat.cua.ControlProjection.BACKEND_WIRELESS_ADB ->
                            adbControl.bind(projection.backendEpoch)
                        else -> {
                            shizukuControl.unbind()
                            adbControl.unbind()
                        }
                    }
                }
                val epoch = nodeHost.currentHostEpoch() ?: return@collect
                if (projection.hostEpoch == epoch) {
                    nodeHost.pushControlState(epoch, projection.toJson().toString())
                }
            }
        }
        val power = application.getSystemService(Context.POWER_SERVICE) as? PowerManager
        val keyguard = application.getSystemService(Context.KEYGUARD_SERVICE) as? KeyguardManager
        TtsPlayer.watchScreenLock { power?.isInteractive == false || keyguard?.isKeyguardLocked == true }
        val screenOffReceiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context?, intent: Intent?) {
                if (intent?.action == Intent.ACTION_SCREEN_OFF) {
                    TtsPlayer.interrupt()
                    liveSession.stop("screen_off")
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
        if (intent?.getBooleanExtra(VoiceCallService.EXTRA_OPEN_CALL, false) == true &&
            this::voiceCall.isInitialized
        ) {
            voiceCall.showUi()
        }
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
        dispatchControlProjection()
    }

    fun dispatchControlProjection() {
        scope.launch { pushCurrentControlProjection() }
    }

    fun pushCurrentControlProjection() {
        val epoch = nodeHost.currentHostEpoch() ?: return
        val projection = controlSession.state.value
        if (projection.hostEpoch == epoch) {
            nodeHost.pushControlState(epoch, projection.toJson().toString())
        }
    }

    fun connectLiveBackend(backend: String): Boolean = when (backend) {
        ControlProjection.BACKEND_SHIZUKU -> shizukuTransport.connect()
        ControlProjection.BACKEND_WIRELESS_ADB -> adbTransport.attach()
        ControlProjection.BACKEND_ACCESSIBILITY ->
            XgrassAccessibilityService.isConnected() &&
                XgrassAccessibilityService.instance.get()?.accessibilityBound() == true
        else -> false
    }

    fun activateLiveControl(grant: LiveGrant, notificationsOk: Boolean): GrantResult {
        val accessibilityBound = XgrassAccessibilityService.isConnected() &&
            XgrassAccessibilityService.instance.get()?.accessibilityBound() == true
        val backendReady = when (grant.backend) {
            ControlProjection.BACKEND_SHIZUKU -> {
                if (!shizukuTransport.isReady()) shizukuTransport.connect()
                shizukuControl.ready() || shizukuTransport.isReady()
            }
            ControlProjection.BACKEND_WIRELESS_ADB -> {
                if (!adbTransport.isReady()) adbTransport.attach()
                adbControl.ready() || adbTransport.isReady()
            }
            else -> accessibilityBound
        }
        val backendEpoch = when (grant.backend) {
            ControlProjection.BACKEND_SHIZUKU -> shizukuControl.backendEpoch()
            ControlProjection.BACKEND_WIRELESS_ADB -> adbControl.backendEpoch()
            else -> 0L
        }
        val systemWide = grant.targetPackage.trim() == ControlPolicy.ALL_PACKAGES_TOKEN
        return controlSession.grant(
            packages = if (systemWide) {
                listOf(ControlPolicy.ALL_PACKAGES_TOKEN)
            } else {
                listOf(grant.targetPackage)
            },
            durationMs = grant.remainingMs(SystemClock.elapsedRealtime()).coerceAtLeast(1_000L),
            allowScreenshot = grant.permissions.continuousScreen,
            accessibilityBound = accessibilityBound,
            notificationsAvailable = notificationsOk,
            route = grant.route,
            allowLocalOcr = grant.permissions.allowLocalOcr,
            backend = grant.backend,
            owner = ControlProjection.OWNER_LIVE,
            backendReady = backendReady,
            backendEpoch = backendEpoch,
            capabilities = when (grant.backend) {
                ControlProjection.BACKEND_SHIZUKU -> shizukuControl.capabilities()
                ControlProjection.BACKEND_WIRELESS_ADB -> adbControl.capabilities()
                else -> null
            },
            scope = if (systemWide) ControlProjection.SCOPE_SYSTEM else ControlProjection.SCOPE_SELECTED,
        )
    }

    fun startVoiceCall(): String? {
        if (liveBlocksVoice()) return "live_active"
        if (nodeManager.current() == null) return "no_session"
        if (voiceCall.state.value.active) {
            voiceCall.showUi()
            ensureVoicePhoneControl()
            return null
        }
        val started = voiceCall.start()
        if (started != null) return started
        ensureVoicePhoneControl()
        scope.launch {
            runCatching {
                voiceWorker.open(chinese = appearance.state.value.locale != "en")
            }.onSuccess { taskId ->
                voiceCall.setTaskId(taskId)
            }.onFailure {
                voiceCall.fail("task_failed")
                voiceWorker.close()
            }
        }
        return null
    }

    private fun notificationsAllowed(): Boolean =
        notifications.hasPermission() &&
            NotificationManagerCompat.from(application).areNotificationsEnabled()

    fun voiceCallIsActive(): Boolean =
        this::voiceCall.isInitialized && voiceCall.state.value.active

    /**
     * Voice call always uses system-wide, unlimited worker control.
     * Call again after accessibility/notifications become available.
     */
    fun ensureVoicePhoneControl(): GrantResult {
        refreshAccessibilityState()
        val result = grantVoicePhoneControl()
        pushCurrentControlProjection()
        return result
    }

    private fun grantVoicePhoneControl(): GrantResult {
        val current = controlSession.state.value
        val granted = current.state == ControlProjection.STATE_ACTIVE ||
            current.state == ControlProjection.STATE_PAUSED
        if (granted && current.owner == ControlProjection.OWNER_LIVE && liveBlocksVoice()) {
            return GrantResult.Rejected("LIVE_ACTIVE", "实时协助占用了手机控制")
        }
        if (granted &&
            current.unlimited &&
            current.scope == ControlProjection.SCOPE_SYSTEM &&
            current.owner == ControlProjection.OWNER_WORKER
        ) {
            return GrantResult.Granted
        }
        val accessibilityBound = XgrassAccessibilityService.isConnected() &&
            XgrassAccessibilityService.instance.get()?.accessibilityBound() == true
        return controlSession.grant(
            packages = emptyList(),
            durationMs = 0L,
            allowScreenshot = current.allowScreenshot,
            accessibilityBound = accessibilityBound,
            notificationsAvailable = notificationsAllowed(),
            allowLocalOcr = current.allowLocalOcr,
            owner = ControlProjection.OWNER_WORKER,
            scope = ControlProjection.SCOPE_SYSTEM,
            unlimited = true,
        )
    }

    fun stopVoiceCall() {
        if (this::voiceCall.isInitialized) voiceCall.stop()
        if (this::voiceWorker.isInitialized) voiceWorker.close()
    }

    private fun liveBlocksVoice(): Boolean {
        val phase = liveSession.state.value.phase
        return phase == LiveSessionPhase.Connecting ||
            phase == LiveSessionPhase.WaitingForTarget ||
            phase == LiveSessionPhase.Live ||
            phase == LiveSessionPhase.Paused ||
            phase == LiveSessionPhase.Handoff
    }

    fun startLiveTransport(grant: LiveGrant): String? {
        if (this::voiceCall.isInitialized) voiceCall.stop()
        if (this::voiceWorker.isInitialized) voiceWorker.close()
        val config = liveCredentials.connectConfig(grant) ?: return "LIVE_CREDENTIALS_MISSING"
        LiveAssistService.start(
            application,
            grant.liveEpoch,
            useProjection = grant.destination == LiveGrant.DESTINATION_GATEWAY &&
                grant.permissions.continuousScreen,
        )
        liveOrchestrator.startTransport(grant, config)
        return null
    }

    fun stopLive(reason: String = "manual_stop") {
        val epoch = liveSession.state.value.liveEpoch
        liveOrchestrator.stop(reason)
        LiveAssistService.stop(application, epoch)
    }

    private fun pumpLiveCapture() {
        val snap = liveSession.tick()
        if (snap.phase != com.xgrass.chat.live.LiveSessionPhase.Live) return
        val grant = snap.grant ?: return
        if (snap.activity.uploadingFrames != com.xgrass.chat.live.LiveMediaPhase.Active) return
        val projection = controlSession.tick()
        if (!projection.isActive || projection.owner != ControlProjection.OWNER_LIVE) return
        val platform = when (val resolved = controlBackends.resolve(projection)) {
            is BackendResolution.Ready -> resolved.platform
            is BackendResolution.Unavailable -> return
        }
        val identity = platform.foregroundIdentity() ?: return
        val window = platform.readActiveWindow()
        val frame = platform.takeWindowFrame(identity.windowId) ?: return
        liveOrchestrator.offerCapture(
            CaptureCandidate(
                frame = frame,
                identity = identity,
                window = window,
                grantedPackage = grant.targetPackage,
                grantedOrigin = grant.browserOrigin,
                currentOrigin = grant.browserOrigin,
                capturedAtElapsed = SystemClock.elapsedRealtime(),
            ),
        )
    }
}

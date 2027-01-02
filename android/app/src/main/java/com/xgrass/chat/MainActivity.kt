package com.xgrass.chat

import android.content.Intent
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.xgrass.chat.data.AppViewerState
import com.xgrass.chat.ui.ChatScreen
import com.xgrass.chat.ui.LiveAssistScreen
import com.xgrass.chat.ui.VoiceCallScreen
import com.xgrass.chat.ui.ConnectionScreen
import com.xgrass.chat.ui.LocalOpenPreview
import com.xgrass.chat.ui.LocalPresentationPolicy
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.PreviewRequest
import com.xgrass.chat.ui.PreviewScreen
import com.xgrass.chat.ui.SettingsScreen
import com.xgrass.chat.ui.KeyboardBackPolicy
import com.xgrass.chat.ui.dismissKeyboardOnTap
import com.xgrass.chat.ui.XgrassTheme
import com.xgrass.chat.ui.apps.AppViewerScreen
import com.xgrass.chat.ui.apps.AppsLaunchpadScreen
import com.xgrass.chat.ui.apps.LocalAppLogoLoader
import com.xgrass.chat.ui.apps.LocalAppLogoRevs
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import com.xgrass.chat.node.NodeHostService
import com.xgrass.chat.ui.tasks.TaskDetailScreen

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        instance = this
        enableEdgeToEdge()
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        val container = (application as XgrassApplication).container
        container.handleNotificationIntent(intent)
        setContent { XgrassRoot(container, recreated = savedInstanceState != null) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        (application as XgrassApplication).container.handleNotificationIntent(intent)
    }

    override fun onStart() {
        super.onStart()
        val container = (application as XgrassApplication).container
        container.notifications.setAppFocused(true)
        container.refreshAccessibilityState()
        if (container.store.lastConnection()?.source == "embedded" &&
            container.nodeManager.current() == null
        ) {
            NodeHostService.start(this)
        }
    }

    override fun onResume() {
        super.onResume()
        instance = this
        (application as XgrassApplication).container.refreshAccessibilityState()
    }

    override fun onStop() {
        super.onStop()
        (application as XgrassApplication).container.notifications.setAppFocused(false)
    }

    override fun onDestroy() {
        if (instance === this) instance = null
        super.onDestroy()
    }

    companion object {
        @Volatile
        private var instance: MainActivity? = null

        fun current(): MainActivity? = instance
    }
}

@Composable
private fun XgrassRoot(container: AppContainer, recreated: Boolean) {
    val appearance by container.appearance.state.collectAsState()
    val session by container.nodeManager.info.collectAsState()
    val voiceCall by container.voiceCall.state.collectAsState()
    val pendingNotification by container.pendingNotification.collectAsState()
    val appsViewer by container.appsController.viewerState.collectAsState()
    // key -> logo rev from the loaded app list; distinct so list busy/refresh churn does not recompose the root.
    val logoRevsFlow = remember(container) {
        container.appsController.listState
            .map { state -> state.apps.mapNotNull { app -> app.logo?.let { app.key to it } }.toMap() }
            .distinctUntilChanged()
    }
    val logoRevs by logoRevsFlow.collectAsState(initial = emptyMap())

    var connectPanelOpen by remember { mutableStateOf(false) }
    var settingsOpen by remember { mutableStateOf(false) }
    var liveAssistOpen by rememberSaveable { mutableStateOf(false) }
    var drawerOpen by remember { mutableStateOf(false) }
    var taskId by remember { mutableStateOf<Int?>(null) }
    val previewStack = remember { mutableStateOf<List<PreviewRequest>>(emptyList()) }
    val openPreview: (PreviewRequest) -> Unit = remember {
        { request -> previewStack.value = previewStack.value + request }
    }
    val closePreview: () -> Unit = remember {
        { previewStack.value = previewStack.value.dropLast(1) }
    }
    var appsLaunchpadOpen by rememberSaveable { mutableStateOf(false) }
    var appReturnTarget by rememberSaveable { mutableStateOf("chat") }
    var appReturnGeneration by rememberSaveable { mutableStateOf<Long?>(null) }

    val lifecycleOwner = LocalLifecycleOwner.current
    var lifecycleResumed by remember {
        mutableStateOf(lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED))
    }
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_RESUME -> lifecycleResumed = true
                Lifecycle.Event.ON_PAUSE, Lifecycle.Event.ON_STOP -> lifecycleResumed = false
                else -> Unit
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    // Rotation/config rebuild: keep only app key/return target; the controller
    // destroys the old view and requests a fresh ticket (never restores history
    // or capability URLs). Activity recreation is handled the same way.
    val configuration = LocalConfiguration.current
    val configKey = "${configuration.orientation}:${configuration.screenWidthDp}x${configuration.screenHeightDp}"
    var lastConfigKey by rememberSaveable { mutableStateOf(configKey) }
    LaunchedEffect(configKey) {
        if (lastConfigKey != configKey) {
            lastConfigKey = configKey
            container.appsController.onHostRecreated()
        }
    }
    LaunchedEffect(recreated) {
        if (recreated) container.appsController.onHostRecreated()
    }

    val appViewerOpen = appsViewer !is AppViewerState.Closed
    var wasViewerOpen by remember { mutableStateOf(false) }
    LaunchedEffect(appViewerOpen) {
        if (wasViewerOpen && !appViewerOpen) {
            if (appReturnTarget == "launchpad" && session != null &&
                session?.generation == appReturnGeneration
            ) {
                appReturnTarget = "chat"
                appReturnGeneration = null
                appsLaunchpadOpen = true
            }
        }
        wasViewerOpen = appViewerOpen
    }

    LaunchedEffect(session == null) {
        if (session == null) {
            connectPanelOpen = false
            settingsOpen = false
            liveAssistOpen = false
            drawerOpen = false
            taskId = null
            previewStack.value = emptyList()
            appsLaunchpadOpen = false
            appReturnTarget = "chat"
            appReturnGeneration = null
        }
    }
    var lastGeneration by remember { mutableStateOf(session?.generation) }
    LaunchedEffect(session?.generation) {
        val currentGeneration = session?.generation
        if (lastGeneration != currentGeneration) {
            lastGeneration = currentGeneration
            if (currentGeneration == null) {
                connectPanelOpen = false
                settingsOpen = false
                drawerOpen = false
                taskId = null
                previewStack.value = emptyList()
                appsLaunchpadOpen = false
                appReturnTarget = "chat"
                appReturnGeneration = null
            } else if (connectPanelOpen) {
                connectPanelOpen = false
            }
        }
    }

    val appsUiVisible = lifecycleResumed && session != null &&
        !connectPanelOpen && !settingsOpen && !liveAssistOpen && !voiceCall.uiOpen && taskId == null && previewStack.value.isEmpty() &&
        !appsLaunchpadOpen && !drawerOpen
    LaunchedEffect(appsUiVisible) {
        container.appsController.setUiVisible(appsUiVisible)
    }
    val tasksActive = lifecycleResumed && appViewerOpen && !connectPanelOpen && !settingsOpen &&
        taskId == null && previewStack.value.isEmpty() && !appsLaunchpadOpen && !drawerOpen

    XgrassTheme(appearance) {
        val c = LocalXColors.current
        val presentationPolicy by container.settingsRepository.presentationPolicy.collectAsState()
        KeyboardBackPolicy()
        CompositionLocalProvider(
            LocalOpenPreview provides openPreview,
            LocalPresentationPolicy provides presentationPolicy,
            LocalAppLogoLoader provides container.appLogoLoader,
            LocalAppLogoRevs provides logoRevs,
        ) {
        Box(Modifier.fillMaxSize().background(c.bg)) {
            if (session == null) {
                ConnectionScreen(container, onClose = null)
            } else {
                val covered = connectPanelOpen || settingsOpen || liveAssistOpen || voiceCall.uiOpen || taskId != null ||
                    previewStack.value.isNotEmpty() || appsLaunchpadOpen || appViewerOpen
                LaunchedEffect(covered) {
                    if (covered) drawerOpen = false
                }
                ChatScreen(
                    container = container,
                    modifier = if (covered) Modifier.clearAndSetSemantics {} else Modifier,
                    focused = !covered && !drawerOpen,
                    drawerOpen = drawerOpen,
                    drawerSwipeEnabled = !covered,
                    onOpenDrawer = { if (session != null) drawerOpen = true },
                    onCloseDrawer = { drawerOpen = false },
                    onOpenConnection = {
                        drawerOpen = false
                        connectPanelOpen = true
                    },
                    onOpenSettings = {
                        drawerOpen = false
                        settingsOpen = true
                    },
                    onOpenApps = {
                        drawerOpen = false
                        appReturnTarget = "chat"
                        appReturnGeneration = null
                        appsLaunchpadOpen = true
                    },
                    onOpenTask = { id ->
                        drawerOpen = false
                        taskId = id
                    },
                    onOpenPreview = openPreview,
                    onOpenLiveAssist = {
                        drawerOpen = false
                        liveAssistOpen = true
                    },
                    onOpenVoiceCall = {
                        drawerOpen = false
                        container.voiceCall.showUi()
                    },
                )
                if (appsLaunchpadOpen) {
                    FullScreenOverlay {
                        AppsLaunchpadScreen(
                            container = container,
                            onClose = {
                                appsLaunchpadOpen = false
                                appReturnTarget = "chat"
                                appReturnGeneration = null
                            },
                            onOpenApp = { key ->
                                appReturnTarget = "launchpad"
                                appReturnGeneration = session?.generation
                                appsLaunchpadOpen = false
                                container.appsController.openApp(key)
                            },
                        )
                    }
                }
                if (appViewerOpen) {
                    FullScreenOverlay {
                        AppViewerScreen(
                            container = container,
                            state = appsViewer,
                            tasksActive = tasksActive,
                            onOpenTask = { id -> taskId = id },
                            onOpenLibrary = { id ->
                                taskId = null
                                container.appsController.openLibraryForTask(id)
                            },
                            onOpenKnowledge = { artifactId ->
                                container.appsController.openKnowledgeForArtifact(artifactId)
                            },
                            onBack = { container.appsController.closeView() },
                        )
                    }
                }
                if (connectPanelOpen) {
                    FullScreenOverlay {
                        ConnectionScreen(container, onClose = { connectPanelOpen = false })
                    }
                }
                if (settingsOpen) {
                    FullScreenOverlay {
                        SettingsScreen(container, onClose = { settingsOpen = false })
                    }
                }
                if (liveAssistOpen) {
                    FullScreenOverlay {
                        LiveAssistScreen(container, onBack = { liveAssistOpen = false })
                    }
                }
                if (voiceCall.uiOpen) {
                    FullScreenOverlay {
                        VoiceCallScreen(
                            container = container,
                            onBack = { container.voiceCall.hideUi() },
                        )
                    }
                }
                taskId?.let { id ->
                    FullScreenOverlay {
                        TaskDetailScreen(
                            container = container,
                            taskId = id,
                            session = session,
                            onBack = { taskId = null },
                            onOpenPreview = openPreview,
                            onOpenTask = { taskId = it },
                        )
                    }
                }
                previewStack.value.forEachIndexed { index, request ->
                    key(index) {
                        FullScreenOverlay(transparent = request.lightbox) {
                            PreviewScreen(
                                container = container,
                                request = request,
                                session = session,
                                onBack = closePreview,
                            )
                        }
                    }
                }
            }

            pendingNotification?.let { target ->
                val connected = session
                val sameNode = connected != null &&
                    connected.harnessId == target.harnessId &&
                    connected.generation == container.nodeManager.info.value?.generation
                if (sameNode) {
                    LaunchedEffect(target) {
                        container.consumeNotificationTarget()
                        connectPanelOpen = false
                        settingsOpen = false
                        drawerOpen = false
                        taskId = null
                        previewStack.value = emptyList()
                        appsLaunchpadOpen = false
                        appReturnTarget = "chat"
                        appReturnGeneration = null
                        container.appsController.closeView()
                    }
                } else {
                    com.xgrass.chat.ui.components.XDialogShell(
                        title = "通知来自其他节点",
                        onDismiss = { container.consumeNotificationTarget() },
                        actions = {
                            com.xgrass.chat.ui.components.XDialogActionButton(
                                text = "取消",
                                onClick = { container.consumeNotificationTarget() },
                            )
                            com.xgrass.chat.ui.components.XDialogActionButton(
                                text = "去连接",
                                primary = true,
                                onClick = {
                                    container.consumeNotificationTarget()
                                    settingsOpen = false
                                    drawerOpen = false
                                    taskId = null
                                    previewStack.value = emptyList()
                                    appsLaunchpadOpen = false
                                    appReturnTarget = "chat"
                                    appReturnGeneration = null
                                    container.appsController.closeView()
                                    connectPanelOpen = true
                                },
                            )
                        },
                    ) {
                        Text(
                            "当前${if (session == null) "未连接节点" else "连接的是「${session?.label}」"}。" +
                                "通知不能直接批准任何操作；需要先在连接面板验证并连接该节点后才能查看对应对话。",
                            color = c.secondary,
                            style = com.xgrass.chat.ui.XType.body(),
                        )
                    }
                }
            }
            com.xgrass.chat.ui.components.AppToastHost()
        }
        }
    }
}

@Composable
private fun FullScreenOverlay(transparent: Boolean = false, content: @Composable () -> Unit) {
    val background = if (transparent) Modifier else Modifier.background(LocalXColors.current.bg)
    // Keep taps on empty areas of a modal page from hitting the chat behind it.
    Box(Modifier.fillMaxSize().then(background).dismissKeyboardOnTap()) { content() }
}

package com.xgrass.chat

import android.app.Application
import android.content.Intent
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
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

    val pendingNotification = MutableStateFlow<NotificationTarget?>(null)

    init {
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

        chatController.onNotification = { kind, harnessId, eventId ->
            val info = nodeManager.info.value
            if (info != null && info.harnessId == harnessId) {
                notifications.notify(kind, harnessId, eventId, info.label)
            }
        }
        scope.launch {
            nodeManager.info.collect { info ->
                if (info != null && notifications.backgroundEnabled()) {
                    EventForegroundService.start(application)
                } else if (info == null) {
                    EventForegroundService.stop(application)
                }
            }
        }
        // ConnectionController may restore a node immediately and invoke the reset callback.
        connections = ConnectionController(store, nodeManager, previewRepository, lanDiscovery) {
            notifications.hasPermission() && notifications.masterEnabled()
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
        val hasSession = nodeManager.info.value != null
        if (hasSession && notifications.backgroundEnabled()) {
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
}

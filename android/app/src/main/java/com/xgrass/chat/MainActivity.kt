package com.xgrass.chat

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.unit.dp
import com.xgrass.chat.ui.ChatScreen
import com.xgrass.chat.ui.ConnectionScreen
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.PreviewRequest
import com.xgrass.chat.ui.PreviewScreen
import com.xgrass.chat.ui.SettingsScreen
import com.xgrass.chat.ui.XgrassTheme
import com.xgrass.chat.ui.tasks.TaskDetailScreen

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val container = (application as XgrassApplication).container
        container.handleNotificationIntent(intent)
        setContent { XgrassRoot(container) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        (application as XgrassApplication).container.handleNotificationIntent(intent)
    }

    override fun onStart() {
        super.onStart()
        (application as XgrassApplication).container.notifications.setAppFocused(true)
    }

    override fun onStop() {
        super.onStop()
        (application as XgrassApplication).container.notifications.setAppFocused(false)
    }
}

@Composable
private fun XgrassRoot(container: AppContainer) {
    val appearance by container.appearance.state.collectAsState()
    val session by container.nodeManager.info.collectAsState()
    val pendingNotification by container.pendingNotification.collectAsState()

    var connectPanelOpen by remember { mutableStateOf(true) }
    var settingsOpen by remember { mutableStateOf(false) }
    var taskId by remember { mutableStateOf<Int?>(null) }
    var previewRequest by remember { mutableStateOf<PreviewRequest?>(null) }

    LaunchedEffect(session == null) {
        if (session == null) {
            connectPanelOpen = true
            settingsOpen = false
            taskId = null
            previewRequest = null
        }
    }
    LaunchedEffect(session?.generation) {
        settingsOpen = false
        taskId = null
        previewRequest = null
    }

    XgrassTheme(appearance) {
        val c = LocalXColors.current
        Box(Modifier.fillMaxSize().background(c.bg)) {
            if (session == null) {
                ConnectionScreen(container, onClose = null)
            } else {
                val overlaysActive = connectPanelOpen || settingsOpen || taskId != null || previewRequest != null
                ChatScreen(
                    container = container,
                    focused = !overlaysActive,
                    onOpenConnection = { connectPanelOpen = true },
                    onOpenSettings = { settingsOpen = true },
                    onOpenTask = { id -> taskId = id },
                    onOpenPreview = { request -> previewRequest = request },
                )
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
                taskId?.let { id ->
                    FullScreenOverlay {
                        TaskDetailScreen(
                            container = container,
                            taskId = id,
                            session = session,
                            onBack = { taskId = null },
                            onOpenPreview = { request -> previewRequest = request },
                        )
                    }
                }
                previewRequest?.let { request ->
                    FullScreenOverlay {
                        PreviewScreen(
                            container = container,
                            request = request,
                            session = session,
                            onBack = { previewRequest = null },
                        )
                    }
                }
            }

            pendingNotification?.let { target ->
                val sameNode = session?.harnessId == target.harnessId
                if (sameNode) {
                    LaunchedEffect(target) {
                        container.consumeNotificationTarget()
                        connectPanelOpen = false
                        settingsOpen = false
                        taskId = null
                        previewRequest = null
                    }
                } else {
                    AlertDialog(
                        onDismissRequest = { container.consumeNotificationTarget() },
                        title = { Text("通知来自节点「${target.nodeLabel.ifBlank { target.harnessId.takeLast(8) }}」") },
                        text = {
                            Text(
                                "当前${if (session == null) "未连接节点" else "连接的是「${session?.label}」"}。" +
                                    "通知不能直接批准任何操作；需要先在连接面板验证并连接该节点后才能查看对应对话。",
                            )
                        },
                        confirmButton = {
                            Text(
                                "去连接", color = c.blue, fontWeight = FontWeight.Medium,
                                modifier = Modifier.clickable {
                                    container.consumeNotificationTarget()
                                    settingsOpen = false
                                    taskId = null
                                    previewRequest = null
                                    connectPanelOpen = true
                                }.padding(12.dp),
                            )
                        },
                        dismissButton = {
                            Text(
                                "取消", color = c.muted,
                                modifier = Modifier.clickable { container.consumeNotificationTarget() }.padding(12.dp),
                            )
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun FullScreenOverlay(content: @Composable () -> Unit) {
    val c = LocalXColors.current
    Box(Modifier.fillMaxSize().background(c.bg)) { content() }
}

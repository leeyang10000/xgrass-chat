package com.xgrass.chat.ui

import android.Manifest
import android.app.NotificationManager
import android.content.Intent
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.xgrass.chat.AppContainer
import com.xgrass.chat.BuildConfig
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.notify.LocalNotificationManager
import com.xgrass.chat.ui.components.NoticeTone
import com.xgrass.chat.ui.components.XCardRowDivider
import com.xgrass.chat.ui.components.XGroupTitle
import com.xgrass.chat.ui.components.XNoticeBanner
import com.xgrass.chat.ui.components.showAppToast

@Composable
internal fun NotificationsPage(container: AppContainer, onBack: () -> Unit) {
    val context = LocalContext.current
    val manager = container.notifications
    val registration by container.connections.notificationState.collectAsState()
    val account by container.connections.account.collectAsState()
    val system = remember(context) { context.getSystemService(NotificationManager::class.java) }
    fun authorized() = manager.hasPermission() && system?.areNotificationsEnabled() == true
    var hasPermission by remember { mutableStateOf(authorized()) }
    var master by remember { mutableStateOf(manager.masterEnabled()) }
    var background by remember { mutableStateOf(manager.backgroundEnabled()) }
    val permissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        hasPermission = authorized()
        if (!granted) showAppToast(context, "未授予通知权限")
        container.connections.refreshDeviceRegistration()
    }
    LifecycleResumeEffect(manager) {
        hasPermission = authorized()
        onPauseOrDispose { }
    }
    fun openSystemSettings() {
        runCatching {
            context.startActivity(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName))
        }.onFailure { showAppToast(context, "无法打开系统通知设置") }
    }
    SettingsSubScaffold("后台提醒", null, onBack) {
        SettingsPageScroll {
            registration.error?.let { XNoticeBanner(it, tone = NoticeTone.Warn) }
            XNoticeBanner("通知设置保存在本机，登录后同步到 Server 上的本设备偏好。聊天已聚焦时不会弹出通知；同一节点同一事件只提示一次。")
            if (!hasPermission) {
                XNoticeBanner("尚未授予系统通知权限；拒绝权限不会阻塞聊天与连接。", tone = NoticeTone.Warn)
                XButton("请求通知权限", onClick = {
                    if (Build.VERSION.SDK_INT >= 33 && !manager.hasPermission()) {
                        permissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                    } else openSystemSettings()
                })
            }
            SettingsGroup {
                SectionSwitchRow("允许后台提醒", "关闭后不显示任何本地通知", master) { next ->
                    manager.setMasterEnabled(next)
                    master = next
                    container.connections.refreshDeviceRegistration()
                }
            }
            XGroupTitle("三类通知")
            SettingsGroup {
                val events = listOf(
                    Triple("chat_done", "回复完成", "节点回复完成时提示"),
                    Triple("schedule_reminder", "提醒到期", "计划提醒触发时提示"),
                    Triple("approval_ask", "等待审批", "节点等待用户许可或回答时提示"),
                )
                events.forEachIndexed { index, (kind, title, hint) ->
                    if (index > 0) XCardRowDivider(14.dp)
                    SectionSwitchRow(title, hint, registration.preferences.getValue(kind), enabled = master && !registration.busy) { next ->
                        container.connections.setDeviceNotification(kind, next)
                    }
                }
            }
            XGroupTitle("后台连接")
            SettingsGroup {
                SectionSwitchRow("后台保持通知连接", "仅在主动开启且节点已连接时运行前台服务。Android 回收后台进程或强行停止应用后，提醒可能无法送达。", background) { next ->
                    background = next
                    manager.setBackgroundEnabled(next)
                    container.syncForegroundService()
                }
            }
            XGroupTitle("系统与推送通道")
            SettingsGroup {
                SettingsInfoLine("系统通知权限", if (hasPermission) "已授权" else "未授权")
                SettingsInfoLine("推送提供方", registration.provider)
                SettingsInfoLine("Firebase", if (registration.provider == "fcm") "已配置" else "未启用")
                registration.rowId?.let { SettingsInfoLine("设备记录", it.take(14)) }
                SettingsInfoLine("系统通知设置", "", ::openSystemSettings)
            }
            if (account.hasSession) {
                XButton(if (registration.busy) "正在同步…" else "重新登记推送令牌", primary = false, enabled = !registration.busy,
                    onClick = container.connections::refreshDeviceRegistration)
            }
            if (registration.provider == "none") {
                Text("当前仅通过活跃的 SSE 连接和前台服务接收提醒。跨节点通知只打开连接面板，不会自动批准操作。",
                    style = MaterialTheme.typography.bodySmall, color = LocalXColors.current.secondary)
            }
            XButton("清除已送达通知", primary = false, onClick = {
                val channels = setOf(LocalNotificationManager.CHANNEL_DONE, LocalNotificationManager.CHANNEL_REMINDER, LocalNotificationManager.CHANNEL_APPROVAL)
                runCatching {
                    val service = checkNotNull(system)
                    service.activeNotifications.filter { it.notification.channelId in channels }.forEach { service.cancel(it.tag, it.id) }
                }.onSuccess { showAppToast(context, "已清除已送达通知") }.onFailure { showAppToast(context, "清除通知失败") }
            })
        }
    }
}

@Composable
internal fun AboutPage(container: AppContainer, session: SessionInfo?, onBack: () -> Unit) {
    val registration by container.connections.notificationState.collectAsState()
    val c = LocalXColors.current
    val appearance by container.appearance.state.collectAsState()
    SettingsSubScaffold("关于", null, onBack) {
        SettingsPageScroll {
            SettingsGroup {
                Row(Modifier.padding(14.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    BrandMark(48.dp)
                    Column {
                        Text("芽 Xgrass Chat", style = MaterialTheme.typography.titleLarge, color = c.text)
                        Text("原生 Android 客户端 · Android 8.0+", color = c.tertiary, style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
            XGroupTitle("应用")
            SettingsGroup {
                SettingsInfoLine("应用版本", "v${BuildConfig.VERSION_NAME} (${BuildConfig.VERSION_CODE})")
                SettingsInfoLine("应用包名", BuildConfig.APPLICATION_ID)
                SettingsInfoLine("构建类型", if (BuildConfig.DEBUG) "Debug" else "Release")
                SettingsInfoLine("Server 地址", container.connections.effectiveServerUrl())
                SettingsInfoLine("外观", "${appearance.palette.labelZh} · ${themeLabel(appearance.theme)} · ${appearance.fontSize}")
                SettingsInfoLine("推送提供方", registration.provider)
            }
            XGroupTitle("节点")
            SettingsGroup {
                SettingsInfoLine("当前节点", session?.label ?: "未连接")
                SettingsInfoLine("节点 ID", session?.harnessId ?: "—")
                SettingsInfoLine("节点协议版本", session?.let { "v${it.protocolVersion}" } ?: "—")
                SettingsInfoLine("节点模型", session?.let { listOf(it.provider, it.model).filter(String::isNotBlank).joinToString("/") }.orEmpty().ifBlank { "—" })
                SettingsInfoLine("节点权限", session?.permission.orEmpty().ifBlank { "—" })
                SettingsInfoLine("节点工作目录", session?.workdir.orEmpty().ifBlank { "—" })
                SettingsInfoLine("节点应用", "仅手机视图，运行在节点")
            }
            XGroupTitle("说明")
            Column(Modifier.fillMaxWidth().background(c.bgSoft, RoundedCornerShape(16.dp)).padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                AboutNote("工具、浏览器、任务与文件都在远端节点执行，不在手机上运行 Harness、CUA、PTY 或应用运行时。")
                AboutNote("应用中心只保留一个活动应用视图。关闭应用只释放手机视图并撤销该应用会话；停止应用会停止节点上的运行时。")
                AboutNote("已认领账号节点优先局域网，不可达时回退原生中继。中继使用可信 Web Origin，直连、手填和局域网连接不附带中继凭据。")
                AboutNote("系统 WebView 只信任系统 CA。仅会话信任的私有证书无法用于 WebView 的 HTTPS/WSS；请为节点配置系统受信证书。原生聊天不受影响，应用不会跳过证书校验或降级到 HTTP。")
                AboutNote("内置任务的原生详情依赖 AndroidX WebKit 的 WebMessageListener，不可用时只禁用原生详情入口并提示。")
                AboutNote("通知在聊天聚焦时静默，跨节点通知只打开连接面板，不会自动批准操作。")
            }
        }
    }
}

@Composable
private fun AboutNote(text: String) {
    val c = LocalXColors.current
    Row(horizontalArrangement = Arrangement.spacedBy(7.dp)) {
        Box(Modifier.padding(top = 7.dp).size(4.dp).background(c.tertiary, CircleShape))
        Text(text, color = c.secondary, style = MaterialTheme.typography.bodySmall)
    }
}

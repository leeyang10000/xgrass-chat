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
            val c = LocalXColors.current
            registration.error?.let { XNoticeBanner(it, tone = NoticeTone.Warn) }
            Text(
                "通知设置只保存在本机与 Server 设备偏好；聊天已聚焦时不会弹出系统横幅；同一节点同一事件只提示一次。已启用远推的认领节点由远推负责系统横幅，不再用 SSE 补发。",
                color = c.secondary,
                style = MaterialTheme.typography.bodySmall,
            )
            if (!hasPermission) {
                XNoticeBanner("尚未授予系统通知权限；拒绝权限不会阻塞聊天与连接。", tone = NoticeTone.Warn)
                SettingsGroup {
                    SettingsActionRow(
                        title = "系统通知权限",
                        hint = "授权后才能在后台收到回复完成、提醒和审批提示。",
                        action = "请求",
                        onClick = {
                            if (Build.VERSION.SDK_INT >= 33 && !manager.hasPermission()) {
                                permissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                            } else openSystemSettings()
                        },
                    )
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
                    SectionSwitchRow(title, hint, registration.preferences.getValue(kind), enabled = !registration.busy) { next ->
                        container.connections.setDeviceNotification(kind, next)
                    }
                }
            }
            XGroupTitle("系统与推送通道")
            SettingsGroup {
                SettingsInfoLine("系统通知权限", if (hasPermission) "已授权" else "未授权")
                XCardRowDivider(14.dp)
                SettingsInfoLine("推送提供方", registration.provider)
                XCardRowDivider(14.dp)
                SettingsInfoLine("Firebase", if (registration.provider == "fcm") "已配置" else "未配置（降级为 none）")
                XCardRowDivider(14.dp)
                SettingsInfoLine("远程注册令牌", "仅上传 FCM 注册令牌，不展示令牌内容")
                registration.rowId?.let {
                    XCardRowDivider(14.dp)
                    SettingsInfoLine("设备记录", it.take(14))
                }
                XCardRowDivider(14.dp)
                SettingsInfoLine("系统通知设置", "打开", ::openSystemSettings)
            }
            Text(
                "未授权或当前构建未链接 Firebase 时注册 push_provider=none；通知数据仅含 kind、harness_id、event_id，不含聊天内容或密钥。跨节点通知只打开连接面板，绝不自动批准。",
                style = MaterialTheme.typography.bodySmall,
                color = c.tertiary,
            )
            SettingsGroup {
                if (account.hasSession) {
                    SettingsActionRow(
                        title = "推送令牌",
                        hint = "向 Server 重新登记当前设备的推送令牌。",
                        action = if (registration.busy) "同步中…" else "重新登记",
                        enabled = !registration.busy,
                        onClick = container.connections::refreshDeviceRegistration,
                    )
                    XCardRowDivider(14.dp)
                }
                SettingsActionRow(
                    title = "已送达通知",
                    hint = "清除本应用已经显示的回复、提醒和审批通知。",
                    action = "清除",
                    onClick = {
                        val channels = setOf(LocalNotificationManager.CHANNEL_DONE, LocalNotificationManager.CHANNEL_REMINDER, LocalNotificationManager.CHANNEL_APPROVAL)
                        runCatching {
                            val service = checkNotNull(system)
                            service.activeNotifications.filter { it.notification.channelId in channels }.forEach { service.cancel(it.tag, it.id) }
                        }.onSuccess { showAppToast(context, "已清除已送达通知") }.onFailure { showAppToast(context, "清除通知失败") }
                    },
                )
            }
            if (registration.provider == "none") {
                Text("当前未包含 Firebase Messaging，真机远程推送不可用；本地通知需应用在前台/活跃期间由 SSE 触发。",
                    style = MaterialTheme.typography.bodySmall, color = c.secondary)
            }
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
                        Text("Xgrass Chat", style = MaterialTheme.typography.titleLarge, color = c.text)
                        Text("原生 Android 客户端 · Android 8.0+", color = c.tertiary, style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
            XGroupTitle("应用")
            SettingsGroup {
                SettingsInfoLine("应用版本", "v${BuildConfig.VERSION_NAME} (${BuildConfig.VERSION_CODE})")
                XCardRowDivider(14.dp)
                SettingsInfoLine("开源协议", "Apache License 2.0")
                XCardRowDivider(14.dp)
                SettingsInfoLine("应用包名", BuildConfig.APPLICATION_ID)
                XCardRowDivider(14.dp)
                SettingsInfoLine("构建类型", if (BuildConfig.DEBUG) "Debug" else "Release")
                XCardRowDivider(14.dp)
                SettingsInfoLine("Server 地址", container.connections.effectiveServerUrl())
                XCardRowDivider(14.dp)
                SettingsInfoLine("外观", "${themeLabel(appearance.theme)} · ${appearance.fontSize}")
                XCardRowDivider(14.dp)
                SettingsInfoLine("推送提供方", registration.provider)
            }
            XGroupTitle("节点")
            SettingsGroup {
                SettingsInfoLine("当前节点", session?.label ?: "未连接")
                XCardRowDivider(14.dp)
                SettingsInfoLine("节点 ID", session?.harnessId ?: "—")
                XCardRowDivider(14.dp)
                SettingsInfoLine("节点协议版本", session?.let { "v1" } ?: "—")
                XCardRowDivider(14.dp)
                SettingsInfoLine("节点模型", session?.let { listOf(it.provider, it.model).filter(String::isNotBlank).joinToString("/") }.orEmpty().ifBlank { "—" })
                XCardRowDivider(14.dp)
                SettingsInfoLine("节点权限", session?.permission.orEmpty().ifBlank { "—" })
                XCardRowDivider(14.dp)
                SettingsInfoLine("节点工作目录", session?.workdir.orEmpty().ifBlank { "—" })
                XCardRowDivider(14.dp)
                SettingsInfoLine("节点应用", "仅手机视图，运行在节点")
            }
            XGroupTitle("说明")
            SettingsGroup {
                Column(Modifier.fillMaxWidth().padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    AboutNote("工具、浏览器、任务与文件都在远端节点执行，不在手机上运行 Harness、CUA、PTY 或应用运行时。")
                    AboutNote("应用中心只保留一个活动应用视图。关闭应用只释放手机视图并撤销该应用会话；停止应用会停止节点上的运行时。")
                    AboutNote("已认领账号节点优先局域网，不可达时回退原生中继。中继使用可信 Web Origin，直连、手填和局域网连接不附带中继凭据。")
                    AboutNote("应用 WebView 使用与聊天相同的会话证书钉扎；主机不一致或钉扎不匹配会拒绝加载。应用不会跳过主机名校验或降级到 HTTP。")
                    AboutNote("内置任务的原生详情依赖 AndroidX WebKit 的 WebMessageListener，不可用时只禁用原生详情入口并提示。")
                    AboutNote("通知由系统显示，应用前台聚焦时抑制横幅；通知数据只含 kind、harness_id、event_id，不含聊天内容或密钥。跨节点通知只打开连接面板，绝不自动批准。")
                }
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

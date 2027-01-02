package com.xgrass.chat.ui

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.xgrass.chat.AppContainer
import com.xgrass.chat.cua.AppEntry
import com.xgrass.chat.cua.ControlPolicy
import com.xgrass.chat.cua.ControlProjection
import com.xgrass.chat.cua.GrantResult
import com.xgrass.chat.cua.XgrassAccessibilityService
import com.xgrass.chat.live.LiveGrant
import com.xgrass.chat.live.LiveGrantDraft
import com.xgrass.chat.live.LivePermissions
import com.xgrass.chat.live.LivePreflight
import com.xgrass.chat.live.LiveSessionPhase
import com.xgrass.chat.live.LiveTransitionResult
import com.xgrass.chat.node.NodePhase
import com.xgrass.chat.ui.components.NoticeTone
import com.xgrass.chat.ui.components.XGroupCard
import com.xgrass.chat.ui.components.XNoticeBanner
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun LiveAssistScreen(container: AppContainer, onBack: () -> Unit) {
    val c = LocalXColors.current
    val context = LocalContext.current
    val en = LocalAppLocale.current == "en"
    fun L(zh: String, enText: String) = if (en) enText else zh
    val scope = rememberCoroutineScope()
    val nodeState by container.nodeHost.state.collectAsStateWithLifecycle()
    val live by container.liveSession.state.collectAsStateWithLifecycle()
    val ui by container.liveUi.collectAsStateWithLifecycle()
    val session by container.nodeManager.info.collectAsStateWithLifecycle()
    var destination by rememberSaveable { mutableStateOf(LiveGrant.DESTINATION_OPENAI_DIRECT) }
    var backend by rememberSaveable { mutableStateOf(ControlProjection.BACKEND_ACCESSIBILITY) }
    var durationMs by rememberSaveable { mutableStateOf(LiveGrant.DEFAULT_DURATION_MS) }
    var writeMode by rememberSaveable { mutableStateOf(true) }
    var selectedPackage by rememberSaveable { mutableStateOf(ControlPolicy.ALL_PACKAGES_TOKEN) }
    var openaiKey by remember { mutableStateOf(container.liveCredentials.openaiKey()) }
    var gatewayUrl by remember { mutableStateOf(container.liveCredentials.gatewayUrl()) }
    var gatewayToken by remember { mutableStateOf(container.liveCredentials.gatewayToken()) }
    var apps by remember { mutableStateOf<List<AppEntry>>(emptyList()) }
    var error by remember { mutableStateOf<String?>(null) }
    var notice by remember { mutableStateOf<String?>(null) }
    var micGranted by remember {
        mutableStateOf(
            ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) ==
                PackageManager.PERMISSION_GRANTED,
        )
    }
    val micLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        micGranted = it
        if (!it) error = L("未授予麦克风权限，无法开始实时协助。", "Microphone permission is required.")
    }
    val notificationLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (!granted) error = L("未授予通知权限，无法开始实时协助。", "Notification permission is required.")
    }

    LaunchedEffect(Unit) {
        apps = withContext(Dispatchers.IO) { queryEligibleApps(context) }
        if (selectedPackage.isBlank()) {
            selectedPackage = ControlPolicy.ALL_PACKAGES_TOKEN
        }
    }

    val running = live.phase == LiveSessionPhase.Live ||
        live.phase == LiveSessionPhase.Connecting ||
        live.phase == LiveSessionPhase.Paused ||
        live.phase == LiveSessionPhase.Handoff ||
        live.phase == LiveSessionPhase.WaitingForTarget
    val embedded = session?.source == "embedded" && nodeState.phase == NodePhase.RUNNING

    NodeScreenScaffold(L("实时协助", "Live assist"), onBack) {
        XNoticeBanner(
            L(
                "画面、麦克风和控制只在你点开始后发送给所选服务。AI 不会提交、登录、支付或处理验证码；完成后请你在原页面自行提交。",
                "Screen, microphone and control are sent only after you start. The assistant will not submit, sign in, pay or solve captchas. You submit on the original page.",
            ),
            tone = NoticeTone.Info,
        )
        if (!embedded) {
            XNoticeBanner(
                L("请先在本机节点启动并连接。远程聊天不会自动共享本机屏幕。", "Start and connect the on-device node first. Remote chats never share this phone."),
                tone = NoticeTone.Warn,
            )
        }
        error?.let { XNoticeBanner(it, tone = NoticeTone.Danger) }
        notice?.let { XNoticeBanner(it, tone = NoticeTone.Info) }

        if (running) {
            XGroupCard {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(statusLabel(ui.status, live.phase, en), color = c.text, fontWeight = FontWeight.SemiBold)
                    Text(
                        L("目标 ${ui.targetPackage ?: "—"} · ${backendLabel(ui.backend, en)} · 剩余 ${formatLiveRemaining(ui.remainingMs)}",
                            "Target ${ui.targetPackage ?: "—"} · ${backendLabel(ui.backend, en)} · ${formatLiveRemaining(ui.remainingMs)} left"),
                        color = c.secondary, fontSize = 13.sp,
                    )
                    Text(
                        L(
                            "麦克风 ${if (ui.microphoneSending) "正在发送" else "未发送"} · 画面 ${if (ui.framesSending) "正在发送" else "未发送"} · ${if (ui.writeMode) "允许代填" else "仅看和听"}",
                            "Mic ${if (ui.microphoneSending) "sending" else "off"} · frames ${if (ui.framesSending) "sending" else "off"} · ${if (ui.writeMode) "fill allowed" else "watch only"}",
                        ),
                        color = c.muted, fontSize = 12.sp,
                    )
                    ui.question?.let { Text(it, color = c.text, fontSize = 14.sp) }
                    ui.summary?.let { Text(it, color = c.text, fontSize = 14.sp) }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                        if (live.phase == LiveSessionPhase.Paused) {
                            XButton(L("恢复", "Resume"), onClick = { container.liveOrchestrator.resume() }, modifier = Modifier.weight(1f))
                        } else {
                            XButton(L("暂停", "Pause"), onClick = { container.liveOrchestrator.pause() }, modifier = Modifier.weight(1f), primary = false)
                        }
                        XButton(L("结束协助", "End assist"), onClick = { container.stopLive("manual_stop") }, modifier = Modifier.weight(1f), danger = true, primary = false)
                    }
                }
            }
            return@NodeScreenScaffold
        }

        XGroupCard {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(L("发送到", "Destination"), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = c.text)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                    XButton(L("OpenAI 直连", "OpenAI direct"), onClick = { destination = LiveGrant.DESTINATION_OPENAI_DIRECT }, primary = destination == LiveGrant.DESTINATION_OPENAI_DIRECT, modifier = Modifier.weight(1f))
                    XButton(L("自建网关", "Gateway"), onClick = { destination = LiveGrant.DESTINATION_GATEWAY }, primary = destination == LiveGrant.DESTINATION_GATEWAY, modifier = Modifier.weight(1f))
                }
                if (destination == LiveGrant.DESTINATION_OPENAI_DIRECT) {
                    Text(L("使用你自己的 OpenAI 密钥换短期凭据，不会登录 Xgrass Server。", "Uses your own OpenAI key for a short-lived credential. Xgrass Server login is not required."), color = c.muted, fontSize = 12.sp)
                    XTextField(openaiKey, { openaiKey = it }, placeholder = L("sk-… 密钥", "sk-… key"), password = true)
                } else {
                    Text(L("网关会解密媒体；不要把它宣传为端到端加密。", "The gateway decrypts media. Do not describe this as end-to-end encryption."), color = c.muted, fontSize = 12.sp)
                    XTextField(gatewayUrl, { gatewayUrl = it }, placeholder = "https://live.example.com")
                    XTextField(gatewayToken, { gatewayToken = it }, placeholder = L("网关令牌", "Gateway token"), password = true)
                }
            }
        }

        XGroupCard {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(L("目标应用", "Target app"), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = c.text)
                Text(L("系统控制默认覆盖全部可操作应用。也可改选单个应用。", "System control covers every eligible app by default. You can still pick a single app."), color = c.muted, fontSize = 12.sp)
                XButton(
                    L("系统控制 · 全部应用", "System control · all apps"),
                    onClick = { selectedPackage = ControlPolicy.ALL_PACKAGES_TOKEN },
                    primary = selectedPackage == ControlPolicy.ALL_PACKAGES_TOKEN,
                    modifier = Modifier.fillMaxWidth().semantics { contentDescription = ControlPolicy.ALL_PACKAGES_TOKEN },
                )
                apps.take(12).forEach { app ->
                    XButton(
                        app.label,
                        onClick = { selectedPackage = app.packageName },
                        primary = selectedPackage == app.packageName,
                        modifier = Modifier.fillMaxWidth().semantics { contentDescription = app.packageName },
                    )
                }
                if (apps.isEmpty() && selectedPackage != ControlPolicy.ALL_PACKAGES_TOKEN) {
                    Text(L("没有可共享的应用。", "No eligible apps."), color = c.muted, fontSize = 12.sp)
                }
            }
        }

        XGroupCard {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(L("执行方式", "Control backend"), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = c.text)
                Text(L("三种方式互相独立，不会在失败时自动换用另一种。", "The three backends are independent and never fall back to each other."), color = c.muted, fontSize = 12.sp)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                    XButton(L("无障碍", "Accessibility"), onClick = { backend = ControlProjection.BACKEND_ACCESSIBILITY }, primary = backend == ControlProjection.BACKEND_ACCESSIBILITY, modifier = Modifier.weight(1f))
                    XButton("Shizuku", onClick = { backend = ControlProjection.BACKEND_SHIZUKU }, primary = backend == ControlProjection.BACKEND_SHIZUKU, modifier = Modifier.weight(1f))
                    XButton(L("无线 ADB", "Wireless ADB"), onClick = { backend = ControlProjection.BACKEND_WIRELESS_ADB }, primary = backend == ControlProjection.BACKEND_WIRELESS_ADB, modifier = Modifier.weight(1f))
                }
                if (backend == ControlProjection.BACKEND_ACCESSIBILITY) {
                    XButton(L("打开无障碍设置", "Open accessibility settings"), onClick = {
                        runCatching { context.startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
                    }, primary = false)
                } else {
                    Text(L("请在手机控制页完成 Shizuku 授权或本机无线调试配对。", "Finish Shizuku authorization or local wireless debugging pairing on the Phone control page."), color = c.muted, fontSize = 12.sp)
                }
            }
        }

        XGroupCard {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(L("时长与权限", "Duration and permissions"), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = c.text)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                    listOf(LiveGrant.ALLOWED_5_MIN_MS to "5", LiveGrant.ALLOWED_10_MIN_MS to "10", LiveGrant.ALLOWED_30_MIN_MS to "30").forEach { (ms, label) ->
                        XButton("${label}m", onClick = { durationMs = ms }, primary = durationMs == ms, modifier = Modifier.weight(1f))
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                    XButton(L("仅看和听", "Watch and listen"), onClick = { writeMode = false }, primary = !writeMode, modifier = Modifier.weight(1f))
                    XButton(L("允许代填", "Allow filling"), onClick = { writeMode = true }, primary = writeMode, modifier = Modifier.weight(1f))
                }
                Text(
                    L(
                        "将发送：麦克风音频、变化后的画面、脱敏控件角色/标签，以及所选服务的用量。本地清理不等于供应商删除。模型、流量和网关可能收费。",
                        "This sends microphone audio, changed frames, redacted control roles/labels, and usage to the chosen service. Local cleanup does not delete vendor copies. Models, traffic and the gateway may be billed.",
                    ),
                    color = c.muted, fontSize = 12.sp,
                )
            }
        }

        XButton(
            L("开始实时协助", "Start live assist"),
            onClick = {
                error = null
                notice = null
                if (!embedded) {
                    error = L("本机节点未运行。", "The on-device node is not running.")
                    return@XButton
                }
                if (Build.VERSION.SDK_INT >= 33 &&
                    ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
                ) {
                    notificationLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                    return@XButton
                }
                if (!micGranted) {
                    micLauncher.launch(Manifest.permission.RECORD_AUDIO)
                    return@XButton
                }
                if (destination == LiveGrant.DESTINATION_OPENAI_DIRECT) container.liveCredentials.setOpenaiKey(openaiKey)
                else {
                    container.liveCredentials.setGatewayUrl(gatewayUrl)
                    container.liveCredentials.setGatewayToken(gatewayToken)
                }
                if (!container.liveCredentials.configured(destination)) {
                    error = L("请先填写所选服务的凭据。", "Enter credentials for the selected destination.")
                    return@XButton
                }
                scope.launch {
                    container.liveSession.beginCheck()
                    val backendOk = withContext(Dispatchers.IO) { container.connectLiveBackend(backend) }
                    val accessibilityBound = XgrassAccessibilityService.isConnected() &&
                        XgrassAccessibilityService.instance.get()?.accessibilityBound() == true
                    val preflight = LivePreflight(
                        ok = backendOk && micGranted,
                        checks = mapOf(
                            "node" to embedded,
                            "backend" to backendOk,
                            "microphone" to micGranted,
                            "accessibility" to accessibilityBound,
                        ),
                        reasons = buildList {
                            if (!embedded) add("node_not_running")
                            if (!backendOk) add("backend_unavailable")
                            if (!micGranted) add("microphone_denied")
                        },
                    )
                    container.liveSession.updatePreflight(preflight)
                    if (!preflight.ok) {
                        container.liveSession.failPreflight(preflight.reasons.firstOrNull() ?: "preflight_failed")
                        error = L("自检未通过：${preflight.reasons.joinToString()}", "Preflight failed: ${preflight.reasons.joinToString()}")
                        return@launch
                    }
                    val draft = LiveGrantDraft(
                        targetPackage = selectedPackage,
                        backend = backend,
                        destination = destination,
                        model = if (destination == LiveGrant.DESTINATION_GATEWAY) {
                            container.liveCredentials.gatewayModel()
                        } else {
                            container.liveCredentials.openaiModel()
                        },
                        durationMs = durationMs,
                        permissions = if (writeMode) LivePermissions.READ_WRITE else LivePermissions.READ_ONLY,
                    )
                    when (val consent = container.liveSession.prepareConsent(draft)) {
                        is LiveTransitionResult.Rejected -> {
                            error = consent.message
                            return@launch
                        }
                        is LiveTransitionResult.Ok -> Unit
                    }
                    when (val approved = container.liveSession.approveConsent()) {
                        is LiveTransitionResult.Rejected -> {
                            error = approved.message
                            return@launch
                        }
                        is LiveTransitionResult.Ok -> {
                            val grant = approved.state.grant ?: return@launch
                            when (val granted = container.activateLiveControl(grant, notificationsOk = true)) {
                                GrantResult.Granted -> {
                                    val startError = container.startLiveTransport(grant)
                                    if (startError != null) {
                                        container.stopLive(startError)
                                        error = L("无法连接实时服务。", "Could not connect the live service.")
                                    } else {
                                        notice = L("已开始。切回目标应用后即可说话。", "Started. Switch back to the target app and speak.")
                                    }
                                }
                                is GrantResult.Rejected -> {
                                    container.stopLive(granted.code)
                                    error = granted.message
                                }
                            }
                        }
                    }
                }
            },
            modifier = Modifier.fillMaxWidth(),
            enabled = embedded && !running,
        )
    }
}

private fun statusLabel(status: String, phase: LiveSessionPhase, en: Boolean): String = when {
    phase == LiveSessionPhase.Paused -> if (en) "Paused" else "已暂停"
    phase == LiveSessionPhase.Handoff -> if (en) "Please take over" else "请你接管"
    status == "listening" -> if (en) "Listening" else "正在听"
    status == "watching" -> if (en) "Watching" else "正在看"
    status == "filling" -> if (en) "Filling" else "正在填写"
    status == "ask" -> if (en) "Waiting for you" else "等你回答"
    status == "speaking" -> if (en) "Speaking" else "正在播报"
    status == "thinking" -> if (en) "Thinking" else "正在思考"
    else -> if (en) phase.name else phase.name
}

private fun backendLabel(backend: String?, en: Boolean): String = when (backend) {
    ControlProjection.BACKEND_SHIZUKU -> "Shizuku"
    ControlProjection.BACKEND_WIRELESS_ADB -> if (en) "Wireless ADB" else "无线 ADB"
    else -> if (en) "Accessibility" else "无障碍"
}

private fun formatLiveRemaining(ms: Long?): String {
    val total = ((ms ?: 0L) / 1000L).coerceAtLeast(0L)
    return "%d:%02d".format(total / 60, total % 60)
}

private fun queryEligibleApps(context: android.content.Context): List<AppEntry> {
    val intent = Intent(android.content.Intent.ACTION_MAIN).addCategory(android.content.Intent.CATEGORY_LAUNCHER)
    val pm = context.packageManager
    val resolved = runCatching {
        if (Build.VERSION.SDK_INT >= 33) {
            pm.queryIntentActivities(intent, PackageManager.ResolveInfoFlags.of(0))
        } else {
            @Suppress("DEPRECATION")
            pm.queryIntentActivities(intent, 0)
        }
    }.getOrDefault(emptyList())
    return resolved.mapNotNull { info ->
        val pkg = info.activityInfo?.packageName ?: return@mapNotNull null
        if (!ControlPolicy.isEligiblePackage(pkg)) return@mapNotNull null
        val label = runCatching { info.loadLabel(pm)?.toString() }.getOrNull().orEmpty().ifBlank { pkg }
        AppEntry(pkg, label)
    }.distinctBy { it.packageName }.sortedBy { it.label.lowercase() }
}

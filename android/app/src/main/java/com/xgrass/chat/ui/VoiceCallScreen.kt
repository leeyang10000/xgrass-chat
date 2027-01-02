package com.xgrass.chat.ui

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.SystemClock
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CallEnd
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Mic
import androidx.compose.material.icons.outlined.MicOff
import androidx.compose.material.icons.outlined.VolumeOff
import androidx.compose.material.icons.outlined.VolumeUp
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.xgrass.chat.AppContainer
import com.xgrass.chat.cua.ControlProjection
import com.xgrass.chat.cua.XgrassAccessibilityService
import com.xgrass.chat.ui.components.NoticeTone
import com.xgrass.chat.ui.components.XNoticeBanner
import com.xgrass.chat.voice.VoiceCallPhase
import com.xgrass.chat.voice.VoiceCallTurn
import com.xgrass.chat.voice.VoiceCallTurns
import kotlinx.coroutines.delay

@Composable
fun VoiceCallScreen(
    container: AppContainer,
    onBack: () -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    fun L(zh: String, enText: String) = if (en) enText else zh
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val call by container.voiceCall.state.collectAsStateWithLifecycle()
    val control by container.controlSession.state.collectAsStateWithLifecycle()
    val transcript by container.voiceWorker.transcript.collectAsStateWithLifecycle()
    val turns = remember(transcript.entries, call.userCaption) {
        VoiceCallTurns.from(transcript.entries, call.userCaption)
    }
    val listState = rememberLazyListState()
    var error by remember { mutableStateOf<String?>(null) }
    var elapsed by remember { mutableLongStateOf(0L) }
    var permissionEpoch by remember { mutableIntStateOf(0) }
    var micGranted by remember {
        mutableStateOf(
            ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) ==
                PackageManager.PERMISSION_GRANTED,
        )
    }
    val micLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        micGranted = it
        if (it) permissionEpoch++
        else error = L("未授予麦克风权限，无法开始语音通话。", "Microphone permission is required.")
    }
    val notificationLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) permissionEpoch++
        else error = L("未授予通知权限，无法在后台保持通话。", "Notification permission is required.")
    }

    fun startCall() {
        error = null
        if (Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            notificationLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
            return
        }
        if (!micGranted) {
            micLauncher.launch(Manifest.permission.RECORD_AUDIO)
            return
        }
        error = when (container.startVoiceCall()) {
            null -> null
            "live_active" -> L("请先结束实时协助。", "End live assist first.")
            "no_session" -> L("请先连接节点。", "Connect a node first.")
            "asr_unavailable" -> L("当前设备的语音识别不可用。", "Speech recognition is unavailable.")
            else -> L("无法开始语音通话。", "Unable to start the voice call.")
        }
    }

    BackHandler(onBack = onBack)
    LaunchedEffect(permissionEpoch) {
        if (!call.active) startCall()
    }
    LaunchedEffect(call.active, control.accessibilityBound) {
        if (call.active) container.ensureVoicePhoneControl()
    }
    DisposableEffect(lifecycleOwner, call.active) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME && call.active) {
                container.ensureVoicePhoneControl()
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }
    LaunchedEffect(turns.size, turns.lastOrNull()?.text) {
        if (turns.isNotEmpty()) {
            runCatching { listState.animateScrollToItem(turns.lastIndex) }
        }
    }
    LaunchedEffect(call.active, call.startedAtElapsed) {
        if (!call.active) {
            elapsed = 0L
            return@LaunchedEffect
        }
        while (true) {
            elapsed = (SystemClock.elapsedRealtime() - call.startedAtElapsed).coerceAtLeast(0L)
            delay(1_000)
        }
    }

    Column(
        Modifier
            .fillMaxSize()
            .background(c.bg)
            .statusBarsPadding()
            .navigationBarsPadding()
            .safeDrawingPadding()
            .padding(horizontal = 16.dp),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .heightIn(min = 56.dp)
                .padding(vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            CallIconButton(
                icon = Icons.Outlined.Close,
                label = L("最小化", "Minimize"),
                onClick = onBack,
                fill = c.surfaceStrong,
                tint = c.text,
            )
            Spacer(Modifier.weight(1f))
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Text(L("语音通话", "Voice call"), color = c.text, fontWeight = FontWeight.SemiBold, fontSize = 16.sp)
                call.taskId?.let { id ->
                    Text(
                        L("Worker 任务 #$id", "Worker task #$id"),
                        color = c.secondary,
                        fontSize = 12.sp,
                    )
                }
            }
            Spacer(Modifier.weight(1f))
            Box(Modifier.size(48.dp))
        }

        error?.let { XNoticeBanner(it, tone = NoticeTone.Danger) }
        call.error?.let { code ->
            XNoticeBanner(
                when (code) {
                    "mic_denied" -> L("麦克风权限被拒绝。", "Microphone permission denied.")
                    "asr_unavailable" -> L("语音识别不可用。", "Speech recognition unavailable.")
                    "no_session" -> L("节点已断开。", "The node disconnected.")
                    "task_failed" -> L("无法创建 worker 任务。", "Could not create the worker task.")
                    else -> code
                },
                tone = NoticeTone.Danger,
            )
        }

        val granted = control.state == ControlProjection.STATE_ACTIVE ||
            control.state == ControlProjection.STATE_PAUSED
        val accessibilityOn = control.accessibilityBound || XgrassAccessibilityService.isConnected()
        val notificationsOn = container.notifications.hasPermission() &&
            NotificationManagerCompat.from(context).areNotificationsEnabled()
        if (granted) {
            XNoticeBanner(
                L(
                    "手机控制已授权 · ${control.remainingPhrase(en = false)}",
                    "Phone control granted · ${control.remainingPhrase(en = true)}",
                ),
                tone = NoticeTone.Info,
            )
        } else {
            XNoticeBanner(
                when {
                    !accessibilityOn -> L(
                        "语音通话默认开启不限时手机控制。请先打开 Xgrass 无障碍服务。",
                        "Voice calls grant unlimited phone control. Enable the Xgrass accessibility service first.",
                    )
                    !notificationsOn -> L(
                        "语音通话默认开启不限时手机控制。请允许通知后才能开始控制。",
                        "Voice calls grant unlimited phone control. Allow notifications to start control.",
                    )
                    else -> L(
                        "手机控制尚未开启，返回通话后会自动重试。",
                        "Phone control is not active yet. It retries when you return to the call.",
                    )
                },
                tone = NoticeTone.Warn,
            )
            val grantAction = Modifier
                .fillMaxWidth()
                .padding(top = 8.dp)
            if (!accessibilityOn) {
                XButton(
                    L("开启无障碍", "Enable accessibility"),
                    onClick = {
                        runCatching {
                            context.startActivity(
                                Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)
                                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                            )
                        }
                    },
                    modifier = grantAction,
                )
            } else if (!notificationsOn) {
                XButton(
                    L("开启通知", "Enable notifications"),
                    onClick = {
                        runCatching {
                            context.startActivity(
                                Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                                    .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
                                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                            )
                        }
                    },
                    modifier = grantAction,
                )
            } else {
                XButton(
                    L("重试开启手机控制", "Retry phone control"),
                    onClick = { container.ensureVoicePhoneControl() },
                    modifier = grantAction,
                )
            }
        }

        Column(
            Modifier
                .weight(1f)
                .fillMaxWidth()
                .padding(top = 12.dp),
        ) {
            Text(
                phaseLabel(call.phase, en),
                color = c.text,
                fontWeight = FontWeight.SemiBold,
                fontSize = 16.sp,
                textAlign = TextAlign.Center,
                modifier = Modifier.fillMaxWidth(),
            )
            if (call.active) {
                Text(
                    formatCallRemaining(elapsed),
                    color = c.secondary,
                    fontSize = 13.sp,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
                )
            }
            if (call.active && call.taskId == null && call.error == null) {
                Text(
                    L("正在创建 worker 任务…", "Starting the worker task…"),
                    color = c.secondary,
                    fontSize = 13.sp,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                )
            }
            if (turns.isEmpty() && call.active && call.taskId != null) {
                Text(
                    L("说一句指令开始。每一轮对话都会显示在这里。", "Say a command to start. Every turn stays on this screen."),
                    color = c.secondary,
                    fontSize = 14.sp,
                    textAlign = TextAlign.Center,
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(top = 24.dp),
                )
            }
            LazyColumn(
                state = listState,
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .padding(top = 12.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                items(turns, key = { it.id }) { turn ->
                    VoiceCallBubble(turn, en)
                }
            }
        }

        if (!call.active) {
            XButton(
                L("开始通话", "Start call"),
                onClick = { startCall() },
                modifier = Modifier.fillMaxWidth().padding(bottom = 24.dp),
            )
        } else {
            Row(
                Modifier
                    .fillMaxWidth()
                    .padding(bottom = 28.dp),
                horizontalArrangement = Arrangement.SpaceEvenly,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                CallRoundButton(
                    icon = if (call.micMuted) Icons.Outlined.MicOff else Icons.Outlined.Mic,
                    label = if (call.micMuted) L("取消静音", "Unmute") else L("静音", "Mute"),
                    selected = call.micMuted,
                    onClick = { container.voiceCall.setMicMuted(!call.micMuted) },
                )
                CallRoundButton(
                    icon = if (call.speakerOn) Icons.Outlined.VolumeUp else Icons.Outlined.VolumeOff,
                    label = if (call.speakerOn) L("扬声器", "Speaker") else L("听筒", "Earpiece"),
                    selected = call.speakerOn,
                    onClick = { container.voiceCall.setSpeakerOn(!call.speakerOn) },
                )
                CallRoundButton(
                    icon = Icons.Outlined.CallEnd,
                    label = L("挂断", "Hang up"),
                    selected = true,
                    danger = true,
                    onClick = { container.stopVoiceCall() },
                )
            }
        }
    }
}

@Composable
private fun VoiceCallBubble(turn: VoiceCallTurn, en: Boolean) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(UiRadius.md)
    val label = when {
        turn.fromUser && turn.pending -> if (en) "Hearing you" else "正在听你说"
        turn.fromUser -> if (en) "You" else "你"
        else -> "Worker"
    }
    Row(
        Modifier.fillMaxWidth(),
        horizontalArrangement = if (turn.fromUser) Arrangement.End else Arrangement.Start,
    ) {
        Column(
            Modifier.widthIn(max = 300.dp),
            horizontalAlignment = if (turn.fromUser) Alignment.End else Alignment.Start,
        ) {
            Text(
                label,
                color = c.caption,
                fontSize = 11.sp,
                modifier = Modifier.padding(bottom = 4.dp),
            )
            Text(
                turn.text,
                color = if (turn.fromUser) c.userBubbleForeground else c.text,
                fontSize = 15.sp,
                lineHeight = 22.sp,
                modifier = Modifier
                    .background(if (turn.fromUser) c.userBubble.copy(alpha = if (turn.pending) 0.72f else 1f) else c.surface, shape)
                    .then(
                        if (turn.fromUser) Modifier
                        else Modifier.border(UiRadius.hairline, c.border, shape),
                    )
                    .padding(horizontal = 12.dp, vertical = 8.dp)
                    .semantics { contentDescription = "$label: ${turn.text}" },
            )
        }
    }
}

@Composable
private fun CallRoundButton(
    icon: ImageVector,
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
    danger: Boolean = false,
) {
    val c = LocalXColors.current
    val fill = when {
        danger -> c.red
        selected -> c.primary
        else -> c.surfaceStrong
    }
    val tint = when {
        danger -> c.onDanger
        selected -> c.primaryForeground
        else -> c.text
    }
    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Box(
            Modifier
                .size(64.dp)
                .clip(CircleShape)
                .background(fill)
                .clickable(role = Role.Button, onClick = onClick)
                .semantics { contentDescription = label },
            contentAlignment = Alignment.Center,
        ) {
            Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(26.dp))
        }
        Text(label, color = c.secondary, fontSize = 12.sp)
    }
}

@Composable
private fun CallIconButton(
    icon: ImageVector,
    label: String,
    onClick: () -> Unit,
    fill: androidx.compose.ui.graphics.Color,
    tint: androidx.compose.ui.graphics.Color,
) {
    Box(
        Modifier
            .size(48.dp)
            .clip(CircleShape)
            .background(fill)
            .clickable(role = Role.Button, onClick = onClick)
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(20.dp))
    }
}

private fun phaseLabel(phase: VoiceCallPhase, en: Boolean): String = when (phase) {
    VoiceCallPhase.Idle -> if (en) "Ready" else "准备通话"
    VoiceCallPhase.Connecting -> if (en) "Connecting" else "正在接通"
    VoiceCallPhase.Listening -> if (en) "Listening" else "正在听"
    VoiceCallPhase.Hearing -> if (en) "Hearing you" else "正在听你说"
    VoiceCallPhase.Waiting -> if (en) "Working" else "正在处理"
    VoiceCallPhase.Speaking -> if (en) "Speaking" else "正在播报"
    VoiceCallPhase.Muted -> if (en) "Muted" else "已静音"
    VoiceCallPhase.Error -> if (en) "Call error" else "通话出错"
}

private fun formatCallRemaining(ms: Long?): String {
    val total = ((ms ?: 0L) / 1000L).coerceAtLeast(0L)
    return "%d:%02d".format(total / 60, total % 60)
}

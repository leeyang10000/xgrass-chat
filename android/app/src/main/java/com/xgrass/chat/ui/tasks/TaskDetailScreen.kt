@file:OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)

package com.xgrass.chat.ui.tasks

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.layout.LazyLayoutCacheWindow
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ArrowDownward
import androidx.compose.material.icons.outlined.StopCircle
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.data.TaskPreviewPayload
import com.xgrass.chat.domain.CitationSheetRequest
import com.xgrass.chat.ui.DividerLine
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalOpenPreview
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.PreviewRequest
import com.xgrass.chat.ui.TopBar
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.components.ChatSurface
import com.xgrass.chat.ui.components.ChatViewport
import com.xgrass.chat.ui.components.chatSurface
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.XButton
import com.xgrass.chat.ui.XType
import com.xgrass.chat.ui.components.ChatCodeBlockState
import com.xgrass.chat.ui.components.ChatComposer
import com.xgrass.chat.ui.components.ChatTimeline
import com.xgrass.chat.ui.components.CitationBottomSheet
import com.xgrass.chat.ui.components.EmptyChatState
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.LoadingChatState
import com.xgrass.chat.ui.components.LocalChatCodeBlockState
import com.xgrass.chat.ui.components.QuestionCardView
import com.xgrass.chat.ui.components.XInlineIconButton
import com.xgrass.chat.ui.components.rememberChatFollowController
import com.xgrass.chat.ui.components.taskStatusLabel

@Composable
fun TaskDetailScreen(
    container: AppContainer,
    taskId: Int,
    session: SessionInfo?,
    onBack: () -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
    onOpenTask: (Int) -> Unit = {},
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    BackHandler { onBack() }
    val controller = remember(taskId, session?.generation) { TaskDetailController(container, taskId) }
    DisposableEffect(controller) {
        controller.start()
        onDispose { controller.close() }
    }
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner, controller) {
        var paused = false
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_PAUSE) paused = true
            if (event == Lifecycle.Event.ON_RESUME && paused) {
                paused = false
                controller.calibrate()
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }
    val state by controller.stateFlow.collectAsState()
    var citationSheet by remember(taskId, session?.generation) { mutableStateOf<CitationSheetRequest?>(null) }
    LaunchedEffect(state.entries, citationSheet) {
        val active = citationSheet
        if (active != null && state.entries.none { it.id == active.answerId }) citationSheet = null
    }
    val defaultCollapsed by container.settingsRepository.codeBlockCollapsed.collectAsState()
    val codeState = remember(controller) { ChatCodeBlockState() }
    LaunchedEffect(defaultCollapsed, codeState) { codeState.defaultCollapsed = defaultCollapsed }
    val payload = state.payload
    val status = state.status.ifBlank { payload?.status.orEmpty() }
    var headerOverlayHeightPx by remember { mutableStateOf(0) }
    Column(
        Modifier.fillMaxSize().background(c.bg)
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))
            .imePadding(),
    ) {
        if (payload == null) {
            TaskDetailHeader(taskId = taskId, en = en, status = status, subAgentId = state.subAgentId, onBack = onBack, onInterrupt = controller::interruptSubAgent)
            DividerLine()
            Column(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(24.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
            ) {
                if (state.loading) {
                    Text(if (en) "Loading task…" else "加载任务详情…", color = c.secondary)
                } else {
                    Text(if (en) "Failed to load" else "加载失败", style = MaterialTheme.typography.titleMedium)
                    ErrorBanner(state.error)
                    if (!state.notFound && !state.forbidden) XButton(if (en) "Retry" else "重试", controller::retry, primary = false)
                    XButton(if (en) "Back" else "返回", onBack, primary = false)
                }
            }
            return@Column
        }
        ChatViewport(Modifier.fillMaxSize(), state.entries.isNotEmpty()) {
            CompositionLocalProvider(LocalChatCodeBlockState provides codeState, LocalOpenPreview provides onOpenPreview) {
                TaskChatPane(
                    state = state,
                    payload = payload,
                    controller = controller,
                    container = container,
                    onOpenPreview = onOpenPreview,
                    onOpenTask = onOpenTask,
                    onOpenCitation = { citationSheet = it },
                    headerOverlayHeightPx = headerOverlayHeightPx,
                )
            }
            Column(
                Modifier
                    .align(Alignment.TopCenter)
                    .fillMaxWidth()
                    .onSizeChanged { headerOverlayHeightPx = it.height }
                    .chatSurface(ChatSurface.Header),
            ) {
                TaskDetailHeader(taskId = taskId, en = en, status = status, subAgentId = state.subAgentId, onBack = onBack, onInterrupt = controller::interruptSubAgent)
            }
        }
    }
    citationSheet?.let { request ->
        CitationBottomSheet(
            request = request,
            onDismiss = { citationSheet = null },
            loadKbPage = container.taskRepository::loadKbPage,
        )
    }
}

@Composable
private fun TaskChatPane(
    state: TaskDetailState,
    payload: TaskPreviewPayload,
    controller: TaskDetailController,
    container: AppContainer,
    onOpenPreview: (PreviewRequest) -> Unit,
    onOpenTask: (Int) -> Unit,
    onOpenCitation: (CitationSheetRequest) -> Unit,
    headerOverlayHeightPx: Int,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val chat = remember(state) { state.toChatState(state.entries) }
    val listState = androidx.compose.runtime.key(state.generation) {
        rememberLazyListState(cacheWindow = LazyLayoutCacheWindow(aheadFraction = 1f, behindFraction = 1f))
    }
    val follow = rememberChatFollowController(
        listState = listState,
        entries = chat.entries,
        generation = state.generation,
    )

    var composerOverlayHeightPx by remember { mutableStateOf(0) }
    val density = LocalDensity.current
    val reserve = with(density) { composerOverlayHeightPx.toDp() }
    val headerOverlayDp = with(density) { headerOverlayHeightPx.toDp() }
    Column(Modifier.fillMaxSize()) {
        Box(Modifier.weight(1f).fillMaxWidth()) {
            when {
                chat.awaitingSessionData -> LoadingChatState()
                chat.entries.isEmpty() -> EmptyChatState()
                else -> {
                    ChatTimeline(
                        entries = chat.entries,
                        todos = chat.todos,
                        listState = listState,
                        onOpenTask = onOpenTask,
                        onOpenPreview = onOpenPreview,
                        onOpenApp = { key -> container.appsController.openApp(key) },
                        onQuote = { },
                        onRevealProcess = { controller.revealProcess(it) },
                        onOpenCitation = onOpenCitation,
                        topReserve = headerOverlayDp,
                        bottomReserve = reserve,
                    )
                    if (follow.showBackToBottom) {
                        Box(
                            Modifier
                                .align(Alignment.BottomEnd)
                                .padding(
                                    end = UiMetrics.readingGutter.dp,
                                    bottom = reserve + UiMetrics.transcriptBottomGap.dp,
                                )
                                .zIndex(1f)
                                .size(44.dp)
                                .shadow(3.dp, CircleShape, clip = false)
                                .background(c.surfaceStrong, CircleShape)
                                .border(UiRadius.hairline, c.border, CircleShape)
                                .clickable { follow.requestBackToBottom() },
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                Icons.Outlined.ArrowDownward,
                                contentDescription = if (en) "Back to bottom" else "回到底部",
                                tint = c.secondary,
                                modifier = Modifier.size(20.dp),
                            )
                        }
                    }
                }
            }
            chat.historyError?.let { message ->
                Row(
                    Modifier.align(Alignment.TopCenter).fillMaxWidth()
                        .padding(top = headerOverlayDp)
                        .padding(horizontal = 16.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(Modifier.weight(1f)) { ErrorBanner(message) }
                    Text(
                        if (en) "Retry" else "重试",
                        color = c.blue,
                        style = XType.caption(),
                        modifier = Modifier.clickable { controller.retry() }
                            .padding(horizontal = 10.dp, vertical = 8.dp),
                    )
                }
            }

            Column(
                Modifier
                    .align(Alignment.BottomCenter)
                    .fillMaxWidth()
                    .onSizeChanged { composerOverlayHeightPx = it.height }
                    .chatSurface(ChatSurface.Footer)
                    .navigationBarsPadding(),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Spacer(Modifier.height(UiMetrics.headerVeilPad.dp))
                    chat.notice?.let { message ->
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp)
                            .background(c.bgSoft.copy(alpha = 0.92f), RoundedCornerShape(UiRadius.sm))
                            .padding(start = 14.dp, top = 8.dp, bottom = 8.dp, end = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(message, modifier = Modifier.weight(1f), color = c.secondary, style = XType.caption())
                    }
                }
                if (!chat.awaitingSessionData) {
                    Column(Modifier.widthIn(max = UiMetrics.composerMaxWidth.dp).fillMaxWidth()) {
                        val pending = chat.questions.firstOrNull()
                        if (pending != null) {
                            Box(Modifier.padding(horizontal = 12.dp)) {
                                QuestionCardView(
                                    ask = pending,
                                    onSubmit = { answers -> container.chatController.answerQuestion(pending.requestId, answers) },
                                    onCancel = { container.chatController.cancelQuestion(pending.requestId) },
                                    busy = false,
                                )
                            }
                        } else {
                            ChatComposer(
                                chat = chat,
                                container = container,
                                recording = false,
                                onPickFiles = {},
                                onPickMedia = {},
                                onPickCamera = {},
                                onSpeech = {},
                                onOpenPreview = onOpenPreview,
                                enableSkills = true,
                                skills = payload.skills,
                                onChooseSkill = { skill ->
                                    controller.updateDraft("/${skill.name}")
                                    if (controller.sendDraft()) follow.requestBackToBottom()
                                },
                                onCompact = controller::compactTask,
                                onSetMode = { active ->
                                    if (active != state.planModeActive) controller.togglePlanMode()
                                },
                                onSend = {
                                    val sent = controller.sendDraft()
                                    if (sent) follow.requestBackToBottom()
                                    sent
                                },
                                onAbort = controller::interruptSubAgent,
                                onUpdateDraft = controller::updateDraft,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun TaskDetailHeader(
    taskId: Int,
    en: Boolean,
    status: String,
    subAgentId: Int,
    onBack: () -> Unit,
    onInterrupt: () -> Unit,
) {
    val c = LocalXColors.current
    TopBar(
        title = if (en) "Task #$taskId" else "任务 #$taskId",
        subtitle = status.takeIf { it.isNotBlank() }?.let { statusLabel(it, en) },
        onBack = onBack,
        actions = {
            if (subAgentId > 0) {
                XInlineIconButton(
                    icon = Icons.Outlined.StopCircle,
                    contentDescription = if (en) "Interrupt sub-agent" else "中断子代理",
                    onClick = onInterrupt,
                    tint = c.red,
                )
            }
        },
    )
}

private fun statusLabel(status: String, en: Boolean): String = if (!en) taskStatusLabel(status) else when (status) {
    "pending" -> "Pending"
    "running", "working" -> "Running"
    "waiting_user" -> "Waiting for you"
    "retrying" -> "Retrying"
    "completed" -> "Completed"
    "failed" -> "Failed"
    "interrupted" -> "Interrupted"
    "sleeping" -> "Sleeping"
    "deleted" -> "Deleted"
    else -> status.ifBlank { "Unknown" }
}

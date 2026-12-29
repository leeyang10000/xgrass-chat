@file:OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)

package com.xgrass.chat.ui.tasks

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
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
import androidx.compose.material.icons.outlined.Archive
import androidx.compose.material.icons.outlined.ArrowDownward
import androidx.compose.material.icons.outlined.Assignment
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
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.data.TaskPreviewPayload
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.TimelineItemBounds
import com.xgrass.chat.domain.lastTurnHidden
import com.xgrass.chat.domain.lastTurnStartIndex
import com.xgrass.chat.ui.DividerLine
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalOpenPreview
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.PreviewRequest
import com.xgrass.chat.ui.TopBar
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.XButton
import com.xgrass.chat.ui.XType
import com.xgrass.chat.ui.components.ChatCodeBlockState
import com.xgrass.chat.ui.components.ChatComposer
import com.xgrass.chat.ui.components.ChatTimeline
import com.xgrass.chat.ui.components.EmptyChatState
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.LoadingChatState
import com.xgrass.chat.ui.components.LocalChatCodeBlockState
import com.xgrass.chat.ui.components.QuestionCardView
import com.xgrass.chat.ui.components.XInlineIconButton
import com.xgrass.chat.ui.components.taskStatusLabel
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.launch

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
    val defaultCollapsed by container.settingsRepository.codeBlockCollapsed.collectAsState()
    val codeState = remember(controller) { ChatCodeBlockState() }
    LaunchedEffect(defaultCollapsed, codeState) { codeState.defaultCollapsed = defaultCollapsed }
    val payload = state.payload
    val status = state.status.ifBlank { payload?.status.orEmpty() }
    Column(Modifier.fillMaxSize().background(c.bg).imePadding().navigationBarsPadding()) {
        TopBar(
            title = if (en) "Task #$taskId" else "任务 #$taskId",
            subtitle = status.takeIf { it.isNotBlank() }?.let { statusLabel(it, en) },
            onBack = onBack,
            actions = {
                XInlineIconButton(
                    icon = Icons.Outlined.Assignment,
                    contentDescription = if (state.planModeActive) (if (en) "Exit Plan mode" else "退出 Plan 模式")
                    else (if (en) "Enter Plan mode" else "进入 Plan 模式"),
                    onClick = controller::togglePlanMode,
                    tint = if (state.planModeActive) c.blue else c.secondary,
                )
                XInlineIconButton(
                    icon = Icons.Outlined.Archive,
                    contentDescription = if (en) "Compact context" else "压缩上下文",
                    onClick = controller::compactTask,
                    tint = c.secondary,
                )
                if (state.subAgentId > 0) {
                    XInlineIconButton(
                        icon = Icons.Outlined.StopCircle,
                        contentDescription = if (en) "Interrupt sub-agent" else "中断子代理",
                        onClick = controller::interruptSubAgent,
                        tint = c.red,
                    )
                }
            },
        )
        DividerLine()
        if (payload == null) {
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
        CompositionLocalProvider(LocalChatCodeBlockState provides codeState, LocalOpenPreview provides onOpenPreview) {
            TaskChatPane(
                state = state,
                payload = payload,
                controller = controller,
                container = container,
                onOpenPreview = onOpenPreview,
                onOpenTask = onOpenTask,
            )
        }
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
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    val transcript = remember(state.entries, payload.taskText) {
        skipDuplicateTaskUser(state.entries, payload.taskText)
    }
    val chat = remember(state, transcript) { state.toChatState(transcript) }
    val chatState = rememberUpdatedState(chat)
    val listState = androidx.compose.runtime.key(state.generation) {
        rememberLazyListState(cacheWindow = LazyLayoutCacheWindow(aheadFraction = 1f, behindFraction = 1f))
    }
    var followBottom by remember(state.generation) { mutableStateOf(true) }
    var showBackToBottom by remember(state.generation) { mutableStateOf(false) }

    suspend fun alignLastEnd() {
        val count = chatState.value.entries.size
        if (count == 0) return
        val lastIndex = count - 1
        val before = listState.layoutInfo
        if (before.visibleItemsInfo.lastOrNull()?.index != lastIndex) {
            listState.scrollToItem(lastIndex)
            withFrameNanos { }
        }
        val info = listState.layoutInfo
        val lastVisibleInfo = info.visibleItemsInfo.lastOrNull { it.index == lastIndex } ?: return
        val overshoot = lastVisibleInfo.offset + lastVisibleInfo.size + info.afterContentPadding - info.viewportEndOffset
        if (overshoot > 0) listState.scrollBy(overshoot.toFloat())
    }

    val dragging by listState.interactionSource.collectIsDraggedAsState()
    LaunchedEffect(listState, dragging, state.generation) {
        snapshotFlow {
            val info = listState.layoutInfo
            val lastIndex = info.totalItemsCount - 1
            val last = info.visibleItemsInfo.lastOrNull()
            val distance = when {
                lastIndex < 0 -> 0
                last == null || last.index != lastIndex -> Int.MAX_VALUE
                else -> (last.offset + last.size + info.afterContentPadding - info.viewportEndOffset).coerceAtLeast(0)
            }
            val hidden = lastTurnHidden(
                turnStart = lastTurnStartIndex(chatState.value.entries),
                lastIndex = lastIndex,
                viewportStart = info.viewportStartOffset,
                viewportEnd = info.viewportEndOffset,
                visible = info.visibleItemsInfo.map { TimelineItemBounds(it.index, it.offset, it.size) },
            )
            distance to hidden
        }.collect { (distance, hidden) ->
            val thresholdPx = with(density) { 80.dp.toPx() }
            val atBottom = distance <= thresholdPx
            if (atBottom) {
                followBottom = true
                showBackToBottom = false
            } else if (dragging || !followBottom) {
                if (dragging) followBottom = false
                showBackToBottom = !followBottom && hidden
            }
        }
    }

    LaunchedEffect(chat.busy, state.generation) {
        if (chat.busy) {
            followBottom = true
            showBackToBottom = false
            alignLastEnd()
        }
    }

    LaunchedEffect(listState, followBottom, dragging, state.generation) {
        if (!followBottom || dragging) return@LaunchedEffect
        snapshotFlow {
            val entries = chatState.value.entries
            val last = entries.lastOrNull()
            val version = when (last) {
                is AssistantEntry ->
                    "${last.id}:${last.text.length}:${last.thinking.length}:${last.tools.size}:${last.tools.sumOf { it.content.length }}:${last.taskCards.size}:${last.processPending}"
                else -> last?.id
            }
            val layout = listState.layoutInfo
            Triple(entries.size, version, layout.viewportEndOffset to layout.visibleItemsInfo.lastOrNull()?.size)
        }.conflate().collect {
            withFrameNanos { }
            alignLastEnd()
        }
    }

    val transcriptFade = !chat.awaitingSessionData && chat.entries.isNotEmpty()
    val canvas = c.bg
    Column(Modifier.fillMaxSize()) {
        Box(Modifier.weight(1f).fillMaxWidth()) {
            when {
                chat.awaitingSessionData -> LoadingChatState()
                chat.entries.isEmpty() -> EmptyChatState()
                else -> {
                    Box(
                        Modifier.fillMaxSize().then(
                            if (transcriptFade) Modifier.drawWithContent {
                                drawContent()
                                val fadeH = UiMetrics.transcriptBottomFade.dp.toPx()
                                val w = size.width.coerceAtMost(UiMetrics.composerMaxWidth.dp.toPx())
                                val left = (size.width - w) / 2f
                                drawRect(
                                    brush = Brush.verticalGradient(
                                        0f to Color.Transparent,
                                        0.4f to canvas.copy(alpha = 0.55f),
                                        1f to canvas,
                                        startY = size.height - fadeH,
                                        endY = size.height,
                                    ),
                                    topLeft = Offset(left, size.height - fadeH),
                                    size = Size(w, fadeH),
                                )
                            } else Modifier
                        ),
                    ) {
                        ChatTimeline(
                            entries = chat.entries,
                            chat = chat,
                            listState = listState,
                            onOpenTask = onOpenTask,
                            onOpenPreview = onOpenPreview,
                            onOpenApp = { key -> container.appsController.openApp(key) },
                            onQuote = { },
                            onRevealProcess = { controller.revealProcess(it) },
                        )
                    }
                    if (showBackToBottom) {
                        Box(
                            Modifier
                                .align(Alignment.BottomCenter)
                                .padding(bottom = UiMetrics.transcriptBottomFade.dp)
                                .zIndex(1f)
                                .size(44.dp)
                                .shadow(3.dp, CircleShape, clip = false)
                                .background(c.surface, CircleShape)
                                .border(UiRadius.hairline, c.borderStrong, CircleShape)
                                .clickable {
                                    followBottom = true
                                    showBackToBottom = false
                                    scope.launch { alignLastEnd() }
                                },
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
        }

        chat.notice?.let { message ->
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 12.dp).background(c.bgSoft).padding(start = 14.dp, top = 8.dp, bottom = 8.dp, end = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(message, modifier = Modifier.weight(1f), color = c.secondary, style = XType.caption())
            }
        }

        if (!chat.awaitingSessionData) Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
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
                            controller.sendDraft()
                        },
                        onCompact = controller::compactTask,
                        onSetMode = { active ->
                            if (active != state.planModeActive) controller.togglePlanMode()
                        },
                        onSend = {
                            controller.sendDraft()
                            true
                        },
                        onAbort = controller::interruptSubAgent,
                        onUpdateDraft = controller::updateDraft,
                    )
                }
            }
        }
    }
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

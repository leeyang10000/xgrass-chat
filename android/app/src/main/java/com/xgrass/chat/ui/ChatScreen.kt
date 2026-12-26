@file:OptIn(
    androidx.compose.foundation.layout.ExperimentalLayoutApi::class,
    androidx.compose.foundation.ExperimentalFoundationApi::class,
)

package com.xgrass.chat.ui

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.layout.LazyLayoutCacheWindow
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.draw.shadow
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ArrowDownward
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.ChatController
import com.xgrass.chat.data.PendingAttachment
import com.xgrass.chat.data.PreviewSource
import com.xgrass.chat.ui.components.ApprovalCardView
import com.xgrass.chat.ui.components.ChatComposer
import com.xgrass.chat.ui.components.ChatDrawer
import com.xgrass.chat.ui.components.ChatCodeBlockState
import com.xgrass.chat.ui.components.ChatTimeline
import com.xgrass.chat.ui.components.LocalChatCodeBlockState
import com.xgrass.chat.ui.components.MarkdownRenderCache
import com.xgrass.chat.ui.components.ChatTopBar
import com.xgrass.chat.ui.components.EmptyChatState
import com.xgrass.chat.ui.components.PlanReviewCardView
import com.xgrass.chat.ui.components.QuestionCardView
import com.xgrass.chat.ui.components.TaskListPanelView
import com.xgrass.chat.ui.components.XInlineIconButton
import com.xgrass.chat.ui.components.XNoticeBanner
import com.xgrass.chat.ui.components.NoticeTone
import com.xgrass.chat.ui.components.XStatusPane
import com.xgrass.chat.ui.components.showAppToast
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.abs

@Composable
fun ChatScreen(
    container: AppContainer,
    focused: Boolean = true,
    drawerOpen: Boolean = false,
    onOpenDrawer: () -> Unit = {},
    onCloseDrawer: () -> Unit = {},
    onOpenConnection: () -> Unit,
    onOpenSettings: () -> Unit,
    onOpenApps: () -> Unit,
    onOpenTask: (Int) -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    val en = locale == "en"
    fun L(zh: String, enText: String) = if (en) enText else zh
    val context = LocalContext.current
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val scope = rememberCoroutineScope()
    val session by container.nodeManager.info.collectAsState()
    val chat by container.chatController.stateFlow.collectAsState()
    // Render cache covers the previous, current and next message viewport (three screens).
    val listState = rememberLazyListState(
        cacheWindow = LazyLayoutCacheWindow(aheadFraction = 1f, behindFraction = 1f),
    )
    val density = LocalDensity.current
    val chatState = rememberUpdatedState(chat)
    val defaultCollapsed by container.settingsRepository.codeBlockCollapsed.collectAsState()
    val codeBlockState = remember(session?.generation) { ChatCodeBlockState() }
    LaunchedEffect(defaultCollapsed) { codeBlockState.defaultCollapsed = defaultCollapsed }
    DisposableEffect(session?.generation) {
        MarkdownRenderCache.clear()
        onDispose { MarkdownRenderCache.clear() }
    }

    var taskPanelExpanded by remember { mutableStateOf(true) }
    var attachError by remember { mutableStateOf<String?>(null) }
    var followBottom by remember { mutableStateOf(true) }
    var showBackToBottom by remember { mutableStateOf(false) }
    var nearTop by remember { mutableStateOf(false) }
    var olderWarmed by remember(session?.generation) { mutableStateOf(false) }

    LaunchedEffect(chat.notice) {
        val message = chat.notice ?: return@LaunchedEffect
        if (message.isNotBlank()) showAppToast(context, message)
        container.chatController.setNotice(null)
    }
    LaunchedEffect(chat.submitError) {
        val message = chat.submitError ?: return@LaunchedEffect
        if (message.isNotBlank()) showAppToast(context, message)
        container.chatController.clearSubmitError()
    }
    LaunchedEffect(attachError) {
        val message = attachError ?: return@LaunchedEffect
        if (message.isNotBlank()) showAppToast(context, message)
        attachError = null
    }
    LaunchedEffect(chat.historyError) {
        val message = chat.historyError ?: return@LaunchedEffect
        if (message.isNotBlank()) showAppToast(context, message)
    }

    // Suppress local notifications while the chat for this node is actually focused.
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner, session?.harnessId, focused) {
        val harnessId = session?.harnessId
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_START -> if (focused && harnessId != null) container.notifications.setChatFocused(harnessId, true)
                Lifecycle.Event.ON_STOP -> container.notifications.setChatFocused(harnessId, false)
                else -> Unit
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        if (focused && lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED) && harnessId != null) {
            container.notifications.setChatFocused(harnessId, true)
        }
        onDispose {
            lifecycleOwner.lifecycle.removeObserver(observer)
            container.notifications.setChatFocused(harnessId, false)
        }
    }

    val scrolledUnder by remember {
        derivedStateOf {
            listState.firstVisibleItemIndex > 0 || listState.firstVisibleItemScrollOffset > 0
        }
    }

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
        val overshoot = lastVisibleInfo.offset + lastVisibleInfo.size - info.viewportEndOffset
        if (overshoot > 0) listState.scrollBy(overshoot.toFloat())
    }

    // Observe the real viewport: drag up pauses follow, reaching the bottom resumes it.
    val dragging by listState.interactionSource.collectIsDraggedAsState()
    LaunchedEffect(listState, dragging) {
        snapshotFlow {
            val info = listState.layoutInfo
            val lastIndex = info.totalItemsCount - 1
            val last = info.visibleItemsInfo.lastOrNull()
            val distance = when {
                lastIndex < 0 -> 0
                last == null -> Int.MAX_VALUE
                else -> (last.offset + last.size - info.viewportEndOffset).coerceAtLeast(0)
            }
            val firstIndex = info.visibleItemsInfo.firstOrNull()?.index ?: -1
            Triple(distance, firstIndex, info.visibleItemsInfo.size)
        }.collect { (distance, firstIndex, _) ->
            val thresholdPx = with(density) { 4.dp.toPx() }
            val arrowPx = with(density) { 140.dp.toPx() }
            val atBottom = distance <= thresholdPx
            if (atBottom) {
                followBottom = true
                showBackToBottom = false
            } else if (dragging || !followBottom) {
                if (dragging) followBottom = false
                showBackToBottom = !followBottom && distance >= arrowPx
            }
            nearTop = firstIndex <= 1
        }
    }

    // Frame-coalesced follow: conflate streaming updates and align once per frame.
    LaunchedEffect(listState, followBottom) {
        if (!followBottom) return@LaunchedEffect
        snapshotFlow {
            val entries = chatState.value.entries
            val last = entries.lastOrNull()
            val version = when (last) {
                is com.xgrass.chat.domain.AssistantEntry ->
                    "${last.id}:${last.text.length}:${last.thinking.length}:${last.tools.size}:${last.tools.sumOf { it.content.length }}:${last.taskCards.size}:${last.processPending}"
                else -> last?.id
            }
            entries.size to version
        }.conflate().collect {
            withFrameNanos { }
            alignLastEnd()
        }
    }

    val imeVisible = WindowInsets.ime.getBottom(density) > 0
    LaunchedEffect(imeVisible, followBottom) {
        if (followBottom && chatState.value.entries.isNotEmpty()) {
            withFrameNanos { }
            alignLastEnd()
        }
    }

    // Warm one extra history page after the first paint, matching desktop.
    LaunchedEffect(session?.generation, chat.hasMore, chat.loadingHistory, chat.loadingOlder, chat.historyError, chat.entries.size) {
        if (olderWarmed) return@LaunchedEffect
        if (chat.loadingHistory || chat.loadingOlder || chat.historyError != null) return@LaunchedEffect
        if (chat.hasMore && chat.beforeSeq != null && chat.entries.isNotEmpty()) {
            olderWarmed = true
            container.chatController.loadOlder()
        }
    }

    // Auto-prefetch when the reader is within two message viewports of the
    // loaded top. Stops on no-more/error; retry stays explicit.
    val measuredHeights = remember { LinkedHashMap<String, Int>() }
    LaunchedEffect(listState, chat.hasMore, chat.loadingOlder, chat.historyError, chat.beforeSeq, chat.entries.size) {
        if (!chat.hasMore || chat.loadingOlder || chat.historyError != null || chat.beforeSeq == null) return@LaunchedEffect
        snapshotFlow {
            val info = listState.layoutInfo
            val entries = chatState.value.entries
            var visibleSum = 0
            for (item in info.visibleItemsInfo) {
                visibleSum += item.size
                entries.getOrNull(item.index)?.id?.let { key ->
                    measuredHeights[key] = item.size
                    if (measuredHeights.size > 320) measuredHeights.remove(measuredHeights.keys.first())
                }
            }
            val first = info.visibleItemsInfo.firstOrNull()
            val firstIndex = first?.index ?: 0
            val viewport = (info.viewportEndOffset - info.viewportStartOffset).coerceAtLeast(1)
            val average = if (measuredHeights.isNotEmpty()) measuredHeights.values.average().toFloat()
            else if (info.visibleItemsInfo.isNotEmpty()) visibleSum.toFloat() / info.visibleItemsInfo.size
            else viewport / 4f
            val offsetAbove = if (first != null) (first.offset - info.viewportStartOffset).coerceAtLeast(0) else 0
            val remaining = firstIndex * average + offsetAbove
            remaining < viewport * 2f
        }.distinctUntilChanged().collect { withinBuffer ->
            if (withinBuffer && chatState.value.hasMore && !chatState.value.loadingOlder && chatState.value.historyError == null) {
                container.chatController.loadOlder()
            }
        }
    }

    val pickFiles = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isEmpty()) return@rememberLauncherForActivityResult
        scope.launch {
            attachError = null
            for (uri in uris) {
                val result = withContext(Dispatchers.IO) { readAttachment(context, uri) }
                result.onSuccess { container.chatController.addAttachment(it) }
                    .onFailure { attachError = it.message ?: "读取附件失败" }
            }
        }
    }

    val speechAvailable = remember(context) {
        runCatching {
            SpeechRecognizer.isRecognitionAvailable(context) &&
                Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).resolveActivity(context.packageManager) != null
        }.getOrDefault(false)
    }
    val speechLauncher = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        if (result.resultCode == Activity.RESULT_OK) {
            val spoken = result.data?.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS)?.firstOrNull().orEmpty()
            if (spoken.isNotBlank()) {
                val existing = container.chatController.stateFlow.value.draft
                container.chatController.updateDraft(if (existing.isBlank()) spoken else "$existing $spoken")
            }
        }
    }

    Box(
        Modifier
            .fillMaxSize()
            .background(c.bg)
            .pointerInput(Unit) {
                detectTapGestures(onTap = {
                    focusManager.clearFocus()
                    keyboard?.hide()
                })
            },
    ) {
        Column(
            Modifier
                .fillMaxSize()
                .background(c.bg)
                .imePadding()
                .navigationBarsPadding(),
        ) {
            ChatTopBar(
                session = session,
                chat = chat,
                scrolledUnder = scrolledUnder,
                onOpenDrawer = onOpenDrawer,
                onOpenConnection = onOpenConnection,
            )

            // ---------------------------------------------------------- transcript
            Box(Modifier.weight(1f).fillMaxWidth()) {
                val historyError = chat.historyError
                when {
                    chat.loadingHistory && chat.entries.isEmpty() -> {
                        Column(
                            Modifier.fillMaxSize(),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.Center,
                        ) {
                            BrandMark(40.dp)
                            Spacer(Modifier.height(12.dp))
                            Text(
                                L("正在连接节点…", "Connecting to node…"),
                                color = c.tertiary,
                                style = XType.body(),
                            )
                        }
                    }
                    historyError != null && chat.entries.isEmpty() -> {
                        XStatusPane(
                            text = historyError,
                            title = L("加载失败", "Unable to load"),
                            actionText = L("重试", "Retry"),
                            onAction = { container.chatController.retryHistory() },
                            modifier = Modifier.fillMaxSize(),
                        )
                    }
                    chat.entries.isEmpty() -> {
                        EmptyChatState(
                            onSuggestion = { text ->
                                container.chatController.updateDraft(text)
                                if (container.chatController.sendCurrentDraft()) {
                                    focusManager.clearFocus()
                                    keyboard?.hide()
                                }
                            },
                        )
                    }
                    else -> {
                        CompositionLocalProvider(LocalChatCodeBlockState provides codeBlockState) {
                        ChatTimeline(
                            entries = chat.entries,
                            chat = chat,
                            listState = listState,
                            onOpenTask = onOpenTask,
                            onOpenPreview = onOpenPreview,
                            onOpenApp = { key -> container.appsController.openApp(key) },
                        )
                        }
                        if (chat.loadingOlder && nearTop) {
                            Box(
                                Modifier.align(Alignment.TopCenter).padding(top = 8.dp)
                                    .background(c.surface, RoundedCornerShape(UiRadius.pill))
                                    .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.pill))
                                    .padding(horizontal = 12.dp, vertical = 6.dp),
                            ) {
                                Text(
                                    L("正在加载更早消息…", "Loading earlier messages…"),
                                    color = c.tertiary,
                                    style = XType.caption(),
                                )
                            }
                        } else if (chat.historyError != null && nearTop && chat.hasMore) {
                            Box(
                                Modifier.align(Alignment.TopCenter).padding(top = 8.dp)
                                    .background(c.surface, RoundedCornerShape(UiRadius.pill))
                                    .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.pill))
                                    .clickable { container.chatController.loadOlder() }
                                    .padding(horizontal = 12.dp, vertical = 8.dp),
                            ) {
                                Text(
                                    L("加载失败 · 点击重试", "Load failed · Tap to retry"),
                                    color = c.blue,
                                    style = XType.caption(),
                                )
                            }
                        }
                        if (showBackToBottom) {
                            Box(
                                Modifier.align(Alignment.BottomCenter).padding(bottom = 12.dp)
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
                                    contentDescription = L("回到底部", "Back to bottom"),
                                    tint = c.secondary,
                                    modifier = Modifier.size(20.dp),
                                )
                            }
                        }
                    }
                }
            }

            // ------------------------------------------------------ stream banner
            val streamStatus = chat.streamStatus
            if (session != null && streamStatus != "open" && streamStatus != "idle") {
                val text = when (streamStatus) {
                    "reconnecting" -> L("重新连接中…", "Reconnecting…")
                    "unauthorized" -> L("节点凭据被拒绝（401），请重新鉴权", "Node rejected the credential (401)")
                    "forbidden" -> L("权限不足（403）", "Insufficient permission (403)")
                    else -> L("正在连接节点…", "Connecting to node…")
                }
                val danger = streamStatus == "unauthorized" || streamStatus == "forbidden"
                Box(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 2.dp), contentAlignment = Alignment.Center) {
                    Column(Modifier.widthIn(max = UiMetrics.composerMaxWidth.dp).fillMaxWidth()) {
                        XNoticeBanner(text, tone = if (danger) NoticeTone.Danger else NoticeTone.Info)
                    }
                }
            }

            // ------------------------------------------------------ task list/queue
            if (chat.runningTasks.isNotEmpty()) {
                TaskListPanelView(
                    tasks = chat.runningTasks,
                    expanded = taskPanelExpanded,
                    onToggle = { taskPanelExpanded = !taskPanelExpanded },
                    onOpenTask = onOpenTask,
                )
            }
            if (chat.queued.isNotEmpty()) {
                QueuePanel(
                    queued = chat.queued,
                    busySend = container.store.getPref(ChatController.KEY_BUSY_SEND, "queue"),
                    onRemove = { container.chatController.removeQueued(it) },
                )
            }

            // ----------------------------------------------------- composer/overlay
            val approval = chat.approvals.firstOrNull()
            val question = chat.questions.firstOrNull()
            val planReview = chat.planReviews.firstOrNull()
            Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                Column(Modifier.widthIn(max = UiMetrics.composerMaxWidth.dp).fillMaxWidth()) {
                    when {
                        approval != null -> {
                            Box(Modifier.padding(horizontal = 12.dp)) {
                                ApprovalCardView(
                                    ask = approval,
                                    onAnswer = { allowed, always ->
                                        container.chatController.answerApproval(approval.requestId, allowed, always)
                                    },
                                    busy = false,
                                )
                            }
                            if (chat.approvals.size > 1) PaddingQueueHint(chat.approvals.size - 1)
                        }
                        question != null -> {
                            Box(Modifier.padding(horizontal = 12.dp)) {
                                QuestionCardView(
                                    ask = question,
                                    onSubmit = { answers -> container.chatController.answerQuestion(question.requestId, answers) },
                                    onCancel = { container.chatController.cancelQuestion(question.requestId) },
                                    busy = false,
                                )
                            }
                            if (chat.questions.size > 1) PaddingQueueHint(chat.questions.size - 1)
                        }
                        planReview != null -> {
                            Box(Modifier.padding(horizontal = 12.dp)) {
                                PlanReviewCardView(
                                    ask = planReview,
                                    onOpen = {
                                        onOpenPreview(
                                            PreviewRequest(
                                                source = PreviewSource.InlineText(
                                                    planReview.title.ifEmpty { "计划" } + ".md",
                                                    planReview.plan,
                                                    "text/markdown",
                                                ),
                                            ),
                                        )
                                    },
                                    onAnswer = { approved, feedback ->
                                        container.chatController.answerPlanReview(planReview.requestId, approved, feedback)
                                    },
                                    busy = false,
                                )
                            }
                            if (chat.planReviews.size > 1) PaddingQueueHint(chat.planReviews.size - 1)
                        }
                        else -> ChatComposer(
                            chat = chat,
                            container = container,
                            speechAvailable = speechAvailable,
                            onPickFiles = { pickFiles.launch(arrayOf("*/*")) },
                            onSpeech = {
                                runCatching {
                                    speechLauncher.launch(
                                        Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
                                            putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
                                            putExtra(RecognizerIntent.EXTRA_LANGUAGE, if (en) "en-US" else "zh-CN")
                                            putExtra(RecognizerIntent.EXTRA_PROMPT, if (en) "Voice input" else "语音输入")
                                        },
                                    )
                                }
                            },
                            onOpenPreview = onOpenPreview,
                        )
                    }
                }
            }
        }

        ChatDrawer(
            open = drawerOpen,
            container = container,
            session = session,
            chat = chat,
            onDismiss = onCloseDrawer,
            onOpenConnection = onOpenConnection,
            onOpenApps = onOpenApps,
            onOpenSettings = onOpenSettings,
        )
    }
}

@Composable
private fun PaddingQueueHint(count: Int) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    Text(
        if (en) "$count more pending" else "还有 $count 个待处理",
        color = c.tertiary,
        style = XType.caption(),
        modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 4.dp),
    )
}

@Composable
private fun QueuePanel(
    queued: List<com.xgrass.chat.domain.QueuedMessage>,
    busySend: String,
    onRemove: (String) -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    Box(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp), contentAlignment = Alignment.Center) {
        Column(
            Modifier
                .widthIn(max = UiMetrics.composerMaxWidth.dp)
                .fillMaxWidth()
                .background(c.surface, RoundedCornerShape(UiRadius.md))
                .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
                .padding(horizontal = 14.dp, vertical = 10.dp),
        ) {
            Text(
                when {
                    busySend == "now" -> if (en) "Steer · ${queued.size}" else "插话 · ${queued.size} 条"
                    else -> if (en) "Queued · ${queued.size}" else "排队 · ${queued.size} 条"
                },
                color = c.tertiary,
                style = XType.caption(),
            )
            for (item in queued) {
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 48.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        item.text.ifBlank { item.attachments.joinToString("、") { it.name } },
                        style = XType.base(14f, 1.55f),
                        color = c.text,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    XInlineIconButton(
                        icon = Icons.Outlined.Close,
                        contentDescription = if (en) "Remove queued message" else "移除排队消息",
                        onClick = { onRemove(item.id) },
                        visualSize = 32.dp,
                        iconSize = 16.dp,
                        tint = c.tertiary,
                        touchSize = 48.dp,
                    )
                }
            }
        }
    }
}

private const val MAX_ATTACHMENT_BYTES = 20 * 1024 * 1024

private fun readAttachment(context: Context, uri: Uri): Result<PendingAttachment> {
    return runCatching {
        var name = ""
        var size = -1L
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { cursor ->
            if (cursor.moveToFirst()) {
                val nameIdx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (nameIdx >= 0) name = cursor.getString(nameIdx) ?: ""
                val sizeIdx = cursor.getColumnIndex(OpenableColumns.SIZE)
                if (sizeIdx >= 0 && !cursor.isNull(sizeIdx)) size = cursor.getLong(sizeIdx)
            }
        }
        if (name.isBlank()) name = uri.lastPathSegment?.substringAfterLast('/') ?: "附件"
        if (size > MAX_ATTACHMENT_BYTES) throw IllegalArgumentException("附件过大：$name 超过 20 MB")
        val bytes = context.contentResolver.openInputStream(uri)?.use { input ->
            val out = java.io.ByteArrayOutputStream()
            val buffer = ByteArray(16 * 1024)
            var total = 0
            while (true) {
                val read = input.read(buffer)
                if (read < 0) break
                total += read
                if (total > MAX_ATTACHMENT_BYTES) throw IllegalArgumentException("附件过大：$name 超过 20 MB")
                out.write(buffer, 0, read)
            }
            out.toByteArray()
        } ?: throw IllegalArgumentException("无法读取文件：$name")
        val mime = context.contentResolver.getType(uri)
        PendingAttachment(name = name, bytes = bytes, mime = mime, uri = uri.toString())
    }
}

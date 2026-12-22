package com.xgrass.chat.ui

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.ApprovalAsk
import com.xgrass.chat.data.AttachmentRef
import com.xgrass.chat.data.ChatController
import com.xgrass.chat.data.PendingAttachment
import com.xgrass.chat.data.PlanCard
import com.xgrass.chat.data.PlanReviewAsk
import com.xgrass.chat.data.PreviewSource
import com.xgrass.chat.data.QuestionAnswer
import com.xgrass.chat.data.QuestionAsk
import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.data.TodoItem
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.ChatEntry
import com.xgrass.chat.domain.ChatState
import com.xgrass.chat.domain.CompactEntry
import com.xgrass.chat.domain.QueuedMessage
import com.xgrass.chat.domain.ReminderEntry
import com.xgrass.chat.domain.UserEntry
import com.xgrass.chat.ui.components.ApprovalCardView
import com.xgrass.chat.ui.components.AttachmentChip
import com.xgrass.chat.ui.components.AttachmentWrap
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.MarkdownText
import com.xgrass.chat.ui.components.PlanCardView
import com.xgrass.chat.ui.components.PlanReviewCardView
import com.xgrass.chat.ui.components.PresentedFiles
import com.xgrass.chat.ui.components.QuestionCardView
import com.xgrass.chat.ui.components.ReminderCard
import com.xgrass.chat.ui.components.TaskCardView
import com.xgrass.chat.ui.components.TaskListPanelView
import com.xgrass.chat.ui.components.TaskReportCardView
import com.xgrass.chat.ui.components.TodoChecklist
import com.xgrass.chat.ui.components.ToolRow
import com.xgrass.chat.ui.components.showAppToast
import com.xgrass.chat.ui.components.toolDisplayName
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.Locale

@Composable
fun ChatScreen(
    container: AppContainer,
    focused: Boolean = true,
    onOpenConnection: () -> Unit,
    onOpenSettings: () -> Unit,
    onOpenApps: () -> Unit,
    onOpenTask: (Int) -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    fun L(zh: String, en: String) = if (locale == "en") en else zh
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val session by container.nodeManager.info.collectAsState()
    val chat by container.chatController.stateFlow.collectAsState()
    val listState = rememberLazyListState()

    var taskPanelExpanded by remember { mutableStateOf(true) }
    var attachError by remember { mutableStateOf<String?>(null) }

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

    val lastKey = chat.entries.lastOrNull()?.let { entry ->
        when (entry) {
            is AssistantEntry -> "${entry.id}:${entry.text.length}:${entry.thinking.length}:${entry.tools.size}:${entry.tools.sumOf { it.content.length }}"
            else -> entry.id
        }
    } ?: ""
    LaunchedEffect(chat.entries.size, lastKey) {
        if (chat.entries.isNotEmpty()) {
            val lastIndex = chat.entries.lastIndex
            listState.scrollToItem(lastIndex)
            androidx.compose.runtime.withFrameNanos { }
            val info = listState.layoutInfo
            val lastVisible = info.visibleItemsInfo.lastOrNull { it.index == lastIndex }
            if (lastVisible != null) {
                val overshoot = lastVisible.offset + lastVisible.size - info.viewportEndOffset
                if (overshoot > 0) listState.scrollBy(overshoot.toFloat())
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

    Column(Modifier.fillMaxSize().background(c.bg).imePadding().navigationBarsPadding()) {
        // ------------------------------------------------------------ top bar
        Row(
            Modifier.fillMaxWidth().statusBarsPadding().height(52.dp).padding(horizontal = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            BrandMark(21.dp)
            Spacer(Modifier.width(6.dp))
            Text("Xgrass", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
            Spacer(Modifier.weight(1f))
            Row(
                Modifier
                    .clip(RoundedCornerShape(10.dp))
                    .clickable { onOpenConnection() }
                    .padding(horizontal = 6.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(Modifier.size(7.dp).background(c.brand, CircleShape))
                Spacer(Modifier.width(6.dp))
                Text(
                    session?.label ?: "未连接",
                    style = MaterialTheme.typography.bodyMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.widthIn(max = 150.dp),
                )
            }
            IconAction("▦", onOpenApps, contentDescription = "应用", size = 48)
            IconAction("⚙", onOpenSettings, contentDescription = "设置")
        }
        DividerLine()

        // ---------------------------------------------------------- transcript
        Box(Modifier.weight(1f).fillMaxWidth()) {
            val historyError = chat.historyError
            when {
                chat.loadingHistory && chat.entries.isEmpty() -> {
                    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
                        BrandMark(40.dp)
                        Spacer(Modifier.height(12.dp))
                        Text(L("正在连接节点…", "Connecting to node…"), color = c.muted, style = MaterialTheme.typography.bodyMedium)
                    }
                }
                historyError != null && chat.entries.isEmpty() -> {
                    Column(Modifier.fillMaxSize().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
                        Text(
                            historyError,
                            color = c.muted,
                            style = MaterialTheme.typography.bodySmall,
                            textAlign = TextAlign.Center,
                        )
                        Spacer(Modifier.height(10.dp))
                        XButton(L("重试", "Retry"), onClick = { container.chatController.retryHistory() }, primary = false)
                    }
                }
                chat.entries.isEmpty() -> {
                    EmptyChatState(
                        onSuggestion = { text ->
                            container.chatController.updateDraft(text)
                            container.chatController.sendCurrentDraft()
                        },
                    )
                }
                else -> {
                    LazyColumn(
                        state = listState,
                        modifier = Modifier.fillMaxSize(),
                        contentPadding = PaddingValues(horizontal = 14.dp, vertical = 10.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        if (chat.hasMore || chat.loadingOlder) {
                            item(key = "older") {
                                Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                                    if (chat.loadingOlder) {
                                        Text(L("正在加载更早消息…", "Loading earlier messages…"), color = c.muted, style = MaterialTheme.typography.bodySmall)
                                    } else {
                                        Text(
                                            L("加载更早消息", "Load earlier messages"),
                                            color = c.blue, fontSize = 13.sp,
                                            modifier = Modifier.clickable { container.chatController.loadOlder() }.padding(8.dp),
                                        )
                                    }
                                }
                            }
                        }
                        items(chat.entries, key = { it.id }) { entry ->
                            TimelineEntry(
                                entry = entry,
                                chat = chat,
                                onOpenTask = onOpenTask,
                                onOpenPreview = onOpenPreview,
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
                "unauthorized" -> L("节点凭据无效或已撤销（401）", "Node credential invalid or revoked (401)")
                "forbidden" -> L("权限不足（403）", "Insufficient permission (403)")
                else -> L("正在连接节点…", "Connecting to node…")
            }
            Row(
                Modifier.fillMaxWidth().background(c.blueSoft).padding(horizontal = 14.dp, vertical = 5.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (streamStatus == "reconnecting" || streamStatus == "connecting") {
                    Text("…", color = c.blue, modifier = Modifier.padding(end = 6.dp))
                }
                Text(text, color = if (streamStatus == "unauthorized" || streamStatus == "forbidden") c.danger else c.blue, fontSize = 12.sp)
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
        Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp)) {
            when {
                approval != null -> {
                    ApprovalCardView(
                        ask = approval,
                        onAnswer = { allowed, always -> container.chatController.answerApproval(approval.requestId, allowed, always) },
                        busy = false,
                    )
                    if (chat.approvals.size > 1) PaddingQueueHint(chat.approvals.size - 1)
                }
                question != null -> {
                    QuestionCardView(
                        ask = question,
                        onSubmit = { answers -> container.chatController.answerQuestion(question.requestId, answers) },
                        onCancel = { container.chatController.cancelQuestion(question.requestId) },
                        busy = false,
                    )
                    if (chat.questions.size > 1) PaddingQueueHint(chat.questions.size - 1)
                }
                planReview != null -> {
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
                        onAnswer = { approved, feedback -> container.chatController.answerPlanReview(planReview.requestId, approved, feedback) },
                        busy = false,
                    )
                    if (chat.planReviews.size > 1) PaddingQueueHint(chat.planReviews.size - 1)
                }
                else -> Composer(
                    chat = chat,
                    container = container,
                    speechAvailable = speechAvailable,
                    context = context,
                    onPickFiles = { pickFiles.launch(arrayOf("*/*")) },
                    onSpeech = {
                        runCatching {
                            speechLauncher.launch(
                                Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
                                    putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
                                    putExtra(RecognizerIntent.EXTRA_LANGUAGE, if (locale == "en") "en-US" else "zh-CN")
                                    putExtra(RecognizerIntent.EXTRA_PROMPT, "语音输入")
                                },
                            )
                        }
                    },
                    onOpenPreview = onOpenPreview,
                )
            }
            Row(
                Modifier.fillMaxWidth().padding(vertical = 6.dp),
                horizontalArrangement = Arrangement.Center,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("上下文 · ${chat.contextPercent}%", color = c.muted, fontSize = 11.sp)
            }
        }
    }
}

@Composable
private fun PaddingQueueHint(count: Int) {
    val c = LocalXColors.current
    Text("还有 $count 个待处理", color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(top = 4.dp))
}

@Composable
private fun EmptyChatState(onSuggestion: (String) -> Unit) {
    val c = LocalXColors.current
    val suggestions = listOf(
        "创建一个每天 9 点的喝水提醒",
        "看看当前工作区里有什么",
        "帮我写一个 README",
    )
    Column(
        Modifier.fillMaxSize().padding(horizontal = 28.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        BrandMark(58.dp)
        Spacer(Modifier.height(14.dp))
        Text("有什么可以帮你？", style = MaterialTheme.typography.titleLarge)
        Spacer(Modifier.height(8.dp))
        Text(
            "写消息、看文件、跑命令，\n或者创建一个提醒。",
            color = c.muted, style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(22.dp))
        for (text in suggestions) {
            Box(
                Modifier
                    .padding(vertical = 4.dp)
                    .background(c.bubble.copy(alpha = 0.7f), RoundedCornerShape(20.dp))
                    .clickable { onSuggestion(text) }
                    .padding(horizontal = 16.dp, vertical = 9.dp),
            ) {
                Text(text, color = c.text, style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
}

@Composable
private fun TimelineEntry(
    entry: ChatEntry,
    chat: ChatState,
    onOpenTask: (Int) -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
) {
    val c = LocalXColors.current
    when (entry) {
        is UserEntry -> {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                Column(
                    Modifier
                        .widthIn(max = 310.dp)
                        .background(c.bubble, RoundedCornerShape(topStart = 19.dp, topEnd = 19.dp, bottomStart = 19.dp, bottomEnd = 7.dp))
                        .padding(horizontal = 14.dp, vertical = 10.dp),
                ) {
                    if (entry.plan) {
                        Text("计划", color = c.blue, fontSize = 11.sp, fontWeight = FontWeight.Medium)
                        Spacer(Modifier.height(2.dp))
                    }
                    if (entry.attachments.isNotEmpty()) {
                        AttachmentWrap(
                            namesAndSizes = entry.attachments.map { it.name to it.size },
                            onClick = { index ->
                                val a = entry.attachments.getOrNull(index) ?: return@AttachmentWrap
                                if (a.path.isNotBlank()) {
                                    onOpenPreview(PreviewRequest(PreviewSource.NodeFile(a.path, a.name)))
                                }
                            },
                        )
                        if (entry.text.isNotBlank()) Spacer(Modifier.height(6.dp))
                    }
                    if (entry.text.isNotBlank()) {
                        androidx.compose.foundation.text.selection.SelectionContainer {
                            Text(entry.text, color = c.text, style = MaterialTheme.typography.bodyMedium)
                        }
                    }
                }
            }
        }
        is ReminderEntry -> ReminderCard(entry.schedule, entry.occurrenceAt, entry.prompt)
        is CompactEntry -> {
            var open by remember(entry.id) { mutableStateOf(false) }
            Column(
                Modifier
                    .fillMaxWidth()
                    .background(c.surface, RoundedCornerShape(12.dp))
                    .border(1.dp, c.border, RoundedCornerShape(12.dp))
                    .clickable { open = !open }
                    .padding(12.dp),
            ) {
                Text(
                    if (entry.live) "正在压缩上下文…" else "已折叠 ${entry.count} 条历史消息",
                    color = c.muted, fontSize = 12.sp,
                )
                if (open && entry.summary.isNotBlank()) {
                    Spacer(Modifier.height(6.dp))
                    MarkdownText(entry.summary)
                }
            }
        }
        is AssistantEntry -> AssistantMessage(
            entry = entry,
            todoState = chat.todos,
            onOpenTask = onOpenTask,
            onOpenPreview = onOpenPreview,
        )
        else -> Unit
    }
}

@Composable
private fun AssistantMessage(
    entry: AssistantEntry,
    todoState: List<TodoItem>,
    onOpenTask: (Int) -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
) {
    val c = LocalXColors.current
    var userToggled by remember(entry.id) { mutableStateOf<Boolean?>(null) }
    val hasProcess = entry.thinking.isNotBlank() || entry.tools.isNotEmpty()
    val expanded = userToggled ?: entry.live

    Column(Modifier.fillMaxWidth()) {
        if (hasProcess) {
            val thinkingLabel = when {
                entry.thinkingRunning -> "正在思考"
                entry.thinking.isNotBlank() -> "已思考"
                else -> ""
            }
            val toolsLabel = when {
                entry.tools.isEmpty() -> ""
                entry.tools.any { it.running } -> "正在执行 ${entry.tools.size} 个步骤"
                else -> "已查看 ${entry.tools.size} 个步骤"
            }
            val summary = listOf(thinkingLabel, toolsLabel).filter { it.isNotBlank() }.joinToString(" · ")
            Row(
                Modifier
                    .fillMaxWidth()
                    .clickable { userToggled = !expanded }
                    .padding(vertical = 5.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                CenteredGlyph(if (expanded) "⌄" else "›", color = c.muted, fontSize = 13.sp, modifier = Modifier.width(18.dp))
                Text(summary.ifEmpty { "工作步骤" }, color = c.muted, fontSize = 12.sp, modifier = Modifier.weight(1f))
                if (entry.thinkingRunning) Text("…", color = c.blue)
            }
            if (expanded) {
                if (entry.thinking.isNotBlank()) {
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .padding(start = 14.dp, bottom = 6.dp)
                            .background(c.codeBg, RoundedCornerShape(8.dp))
                            .padding(10.dp),
                    ) {
                        Text("思考过程", color = c.muted, fontSize = 11.sp)
                        Spacer(Modifier.height(3.dp))
                        Text(entry.thinking, color = c.muted, style = MaterialTheme.typography.bodySmall)
                    }
                }
                for (tool in entry.tools) {
                    Box(Modifier.padding(start = 8.dp)) { ToolRow(tool) }
                }
                val todos = entry.tools.lastOrNull { it.name == "todo_write" }?.todos?.takeIf { it.isNotEmpty() } ?: todoState
                if (todos.isNotEmpty()) {
                    Column(Modifier.padding(start = 14.dp, top = 4.dp, bottom = 4.dp)) {
                        TodoChecklist(todos)
                    }
                }
            }
        }
        if (entry.retryText != null) {
            Text(entry.retryText, color = c.warn, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(vertical = 3.dp))
        }
        if (entry.text.isNotBlank()) {
            MarkdownText(entry.text)
        } else if (entry.live && entry.tools.isEmpty() && entry.thinking.isBlank() && !entry.thinkingRunning) {
            Text("正在思考…", color = c.muted, style = MaterialTheme.typography.bodyMedium, fontStyle = FontStyle.Italic, modifier = Modifier.padding(vertical = 4.dp))
        }
        if (entry.planCards.isNotEmpty()) {
            Spacer(Modifier.height(6.dp))
            for (card in entry.planCards) {
                Spacer(Modifier.height(6.dp))
                PlanCardView(card) { planCard ->
                    val source: PreviewSource = if (!planCard.path.isNullOrBlank()) {
                        PreviewSource.NodeFile(planCard.path, planCard.title.ifEmpty { "计划" } + ".md")
                    } else {
                        PreviewSource.InlineText(planCard.title.ifEmpty { "计划" } + ".md", planCard.plan.orEmpty(), "text/markdown")
                    }
                    onOpenPreview(PreviewRequest(source, fallbackMarkdown = planCard.plan))
                }
            }
        }
        if (entry.cards.isNotEmpty()) {
            Spacer(Modifier.height(4.dp))
            for (schedule in entry.cards) {
                Spacer(Modifier.height(6.dp))
                ReminderCard(schedule.copy(frequency = schedule.frequency.ifEmpty { "已创建" }), null, schedule.prompt)
            }
        }
        if (entry.taskCards.isNotEmpty()) {
            Spacer(Modifier.height(6.dp))
            for (card in entry.taskCards) {
                Spacer(Modifier.height(6.dp))
                TaskCardView(card, onOpenTask)
            }
        }
        if (entry.taskReports.isNotEmpty()) {
            Spacer(Modifier.height(6.dp))
            for (report in entry.taskReports) {
                Spacer(Modifier.height(6.dp))
                TaskReportCardView(report, onOpenTask)
            }
        }
        if (entry.presented.isNotEmpty()) {
            Spacer(Modifier.height(6.dp))
            PresentedFiles(entry.presented) { file ->
                onOpenPreview(PreviewRequest(PreviewSource.NodeFile(file.path)))
            }
        }
        if (entry.error != null) {
            Spacer(Modifier.height(6.dp))
            ErrorBanner(entry.error)
        }
    }
}

@Composable
private fun TaskListPanelInlinePlaceholder() {}

@Composable
private fun QueuePanel(queued: List<QueuedMessage>, busySend: String, onRemove: (String) -> Unit) {
    val c = LocalXColors.current
    Column(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 4.dp)
            .background(c.surface, RoundedCornerShape(14.dp))
            .border(1.dp, c.border, RoundedCornerShape(14.dp))
            .padding(horizontal = 12.dp, vertical = 8.dp),
    ) {
        Text(
            if (busySend == "now") "插话 · ${queued.size} 条" else "排队 · ${queued.size} 条",
            color = c.muted, fontSize = 12.sp,
        )
        for (item in queued) {
            Row(Modifier.fillMaxWidth().padding(top = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    item.text.ifBlank { item.attachments.joinToString("、") { it.name } },
                    style = MaterialTheme.typography.bodyMedium, maxLines = 2, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Box(Modifier.size(34.dp).clickable { onRemove(item.id) }, contentAlignment = Alignment.Center) {
                    CenteredGlyph("×", color = c.muted, fontSize = 16.sp)
                }
            }
        }
    }
}

@Composable
private fun Composer(
    chat: ChatState,
    container: AppContainer,
    speechAvailable: Boolean,
    context: Context,
    onPickFiles: () -> Unit,
    onSpeech: () -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    val busySend = container.store.getPref(ChatController.KEY_BUSY_SEND, "queue")
    val canSend = chat.draft.isNotBlank() || chat.draftAttachments.isNotEmpty()
    val running = chat.busy
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.inputBg, RoundedCornerShape(22.dp))
            .border(1.dp, c.border, RoundedCornerShape(22.dp))
            .padding(horizontal = 12.dp, vertical = 8.dp),
    ) {
        if (chat.draftAttachments.isNotEmpty()) {
            AttachmentWrap(
                namesAndSizes = chat.draftAttachments.map { it.name to it.bytes.size.toLong() },
                onRemove = { container.chatController.removeAttachment(it) },
                onClick = { index ->
                    val file = chat.draftAttachments.getOrNull(index) ?: return@AttachmentWrap
                    val uri = file.uri
                    if (uri != null) {
                        onOpenPreview(PreviewRequest(PreviewSource.LocalContent(uri, file.name, file.mime.orEmpty())))
                    }
                },
            )
            Spacer(Modifier.height(6.dp))
        }
        BasicTextField(
            value = chat.draft,
            onValueChange = { container.chatController.updateDraft(it) },
            modifier = Modifier.fillMaxWidth().heightIn(min = 28.dp, max = 120.dp),
            textStyle = MaterialTheme.typography.bodyMedium.merge(TextStyle(color = c.text)),
            cursorBrush = SolidColor(c.blue),
            maxLines = 5,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Default),
            decorationBox = { inner ->
                Box(Modifier.padding(vertical = 3.dp), contentAlignment = Alignment.CenterStart) {
                    if (chat.draft.isEmpty()) {
                        Text(
                            if (chat.planModeActive) "描述计划，或输入要完成的任务…" else "有什么可以帮忙的…",
                            color = c.muted, style = MaterialTheme.typography.bodyMedium,
                        )
                    }
                    inner()
                }
            },
        )
        Spacer(Modifier.height(4.dp))
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Box(
                Modifier.size(38.dp).clip(CircleShape).clickable { onPickFiles() },
                contentAlignment = Alignment.Center,
            ) { CenteredGlyph("＋", color = c.text, fontSize = 22.sp) }
            Box(
                Modifier
                    .clip(RoundedCornerShape(8.dp))
                    .background(if (chat.planModeActive) c.blueSoft else Color.Transparent)
                    .clickable { container.chatController.setMode(!chat.planModeActive) }
                    .padding(horizontal = 8.dp, vertical = 7.dp),
            ) {
                Text(
                    if (chat.planModeActive) "计划 ✓" else "/计划",
                    color = if (chat.planModeActive) c.blue else c.muted,
                    fontSize = 12.sp,
                )
            }
            Text(
                "压缩",
                color = c.muted, fontSize = 12.sp,
                modifier = Modifier.clip(RoundedCornerShape(8.dp)).clickable(enabled = !running) { container.chatController.compact() }.padding(horizontal = 8.dp, vertical = 7.dp),
            )
            Spacer(Modifier.weight(1f))
            if (running && !canSend) {
                // Stop button: text color background, background color icon.
                Box(
                    Modifier.size(36.dp).clip(CircleShape).background(c.text).clickable { container.chatController.abort() },
                    contentAlignment = Alignment.Center,
                ) { Text("■", color = c.bg, fontSize = 13.sp) }
            } else if (!canSend && speechAvailable) {
                Box(
                    Modifier.size(38.dp).clip(CircleShape).clickable { onSpeech() },
                    contentAlignment = Alignment.Center,
                ) { Text("🎙", fontSize = 18.sp) }
            } else {
                val enabled = canSend && !chat.submitting
                val bg = if (enabled) c.text else c.border
                val fg = if (enabled) c.bg else c.muted
                Box(
                    Modifier.size(36.dp).clip(CircleShape).background(bg).clickable(enabled = enabled) {
                        container.chatController.sendCurrentDraft()
                    },
                    contentAlignment = Alignment.Center,
                ) {
                    Text(if (chat.submitting) "…" else "↑", color = fg, fontSize = 17.sp, fontWeight = FontWeight.Bold)
                }
            }
        }
        if (running) {
            Text(
                if (busySend == "now") "发送将立即插话到当前运行" else "发送将排队，当前回复结束后自动发出",
                color = c.muted, fontSize = 10.sp,
                modifier = Modifier.padding(top = 2.dp, start = 4.dp),
            )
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

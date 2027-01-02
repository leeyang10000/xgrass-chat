package com.xgrass.chat.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.clickable
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.draw.rotate
import androidx.compose.material.icons.outlined.ExpandMore
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Archive
import androidx.compose.material.icons.outlined.Assignment
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.FormatQuote
import androidx.compose.material.icons.outlined.Memory
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.SelectAll
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material.icons.outlined.Sync
import androidx.compose.material.icons.outlined.VolumeUp
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.xgrass.chat.data.AppMessageView
import com.xgrass.chat.data.PreviewSource
import com.xgrass.chat.data.TodoItem
import com.xgrass.chat.data.WorkerSummaryCard
import com.xgrass.chat.data.WorkspaceChangesView
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.CitationAnswerScope
import com.xgrass.chat.domain.CitationSheetRequest
import com.xgrass.chat.domain.ChatEntry
import com.xgrass.chat.domain.answerScopeForEntry
import com.xgrass.chat.domain.answerScopeForWorkerSummary
import com.xgrass.chat.domain.visibleCitationNumbers
import com.xgrass.chat.domain.CompactEntry
import com.xgrass.chat.domain.JobEntry
import com.xgrass.chat.domain.PreviewKindClassifier
import com.xgrass.chat.domain.ReminderEntry
import com.xgrass.chat.domain.TurnFooterTarget
import com.xgrass.chat.domain.UserEntry
import com.xgrass.chat.domain.copyText
import com.xgrass.chat.domain.TaskMentionRef
import com.xgrass.chat.domain.defaultProcessExpanded
import com.xgrass.chat.domain.deriveTurnFooters
import com.xgrass.chat.domain.lastUserEntryIndex
import com.xgrass.chat.domain.visibleReplyText
import com.xgrass.chat.domain.taskMentionLabel
import com.xgrass.chat.domain.taskMentionsFromEntry
import com.xgrass.chat.ui.BrandMark
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalPresentationPolicy
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.PreviewRequest
import com.xgrass.chat.ui.TimelineRowKind
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.UiSpace
import com.xgrass.chat.ui.XType
import com.xgrass.chat.ui.apps.AppIcon
import com.xgrass.chat.ui.apps.LocalAppLogoRevs
import com.xgrass.chat.ui.timelineGapBefore

internal fun rowKind(entry: ChatEntry): TimelineRowKind = when (entry) {
    is UserEntry -> TimelineRowKind.User
    is ReminderEntry -> TimelineRowKind.Reminder
    is CompactEntry -> TimelineRowKind.Compact
    is JobEntry -> TimelineRowKind.AssistantProcess
    is AssistantEntry -> when {
        entry.text.isNotBlank() -> TimelineRowKind.AssistantBody
        entry.taskCards.isNotEmpty() || entry.taskReports.isNotEmpty() -> TimelineRowKind.TaskOrReport
            entry.planCards.isNotEmpty() || entry.presented.isNotEmpty() || entry.workspaceChanges.isNotEmpty() ||
            entry.appMessages.isNotEmpty() || entry.workerSummary != null -> TimelineRowKind.AssistantCard
        else -> TimelineRowKind.AssistantProcess
    }
}

@Composable
@OptIn(ExperimentalFoundationApi::class)
fun ChatTimeline(
    entries: List<ChatEntry>,
    todos: List<TodoItem>,
    listState: LazyListState,
    onOpenTask: (Int) -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
    onOpenApp: (String) -> Unit = {},
    onQuote: (String) -> Unit = {},
    onSpeak: (String, String) -> Unit = { _, _ -> },
    onRevealProcess: (AssistantEntry) -> Unit = {},
    onOpenCitation: (CitationSheetRequest) -> Unit = {},
    onSelectingChange: (Boolean) -> Unit = {},
    topReserve: Dp = 0.dp,
    bottomReserve: Dp = 0.dp,
) {
    val footers = remember(entries) { deriveTurnFooters(entries) }
    val latestAssistantId = remember(entries) { entries.lastOrNull { it is AssistantEntry }?.id }
    val lastUserIndex = remember(entries) { lastUserEntryIndex(entries) }
    var selection by remember { mutableStateOf<MessageSelectionRequest?>(null) }
    val registry = remember { MessageTextRegistry() }
    var host by remember { mutableStateOf<LayoutCoordinates?>(null) }
    var lastPressWindow by remember { mutableStateOf(Offset.Zero) }
    val selecting = selection != null
    LaunchedEffect(selecting) { onSelectingChange(selecting) }
    Box(
        Modifier
            .fillMaxSize()
            .onGloballyPositioned { host = it }
            .pointerInput(Unit) {
                awaitPointerEventScope {
                    while (true) {
                        val event = awaitPointerEvent(PointerEventPass.Initial)
                        val change = event.changes.firstOrNull() ?: continue
                        if (change.changedToDown()) {
                            lastPressWindow = host?.localToWindow(change.position) ?: change.position
                        }
                    }
                }
            },
    ) {
        LazyColumn(
            state = listState,
            userScrollEnabled = !selecting,
            modifier = Modifier.fillMaxSize().transcriptSource(),
            contentPadding = PaddingValues(
                top = topReserve + UiMetrics.transcriptTopGap.dp,
                bottom = bottomReserve + UiMetrics.transcriptBottomGap.dp,
            ),
        ) {
            itemsIndexed(entries, key = { _, entry -> entry.id }, contentType = { _, entry -> rowKind(entry) }) { index, entry ->
                val previous = entries.getOrNull(index - 1)?.let(::rowKind)
                val gap = timelineGapBefore(previous, rowKind(entry)).dp
                Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.TopCenter) {
                    Box(
                        Modifier.widthIn(max = UiMetrics.columnMaxWidth.dp).fillMaxWidth()
                            .padding(top = gap).padding(horizontal = UiMetrics.readingGutter.dp),
                    ) {
                        when (entry) {
                            is UserEntry -> UserMessage(
                                entry,
                                onOpenPreview,
                                onQuote,
                                selecting = selection?.id == entry.id,
                                registry = registry,
                                onSelect = {
                                    registry.clear()
                                    selection = MessageSelectionRequest(entry.id, lastPressWindow, user = true)
                                },
                            )
                            is ReminderEntry -> ReminderCard(entry.schedule, entry.occurrenceAt, entry.prompt, chatStyle = true)
                            is CompactEntry -> CompactSummary(entry)
                            is JobEntry -> JobMessage(entry)
                            is AssistantEntry -> {
                                val stale = index < lastUserIndex
                                val display = if (stale && (entry.live || !entry.finalized || entry.thinkingRunning)) {
                                    entry.copy(live = false, finalized = true, thinkingRunning = false)
                                } else entry
                                AssistantMessage(
                                    entry = display,
                                    footer = footers[display.id],
                                    todos = if (display.live && index == entries.lastIndex) todos else emptyList(),
                                    isLatest = display.id == latestAssistantId,
                                    selecting = selection?.id == display.id,
                                    registry = registry,
                                    onSelect = {
                                        registry.clear()
                                        selection = MessageSelectionRequest(display.id, lastPressWindow, user = false)
                                    },
                                    onOpenTask = onOpenTask,
                                    onOpenPreview = onOpenPreview,
                                    onOpenApp = onOpenApp,
                                    onQuote = onQuote,
                                    onSpeak = onSpeak,
                                    onRevealProcess = onRevealProcess,
                                    onOpenCitation = onOpenCitation,
                                )
                            }
                        }
                    }
                }
            }
        }
        val request = selection
        val coords = host
        if (request != null && coords != null && coords.isAttached) {
            MessageSelectionOverlay(
                request = request,
                registry = registry,
                host = coords,
                onDismiss = {
                    selection = null
                    registry.clear()
                },
            )
        }
    }
}

@Composable
@OptIn(ExperimentalFoundationApi::class)
private fun UserMessage(
    entry: UserEntry,
    onOpenPreview: (PreviewRequest) -> Unit,
    onQuote: (String) -> Unit,
    selecting: Boolean,
    registry: MessageTextRegistry,
    onSelect: () -> Unit,
) {
    val c = LocalXColors.current
    val scale = chatFontScale()
    BoxWithConstraints(Modifier.fillMaxWidth(), contentAlignment = Alignment.TopEnd) {
        val maxBubble = (maxWidth * UiMetrics.userBubbleMaxFraction).coerceIn(96.dp, 525.dp)
        Column(Modifier.widthIn(max = maxBubble), horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            for (file in entry.attachments) {
                UserAttachment(file) {
                    if (file.path.isNotBlank()) {
                        val name = file.name.ifBlank { file.path.substringAfterLast('/').substringAfterLast('\\') }
                        onOpenPreview(PreviewRequest(PreviewSource.NodeFile(file.path, name, PreviewKindClassifier.mimeForExtension(name))))
                    }
                }
            }
            if (entry.text.isNotBlank()) {
                val shape = RoundedCornerShape(UiMetrics.userBubbleRadius.dp)
                var menu by remember { mutableStateOf(false) }
                var layout by remember(entry.id) { mutableStateOf<TextLayoutResult?>(null) }
                var coords by remember { mutableStateOf<LayoutCoordinates?>(null) }
                Column(
                    Modifier.background(c.userBubble, shape)
                        .then(
                            if (selecting) Modifier
                            else Modifier.combinedClickable(onClick = {}, onLongClick = { menu = true }),
                        )
                        .padding(horizontal = UiMetrics.userBubblePaddingH.dp, vertical = UiMetrics.userBubblePaddingV.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    if (entry.plan) {
                        Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                            Icon(Icons.Outlined.Assignment, null, tint = c.userBubbleForeground, modifier = Modifier.size(12.dp))
                            Text(if (LocalAppLocale.current == "en") "Plan mode" else "计划模式", color = c.userBubbleForeground,
                                style = XType.base(10f * scale, 1.35f, FontWeight.SemiBold))
                        }
                    }
                    CompositionLocalProvider(LocalMessageTextRegistry provides registry.takeIf { selecting }) {
                        MessageTextLayoutReporter(entry.id, entry.text, layout, coords)
                        val body: @Composable () -> Unit = {
                            Text(
                                entry.text,
                                color = c.userBubbleForeground,
                                style = XType.chatBody(scale),
                                onTextLayout = { layout = it },
                                modifier = Modifier.onGloballyPositioned { coords = it },
                            )
                        }
                        if (selecting) body() else SelectionContainer { body() }
                    }
                    MessageActionMenu(
                        expanded = menu,
                        onDismiss = { menu = false },
                        copyText = entry.text,
                        quoteText = entry.text,
                        onQuote = onQuote,
                        onSelect = onSelect,
                    )
                }
            }
        }
    }
}

@Composable
private fun MessageActionMenu(
    expanded: Boolean,
    onDismiss: () -> Unit,
    copyText: String,
    quoteText: String,
    onQuote: (String) -> Unit,
    onSpeak: ((String) -> Unit)? = null,
    onSelect: () -> Unit,
) {
    val en = LocalAppLocale.current == "en"
    val clipboard = LocalClipboardManager.current
    DropdownMenu(expanded = expanded, onDismissRequest = onDismiss) {
        DropdownMenuItem(
            text = { Text(if (en) "Select text" else "选择") },
            leadingIcon = { Icon(Icons.Outlined.SelectAll, contentDescription = null) },
            onClick = {
                onDismiss()
                onSelect()
            },
        )
        DropdownMenuItem(
            text = { Text(if (en) "Copy" else "复制") },
            leadingIcon = { Icon(Icons.Outlined.ContentCopy, contentDescription = null) },
            onClick = {
                onDismiss()
                clipboard.setText(AnnotatedString(copyText))
            },
        )
        if (onSpeak != null && copyText.isNotBlank()) {
            DropdownMenuItem(
                text = { Text(if (en) "Speak" else "朗读") },
                leadingIcon = { Icon(Icons.Outlined.VolumeUp, contentDescription = null) },
                onClick = {
                    onDismiss()
                    onSpeak(copyText)
                },
            )
        }
        DropdownMenuItem(
            text = { Text(if (en) "Quote" else "引用") },
            leadingIcon = { Icon(Icons.Outlined.FormatQuote, contentDescription = null) },
            onClick = {
                onDismiss()
                onQuote(quoteText)
            },
        )
    }
}

@Composable
private fun CompactSummary(entry: CompactEntry) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val body = entry.summary.trim()
    var expanded by rememberSaveable(entry.id) { mutableStateOf(false) }
    val label = when {
        entry.count > 0 -> if (en) "Compacted ${entry.count} messages" else "已压缩 ${entry.count} 条历史"
        entry.live -> if (en) "Background compaction submitted; you can keep chatting." else "已提交后台压缩，可继续聊天。"
        else -> if (en) "Compacted history" else "已压缩历史"
    }
    val action = if (expanded) (if (en) "Collapse compacted history" else "折叠压缩摘要") else (if (en) "Expand compacted history" else "展开压缩摘要")
    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
        Row(
            Modifier
                .heightIn(min = 44.dp)
                .then(
                    if (body.isNotBlank()) {
                        Modifier.clickable(role = Role.Button, onClickLabel = action) { expanded = !expanded }
                    } else {
                        Modifier
                    },
                )
                .padding(horizontal = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Icon(
                if (entry.live) Icons.Outlined.Sync else Icons.Outlined.Archive,
                contentDescription = null,
                tint = c.caption,
                modifier = Modifier.size(14.dp),
            )
            Text(label, color = c.caption, style = XType.base(12f * chatFontScale(), 1.35f))
            if (entry.live) {
                Text(
                    if (en) "Compacting context…" else "正在压缩上下文",
                    color = c.blue,
                    style = XType.base(12f * chatFontScale(), 1.35f),
                )
            }
            if (body.isNotBlank()) {
                Icon(
                    Icons.Outlined.ExpandMore,
                    contentDescription = null,
                    tint = c.caption,
                    modifier = Modifier.size(14.dp).rotate(if (expanded) 180f else 0f),
                )
            }
        }
        if (expanded && body.isNotBlank()) {
            ChatMarkdownText(
                text = body,
                messageKey = "${entry.id}#compact",
                compact = true,
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = 6.dp)
                    .heightIn(max = 320.dp)
                    .verticalScroll(rememberScrollState())
                    .background(c.surface, RoundedCornerShape(UiRadius.md))
                    .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
                    .padding(horizontal = 12.dp, vertical = 10.dp),
            )
        }
    }
}

@Composable
private fun AssistantTaskMentionLines(
    mentions: List<TaskMentionRef>,
    onOpenTask: (Int) -> Unit,
) {
    Column(Modifier.wrapContentWidth(Alignment.Start), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        for (task in mentions) TaskMentionLine(task, onOpenTask)
    }
}

@Composable
private fun TurnTaskHeader(task: TaskMentionRef, onOpenTask: (Int) -> Unit) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    val scale = chatFontScale()
    val status = if (task.status == "aborted") "interrupted" else task.status.ifBlank { "completed" }
    val tone = when (status) {
        "completed" -> c.green
        "failed" -> c.red
        "interrupted" -> c.amber
        else -> c.tertiary
    }
    val label = taskMentionLabel(task, locale)
    val open = if (locale == "en") "Open $label" else "打开$label"
    Row(
        Modifier.wrapContentWidth(Alignment.Start).heightIn(min = 32.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(
            localizedTaskStatus(status),
            color = tone,
            fontWeight = FontWeight.Medium,
            style = XType.base(12f * scale, 1.5f, FontWeight.Medium),
            modifier = Modifier
                .background(tone.copy(alpha = 0.12f), RoundedCornerShape(UiRadius.pill))
                .padding(horizontal = 8.dp, vertical = 3.dp),
        )
        Row(
            Modifier
                .clip(RoundedCornerShape(UiRadius.sm))
                .clickable(role = Role.Button, onClickLabel = open, onClick = { onOpenTask(task.taskId) })
                .heightIn(min = 32.dp)
                .padding(horizontal = 6.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(
                if (locale == "en") "Task #${task.taskId}" else "任务 #${task.taskId}",
                color = c.text,
                fontWeight = FontWeight.SemiBold,
                style = XType.base(13f * scale, 1.5f, FontWeight.SemiBold),
                maxLines = 1,
            )
            if (task.subAgentName.isNotBlank()) {
                Text("·", color = c.tertiary, style = XType.base(13f * scale, 1.5f))
                Text(
                    task.subAgentName,
                    color = c.secondary,
                    fontWeight = FontWeight.Medium,
                    style = XType.base(13f * scale, 1.5f, FontWeight.Medium),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun TaskMentionLine(task: TaskMentionRef, onOpenTask: (Int) -> Unit) {
    Row(Modifier.wrapContentWidth(Alignment.Start).heightIn(min = 32.dp), verticalAlignment = Alignment.CenterVertically) {
        TaskMentionChip(task, onClick = { onOpenTask(task.taskId) })
    }
}

@Composable
internal fun TaskMentionChip(task: TaskMentionRef, onClick: () -> Unit) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    val label = taskMentionLabel(task, locale)
    val open = if (locale == "en") "Open $label" else "打开$label"
    Text(
        label,
        color = c.blue,
        fontWeight = FontWeight.SemiBold,
        style = XType.chatBody(chatFontScale()),
        modifier = Modifier
            .clip(RoundedCornerShape(4.dp))
            .background(c.blueSoft)
            .clickable(role = Role.Button, onClickLabel = open, onClick = onClick)
            .padding(horizontal = 6.dp, vertical = 1.dp),
    )
}

@Composable
private fun JobMessage(entry: JobEntry) {
    val c = LocalXColors.current
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(c.surface)
            .padding(horizontal = 12.dp, vertical = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Outlined.Settings, null, tint = c.tertiary, modifier = Modifier.size(16.dp))
        Text(entry.label, color = c.text, style = XType.base(13f * chatFontScale(), 1.35f, FontWeight.Medium),
            maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
        Text(entry.status, color = c.tertiary, style = XType.micro(chatFontScale()))
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun AssistantMessage(
    entry: AssistantEntry,
    footer: TurnFooterTarget?,
    todos: List<TodoItem>,
    isLatest: Boolean,
    selecting: Boolean,
    registry: MessageTextRegistry,
    onSelect: () -> Unit,
    onOpenTask: (Int) -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
    @Suppress("UNUSED_PARAMETER") onOpenApp: (String) -> Unit,
    onQuote: (String) -> Unit = {},
    onSpeak: (String, String) -> Unit = { _, _ -> },
    onRevealProcess: (AssistantEntry) -> Unit = {},
    onOpenCitation: (CitationSheetRequest) -> Unit = {},
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val policy = LocalPresentationPolicy.current
    var userOverride by rememberSaveable(entry.id) { mutableStateOf<Boolean?>(null) }
    LaunchedEffect(entry.live, policy.mode, policy.collapseTiming, policy.foldCompletedTurns, isLatest) {
        userOverride = null
    }
    val processExpanded = userOverride ?: defaultProcessExpanded(policy, entry.live, isLatest)
    val hasProcess = entry.hasProcessBar || todos.isNotEmpty()
    val body = visibleReplyText(entry, policy, processExpanded)
    val mainScope = remember(entry.taskReports, entry.citations) { answerScopeForEntry(entry) }
    val summary = entry.workerSummary
    val summaryScope = remember(summary, entry.citations) {
        if (summary != null) answerScopeForWorkerSummary(entry, summary) else CitationAnswerScope()
    }
    val visibleCitations = remember(body, mainScope, summary, summaryScope) {
        val numbers = LinkedHashSet<Int>()
        if (body.isNotBlank()) numbers.addAll(visibleCitationNumbers(body, mainScope))
        if (summary != null && summary.summary.isNotBlank()) numbers.addAll(visibleCitationNumbers(summary.summary, summaryScope))
        numbers.sorted()
    }
    val entryCitationScope = if (body.isNotBlank() || summary == null) mainScope else summaryScope
    val openSingleMain: (Int) -> Unit = remember(entry.id, mainScope, onOpenCitation) {
        { number -> onOpenCitation(CitationSheetRequest.Single(entry.id, number, mainScope)) }
    }
    val openSingleSummary: (Int) -> Unit = remember(entry.id, summaryScope, onOpenCitation) {
        { number -> onOpenCitation(CitationSheetRequest.Single(entry.id, number, summaryScope)) }
    }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(UiSpace.inTurn)) {
        val mentions = remember(entry.taskCards, entry.taskReports) {
            taskMentionsFromEntry(entry.taskCards, entry.taskReports)
        }
        val headerTasks = remember(entry.taskReports) {
            taskMentionsFromEntry(emptyList(), entry.taskReports)
        }
        val headerIds = remember(headerTasks) { headerTasks.map { it.taskId }.toSet() }
        for (task in headerTasks) {
            key("turn-task-${task.taskId}") {
                Box(Modifier.padding(vertical = UiSpace.md)) { TurnTaskHeader(task, onOpenTask) }
            }
        }
        if (hasProcess) {
            ChatProcess(
                entry,
                todos,
                expanded = processExpanded,
                onToggle = { userOverride = !processExpanded },
                onRevealProcess = if (entry.processSeqs.isNotEmpty()) ({ onRevealProcess(entry) }) else null,
            )
        }
        entry.retryText?.let {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Icon(Icons.Outlined.Refresh, null, tint = c.amber, modifier = Modifier.size(14.dp))
                Text(it, color = c.amber, style = MaterialTheme.typography.bodySmall)
            }
        }
        if (body.isNotBlank()) {
            var menu by remember { mutableStateOf(false) }
            val copyPayload = entry.copyText().ifBlank { entry.text }
            Box(
                Modifier.then(
                    if (selecting) Modifier
                    else Modifier.combinedClickable(onClick = {}, onLongClick = { menu = true }),
                ),
            ) {
                CompositionLocalProvider(LocalMessageTextRegistry provides registry.takeIf { selecting }) {
                    AssistantMarkdownBubble(
                        body,
                        messageKey = entry.id,
                        selectable = !selecting,
                        tasks = mentions,
                        onOpenTask = onOpenTask,
                        citationScope = mainScope,
                        onOpenCitation = openSingleMain,
                    )
                }
                MessageActionMenu(
                    expanded = menu,
                    onDismiss = { menu = false },
                    copyText = copyPayload,
                    quoteText = entry.text,
                    onQuote = onQuote,
                    onSpeak = { onSpeak(it, entry.id) },
                    onSelect = onSelect,
                )
            }
        } else {
            val leftover = mentions.filter { it.taskId !in headerIds }
            if (leftover.isNotEmpty()) AssistantTaskMentionLines(leftover, onOpenTask)
        }
        entry.error?.let { ErrorBanner(it) }
        for (card in entry.planCards) {
            PlanCardView(card) { planCard ->
                val name = planCard.title.ifEmpty { if (en) "Plan" else "计划" } + ".md"
                val source = if (!planCard.path.isNullOrBlank()) PreviewSource.NodeFile(planCard.path, name, "text/markdown")
                    else PreviewSource.InlineText(name, planCard.plan.orEmpty(), "text/markdown")
                onOpenPreview(PreviewRequest(source))
            }
        }
        for (schedule in entry.cards) ReminderCard(schedule, schedule.nextAt, schedule.prompt, chatStyle = true)
        entry.workerSummary?.let {
            WorkerSummaryCardView(
                it,
                entry.id,
                citationScope = summaryScope,
                onOpenCitation = openSingleSummary,
            )
        }
        if (entry.presented.isNotEmpty()) {
            PresentedFiles(entry.presented, chatStyle = true) { file -> onOpenPreview(PreviewRequest(PreviewSource.NodeFile(file.path))) }
        }
        for (changes in entry.workspaceChanges) WorkspaceChangesCardView(changes, onOpenPreview)
        for (message in entry.appMessages) key(message.id) { AppMessageCardView(message, entry.id) }
        if (!entry.live && (entry.stopReason == "aborted" || entry.stopReason == "interrupted")) {
            val shape = RoundedCornerShape(UiRadius.pill)
            Text(
                if (entry.stopReason == "interrupted") (if (en) "Paused" else "已暂停") else (if (en) "Stopped" else "已停止"),
                color = c.amber, style = XType.micro(chatFontScale()), fontWeight = FontWeight.Medium,
                modifier = Modifier.background(c.amber.copy(alpha = 0.12f), shape)
                    .border(UiRadius.hairline, c.amber.copy(alpha = 0.3f), shape).padding(horizontal = 8.dp, vertical = 3.dp),
            )
        }
        if (entry.live) RunningStatus(entry)
        if (!entry.live && visibleCitations.isNotEmpty()) {
            CitationSourcesRow(
                visibleNumbers = visibleCitations,
                scope = entryCitationScope,
                answerId = entry.id,
                onOpen = onOpenCitation,
            )
        }
        if (footer != null) ReplyActionRow(target = footer, onSpeak = onSpeak)
    }
}

@Composable
private fun WorkerSummaryCardView(
    summary: WorkerSummaryCard,
    messageKey: String,
    citationScope: CitationAnswerScope = CitationAnswerScope(),
    onOpenCitation: ((Int) -> Unit)? = null,
) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(UiRadius.md)
    Column(
        Modifier.fillMaxWidth().background(c.surface, shape).border(UiRadius.hairline, c.border, shape)
            .padding(start = 14.dp, end = 14.dp, top = 12.dp, bottom = 14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        val title = summary.title?.trim().orEmpty()
        if (title.isNotEmpty() || summary.summary.isNotBlank()) {
            CollapsibleMarkdownText(
                text = summary.summary,
                messageKey = "$messageKey#worker",
                citationScope = citationScope,
                onOpenCitation = onOpenCitation,
                leading = if (title.isEmpty()) null else {
                    {
                        Icon(Icons.Outlined.Memory, null, tint = c.green, modifier = Modifier.size(16.dp))
                        Text(
                            title,
                            color = c.text,
                            style = XType.base(13.5f * chatFontScale(), 1.4f, FontWeight.SemiBold),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f).padding(start = 6.dp, end = 8.dp),
                        )
                    }
                },
            )
        }
    }
}

@Composable
private fun WorkspaceChangesCardView(changes: WorkspaceChangesView, onOpenPreview: (PreviewRequest) -> Unit) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val scale = chatFontScale()
    Column(Modifier.fillMaxWidth().background(c.bgSoft, RoundedCornerShape(UiRadius.md)).padding(12.dp)) {
        val title = if (en) "Workspace changes" else "工作区变更"
        val count = if (en) "${changes.total} files" else "${changes.total} 个文件"
        Text("$title · +${changes.added} −${changes.deleted} · $count", color = c.secondary, style = XType.caption(scale), fontWeight = FontWeight.SemiBold)
        for (file in changes.files.take(8)) {
            Row(
                Modifier.fillMaxWidth().clickable(enabled = file.path.isNotBlank(), role = Role.Button) {
                    onOpenPreview(PreviewRequest(PreviewSource.NodeFile(file.path)))
                }.padding(vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(file.display.ifBlank { file.path }, color = c.text, style = XType.caption(scale), maxLines = 1,
                    overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                Spacer(Modifier.width(8.dp))
                Text("+${file.added} −${file.deleted}", color = c.tertiary, style = XType.micro(scale))
            }
        }
    }
}

@Composable
private fun AppMessageCardView(message: AppMessageView, messageKey: String) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val scale = chatFontScale()
    Column(
        Modifier.fillMaxWidth().background(c.bgSoft, RoundedCornerShape(UiRadius.md)).padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            AppIcon(icon = message.appIcon, size = 18.dp, appKey = message.appKey.ifBlank { null }, logo = LocalAppLogoRevs.current[message.appKey])
            Text(message.appName.ifBlank { message.appKey.ifBlank { if (en) "App message" else "应用消息" } },
                color = c.tertiary, style = XType.micro(scale), fontWeight = FontWeight.SemiBold, maxLines = 1,
                overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
        }
        val body = message.markdown?.takeIf { it.isNotBlank() } ?: message.text
        if (body.isNotBlank()) ChatMarkdownText(body, messageKey = "$messageKey#app-${message.id}")
    }
}

@Composable
fun LoadingChatState(topReserve: Dp = 0.dp, bottomReserve: Dp = 0.dp) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val title = if (en) "Loading conversation" else "正在加载对话"
    BoxWithConstraints(Modifier.fillMaxSize().padding(top = topReserve, bottom = bottomReserve)) {
        Column(
            Modifier
                .fillMaxWidth()
                .heightIn(min = maxHeight)
                .verticalScroll(rememberScrollState())
                .semantics {
                    liveRegion = LiveRegionMode.Polite
                    contentDescription = title
                }
                .padding(horizontal = 24.dp, vertical = 16.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center,
        ) {
            CircularProgressIndicator(Modifier.size(28.dp), color = c.blue, strokeWidth = 2.dp)
            Spacer(Modifier.size(16.dp))
            Text(title, style = XType.title16(chatFontScale()), color = c.text)
            Text(
                if (en) "Fetching data from the node…" else "正在从节点获取数据…",
                color = c.tertiary,
                style = MaterialTheme.typography.bodySmall,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(top = 8.dp),
            )
        }
    }
}

@Composable
fun EmptyChatState(topReserve: Dp = 0.dp, bottomReserve: Dp = 0.dp, hint: String? = null) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    BoxWithConstraints(Modifier.fillMaxSize().padding(top = topReserve, bottom = bottomReserve)) {
        Column(
            Modifier
                .fillMaxWidth()
                .heightIn(min = maxHeight)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 24.dp, vertical = 16.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterVertically),
        ) {
            BrandMark(40.dp)
            if (hint != null) {
                Text(hint, style = XType.body(chatFontScale()), color = c.secondary, textAlign = TextAlign.Center)
            } else {
                Text(if (en) "Start a conversation" else "开始一段对话", style = XType.title16(chatFontScale()), color = c.text)
                Text(
                    if (en) "For example: Explore the workspace / Summarize this week's progress / Check whether project tests pass"
                    else "例如：看看工作区里有什么 / 帮我整理本周进展 / 检查项目测试是否通过",
                    color = c.tertiary, style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center,
                )
            }
        }
    }
}

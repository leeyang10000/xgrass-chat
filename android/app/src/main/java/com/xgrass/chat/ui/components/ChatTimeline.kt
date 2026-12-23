@file:OptIn(ExperimentalLayoutApi::class, ExperimentalFoundationApi::class)

package com.xgrass.chat.ui.components

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.ExpandMore
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xgrass.chat.data.PreviewSource
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.ChatEntry
import com.xgrass.chat.domain.ChatState
import com.xgrass.chat.domain.CompactEntry
import com.xgrass.chat.domain.ReminderEntry
import com.xgrass.chat.domain.TurnFooterTarget
import com.xgrass.chat.domain.UserEntry
import com.xgrass.chat.domain.deriveTurnFooters
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.PreviewRequest
import com.xgrass.chat.ui.TimelineRowKind
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.UiSpace
import com.xgrass.chat.ui.XType
import com.xgrass.chat.ui.timelineGapBefore
import kotlinx.coroutines.launch

/** Maximum outer box width: 720dp text column plus 2 x 16dp gutters. */
private val ReadingOuterMaxWidth = (UiMetrics.readingMaxWidth + UiMetrics.readingGutter * 2f).dp

private fun rowKind(entry: ChatEntry): TimelineRowKind = when (entry) {
    is UserEntry -> TimelineRowKind.User
    is ReminderEntry -> TimelineRowKind.Reminder
    is CompactEntry -> TimelineRowKind.Compact
    is AssistantEntry -> when {
        entry.thinking.isNotBlank() || entry.tools.isNotEmpty() -> TimelineRowKind.AssistantProcess
        entry.text.isNotBlank() -> TimelineRowKind.AssistantBody
        else -> TimelineRowKind.AssistantCard
    }
    else -> TimelineRowKind.AssistantBody
}

@Composable
fun ChatTimeline(
    entries: List<ChatEntry>,
    chat: ChatState,
    listState: LazyListState,
    hasMore: Boolean,
    loadingOlder: Boolean,
    onLoadOlder: () -> Unit,
    onOpenTask: (Int) -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
) {
    val locale = LocalAppLocale.current
    val footers = remember(entries) { deriveTurnFooters(entries) }
    val kinds = remember(entries) { entries.map(::rowKind) }

    LazyColumn(
        state = listState,
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(top = UiSpace.xs, bottom = UiSpace.md),
    ) {
        if (hasMore || loadingOlder) {
            item(key = "older") {
                Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                    if (loadingOlder) {
                        Text(
                            if (locale == "en") "Loading earlier messages…" else "正在加载更早消息…",
                            color = com.xgrass.chat.ui.LocalXColors.current.tertiary,
                            style = XType.caption(),
                            modifier = Modifier.padding(vertical = 10.dp),
                        )
                    } else {
                        val c = com.xgrass.chat.ui.LocalXColors.current
                        Text(
                            if (locale == "en") "Load earlier messages" else "加载更早消息",
                            color = c.blue,
                            style = XType.base(13f, 1.5f),
                            modifier = Modifier
                                .heightIn(min = 48.dp)
                                .clickable(onClick = onLoadOlder)
                                .padding(horizontal = 16.dp, vertical = 12.dp),
                        )
                    }
                }
            }
        }
        itemsIndexed(entries, key = { _, entry -> entry.id }) { index, entry ->
            val current = kinds.getOrElse(index) { rowKind(entry) }
            val previous = if (index == 0) {
                if (hasMore || loadingOlder) TimelineRowKind.HistoryEdge else null
            } else {
                kinds.getOrNull(index - 1)
            }
            val gap = timelineGapBefore(previous, current)
            Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.TopCenter) {
                Box(
                    Modifier
                        .widthIn(max = ReadingOuterMaxWidth)
                        .fillMaxWidth()
                        .padding(top = gap.dp),
                ) {
                    TimelineEntry(
                        entry = entry,
                        chat = chat,
                        footer = footers[entry.id],
                        onOpenTask = onOpenTask,
                        onOpenPreview = onOpenPreview,
                    )
                }
            }
        }
    }
}

@Composable
private fun TimelineEntry(
    entry: ChatEntry,
    chat: ChatState,
    footer: TurnFooterTarget?,
    onOpenTask: (Int) -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
) {
    val c = LocalXColors.current
    when (entry) {
        is UserEntry -> UserMessage(entry, onOpenPreview)
        is ReminderEntry -> ReminderCard(
            entry.schedule,
            entry.occurrenceAt,
            entry.prompt,
            modifier = Modifier.padding(horizontal = UiMetrics.readingGutter.dp),
        )
        is CompactEntry -> CompactSummary(entry)
        is AssistantEntry -> AssistantMessage(
            entry = entry,
            footer = footer,
            todoState = chat.todos,
            onOpenTask = onOpenTask,
            onOpenPreview = onOpenPreview,
        )
        else -> Unit
    }
}

@Composable
private fun UserMessage(entry: UserEntry, onOpenPreview: (PreviewRequest) -> Unit) {
    val c = LocalXColors.current
    BoxWithConstraints(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = UiMetrics.readingGutter.dp),
    ) {
        val maxBubble = maxWidth * UiMetrics.userBubbleMaxFraction
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            Column(
                Modifier.widthIn(max = maxBubble),
                horizontalAlignment = Alignment.End,
            ) {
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
                    if (entry.text.isNotBlank()) Spacer(Modifier.height(UiMetrics.userBubbleAttachmentGap.dp))
                }
                if (entry.text.isNotBlank()) {
                    Column(
                        Modifier
                            .background(c.bubble, RoundedCornerShape(UiMetrics.userBubbleRadius.dp))
                            .padding(
                                horizontal = UiMetrics.userBubblePaddingH.dp,
                                vertical = UiMetrics.userBubblePaddingV.dp,
                            ),
                    ) {
                        if (entry.plan) {
                            Text(
                                if (LocalAppLocale.current == "en") "Plan" else "计划",
                                color = c.blue,
                                style = XType.micro(),
                                fontWeight = FontWeight.Medium,
                                modifier = Modifier.padding(bottom = 2.dp),
                            )
                        }
                        SelectionContainer {
                            Text(
                                entry.text,
                                color = c.text,
                                style = MaterialTheme.typography.bodyLarge,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun CompactSummary(entry: CompactEntry) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    var open by remember(entry.id) { mutableStateOf(false) }
    Column(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = UiMetrics.readingGutter.dp)
            .background(c.surface, RoundedCornerShape(UiRadius.md))
            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
            .clickable { open = !open }
            .padding(horizontal = 14.dp, vertical = 12.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Icon(
                Icons.Outlined.ExpandMore,
                contentDescription = null,
                tint = c.tertiary,
                modifier = Modifier.size(16.dp).rotate(if (open) 180f else 0f),
            )
            Spacer(Modifier.width(6.dp))
            Text(
                if (entry.live) {
                    if (locale == "en") "Compacting context…" else "正在压缩上下文…"
                } else {
                    if (locale == "en") "Folded ${entry.count} earlier messages" else "已折叠 ${entry.count} 条历史消息"
                },
                color = c.secondary,
                style = XType.caption(),
                modifier = Modifier.weight(1f),
            )
        }
        if (open && entry.summary.isNotBlank()) {
            Spacer(Modifier.height(6.dp))
            MarkdownText(entry.summary)
        }
    }
}

@Composable
private fun AssistantMessage(
    entry: AssistantEntry,
    footer: TurnFooterTarget?,
    todoState: List<com.xgrass.chat.data.TodoItem>,
    onOpenTask: (Int) -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    var userToggled by remember(entry.id) { mutableStateOf<Boolean?>(null) }
    val hasProcess = entry.thinking.isNotBlank() || entry.tools.isNotEmpty()
    val expanded = userToggled ?: entry.live
    val scope = rememberCoroutineScope()
    val processHeader = remember(entry.id) { BringIntoViewRequester() }

    fun toggleProcess() {
        val next = !expanded
        userToggled = next
        scope.launch {
            runCatching {
                processHeader.bringIntoView()
            }
        }
    }

    Column(Modifier.fillMaxWidth()) {
        if (hasProcess) {
            val en = locale == "en"
            val thinkingLabel = when {
                entry.thinkingRunning -> if (en) "Thinking" else "正在思考"
                entry.thinking.isNotBlank() -> if (en) "Thought" else "已思考"
                else -> ""
            }
            val toolsLabel = when {
                entry.tools.isEmpty() -> ""
                entry.tools.any { it.running } -> if (en) "Running ${entry.tools.size} steps" else "正在执行 ${entry.tools.size} 个步骤"
                else -> if (en) "Viewed ${entry.tools.size} steps" else "已查看 ${entry.tools.size} 个步骤"
            }
            val summary = listOf(thinkingLabel, toolsLabel).filter { it.isNotBlank() }.joinToString(" · ")
            Row(
                Modifier
                    .fillMaxWidth()
                    .bringIntoViewRequester(processHeader)
                    .padding(horizontal = 8.dp)
                    .heightIn(min = UiMetrics.processMinHeight.dp)
                    .clickable { userToggled = !expanded }
                    .padding(vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(
                    Modifier.size(UiMetrics.processLead.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        Icons.Outlined.ChevronRight,
                        contentDescription = null,
                        tint = c.tertiary,
                        modifier = Modifier.size(16.dp).rotate(if (expanded) 90f else 0f),
                    )
                }
                Spacer(Modifier.width(UiMetrics.processGap.dp))
                Text(
                    summary.ifEmpty { if (en) "Process" else "工作步骤" },
                    color = c.secondary,
                    style = XType.base(14f, 1.3f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                if (entry.thinkingRunning || entry.tools.any { it.running }) {
                    Spacer(Modifier.width(6.dp))
                    StatusDot(StatusTone.Progress, size = 6)
                }
            }
            if (expanded) {
                Column(
                    Modifier
                        .fillMaxWidth()
                        .padding(start = 32.dp, end = UiMetrics.readingGutter.dp, bottom = 4.dp),
                ) {
                    if (entry.thinking.isNotBlank()) {
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .background(c.codeBg, RoundedCornerShape(UiRadius.md))
                                .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
                                .heightIn(max = UiMetrics.processDetailMaxHeight.dp)
                                .verticalScroll(rememberScrollState())
                                .padding(horizontal = 14.dp, vertical = 12.dp),
                        ) {
                            Text(
                                if (locale == "en") "Reasoning" else "思考过程",
                                color = c.tertiary,
                                style = XType.micro(),
                            )
                            Spacer(Modifier.height(4.dp))
                            Text(entry.thinking, color = c.secondary, style = XType.base(13f, 1.55f))
                        }
                        Spacer(Modifier.height(4.dp))
                    }
                    for (tool in entry.tools) {
                        ToolRow(tool)
                    }
                    val todos = entry.tools.lastOrNull { it.name == "todo_write" }?.todos?.takeIf { it.isNotEmpty() } ?: todoState
                    if (todos.isNotEmpty()) {
                        Column(Modifier.padding(top = 6.dp, bottom = 4.dp)) {
                            TodoChecklist(todos)
                        }
                    }
                }
            }
        }
        if (entry.retryText != null) {
            Text(
                entry.retryText,
                color = c.amber,
                style = XType.caption(),
                modifier = Modifier.padding(horizontal = UiMetrics.readingGutter.dp, vertical = 4.dp),
            )
        }
        if (entry.text.isNotBlank()) {
            Box(Modifier.fillMaxWidth().padding(horizontal = UiMetrics.readingGutter.dp)) {
                MarkdownText(entry.text)
            }
        } else if (entry.live && entry.tools.isEmpty() && entry.thinking.isBlank() && !entry.thinkingRunning) {
            Text(
                if (locale == "en") "Thinking…" else "正在思考…",
                color = c.tertiary,
                style = XType.chatBody(),
                fontStyle = FontStyle.Italic,
                modifier = Modifier.padding(horizontal = UiMetrics.readingGutter.dp, vertical = 4.dp),
            )
        }
        if (entry.planCards.isNotEmpty()) {
            Column(
                Modifier.padding(horizontal = UiMetrics.readingGutter.dp, vertical = 12.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                for (card in entry.planCards) {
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
        }
        if (entry.cards.isNotEmpty()) {
            Column(
                Modifier.padding(horizontal = UiMetrics.readingGutter.dp, vertical = 12.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                for (schedule in entry.cards) {
                    ReminderCard(schedule.copy(frequency = schedule.frequency.ifEmpty { "已创建" }), null, schedule.prompt)
                }
            }
        }
        if (entry.taskCards.isNotEmpty() || entry.taskReports.isNotEmpty()) {
            Column(
                Modifier.padding(horizontal = UiMetrics.readingGutter.dp, vertical = 12.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                for (card in entry.taskCards) {
                    TaskCardView(card, onOpenTask)
                }
                for (report in entry.taskReports) {
                    TaskReportCardView(report, onOpenTask)
                }
            }
        }
        if (entry.presented.isNotEmpty()) {
            Box(Modifier.padding(horizontal = UiMetrics.readingGutter.dp, vertical = 12.dp)) {
                PresentedFiles(entry.presented) { file ->
                    onOpenPreview(PreviewRequest(PreviewSource.NodeFile(file.path)))
                }
            }
        }
        if (entry.error != null) {
            Box(Modifier.padding(horizontal = UiMetrics.readingGutter.dp, vertical = 12.dp)) {
                ErrorBanner(entry.error)
            }
        }
        if (footer != null) {
            ReplyActionRow(
                target = footer,
                processExpanded = expanded,
                onToggleProcess = { toggleProcess() },
            )
        }
    }
}

@Composable
fun EmptyChatState(onSuggestion: (String) -> Unit) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    val en = locale == "en"
    val suggestions = if (en) {
        listOf(
            "Create a daily 9am water reminder",
            "See what's in the current workspace",
            "Help me write a README",
        )
    } else {
        listOf(
            "创建一个每天 9 点的喝水提醒",
            "看看当前工作区里有什么",
            "帮我写一个 README",
        )
    }
    Column(
        Modifier.fillMaxSize().padding(horizontal = 28.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        com.xgrass.chat.ui.BrandMark(58.dp)
        Spacer(Modifier.height(14.dp))
        Text(
            if (en) "What can I help with?" else "有什么可以帮你？",
            style = XType.title20(),
            color = c.text,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(8.dp))
        Text(
            if (en) "Send a message, inspect files, run commands,\nor create a reminder." else "写消息、看文件、跑命令，\n或者创建一个提醒。",
            color = c.tertiary,
            style = XType.body(),
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(22.dp))
        for (text in suggestions) {
            Box(
                Modifier
                    .padding(vertical = 4.dp)
                    .heightIn(min = 44.dp)
                    .background(c.surface, RoundedCornerShape(UiRadius.lg))
                    .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.lg))
                    .clickable { onSuggestion(text) }
                    .padding(horizontal = 16.dp, vertical = 10.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(text, color = c.text, style = XType.body())
            }
        }
    }
}

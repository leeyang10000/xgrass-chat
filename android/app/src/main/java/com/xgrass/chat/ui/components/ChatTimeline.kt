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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xgrass.chat.data.PreviewSource
import com.xgrass.chat.data.AppMessageView
import com.xgrass.chat.data.WorkerSummaryCard
import com.xgrass.chat.data.WorkspaceChangesView
import com.xgrass.chat.domain.AssistantEntry
import androidx.compose.material.icons.outlined.SmartToy
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.Extension
import com.xgrass.chat.domain.ChatEntry
import com.xgrass.chat.domain.ChatState
import com.xgrass.chat.domain.CompactEntry
import com.xgrass.chat.domain.ReminderEntry
import com.xgrass.chat.domain.TurnFooterTarget
import com.xgrass.chat.domain.UserEntry
import com.xgrass.chat.domain.deriveTurnFooters
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.apps.AppIcon
import com.xgrass.chat.ui.apps.LocalAppLogoRevs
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
    onOpenTask: (Int) -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
    onOpenApp: (String) -> Unit = {},
) {
    val footers = remember(entries) { deriveTurnFooters(entries) }
    val kinds = remember(entries) { entries.map(::rowKind) }

    LazyColumn(
        state = listState,
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(top = UiSpace.xs, bottom = UiSpace.md),
    ) {
        itemsIndexed(
            entries,
            key = { _, entry -> entry.id },
            contentType = { _, entry -> rowKind(entry) },
        ) { index, entry ->
            val current = kinds.getOrElse(index) { rowKind(entry) }
            val previous = if (index == 0) null else kinds.getOrNull(index - 1)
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
                        onOpenApp = onOpenApp,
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
    onOpenApp: (String) -> Unit = {},
) {
    val c = LocalXColors.current
    when (entry) {
        is UserEntry -> UserMessage(entry, onOpenPreview)
        is ReminderEntry -> ReminderCard(
            entry.schedule,
            entry.occurrenceAt,
            entry.prompt,
            modifier = Modifier.padding(horizontal = UiMetrics.readingGutter.dp),
            chatStyle = true,
        )
        is CompactEntry -> CompactSummary(entry)
        is AssistantEntry -> AssistantMessage(
            entry = entry,
            footer = footer,
            todoState = chat.todos,
            onOpenTask = onOpenTask,
            onOpenPreview = onOpenPreview,
            onOpenApp = onOpenApp,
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
            ChatMarkdownText(entry.summary, messageKey = "${entry.id}#summary")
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
    onOpenApp: (String) -> Unit = {},
) {
    val c = LocalXColors.current
    val locale = LocalAppLocale.current
    var userToggled by remember(entry.id) { mutableStateOf<Boolean?>(null) }
    val hasProcess = entry.thinking.isNotBlank() || entry.tools.isNotEmpty() ||
        entry.processSeqs.isNotEmpty() || entry.processPending
    val expanded = userToggled ?: entry.live
    val scope = rememberCoroutineScope()
    val processHeader = remember(entry.id) { BringIntoViewRequester() }

    Column(Modifier.fillMaxWidth()) {
        if (hasProcess) {
            val en = locale == "en"
            val aborted = entry.stopReason == "aborted"
            val interrupted = entry.stopReason == "interrupted"
            val failed = !aborted && !interrupted && (entry.stopReason == "error" || (entry.error != null && entry.text.isBlank()))
            val liveLabel = when {
                entry.thinkingRunning && entry.tools.isEmpty() -> if (en) "Thinking" else "正在思考"
                entry.tools.any { it.running } -> if (en) "Running" else "正在执行"
                else -> if (en) "Working" else "正在处理"
            }
            val settledLabel = when {
                aborted -> if (en) "Stopped" else "已停止"
                interrupted -> if (en) "Paused" else "已暂停"
                failed -> if (en) "Failed" else "已失败"
                entry.durationMs > 0 -> {
                    val duration = com.xgrass.chat.domain.formatTurnDuration(entry.durationMs, locale)
                    if (en) "Done · $duration" else "已完成 · $duration"
                }
                else -> if (en) "Done" else "已完成"
            }
            val summary = if (entry.live) liveLabel else settledLabel
            val counts = entry.processSummary.ifBlank {
                if (entry.tools.isNotEmpty()) {
                    if (en) "${entry.tools.size} steps" else "${entry.tools.size} 个步骤"
                } else if (entry.thinking.isNotBlank()) {
                    if (en) "1 thought" else "1 次思考"
                } else ""
            }
            val summaryColor = when {
                aborted || interrupted -> c.amber
                failed -> c.red
                entry.live -> c.secondary
                else -> c.tertiary
            }
            Row(
                Modifier
                    .fillMaxWidth()
                    .bringIntoViewRequester(processHeader)
                    .padding(horizontal = 8.dp)
                    .heightIn(min = UiMetrics.processMinHeight.dp)
                    .clickable {
                        scope.launch { runCatching { processHeader.bringIntoView() } }
                        userToggled = !expanded
                    }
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
                    summary,
                    color = summaryColor,
                    style = XType.base(14f, 1.3f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                if (counts.isNotBlank()) {
                    Spacer(Modifier.width(8.dp))
                    Text(
                        counts,
                        color = c.tertiary,
                        style = XType.base(12f, 1.35f),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false),
                    )
                }
                Spacer(Modifier.weight(0.001f))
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
                ChatMarkdownText(entry.text, messageKey = entry.id)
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
                    ReminderCard(schedule.copy(frequency = schedule.frequency.ifEmpty { "已创建" }), null, schedule.prompt, chatStyle = true)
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
                PresentedFiles(entry.presented, chatStyle = true) { file ->
                    onOpenPreview(PreviewRequest(PreviewSource.NodeFile(file.path)))
                }
            }
        }
        entry.workerSummary?.let { summary ->
            Box(Modifier.fillMaxWidth().padding(horizontal = UiMetrics.readingGutter.dp, vertical = 8.dp)) {
                WorkerSummaryCardView(
                    summary = summary,
                    messageKey = entry.id,
                    onOpenPreview = onOpenPreview,
                )
            }
        }
        if (entry.workspaceChanges.isNotEmpty()) {
            Column(
                Modifier.fillMaxWidth().padding(horizontal = UiMetrics.readingGutter.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                for (changes in entry.workspaceChanges) {
                    WorkspaceChangesCardView(changes)
                }
            }
        }
        if (entry.appMessages.isNotEmpty()) {
            Column(
                Modifier.fillMaxWidth().padding(horizontal = UiMetrics.readingGutter.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                for (message in entry.appMessages) {
                    AppMessageCardView(
                        message = message,
                        messageKey = entry.id,
                        onOpenApp = if (message.appKey.isNotBlank()) onOpenApp else null,
                    )
                }
            }
        }
        if (entry.error != null) {
            Box(Modifier.padding(horizontal = UiMetrics.readingGutter.dp, vertical = 12.dp)) {
                ErrorBanner(entry.error)
            }
        }
        if (footer != null) {
            ReplyActionRow(target = footer)
        }
    }
}

@Composable
private fun WorkerSummaryCardView(
    summary: WorkerSummaryCard,
    messageKey: String,
    onOpenPreview: (PreviewRequest) -> Unit,
) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(UiRadius.md)
    Column(
        Modifier.fillMaxWidth().background(c.surface, shape).border(UiRadius.hairline, c.border, shape)
            .padding(start = 14.dp, end = 14.dp, top = 12.dp, bottom = 14.dp),
    ) {
        if (!summary.title.isNullOrBlank()) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Outlined.SmartToy, contentDescription = null, tint = c.green, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(6.dp))
                Text(summary.title, color = c.text, style = XType.base(13.5f, 1.4f, FontWeight.SemiBold))
            }
            Spacer(Modifier.height(8.dp))
        }
        if (summary.summary.isNotBlank()) {
            ChatMarkdownText(summary.summary, messageKey = "$messageKey#worker")
        }
        if (summary.files.isNotEmpty()) {
            Spacer(Modifier.height(10.dp))
            PresentedFiles(summary.files, chatStyle = true) { file ->
                onOpenPreview(PreviewRequest(PreviewSource.NodeFile(file.path)))
            }
        }
    }
}

@Composable
private fun WorkspaceChangesCardView(changes: WorkspaceChangesView) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    var open by remember(changes) { mutableStateOf(false) }
    val shape = RoundedCornerShape(UiRadius.md)
    Column(
        Modifier.fillMaxWidth().background(c.surface, shape).border(UiRadius.hairline, c.border, shape),
    ) {
        Row(
            Modifier.fillMaxWidth().clickable { open = !open }.padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                Modifier.size(34.dp).background(c.blueSoft, RoundedCornerShape(UiRadius.sm)),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Outlined.Folder, contentDescription = null, tint = c.blue, modifier = Modifier.size(18.dp))
            }
            Spacer(Modifier.width(10.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    if (en) "Workspace changes · ${changes.total} files" else "工作区变更 · ${changes.total} 个文件",
                    color = c.text,
                    style = XType.base(13.5f, 1.35f, FontWeight.Medium),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("+${changes.added}", color = c.green, style = XType.micro())
                    Text("-${changes.deleted}", color = c.red, style = XType.micro())
                }
            }
            Icon(
                if (open) Icons.Outlined.ExpandMore else Icons.Outlined.ChevronRight,
                contentDescription = if (open) (if (en) "Collapse" else "收起") else (if (en) "Expand" else "展开"),
                tint = c.tertiary,
                modifier = Modifier.size(18.dp),
            )
        }
        if (open) {
            Box(Modifier.fillMaxWidth().height(UiRadius.hairline).background(c.border))
            for (file in changes.files) {
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 7.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        file.display.ifBlank { file.path },
                        color = c.text,
                        style = XType.caption(),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    Spacer(Modifier.width(8.dp))
                    if (file.binary) {
                        Text(if (en) "Binary" else "二进制", color = c.tertiary, style = XType.micro())
                    } else if (file.oversized) {
                        Text(if (en) "Too large" else "过大", color = c.tertiary, style = XType.micro())
                    } else {
                        Text("+${file.added}", color = c.green, style = XType.micro())
                        Spacer(Modifier.width(6.dp))
                        Text("-${file.deleted}", color = c.red, style = XType.micro())
                    }
                }
            }
        }
    }
}

@Composable
private fun AppMessageCardView(
    message: AppMessageView,
    messageKey: String,
    onOpenApp: ((String) -> Unit)?,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val shape = RoundedCornerShape(UiRadius.md)
    val dev = message.appChannel == "dev"
    Column(
        Modifier.fillMaxWidth().background(c.surface, shape).border(UiRadius.hairline, c.border, shape),
    ) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // Messages carry only appKey: take the logo rev from the loaded app list; no rev -> emoji.
            AppIcon(
                icon = message.appIcon,
                size = 30.dp,
                appKey = message.appKey.ifBlank { null },
                logo = LocalAppLogoRevs.current[message.appKey],
            )
            Spacer(Modifier.width(8.dp))
            Text(
                message.appName.ifBlank { message.appKey.ifBlank { if (en) "App" else "应用" } },
                color = c.text,
                style = XType.base(13.5f, 1.35f, FontWeight.Medium),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            if (dev) {
                Box(
                    Modifier.background(c.amber.copy(alpha = 0.14f), RoundedCornerShape(UiRadius.xs))
                        .padding(horizontal = 5.dp, vertical = 1.dp),
                ) {
                    Text("DEV", color = c.amber, style = XType.micro(), fontWeight = FontWeight.Medium)
                }
                Spacer(Modifier.width(6.dp))
            }
            if (onOpenApp != null) {
                Box(
                    Modifier.heightIn(min = 27.dp).clip(RoundedCornerShape(UiRadius.pill))
                        .border(UiRadius.hairline, c.borderStrong, RoundedCornerShape(UiRadius.pill))
                        .clickable(role = Role.Button) { onOpenApp(message.appKey) }
                        .padding(horizontal = 11.dp, vertical = 4.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(if (en) "Open" else "打开", color = c.secondary, style = XType.base(11.5f, 1.35f, FontWeight.Medium))
                }
            }
        }
        val body = message.markdown?.takeIf { it.isNotBlank() } ?: message.text
        if (body.isNotBlank()) {
            Box(Modifier.fillMaxWidth().height(UiRadius.hairline).background(c.border))
            Box(Modifier.padding(start = 14.dp, end = 14.dp, top = 10.dp, bottom = 12.dp)) {
                ChatMarkdownText(body, messageKey = "$messageKey#app-${message.id}")
            }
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

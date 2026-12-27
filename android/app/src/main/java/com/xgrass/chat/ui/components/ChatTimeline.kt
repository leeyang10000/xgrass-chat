package com.xgrass.chat.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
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
import androidx.compose.material.icons.outlined.ExpandMore
import androidx.compose.material.icons.outlined.Memory
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material.icons.outlined.Sync
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.xgrass.chat.data.AppMessageView
import com.xgrass.chat.data.PreviewSource
import com.xgrass.chat.data.TodoItem
import com.xgrass.chat.data.WorkerSummaryCard
import com.xgrass.chat.data.WorkspaceChangesView
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.ChatEntry
import com.xgrass.chat.domain.ChatState
import com.xgrass.chat.domain.CompactEntry
import com.xgrass.chat.domain.JobEntry
import com.xgrass.chat.domain.PreviewKindClassifier
import com.xgrass.chat.domain.ReminderEntry
import com.xgrass.chat.domain.TurnFooterTarget
import com.xgrass.chat.domain.UserEntry
import com.xgrass.chat.domain.deriveTurnFooters
import com.xgrass.chat.ui.BrandMark
import com.xgrass.chat.ui.LocalAppLocale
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
            entry.cards.isNotEmpty() || entry.appMessages.isNotEmpty() || entry.workerSummary != null -> TimelineRowKind.AssistantCard
        else -> TimelineRowKind.AssistantProcess
    }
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
    LazyColumn(
        state = listState,
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(top = UiSpace.md, bottom = UiSpace.lg),
    ) {
        itemsIndexed(entries, key = { _, entry -> entry.id }, contentType = { _, entry -> rowKind(entry) }) { index, entry ->
            val previous = entries.getOrNull(index - 1)?.let(::rowKind)
            val gap = timelineGapBefore(previous, rowKind(entry)).dp
            Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.TopCenter) {
                Box(
                    Modifier.widthIn(max = UiMetrics.readingMaxWidth.dp).fillMaxWidth()
                        .padding(top = gap).padding(horizontal = UiMetrics.readingGutter.dp),
                ) {
                    when (entry) {
                        is UserEntry -> UserMessage(entry, onOpenPreview)
                        is ReminderEntry -> ReminderCard(entry.schedule, entry.occurrenceAt, entry.prompt, chatStyle = true)
                        is CompactEntry -> CompactSummary(entry)
                        is JobEntry -> JobMessage(entry)
                        is AssistantEntry -> AssistantMessage(
                            entry = entry,
                            footer = footers[entry.id],
                            todos = if (entry.live && index == entries.lastIndex) chat.todos else emptyList(),
                            onOpenTask = onOpenTask,
                            onOpenPreview = onOpenPreview,
                            onOpenApp = onOpenApp,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun UserMessage(entry: UserEntry, onOpenPreview: (PreviewRequest) -> Unit) {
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
                val radius = UiMetrics.userBubbleRadius.dp
                val shape = RoundedCornerShape(topStart = radius, topEnd = radius, bottomStart = radius, bottomEnd = UiMetrics.userBubbleTailRadius.dp)
                Column(
                    Modifier.background(c.bubble, shape).padding(horizontal = UiMetrics.userBubblePaddingH.dp, vertical = UiMetrics.userBubblePaddingV.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    if (entry.plan) {
                        Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                            Icon(Icons.Outlined.Assignment, null, tint = c.blue, modifier = Modifier.size(12.dp))
                            Text(if (LocalAppLocale.current == "en") "Plan mode" else "计划模式", color = c.blue,
                                style = XType.base(10f * scale, 1.35f, FontWeight.SemiBold))
                        }
                    }
                    SelectionContainer { Text(entry.text, color = c.text, style = XType.base(15f * scale, 1.4f)) }
                }
            }
        }
    }
}

@Composable
private fun CompactSummary(entry: CompactEntry) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    var open by rememberSaveable(entry.id) { mutableStateOf(true) }
    Column(
        Modifier.fillMaxWidth().background(c.bgSoft, RoundedCornerShape(UiRadius.md)).padding(horizontal = 14.dp, vertical = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Row(
            Modifier.then(if (entry.summary.isNotBlank()) Modifier.clickable(role = Role.Button) { open = !open } else Modifier),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Icon(if (entry.live) Icons.Outlined.Sync else Icons.Outlined.Archive, null, tint = c.tertiary, modifier = Modifier.size(16.dp))
            Text(
                if (entry.live) (if (en) "Compacting context…" else "正在压缩上下文…")
                else (if (en) "Compacted ${entry.count} messages" else "已压缩 ${entry.count} 条上下文"),
                color = c.tertiary, style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.Medium,
            )
            if (entry.summary.isNotBlank()) {
                Icon(Icons.Outlined.ExpandMore, null, tint = c.tertiary, modifier = Modifier.size(16.dp).rotate(if (open) 180f else 0f))
            }
        }
        if (open && entry.summary.isNotBlank()) {
            SelectionContainer { Text(entry.summary, color = c.secondary, style = XType.mono(12f, chatFontScale()), modifier = Modifier.fillMaxWidth()) }
        }
    }
}

@Composable
private fun JobMessage(entry: JobEntry) {
    val c = LocalXColors.current
    var open by rememberSaveable(entry.id) { mutableStateOf(false) }
    Column(Modifier.clip(RoundedCornerShape(12.dp)).background(c.surface)) {
        Row(
            Modifier.then(if (!entry.output.isNullOrBlank()) Modifier.clickable(role = Role.Button) { open = !open } else Modifier)
                .padding(horizontal = 12.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(Icons.Outlined.Settings, null, tint = c.tertiary, modifier = Modifier.size(16.dp))
            Text(entry.label, color = c.text, style = XType.base(13f * chatFontScale(), 1.35f, FontWeight.Medium),
                maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
            Text(entry.status, color = c.tertiary, style = XType.micro(chatFontScale()))
            if (!entry.output.isNullOrBlank()) {
                Icon(Icons.Outlined.ExpandMore, null, tint = c.tertiary, modifier = Modifier.size(16.dp).rotate(if (open) 180f else 0f))
            }
        }
        if (open && !entry.output.isNullOrBlank()) MonospaceText(entry.output, maxHeight = UiMetrics.processDetailMaxHeight.dp)
    }
}

@Composable
private fun AssistantMessage(
    entry: AssistantEntry,
    footer: TurnFooterTarget?,
    todos: List<TodoItem>,
    onOpenTask: (Int) -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
    onOpenApp: (String) -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val hasProcess = entry.thinking.isNotBlank() || entry.tools.isNotEmpty() || entry.processSeqs.isNotEmpty() ||
        entry.processPending || entry.processSummary.isNotBlank() || todos.isNotEmpty()
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(UiSpace.inTurn)) {
        if (hasProcess) ChatProcess(entry, todos)
        entry.retryText?.let {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Icon(Icons.Outlined.Refresh, null, tint = c.amber, modifier = Modifier.size(14.dp))
                Text(it, color = c.amber, style = MaterialTheme.typography.bodySmall)
            }
        }
        if (entry.text.isNotBlank() && entry.taskReports.isEmpty()) {
            ChatMarkdownText(entry.text, messageKey = entry.id)
        } else if (entry.live && entry.text.isBlank() && !hasProcess) {
            Text(if (en) "Thinking…" else "正在思考…", color = c.tertiary, style = MaterialTheme.typography.bodyMedium)
        }
        entry.error?.let { ErrorBanner(it) }
        for (card in entry.planCards) {
            PlanCardView(card) { planCard ->
                val name = planCard.title.ifEmpty { if (en) "Plan" else "计划" } + ".md"
                val source = if (!planCard.path.isNullOrBlank()) PreviewSource.NodeFile(planCard.path, name, "text/markdown")
                    else PreviewSource.InlineText(name, planCard.plan.orEmpty(), "text/markdown")
                onOpenPreview(PreviewRequest(source, fallbackMarkdown = planCard.plan))
            }
        }
        for (schedule in entry.cards) {
            ReminderCard(schedule.copy(frequency = schedule.frequency.ifEmpty { if (en) "Created" else "已创建" }), null, schedule.prompt, chatStyle = true)
        }
        for (card in entry.taskCards) TaskCardView(card, onOpenTask)
        for (report in entry.taskReports) key(report.taskId) { TaskReportCardView(report, onOpenTask) }
        if (entry.presented.isNotEmpty()) {
            PresentedFiles(entry.presented, chatStyle = true) { file -> onOpenPreview(PreviewRequest(PreviewSource.NodeFile(file.path))) }
        }
        entry.workerSummary?.let { WorkerSummaryCardView(it, entry.id, onOpenPreview) }
        for (message in entry.appMessages) key(message.id) { AppMessageCardView(message, entry.id, onOpenApp) }
        for (changes in entry.workspaceChanges) WorkspaceChangesCardView(changes, onOpenPreview)
        if (entry.stopReason == "aborted" || entry.stopReason == "interrupted") {
            val shape = RoundedCornerShape(UiRadius.pill)
            Text(
                if (entry.stopReason == "interrupted") (if (en) "Paused" else "已暂停") else (if (en) "Stopped" else "已停止"),
                color = c.amber, style = XType.micro(chatFontScale()), fontWeight = FontWeight.Medium,
                modifier = Modifier.background(c.amber.copy(alpha = 0.12f), shape)
                    .border(UiRadius.hairline, c.amber.copy(alpha = 0.3f), shape).padding(horizontal = 8.dp, vertical = 3.dp),
            )
        }
        if (footer != null) ReplyActionRow(target = footer)
    }
}

@Composable
private fun WorkerSummaryCardView(summary: WorkerSummaryCard, messageKey: String, onOpenPreview: (PreviewRequest) -> Unit) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(UiRadius.md)
    Column(
        Modifier.fillMaxWidth().background(c.surface, shape).border(UiRadius.hairline, c.border, shape)
            .padding(start = 14.dp, end = 14.dp, top = 12.dp, bottom = 14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (!summary.title.isNullOrBlank()) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Icon(Icons.Outlined.Memory, null, tint = c.green, modifier = Modifier.size(16.dp))
                Text(summary.title, color = c.text, style = XType.base(13.5f * chatFontScale(), 1.4f, FontWeight.SemiBold))
            }
        }
        if (summary.summary.isNotBlank()) CollapsibleMarkdownText(summary.summary, "$messageKey#worker")
        if (summary.files.isNotEmpty()) {
            PresentedFiles(summary.files, chatStyle = true) { file -> onOpenPreview(PreviewRequest(PreviewSource.NodeFile(file.path))) }
        }
    }
}

@Composable
private fun WorkspaceChangesCardView(changes: WorkspaceChangesView, onOpenPreview: (PreviewRequest) -> Unit) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val scale = chatFontScale()
    var all by rememberSaveable(changes.turn, changes.cwd) { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth().background(c.bgSoft, RoundedCornerShape(UiRadius.md)).padding(12.dp)) {
        val title = if (en) "Workspace changes" else "工作区变更"
        val count = if (en) "${changes.total} files" else "${changes.total} 个文件"
        Text("$title · +${changes.added} −${changes.deleted} · $count", color = c.secondary, style = XType.caption(scale), fontWeight = FontWeight.SemiBold)
        for (file in if (all) changes.files else changes.files.take(8)) {
            Row(
                Modifier.fillMaxWidth().clickable(enabled = file.path.isNotBlank(), role = Role.Button) {
                    onOpenPreview(PreviewRequest(PreviewSource.NodeFile(file.path)))
                }.padding(vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(file.display.ifBlank { file.path }, color = c.text, style = XType.caption(scale), maxLines = 1,
                    overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                Spacer(Modifier.width(8.dp))
                val meta = when {
                    file.binary -> if (en) "Binary" else "二进制"
                    file.oversized -> if (en) "Too large" else "过大"
                    else -> "+${file.added} −${file.deleted}"
                }
                Text(meta, color = c.tertiary, style = XType.micro(scale))
            }
        }
        if (changes.files.size > 8) {
            Text(if (all) (if (en) "Collapse" else "收起") else (if (en) "All files" else "全部文件"),
                color = c.blue, style = XType.caption(scale),
                modifier = Modifier.clickable(role = Role.Button) { all = !all }.padding(vertical = 8.dp))
        }
    }
}

@Composable
private fun AppMessageCardView(message: AppMessageView, messageKey: String, onOpenApp: (String) -> Unit) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val scale = chatFontScale()
    Column(
        Modifier.fillMaxWidth().background(c.bgSoft, RoundedCornerShape(UiRadius.md)).padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Row(Modifier.fillMaxWidth().then(if (message.appKey.isNotBlank()) Modifier.clickable(role = Role.Button) {
            onOpenApp(message.appKey)
        } else Modifier), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            AppIcon(icon = message.appIcon, size = 18.dp, appKey = message.appKey.ifBlank { null }, logo = LocalAppLogoRevs.current[message.appKey])
            Text(message.appName.ifBlank { message.appKey.ifBlank { if (en) "App message" else "应用消息" } },
                color = c.tertiary, style = XType.micro(scale), fontWeight = FontWeight.SemiBold, maxLines = 1,
                overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            if (message.appChannel == "dev") Text("DEV", color = c.amber, style = XType.micro(scale), fontWeight = FontWeight.Medium)
            if (message.appKey.isNotBlank()) Text(if (en) "Open" else "打开", color = c.blue, style = XType.caption(scale))
        }
        val body = message.markdown?.takeIf { it.isNotBlank() } ?: message.text
        if (body.isNotBlank()) ChatMarkdownText(body, messageKey = "$messageKey#app-${message.id}")
    }
}

@Composable
fun EmptyChatState() {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp).padding(top = 56.dp, bottom = 24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        BrandMark(40.dp)
        Text(if (en) "Start a conversation" else "开始一段对话", style = XType.title16(chatFontScale()), color = c.text)
        Text(
            if (en) "For example: Explore the workspace / Summarize this week's progress / Check whether project tests pass"
            else "例如：看看工作区里有什么 / 帮我整理本周进展 / 检查项目测试是否通过",
            color = c.tertiary, style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center,
        )
    }
}

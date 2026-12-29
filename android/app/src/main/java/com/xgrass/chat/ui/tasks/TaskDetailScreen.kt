package com.xgrass.chat.ui.tasks

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Archive
import androidx.compose.material.icons.outlined.Assignment
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.HelpOutline
import androidx.compose.material.icons.outlined.Send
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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.PreviewSource
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.data.TaskPreviewPayload
import com.xgrass.chat.data.WorkerSummaryCard
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.ChatEntry
import com.xgrass.chat.domain.ComposerCommands
import com.xgrass.chat.domain.CompactEntry
import com.xgrass.chat.domain.ReminderEntry
import com.xgrass.chat.domain.UserEntry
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
import com.xgrass.chat.ui.components.XInlineIconButton
import com.xgrass.chat.ui.components.ChatCodeBlockState
import com.xgrass.chat.ui.components.AssistantMarkdownBubble
import com.xgrass.chat.ui.components.ChatMarkdownText
import com.xgrass.chat.ui.components.CollapsibleMarkdownText
import com.xgrass.chat.ui.components.processCounts
import com.xgrass.chat.ui.components.processStatus
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.LocalChatCodeBlockState
import com.xgrass.chat.ui.components.NoticeBanner
import com.xgrass.chat.ui.components.PlanCardView
import com.xgrass.chat.ui.components.PresentedFiles
import com.xgrass.chat.ui.components.ReminderCard
import com.xgrass.chat.ui.components.TodoChecklist
import com.xgrass.chat.ui.components.ToolRow
import com.xgrass.chat.ui.components.taskStatusLabel
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

@Composable
fun TaskDetailScreen(
    container: AppContainer,
    taskId: Int,
    session: SessionInfo?,
    onBack: () -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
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
    Column(Modifier.fillMaxSize().background(c.bg).navigationBarsPadding()) {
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
            TaskContent(state, payload, controller, onBack)
        }
    }
}

@Composable
private fun TaskContent(
    state: TaskDetailState,
    payload: TaskPreviewPayload,
    controller: TaskDetailController,
    onBack: () -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val transcript = remember(state.entries, payload.taskText) { skipDuplicateTaskUser(state.entries, payload.taskText) }
    val todos = state.latestTodos
    val pending = state.pendingQuestion
    val lastFailure = if (state.status == "failed" || state.status == "interrupted") state.latestFailure else null
    LazyColumn(
        Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 16.dp, top = 16.dp, end = 16.dp, bottom = 44.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        if (state.error != null) item {
            ErrorBanner(state.error)
            if (!state.notFound && !state.forbidden) {
                XButton(if (en) "Reload outline" else "重试加载大纲", controller::retry, enabled = !state.loading, primary = false)
            }
        }
        item {
            TaskCard {
                val agent = buildList {
                    if (state.subAgentId > 0) add("#${state.subAgentId}")
                    add(payload.subAgentName.ifBlank { if (en) "Sub-agent" else "子智能体" })
                    if (state.subAgentStatus.isNotBlank()) add(state.subAgentStatus)
                }
                val type = buildList {
                    if (payload.classId > 0) add("#${payload.classId}")
                    add(payload.className.ifBlank { "—" })
                    if (payload.classDescription.isNotBlank()) add(payload.classDescription)
                }
                MetaRow(if (en) "ID" else "编号", "#${payload.taskId.takeIf { it > 0 } ?: state.taskId}")
                MetaRow(if (en) "Sub-agent" else "子智能体", agent.joinToString(" · "))
                MetaRow(if (en) "Class" else "类型", type.joinToString(" · "))
                MetaRow(if (en) "Status" else "状态", statusLabel(state.status.ifBlank { payload.status }, en))
                if (payload.createdAt.isNotBlank() || payload.updatedAt.isNotBlank()) {
                    MetaRow(if (en) "Time" else "时间", formatTime(payload.createdAt, en) + " → " + formatTime(payload.updatedAt, en))
                }
            }
        }
        item {
            TaskCard {
                Text(if (en) "Task" else "任务", style = MaterialTheme.typography.labelSmall, color = c.tertiary)
                SelectionContainer {
                    Text(payload.taskText.ifBlank { if (en) "(No task text)" else "（无任务原文）" }, style = MaterialTheme.typography.bodyLarge)
                }
            }
        }
        if (state.status == "waiting_user") item {
            TaskCard(border = c.amber.copy(alpha = 0.45f)) {
                Text(if (en) "Waiting for you" else "需要你回复", color = c.amber, fontWeight = FontWeight.SemiBold)
                if (pending == null || pending.questions.isEmpty()) {
                    Text(if (en) "This task is waiting for an answer in the main chat." else "任务正在等待你在主对话中回答提问。", color = c.secondary)
                } else for (question in pending.questions) {
                    val header = question.header?.takeIf { it.isNotBlank() }?.let { "$it: " }.orEmpty()
                    Text(header + question.question, color = c.secondary, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
        if (todos.isNotEmpty()) item {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (state.status == "running" || state.status == "retrying") {
                    val current = todos.firstOrNull { it.status == "in_progress" }
                    val step = current ?: todos.firstOrNull { it.status == "pending" }
                    if (step != null) {
                        val label = if (current != null) (if (en) "Current step" else "当前步骤") else (if (en) "Next step" else "下一步")
                        Text("$label: ${step.content}", color = if (current != null) c.blue else c.secondary)
                    }
                }
                val completed = todos.count { it.status == "completed" }
                val valid = todos.count { it.status == "completed" || it.status == "pending" || it.status == "in_progress" }
                val cancelled = todos.count { it.status == "cancelled" }
                val unknown = todos.size - valid - cancelled
                val counts = buildList {
                    if (valid > 0) add(if (en) "$completed/$valid done" else "已完成 $completed/$valid")
                    if (cancelled > 0) add(if (en) "$cancelled cancelled" else "已取消 $cancelled 项")
                    if (unknown > 0) add(if (en) "$unknown unknown" else "未知 $unknown 项")
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(if (en) "Checklist" else "任务清单", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                    Text(counts.joinToString(" · "), color = c.tertiary, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f), textAlign = TextAlign.End)
                }
                TodoChecklist(todos)
            }
        }
        item {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(if (en) "Execution" else "执行流程", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                if (state.live) Text(if (en) "Live" else "实时更新中", color = c.blue, style = MaterialTheme.typography.bodySmall)
            }
            state.retryText?.let { Text(it, color = c.amber, style = MaterialTheme.typography.bodySmall) }
            if (!state.full && state.error == null) {
                Text(if (en) "Loading transcript…" else "正在加载执行记录…", color = c.tertiary)
            } else if (state.full && transcript.isEmpty()) {
                Text(if (en) "No transcript yet" else "暂无执行记录", color = c.tertiary)
            }
        }
        if (state.full) {
            items(transcript, key = { "entry:${it.id}" }) { entry ->
                TaskEntryView(entry, state, controller, lastFailure)
            }
        }
        if (pending != null) item {
            TaskCard {
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.Outlined.HelpOutline, null, tint = c.amber, modifier = Modifier.size(18.dp))
                    Text(if (en) "Waiting for an answer" else "等待用户回答", color = c.amber, fontWeight = FontWeight.SemiBold)
                }
                for (question in pending.questions) {
                    Text(question.question, style = MaterialTheme.typography.bodyMedium)
                    for (option in question.options) Text("· ${option.label}", color = c.tertiary, style = MaterialTheme.typography.bodySmall)
                }
                XButton(if (en) "Back to chat" else "返回对话", onBack, primary = false)
                Text(if (en) "Task detail is read-only. Answer in the main chat." else "任务详情为只读；请在主对话中处理等待中的提问。", style = MaterialTheme.typography.bodySmall)
            }
        }
        if (state.full && lastFailure != null) item {
            TaskCard(background = c.red.copy(alpha = 0.08f)) {
                Text(if (en) "Failure" else "失败原因", color = c.tertiary, style = MaterialTheme.typography.labelMedium)
                SelectionContainer { Text(lastFailure, color = c.red) }
            }
        }
        item {
            TaskComposer(state, controller, state.payload)
        }
    }
}

@Composable
private fun TaskComposer(state: TaskDetailState, controller: TaskDetailController, payload: TaskPreviewPayload?) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val slashQuery = ComposerCommands.slashQuery(state.draft)
    val slashItems = slashQuery?.let { ComposerCommands.filterBuiltinCommands(it) }
    val skillItems = if (slashQuery != null) ComposerCommands.filterSkills(payload?.skills.orEmpty(), slashQuery) else emptyList()
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (slashItems != null) {
            Column(
                Modifier.fillMaxWidth().background(c.surface, RoundedCornerShape(UiRadius.group))
                    .border(UiRadius.hairline, c.borderStrong, RoundedCornerShape(UiRadius.group)),
            ) {
                Text(if (en) "Commands" else "内置命令", color = c.tertiary, style = MaterialTheme.typography.labelSmall,
                    fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp))
                for (command in slashItems) {
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable {
                            when (command.name) {
                                "compact" -> { controller.updateDraft(""); controller.compactTask() }
                                "plan" -> {
                                    controller.updateDraft(ComposerCommands.stripSlashToken(state.draft))
                                    if (!state.planModeActive) controller.togglePlanMode()
                                }
                                "agent" -> {
                                    controller.updateDraft(ComposerCommands.stripSlashToken(state.draft))
                                    if (state.planModeActive) controller.togglePlanMode()
                                }
                            }
                        }.padding(horizontal = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text("/${command.name}", color = c.text, fontWeight = FontWeight.Medium)
                        Text(if (en) command.descriptionEn else command.descriptionZh, color = c.secondary,
                            style = XType.caption(), maxLines = 1, modifier = Modifier.weight(1f))
                    }
                }
                if (skillItems.isNotEmpty()) {
                    Text(if (en) "Skills" else "技能", color = c.tertiary, style = MaterialTheme.typography.labelSmall,
                        fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp))
                    for (skill in skillItems) {
                        Row(
                            Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable {
                                controller.updateDraft("/${skill.name}")
                                controller.sendDraft()
                            }.padding(horizontal = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Text("/${skill.name}", color = c.text, fontWeight = FontWeight.Medium)
                            Text(skill.description, color = c.secondary, style = XType.caption(), maxLines = 1, modifier = Modifier.weight(1f))
                        }
                    }
                }
            }
        }
        if (state.planModeActive) {
            Row(
                Modifier.clip(RoundedCornerShape(16.dp)).background(c.surface)
                    .border(UiRadius.hairline, c.borderStrong, RoundedCornerShape(16.dp))
                    .padding(start = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text("Plan", color = c.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
                XInlineIconButton(
                    icon = Icons.Outlined.Close,
                    contentDescription = if (en) "Exit Plan mode" else "退出 Plan 模式",
                    onClick = controller::togglePlanMode,
                    iconSize = 14.dp,
                    visualSize = 40.dp,
                    tint = c.tertiary,
                )
            }
        }
        val shape = RoundedCornerShape(UiRadius.composer)
        Row(
            Modifier.fillMaxWidth()
                .shadow(
                    UiMetrics.composerShadow.dp,
                    shape,
                    clip = false,
                    ambientColor = androidx.compose.ui.graphics.Color.Black.copy(alpha = UiMetrics.composerShadowAlpha(c.dark)),
                    spotColor = androidx.compose.ui.graphics.Color.Black.copy(alpha = UiMetrics.composerShadowAlpha(c.dark) * 0.85f),
                )
                .background(c.surface, shape)
                .border(1.dp, c.borderStrong, shape)
                .padding(6.dp),
            verticalAlignment = Alignment.Bottom,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Box(Modifier.weight(1f).heightIn(min = 44.dp), contentAlignment = Alignment.CenterStart) {
                if (state.draft.isEmpty()) {
                    Text(if (en) "Message task…" else "给任务发消息…", color = c.tertiary, style = XType.chatBody())
                }
                BasicTextField(
                    value = state.draft,
                    onValueChange = controller::updateDraft,
                    textStyle = XType.chatBody().copy(color = c.text),
                    cursorBrush = androidx.compose.ui.graphics.SolidColor(c.primary),
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            Box(
                Modifier.size(48.dp).clip(CircleShape)
                    .background(if (state.draft.isNotBlank()) c.primary else c.surfaceStrong, CircleShape)
                    .clickable(enabled = state.draft.isNotBlank(), role = Role.Button, onClick = controller::sendDraft),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    Icons.Outlined.Send,
                    contentDescription = if (en) "Send task message" else "发送任务消息",
                    tint = if (state.draft.isNotBlank()) c.primaryForeground else c.caption,
                    modifier = Modifier.size(18.dp),
                )
            }
        }
    }
}

@Composable
private fun TaskCard(
    border: Color = LocalXColors.current.border,
    background: Color = LocalXColors.current.surface,
    content: @Composable ColumnScope.() -> Unit,
) {
    val shape = RoundedCornerShape(UiRadius.lg)
    Column(Modifier.fillMaxWidth().background(background, shape).border(UiRadius.hairline, border, shape).padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp), content = content)
}

@Composable
private fun MetaRow(label: String, value: String) {
    val c = LocalXColors.current
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(label, color = c.tertiary, style = MaterialTheme.typography.bodySmall, modifier = Modifier.width(72.dp))
        Text(value, style = MaterialTheme.typography.bodyMedium, color = c.text, modifier = Modifier.weight(1f))
    }
}

@Composable
private fun TaskEntryView(entry: ChatEntry, state: TaskDetailState, controller: TaskDetailController, lastFailure: String?) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val open = LocalOpenPreview.current
    when (entry) {
        is UserEntry -> Row(Modifier.fillMaxWidth().padding(start = 30.dp), horizontalArrangement = Arrangement.End) {
            Column(Modifier.widthIn(max = 520.dp).background(c.bubble, RoundedCornerShape(UiRadius.lg)).padding(horizontal = 14.dp, vertical = 8.dp)) {
                for (file in entry.attachments) {
                    Text(file.name.ifBlank { file.path.substringAfterLast('/') }, color = c.secondary)
                }
                if (entry.text.isNotBlank()) SelectionContainer { Text(entry.text, style = MaterialTheme.typography.bodyMedium) }
            }
        }
        is ReminderEntry -> ReminderCard(entry.schedule, entry.occurrenceAt, entry.prompt)
        is CompactEntry -> Text(if (en) "Folded ${entry.count} messages" else "已折叠 ${entry.count} 条历史消息", color = c.muted,
            style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center, modifier = Modifier.fillMaxWidth())
        is AssistantEntry -> Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (entry.thinking.isNotBlank() || entry.tools.isNotEmpty() || entry.processSeqs.isNotEmpty() || entry.processPending) {
                ProcessRow(entry, state, controller)
            }
            if (entry.text.isNotBlank() && entry.taskReports.none { it.summary == entry.text }) {
                AssistantMarkdownBubble(entry.text, messageKey = entry.id)
            }
            entry.notice?.let { NoticeBanner(it) }
            for (card in entry.planCards) {
                PlanCardView(card) { plan ->
                    val name = plan.title.ifBlank { if (en) "Plan" else "计划" } + ".md"
                    val source = if (!plan.path.isNullOrBlank()) PreviewSource.NodeFile(plan.path, name)
                    else PreviewSource.InlineText(name, plan.plan.orEmpty(), "text/markdown")
                    open(PreviewRequest(source))
                }
            }
            for (task in entry.taskCards) {
                TaskCard {
                    Text("#${task.taskId} · ${task.subAgentName} · ${statusLabel(task.status, en)}", style = MaterialTheme.typography.labelMedium)
                    Text(task.task)
                }
            }
            for (report in entry.taskReports) {
                TaskCard {
                    Text(report.title ?: "#${report.taskId} · ${statusLabel(report.status, en)}", style = MaterialTheme.typography.labelMedium)
                    if (report.summary.isNotBlank()) ChatMarkdownText(report.summary, "${entry.id}#report-${report.taskId}")
                }
            }
            for (schedule in entry.cards) {
                ReminderCard(schedule, schedule.nextAt, schedule.prompt)
            }
            if (entry.presented.isNotEmpty()) {
                PresentedFiles(entry.presented, chatStyle = true) { open(PreviewRequest(PreviewSource.NodeFile(it.path))) }
            }
            entry.workerSummary?.let { SummaryCard(it, entry.id) }
            for (changes in entry.workspaceChanges) {
                TaskCard {
                    Text(if (en) "Workspace changes" else "工作区变更", style = MaterialTheme.typography.labelMedium)
                    for (file in changes.files) {
                        Text("${file.display.ifBlank { file.path }}   +${file.added}  −${file.deleted}",
                            modifier = Modifier.fillMaxWidth().clickable(enabled = file.path.isNotBlank(), role = Role.Button) {
                                open(PreviewRequest(PreviewSource.NodeFile(file.path)))
                            }.heightIn(min = 48.dp).padding(vertical = 12.dp),
                            color = c.blue, style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
            for (message in entry.appMessages) {
                TaskCard {
                    Text(message.appName.ifBlank { message.appKey }, style = MaterialTheme.typography.labelMedium)
                    ChatMarkdownText(message.markdown ?: message.text, "${entry.id}#app-${message.id}")
                }
            }
            if (entry.error != lastFailure) ErrorBanner(entry.error)
        }
        else -> Unit
    }
}

@Composable
private fun SummaryCard(summary: WorkerSummaryCard, key: String) {
    val open = LocalOpenPreview.current
    TaskCard {
        Text(summary.title?.takeIf { it.isNotBlank() } ?: if (LocalAppLocale.current == "en") "Summary" else "总结",
            style = MaterialTheme.typography.titleSmall)
        if (summary.summary.isNotBlank()) CollapsibleMarkdownText(summary.summary, "$key#worker")
        if (summary.files.isNotEmpty()) {
            PresentedFiles(summary.files, chatStyle = true) { open(PreviewRequest(PreviewSource.NodeFile(it.path))) }
        }
    }
}

@Composable
private fun ProcessRow(entry: AssistantEntry, state: TaskDetailState, controller: TaskDetailController) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    var expanded by rememberSaveable(entry.id) { mutableStateOf(false) }
    val label = processStatus(entry, LocalAppLocale.current)
    val counts = processCounts(entry, en)
    Row(Modifier.fillMaxWidth().semantics {
        stateDescription = if (expanded) (if (en) "Expanded" else "已展开") else (if (en) "Collapsed" else "已折叠")
    }.clickable(role = Role.Button) {
        expanded = !expanded
        if (expanded && entry.processSeqs.isNotEmpty()) controller.revealProcess(entry)
    }.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Icon(Icons.Outlined.ChevronRight, null, tint = c.tertiary, modifier = Modifier.size(18.dp).rotate(if (expanded) 90f else 0f))
        Text(listOf(label, counts).filter { it.isNotBlank() }.joinToString(" · "), color = c.secondary, style = MaterialTheme.typography.bodyMedium)
    }
    if (!expanded) return
    Column(Modifier.fillMaxWidth().padding(start = 24.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (entry.thinking.isNotBlank()) {
            Box(Modifier.fillMaxWidth().background(c.codeBg, RoundedCornerShape(UiRadius.md)).heightIn(max = 320.dp)
                .verticalScroll(rememberScrollState()).padding(12.dp)) {
                ChatMarkdownText(entry.thinking, "${entry.id}#thinking", compact = true)
            }
        }
        for (tool in entry.tools) ToolRow(tool)
        for (seq in entry.processSeqs) {
            val failure = state.processErrors[seq]
            if (seq in state.loadingProcess) {
                Text(if (en) "Loading steps…" else "正在加载过程…", color = c.muted)
            } else {
                if (failure != null) ErrorBanner(failure)
                val action = if (failure != null) (if (en) "Retry" else "重试") else (if (en) "Load steps" else "加载过程")
                XButton(action, { controller.retryProcess(entry, seq) }, primary = false)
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

private fun formatTime(raw: String, en: Boolean): String {
    if (raw.isBlank()) return "—"
    return runCatching {
        DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT)
            .withLocale(if (en) Locale.ENGLISH else Locale.SIMPLIFIED_CHINESE)
            .withZone(ZoneId.systemDefault()).format(Instant.parse(raw))
    }.getOrElse { raw }
}

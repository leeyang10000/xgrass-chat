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
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ExpandMore
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.xgrass.chat.AppContainer
import com.xgrass.chat.data.PresentedFile
import com.xgrass.chat.data.SessionInfo
import com.xgrass.chat.data.TaskPreviewPayload
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.ChatEntry
import com.xgrass.chat.domain.CompactEntry
import com.xgrass.chat.domain.ReminderEntry
import com.xgrass.chat.domain.UserEntry
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.XType
import com.xgrass.chat.ui.PreviewRequest
import com.xgrass.chat.ui.TopBar
import com.xgrass.chat.ui.XButton
import com.xgrass.chat.ui.components.ErrorBanner
import com.xgrass.chat.ui.components.MarkdownText
import com.xgrass.chat.ui.components.NoticeBanner
import com.xgrass.chat.ui.components.PresentedFiles
import com.xgrass.chat.ui.components.ReminderCard
import com.xgrass.chat.ui.components.TaskStatusPill
import com.xgrass.chat.ui.components.TodoChecklist
import com.xgrass.chat.ui.components.ToolRow
import com.xgrass.chat.ui.components.taskStatusLabel
import com.xgrass.chat.ui.DividerLine
import com.xgrass.chat.data.PreviewSource
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter

@Composable
fun TaskDetailScreen(
    container: AppContainer,
    taskId: Int,
    session: SessionInfo?,
    onBack: () -> Unit,
    onOpenPreview: (PreviewRequest) -> Unit,
    onOpenLibrary: () -> Unit = {},
) {
    val c = LocalXColors.current
    BackHandler { onBack() }
    val generation = session?.generation
    val controller = remember(taskId, generation) { TaskDetailController(container, taskId) }
    DisposableEffect(controller) {
        controller.start()
        onDispose { controller.close() }
    }
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner, controller) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) controller.calibrate()
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }
    val state by controller.stateFlow.collectAsState()

    Column(Modifier.fillMaxSize().background(c.bg)) {
        TopBar(
            title = "任务 #$taskId",
            onBack = onBack,
            actions = {
                if (state.status.isNotBlank()) {
                    TaskStatusPill(state.status)
                    Spacer(Modifier.width(8.dp))
                }
            },
        )
        DividerLine()
        when {
            state.loading && state.payload == null -> {
                Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
                    Text("正在加载任务详情…", color = c.tertiary, style = XType.body())
                }
            }
            state.error != null && state.payload == null -> {
                Column(
                    Modifier.fillMaxSize().padding(24.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.Center,
                ) {
                    BrandError(state.error ?: "加载失败")
                    Spacer(Modifier.height(12.dp))
                    if (!state.notFound && !state.forbidden) {
                        XButton("重试", onClick = { controller.retry() }, primary = false)
                        Spacer(Modifier.height(8.dp))
                    }
                    XButton("返回", onClick = onBack, primary = false)
                }
            }
            else -> {
                val payload = state.payload ?: return@Column
                Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 10.dp)) {
                    if (state.error != null) {
                        ErrorBanner(state.error, Modifier.padding(bottom = 8.dp))
                        if (!state.notFound && !state.forbidden) {
                            XButton("重试加载大纲", onClick = { controller.retry() }, primary = false, enabled = !state.loading)
                            Spacer(Modifier.height(8.dp))
                        }
                    }
                    // Metadata
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .background(c.surface, RoundedCornerShape(UiRadius.md))
                            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
                            .padding(14.dp),
                    ) {
                        MetaRow("子智能体", payload.subAgentName.ifBlank { "子智能体" })
                        MetaRow("类型", payload.className.ifBlank { "—" } + if (payload.classDescription.isNotBlank()) " · ${payload.classDescription}" else "")
                        MetaRow("创建", formatTime(payload.createdAt) + "    更新 " + formatTime(payload.updatedAt))
                    }
                    Spacer(Modifier.height(12.dp))
                    Text("任务", style = XType.caption(), color = c.tertiary)
                    Spacer(Modifier.height(4.dp))
                    Box(
                        Modifier
                            .fillMaxWidth()
                            .background(c.surface, RoundedCornerShape(UiRadius.md))
                            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
                            .padding(14.dp),
                    ) {
                        SelectionContainer {
                            Text(payload.taskText.ifBlank { "（无任务原文）" }, style = XType.chatBody(), color = c.text)
                        }
                    }

                    val todos = state.latestTodos
                    val completed = todos.count { it.status == "completed" }
                    val pendingTodos = todos.count { it.status == "pending" }
                    val inProgress = todos.count { it.status == "in_progress" }
                    val cancelled = todos.count { it.status == "cancelled" }
                    val validTotal = completed + pendingTodos + inProgress
                    val currentTodo = todos.firstOrNull { it.status == "in_progress" }
                    if (state.status == "waiting_user") {
                        Spacer(Modifier.height(10.dp))
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .background(c.surface, RoundedCornerShape(UiRadius.md))
                                .border(UiRadius.hairline, c.amber.copy(alpha = 0.5f), RoundedCornerShape(UiRadius.md))
                                .padding(12.dp),
                        ) {
                            Text("需要你回复", color = c.amber, fontWeight = FontWeight.SemiBold, fontSize = 13.sp)
                            Spacer(Modifier.height(2.dp))
                            Text("任务正在等待你在主对话中回答提问。", color = c.muted, fontSize = 12.sp)
                        }
                    }
                    Spacer(Modifier.height(14.dp))
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("任务清单", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                        if (todos.isNotEmpty()) {
                            val parts = buildList {
                                if (validTotal > 0) add("已完成 $completed/$validTotal")
                                if (cancelled > 0) add("已取消 $cancelled 项")
                                val unknown = todos.size - validTotal - cancelled
                                if (unknown > 0) add("未知 $unknown 项")
                            }
                            Text(parts.joinToString(" · "), color = c.muted, fontSize = 12.sp)
                        }
                    }
                    Spacer(Modifier.height(4.dp))
                    if (todos.isEmpty()) {
                        Text("暂无任务清单", color = c.muted, style = MaterialTheme.typography.bodySmall)
                    } else {
                        if ((state.status == "running" || state.status == "retrying") && currentTodo != null) {
                            Text(
                                "当前步骤：${currentTodo.content}",
                                color = c.blue,
                                style = MaterialTheme.typography.bodySmall,
                                fontWeight = FontWeight.Medium,
                                modifier = Modifier.padding(bottom = 6.dp),
                            )
                        } else if ((state.status == "running" || state.status == "retrying") && todos.any { it.status == "pending" }) {
                            val next = todos.firstOrNull { it.status == "pending" }
                            if (next != null) {
                                Text(
                                    "下一步：${next.content}",
                                    color = c.muted,
                                    style = MaterialTheme.typography.bodySmall,
                                    modifier = Modifier.padding(bottom = 6.dp),
                                )
                            }
                        }
                        TodoChecklist(todos)
                    }

                    Spacer(Modifier.height(14.dp))
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("执行流程", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                        if (state.live) Text("实时更新中", color = c.blue, fontSize = 11.sp)
                    }
                    val retryText = state.retryText
                    if (retryText != null) {
                        Spacer(Modifier.height(4.dp))
                        Text(retryText, color = c.warn, style = MaterialTheme.typography.bodySmall)
                    }
                    Spacer(Modifier.height(6.dp))
                    if (state.entries.isEmpty()) {
                        Text("暂无执行记录", color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(vertical = 10.dp))
                    } else {
                        for (entry in state.entries) {
                            val assistant = entry as? AssistantEntry
                            TaskEntryView(
                                entry = entry,
                                onOpenPreview = onOpenPreview,
                                loadingProcess = state.loadingProcess,
                                processErrors = state.processErrors,
                                onRevealProcess = { assistant?.let { controller.revealProcess(it) } },
                                onRetryProcess = { seq -> assistant?.let { controller.retryProcess(it, seq) } },
                            )
                            Spacer(Modifier.height(8.dp))
                        }
                    }

                    val pending = state.pendingQuestion
                    if (pending != null) {
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .background(c.surface, RoundedCornerShape(UiRadius.lg))
                                .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.lg))
                                .padding(16.dp),
                        ) {
                            Text("等待用户回答", color = c.amber, fontSize = 12.sp, fontWeight = FontWeight.Medium)
                            Spacer(Modifier.height(4.dp))
                            for (q in pending.questions) {
                                Text(q.question, style = MaterialTheme.typography.bodyMedium)
                                for (opt in q.options) Text("· ${opt.label}", color = c.muted, style = MaterialTheme.typography.bodySmall)
                            }
                            Spacer(Modifier.height(10.dp))
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                                XButton("返回对话", onClick = onBack, primary = false)
                            }
                            Text("任务详情为只读；请在主对话中处理等待中的提问。", color = c.muted, fontSize = 11.sp, modifier = Modifier.padding(top = 6.dp))
                        }
                        Spacer(Modifier.height(12.dp))
                    }

                    val summary = state.summary
                    if (!summary.isNullOrBlank() || state.summaryFiles.isNotEmpty()) {
                        Text("总结", style = MaterialTheme.typography.titleMedium)
                        Spacer(Modifier.height(6.dp))
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .background(c.surface, RoundedCornerShape(UiRadius.md))
                                .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
                                .padding(14.dp),
                        ) {
                            val summaryTitle = state.summaryTitle
                            if (!summaryTitle.isNullOrBlank()) {
                                Text(summaryTitle, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
                                Spacer(Modifier.height(4.dp))
                            }
                            if (!summary.isNullOrBlank()) MarkdownText(summary)
                            if (state.summaryFiles.isNotEmpty()) {
                                Spacer(Modifier.height(8.dp))
                                PresentedFiles(state.summaryFiles) { file ->
                                    onOpenPreview(PreviewRequest(PreviewSource.NodeFile(file.path)))
                                }
                            }
                            Spacer(Modifier.height(10.dp))
                            XButton("查看交付文件", onClick = onOpenLibrary, primary = false)
                        }
                    } else if (!state.live && state.status in setOf("completed", "failed", "interrupted")) {
                        Text("总结", style = MaterialTheme.typography.titleMedium)
                        Spacer(Modifier.height(4.dp))
                        Text("该任务没有记录总结或交付文件。", color = c.muted, style = MaterialTheme.typography.bodySmall)
                        Spacer(Modifier.height(10.dp))
                        XButton("查看交付文件", onClick = onOpenLibrary, primary = false)
                    } else {
                        Spacer(Modifier.height(10.dp))
                        XButton("查看交付文件", onClick = onOpenLibrary, primary = false)
                    }
                    Spacer(Modifier.height(28.dp))
                }
            }
        }
    }
}

@Composable
private fun BrandError(message: String) {
    ErrorBanner(message)
}

@Composable
private fun MetaRow(label: String, value: String) {
    val c = LocalXColors.current
    Row(Modifier.fillMaxWidth().padding(vertical = 3.dp)) {
        Text(label, color = c.tertiary, style = XType.caption(), modifier = Modifier.width(84.dp))
        Text(value, style = XType.body(), color = c.text, modifier = Modifier.weight(1f))
    }
}

@Composable
private fun TaskEntryView(
    entry: ChatEntry,
    onOpenPreview: (PreviewRequest) -> Unit,
    loadingProcess: Set<Int> = emptySet(),
    processErrors: Map<Int, String> = emptyMap(),
    onRevealProcess: () -> Unit = {},
    onRetryProcess: (Int) -> Unit = {},
) {
    val c = LocalXColors.current
    when (entry) {
        is UserEntry -> Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            Column(
                Modifier
                    .widthIn(max = 300.dp)
                    .background(c.bubble, RoundedCornerShape(UiRadius.lg))
                    .padding(horizontal = 16.dp, vertical = 8.dp),
            ) {
                if (entry.attachments.isNotEmpty()) {
                    Text(entry.attachments.joinToString("、") { it.name }, color = c.blue, fontSize = 11.sp)
                }
                if (entry.text.isNotBlank()) SelectionContainer { Text(entry.text, style = MaterialTheme.typography.bodyMedium) }
            }
        }
        is ReminderEntry -> ReminderCard(entry.schedule, entry.occurrenceAt, entry.prompt)
        is CompactEntry -> Text("已折叠 ${entry.count} 条历史消息", color = c.muted, style = MaterialTheme.typography.bodySmall)
        is AssistantEntry -> {
            var toggled by remember(entry.id) { mutableStateOf<Boolean?>(null) }
            val expanded = toggled ?: entry.live
            val processSeqs = entry.processSeqs
            val hasProcess = entry.thinking.isNotBlank() || entry.tools.isNotEmpty() ||
                processSeqs.isNotEmpty() || entry.processPending
            LaunchedEffect(expanded, processSeqs, entry.processPending) {
                if (expanded && entry.processPending && processSeqs.isNotEmpty()) onRevealProcess()
            }
            Column(Modifier.fillMaxWidth()) {
                if (hasProcess) {
                    val summary = listOf(
                        if (entry.thinking.isNotBlank()) (if (entry.thinkingRunning) "正在思考" else "已思考") else "",
                        if (entry.tools.isNotEmpty()) (if (entry.tools.any { it.running }) "正在执行 ${entry.tools.size} 个步骤" else "已查看 ${entry.tools.size} 个步骤") else "",
                        entry.processSummary,
                    ).filter { it.isNotBlank() }.joinToString(" · ").ifBlank { "工作步骤" }
                    Row(
                        Modifier.fillMaxWidth().clickable { toggled = !expanded }.padding(vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(
                            Icons.Outlined.ExpandMore,
                            contentDescription = null,
                            tint = c.tertiary,
                            modifier = Modifier.size(18.dp),
                        )
                        Spacer(Modifier.width(6.dp))
                        Text(summary, color = c.secondary, style = XType.base(14f, 1.3f))
                    }
                    if (expanded) {
                        if (entry.thinking.isNotBlank()) {
                            Text(entry.thinking, color = c.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(start = 14.dp, bottom = 4.dp))
                        }
                        for (tool in entry.tools) Box(Modifier.padding(start = 8.dp)) { ToolRow(tool) }
                        for (seq in processSeqs) {
                            val loading = seq in loadingProcess
                            val failure = processErrors[seq]
                            Row(
                                Modifier.fillMaxWidth().padding(start = 14.dp, top = 2.dp, bottom = 4.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                when {
                                    loading -> Text("正在加载过程…", color = c.muted, style = MaterialTheme.typography.bodySmall)
                                    failure != null -> {
                                        Text("过程加载失败：$failure", color = c.red, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                                        Spacer(Modifier.width(8.dp))
                                        XButton("重试", onClick = { onRetryProcess(seq) }, primary = false)
                                    }
                                    else -> Text("待展开加载", color = c.muted, style = MaterialTheme.typography.bodySmall)
                                }
                            }
                        }
                    }
                }
                if (entry.text.isNotBlank()) {
                    MarkdownText(entry.text)
                } else if (entry.live) {
                    Text("正在思考…", color = c.muted, style = MaterialTheme.typography.bodySmall, fontStyle = FontStyle.Italic)
                }
                if (entry.notice != null) {
                    Spacer(Modifier.height(4.dp))
                    NoticeBanner(entry.notice)
                }
                if (entry.presented.isNotEmpty()) {
                    Spacer(Modifier.height(4.dp))
                    PresentedFiles(entry.presented) { file -> onOpenPreview(PreviewRequest(PreviewSource.NodeFile(file.path))) }
                }
                if (entry.taskReports.isNotEmpty()) {
                    for (report in entry.taskReports) {
                        if (report.summary.isNotBlank()) {
                            Spacer(Modifier.height(4.dp))
                            MarkdownText(report.summary)
                        }
                    }
                }
                if (entry.error != null) {
                    Spacer(Modifier.height(4.dp))
                    ErrorBanner(entry.error)
                }
            }
        }
        else -> Unit
    }
}

private fun formatTime(raw: String): String {
    if (raw.isBlank()) return "—"
    return runCatching {
        val instant = Instant.parse(raw)
        DateTimeFormatter.ofPattern("MM-dd HH:mm").withZone(ZoneId.systemDefault()).format(instant)
    }.getOrElse { raw }
}

package com.xgrass.chat.ui.components

import android.content.Context
import android.graphics.Typeface
import android.text.method.LinkMovementMethod
import android.widget.TextView
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.google.gson.JsonObject
import com.xgrass.chat.data.ApprovalAsk
import com.xgrass.chat.data.AttachmentRef
import com.xgrass.chat.data.PlanCard
import com.xgrass.chat.data.PlanReviewAsk
import com.xgrass.chat.data.PresentedFile
import com.xgrass.chat.data.QuestionAnswer
import com.xgrass.chat.data.QuestionAsk
import com.xgrass.chat.data.QuestionSpec
import com.xgrass.chat.data.ScheduleRecord
import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.data.TaskReportCard
import com.xgrass.chat.data.TodoItem
import com.xgrass.chat.data.arr
import com.xgrass.chat.data.int
import com.xgrass.chat.data.objects
import com.xgrass.chat.data.str
import com.xgrass.chat.domain.ToolUi
import com.xgrass.chat.ui.CenteredGlyph
import com.xgrass.chat.ui.DividerLine
import com.xgrass.chat.ui.LocalOpenPreview
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.Pill
import com.xgrass.chat.XgrassApplication
import com.xgrass.chat.ui.XButton
import com.xgrass.chat.ui.XSwitch
import com.xgrass.chat.ui.XTextField
import io.noties.markwon.Markwon
import io.noties.markwon.ext.strikethrough.StrikethroughPlugin
import io.noties.markwon.ext.tables.TablePlugin
import io.noties.markwon.ext.tasklist.TaskListPlugin
import kotlinx.coroutines.flow.MutableStateFlow

internal class MarkdownRenderer(
    val markwon: Markwon,
    val plugin: MarkdownPreviewPlugin,
)

@Composable
internal fun rememberMarkwon(): MarkdownRenderer {
    val context = LocalContext.current
    val container = remember {
        (context.applicationContext as? XgrassApplication)?.container
    }
    val nodeManager = container?.nodeManager
    val fallbackCollapsed = remember { MutableStateFlow(true) }
    val collapsedFlow = container?.settingsRepository?.codeBlockCollapsed ?: fallbackCollapsed
    val defaultCollapsed by collapsedFlow.collectAsState()
    val openPreview = LocalOpenPreview.current
    return remember(nodeManager, openPreview, defaultCollapsed) {
        val builder = Markwon.builder(context)
            .usePlugin(StrikethroughPlugin.create())
            .usePlugin(TablePlugin.create(context))
            .usePlugin(TaskListPlugin.create(context))
        if (nodeManager != null) {
            for (plugin in MarkdownImages.plugins(nodeManager)) {
                builder.usePlugin(plugin)
            }
        }
        // After ImagesPlugin so the Image visitor keeps the drawable spans
        // and wraps them with the click-to-preview handler.
        val previewPlugin = MarkdownPreviewPlugin(openPreview, defaultCollapsed)
        builder.usePlugin(previewPlugin)
        MarkdownRenderer(builder.build(), previewPlugin)
    }
}

@Composable
fun MarkdownText(text: String, modifier: Modifier = Modifier, selectable: Boolean = true) {
    val renderer = rememberMarkwon()
    val colors = LocalXColors.current
    val spSize = 14f * (MaterialTheme.typography.bodyMedium.fontSize.value / 14f)
    val content: @Composable () -> Unit = {
        AndroidView(
            modifier = modifier.fillMaxWidth(),
            factory = { ctx ->
                TextView(ctx).apply {
                    setTextIsSelectable(selectable)
                    movementMethod = LinkMovementMethod.getInstance()
                    setTextColor(colors.text.toArgb())
                    setTextSize(android.util.TypedValue.COMPLEX_UNIT_SP, spSize)
                    setLineSpacing(0f, 1.25f)
                }
            },
            update = { tv ->
                tv.setTextColor(colors.text.toArgb())
                tv.setTextSize(android.util.TypedValue.COMPLEX_UNIT_SP, spSize)
                renderer.plugin.onRedraw = {
                    renderer.markwon.setMarkdown(tv, text)
                }
                renderer.markwon.setMarkdown(tv, text)
            },
        )
    }
    if (selectable) SelectionContainer { content() } else content()
}

@Composable
fun MonospaceText(text: String, modifier: Modifier = Modifier, maxLines: Int = Int.MAX_VALUE) {
    val c = LocalXColors.current
    Box(
        modifier
            .fillMaxWidth()
            .background(c.codeBg, RoundedCornerShape(8.dp))
            .horizontalScroll(rememberScrollState())
            .padding(10.dp),
    ) {
        Text(
            text, fontFamily = FontFamily.Monospace, fontSize = 12.sp, color = c.text,
            maxLines = maxLines, overflow = TextOverflow.Ellipsis, softWrap = maxLines == Int.MAX_VALUE,
        )
    }
}

fun showAppToast(context: Context, message: String) {
    if (message.isBlank()) return
    Toast.makeText(context, message, Toast.LENGTH_SHORT).show()
}

@Composable
fun ErrorBanner(message: String?, modifier: Modifier = Modifier) {
    if (message.isNullOrBlank()) return
    val c = LocalXColors.current
    Box(
        modifier
            .fillMaxWidth()
            .background(c.dangerSoft, RoundedCornerShape(10.dp))
            .padding(horizontal = 12.dp, vertical = 8.dp),
    ) {
        Text(message, color = c.danger, style = MaterialTheme.typography.bodySmall)
    }
}

@Composable
fun NoticeBanner(message: String?, modifier: Modifier = Modifier) {
    if (message.isNullOrBlank()) return
    val c = LocalXColors.current
    Box(
        modifier
            .fillMaxWidth()
            .background(c.blueSoft, RoundedCornerShape(10.dp))
            .padding(horizontal = 12.dp, vertical = 8.dp),
    ) {
        Text(message, color = c.blue, style = MaterialTheme.typography.bodySmall)
    }
}

fun toolDisplayName(name: String): String = when (name) {
    "read", "read_file" -> "读取"
    "write", "write_file" -> "写入"
    "edit", "edit_file", "apply_patch", "patch" -> "编辑"
    "bash", "shell", "exec", "run_command", "terminal" -> "命令"
    "todo_write", "todo" -> "清单"
    "present", "present_file" -> "文件"
    "web_search", "web_fetch" -> "搜索"
    "dispatch_task", "send_subagent", "subagent" -> "任务"
    "ask_user_question" -> "提问"
    "exit_plan_mode" -> "计划"
    "read_image" -> "图片"
    "job" -> "任务"
    else -> name.ifEmpty { "工具" }
}

fun toolSubtitle(tool: ToolUi): String {
    val args = tool.args
    val candidate = listOf("path", "file_path", "command", "cmd", "pattern", "query", "url", "name", "title")
        .firstNotNullOfOrNull { key -> args.get(key)?.takeIf { it.isJsonPrimitive }?.asString?.takeIf { it.isNotBlank() } }
    if (!candidate.isNullOrBlank()) return candidate.lineSequence().first().take(120)
    if (tool.title != null) return tool.title
    val first = tool.content.lineSequence().firstOrNull()?.trim().orEmpty()
    return first.take(100)
}

fun taskStatusLabel(status: String): String = when (status) {
    "pending" -> "等待中"
    "running", "working" -> "运行中"
    "waiting_user" -> "等待用户"
    "retrying" -> "重试中"
    "completed" -> "已完成"
    "failed" -> "失败"
    "interrupted" -> "已中断"
    "sleeping" -> "休眠"
    "deleted" -> "已删除"
    else -> status.ifEmpty { "未知" }
}

@Composable
fun ToolRow(tool: ToolUi) {
    val c = LocalXColors.current
    var expanded by remember(tool.id) { mutableStateOf(false) }
    Column(
        Modifier
            .fillMaxWidth()
            .clickable { expanded = !expanded }
            .padding(vertical = 3.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            CenteredGlyph(if (expanded) "⌄" else "›", color = c.muted, fontSize = 13.sp, modifier = Modifier.width(16.dp))
            Text(
                toolDisplayName(tool.name),
                color = if (tool.isError) c.danger else c.muted,
                fontSize = 12.sp,
                modifier = Modifier.width(44.dp),
                maxLines = 1,
            )
            Text(
                toolSubtitle(tool).ifEmpty { if (tool.running) "执行中…" else "完成" },
                color = if (tool.isError) c.danger else c.text,
                fontSize = 13.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            if (tool.running) {
                Text("…", color = c.blue, fontSize = 13.sp)
            }
        }
        if (expanded && (tool.content.isNotBlank() || tool.args.size() > 0 || tool.todos.isNotEmpty())) {
            Column(Modifier.padding(start = 16.dp, top = 4.dp, bottom = 4.dp)) {
                if (tool.args.size() > 0) {
                    MonospaceText(tool.args.toString(), maxLines = 8)
                    Spacer(Modifier.height(4.dp))
                }
                if (tool.todos.isNotEmpty()) {
                    for (item in tool.todos) {
                        Text(
                            (if (item.status == "completed") "✓ " else "○ ") + item.content,
                            color = if (item.status == "completed") c.muted else c.text,
                            fontSize = 13.sp,
                        )
                    }
                }
                if (tool.content.isNotBlank()) MonospaceText(tool.content, maxLines = 24)
            }
        }
    }
}

@Composable
fun TodoChecklist(todos: List<TodoItem>, modifier: Modifier = Modifier) {
    val c = LocalXColors.current
    Column(modifier.fillMaxWidth()) {
        for (item in todos) {
            val done = item.status == "completed"
            val active = item.status == "in_progress"
            Row(Modifier.padding(vertical = 3.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    if (done) "✓" else if (active) "●" else "○",
                    color = if (done) c.brand else if (active) c.blue else c.muted,
                    modifier = Modifier.width(20.dp),
                )
                Text(
                    item.content,
                    color = if (done) c.muted else c.text,
                    style = MaterialTheme.typography.bodyMedium,
                    textDecoration = if (done) androidx.compose.ui.text.style.TextDecoration.LineThrough else null,
                )
            }
        }
    }
}

@Composable
fun ReminderCard(schedule: ScheduleRecord, occurrenceAt: Long?, prompt: String, onClick: (() -> Unit)? = null) {
    val c = LocalXColors.current
    val time = remember(occurrenceAt) {
        occurrenceAt?.let {
            java.text.SimpleDateFormat("HH:mm", java.util.Locale.getDefault()).format(java.util.Date(it))
        } ?: ""
    }
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, RoundedCornerShape(14.dp))
            .border(1.dp, c.border, RoundedCornerShape(14.dp))
            .then(if (onClick != null) Modifier.clickable { onClick() } else Modifier)
            .padding(14.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("提醒 · 已触发", color = c.brand, fontSize = 12.sp, modifier = Modifier.weight(1f))
            if (time.isNotEmpty()) Text(time, color = c.muted, fontSize = 12.sp)
        }
        Spacer(Modifier.height(4.dp))
        Text(schedule.title.ifEmpty { "自动提醒" }, style = MaterialTheme.typography.titleMedium)
        val detail = listOf(schedule.frequency, schedule.timeZone).filter { it.isNotBlank() }.joinToString(" · ")
        if (detail.isNotBlank()) Text(detail, color = c.muted, fontSize = 12.sp)
        if (prompt.isNotBlank()) {
            Spacer(Modifier.height(4.dp))
            Text(prompt, color = c.text, style = MaterialTheme.typography.bodyMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}

@Composable
fun AttachmentChip(attachment: AttachmentRef, onClick: () -> Unit) {
    val c = LocalXColors.current
    Row(
        Modifier
            .background(c.surface, RoundedCornerShape(10.dp))
            .border(1.dp, c.border, RoundedCornerShape(10.dp))
            .clickable { onClick() }
            .padding(horizontal = 10.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("📎", fontSize = 12.sp)
        Spacer(Modifier.width(6.dp))
        Text(attachment.name.ifEmpty { "附件" }, fontSize = 12.sp, color = c.text, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.width(150.dp))
        if (attachment.size != null) {
            Spacer(Modifier.width(6.dp))
            Text(formatSize(attachment.size), color = c.muted, fontSize = 11.sp)
        }
    }
}

fun formatSize(bytes: Long): String = when {
    bytes >= 1024 * 1024 -> "%.1f MB".format(bytes / 1024.0 / 1024.0)
    bytes >= 1024 -> "%.1f KB".format(bytes / 1024.0)
    else -> "$bytes B"
}

@Composable
fun TaskCardView(card: TaskCard, onClick: (Int) -> Unit) {
    val c = LocalXColors.current
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, RoundedCornerShape(14.dp))
            .border(1.dp, c.border, RoundedCornerShape(14.dp))
            .clickable { onClick(card.taskId) }
            .padding(12.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("#${card.taskId} ${card.task}", style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            Spacer(Modifier.width(8.dp))
            TaskStatusPill(card.status)
        }
        if (card.subAgentName.isNotBlank() || card.className.isNotBlank()) {
            Spacer(Modifier.height(4.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    listOf(card.subAgentName, card.className).filter { it.isNotBlank() }.joinToString(" · "),
                    color = c.muted, fontSize = 12.sp, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                CenteredGlyph("›", color = c.muted, fontSize = 18.sp)
            }
        }
    }
}

@Composable
fun TaskListPanelView(
    tasks: List<TaskCard>,
    expanded: Boolean,
    onToggle: () -> Unit,
    onOpenTask: (Int) -> Unit,
) {
    val c = LocalXColors.current
    val runningCount = tasks.count { it.status == "running" || it.status == "pending" || it.status == "waiting_user" }
    Column(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 4.dp)
            .background(c.surface, RoundedCornerShape(14.dp))
            .border(1.dp, c.border, RoundedCornerShape(14.dp)),
    ) {
        Row(
            Modifier.fillMaxWidth().clickable { onToggle() }.padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("任务列表", style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium, modifier = Modifier.weight(1f))
            Text("$runningCount 个运行中", color = c.muted, fontSize = 12.sp)
            Spacer(Modifier.width(6.dp))
            CenteredGlyph(if (expanded) "⌄" else "›", color = c.muted, fontSize = 14.sp)
        }
        if (expanded) {
            DividerLine()
            for (task in tasks) {
                Row(
                    Modifier.fillMaxWidth().clickable { onOpenTask(task.taskId) }.padding(horizontal = 12.dp, vertical = 9.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        if (task.status == "waiting_user") "●" else "○",
                        color = if (task.status == "waiting_user") c.warn else c.blue,
                        modifier = Modifier.width(20.dp),
                    )
                    Column(Modifier.weight(1f)) {
                        Text(
                            "#${task.taskId} ${task.task}", style = MaterialTheme.typography.bodyMedium,
                            maxLines = 1, overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            listOf(taskStatusLabel(task.status), task.subAgentName).filter { it.isNotBlank() }.joinToString(" · "),
                            color = c.muted, fontSize = 11.sp,
                        )
                    }
                    CenteredGlyph("›", color = c.muted, fontSize = 18.sp)
                }
            }
        }
    }
}

@Composable
fun TaskStatusPill(status: String) {
    val c = LocalXColors.current
    val color = when (status) {
        "running" -> c.blue
        "completed" -> c.brand
        "waiting_user" -> c.warn
        "failed", "interrupted" -> c.danger
        else -> c.muted
    }
    val bg = when (status) {
        "running" -> c.blueSoft
        "completed" -> if (c.dark) Color(0xFF1C3324) else Color(0xFFE7F6EC)
        "waiting_user" -> if (c.dark) Color(0xFF3A2F1A) else Color(0xFFFEF3C7)
        "failed", "interrupted" -> c.dangerSoft
        else -> c.bubble
    }
    Pill(taskStatusLabel(status), color, bg)
}

@Composable
fun TaskReportCardView(report: TaskReportCard, onClick: (Int) -> Unit) {
    val c = LocalXColors.current
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, RoundedCornerShape(14.dp))
            .border(1.dp, c.border, RoundedCornerShape(14.dp))
            .clickable { onClick(report.taskId) }
            .padding(12.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("#${report.taskId} ${report.title ?: report.subAgentName}", style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Spacer(Modifier.width(8.dp))
            TaskStatusPill(report.status)
        }
        if (report.summary.isNotBlank()) {
            Spacer(Modifier.height(6.dp))
            MarkdownText(report.summary.take(600))
        }
        if (report.task.isNotBlank()) {
            Spacer(Modifier.height(4.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(report.task, color = c.muted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                CenteredGlyph("›", color = c.muted, fontSize = 18.sp)
            }
        }
    }
}

@Composable
fun PlanCardView(card: PlanCard, onOpen: (PlanCard) -> Unit) {
    val c = LocalXColors.current
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, RoundedCornerShape(14.dp))
            .border(1.dp, c.border, RoundedCornerShape(14.dp))
            .padding(14.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("计划 · Markdown", color = c.muted, fontSize = 12.sp, modifier = Modifier.weight(1f))
            CenteredGlyph("×", color = c.muted, fontSize = 16.sp)
        }
        Spacer(Modifier.height(4.dp))
        Text(card.title.ifEmpty { "计划" }, style = MaterialTheme.typography.titleMedium)
        val preview = (card.plan ?: "").lineSequence().filter { it.isNotBlank() }.take(4).joinToString("\n")
        if (preview.isNotBlank()) {
            Spacer(Modifier.height(6.dp))
            Text(preview, color = c.text, style = MaterialTheme.typography.bodyMedium, maxLines = 4, overflow = TextOverflow.Ellipsis)
        }
        Spacer(Modifier.height(8.dp))
        Text("查看全文", color = c.blue, fontSize = 13.sp, modifier = Modifier.clickable { onOpen(card) })
    }
}

@Composable
fun PresentedFiles(list: List<PresentedFile>, onOpen: (PresentedFile) -> Unit) {
    if (list.isEmpty()) return
    val c = LocalXColors.current
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, RoundedCornerShape(14.dp))
            .border(1.dp, c.border, RoundedCornerShape(14.dp))
            .padding(10.dp),
    ) {
        for (file in list.distinctBy { it.path }) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .clickable { onOpen(file) }
                    .padding(vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("📄", fontSize = 14.sp)
                Spacer(Modifier.width(8.dp))
                Column(Modifier.weight(1f)) {
                    Text(file.path.substringAfterLast('/').substringAfterLast('\\'), style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (!file.description.isNullOrBlank()) Text(file.description, color = c.muted, fontSize = 12.sp)
                }
                CenteredGlyph("›", color = c.muted, fontSize = 18.sp)
            }
        }
    }
}

@Composable
fun ApprovalCardView(
    ask: ApprovalAsk,
    onAnswer: (Boolean, Boolean) -> Unit,
    busy: Boolean,
) {
    val c = LocalXColors.current
    var always by remember(ask.requestId) { mutableStateOf(false) }
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, RoundedCornerShape(16.dp))
            .border(1.dp, c.border, RoundedCornerShape(16.dp))
            .padding(14.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("等待审批", color = c.warn, fontSize = 12.sp, modifier = Modifier.weight(1f))
            Pill(ask.toolName.ifEmpty { "tool" }, c.muted, c.bubble)
        }
        Spacer(Modifier.height(6.dp))
        Text("请求权限：${ask.permissions}", style = MaterialTheme.typography.bodyMedium)
        if (ask.justification.isNotBlank()) {
            Spacer(Modifier.height(4.dp))
            Text(ask.justification, style = MaterialTheme.typography.bodyMedium, color = c.text)
        }
        if (!ask.command.isNullOrBlank()) {
            Spacer(Modifier.height(8.dp))
            MonospaceText(ask.command, maxLines = 8)
        }
        if (ask.rememberable) {
            Spacer(Modifier.height(6.dp))
            Row(
                Modifier.fillMaxWidth().clickable { always = !always }.padding(vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(if (always) "☑" else "□", fontSize = 16.sp, color = c.text)
                Spacer(Modifier.width(8.dp))
                Text("总是允许", style = MaterialTheme.typography.bodyMedium)
            }
        }
        Spacer(Modifier.height(8.dp))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End, verticalAlignment = Alignment.CenterVertically) {
            XButton("拒绝", onClick = { onAnswer(false, false) }, primary = false, enabled = !busy)
            Spacer(Modifier.width(8.dp))
            XButton(if (always) "总是允许" else "允许一次", onClick = { onAnswer(true, always) }, enabled = !busy)
        }
    }
}

@Composable
fun QuestionCardView(ask: QuestionAsk, onSubmit: (List<QuestionAnswer>) -> Unit, onCancel: () -> Unit, busy: Boolean) {
    val c = LocalXColors.current
    val selections = remember(ask.requestId) {
        mutableStateOf(ask.questions.associate { q -> q.id to mutableListOf<String>() })
    }
    val otherText = remember(ask.requestId) { mutableStateOf(ask.questions.associate { q -> q.id to "" }) }
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, RoundedCornerShape(16.dp))
            .border(1.dp, c.border, RoundedCornerShape(16.dp))
            .padding(14.dp),
    ) {
        for (q in ask.questions) {
            if (!q.header.isNullOrBlank()) {
                Text(q.header, color = c.muted, fontSize = 12.sp)
                Spacer(Modifier.height(2.dp))
            }
            Text(q.question, style = MaterialTheme.typography.bodyLarge)
            Spacer(Modifier.height(6.dp))
            val selected = selections.value[q.id] ?: mutableListOf()
            for (opt in q.options) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clickable {
                            if (q.multiSelect) {
                                if (opt.label in selected) selected.remove(opt.label) else selected.add(opt.label)
                            } else {
                                selected.clear(); selected.add(opt.label)
                            }
                            selections.value = selections.value.toMutableMap()
                        }
                        .padding(vertical = 5.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        if (q.multiSelect) (if (opt.label in selected) "☑" else "□") else (if (opt.label in selected) "◉" else "○"),
                        color = if (opt.label in selected) c.blue else c.muted,
                        modifier = Modifier.width(24.dp),
                    )
                    Column {
                        Text(opt.label, style = MaterialTheme.typography.bodyMedium)
                        if (!opt.description.isNullOrBlank()) Text(opt.description, color = c.muted, fontSize = 12.sp)
                    }
                }
            }
            val other = otherText.value[q.id].orEmpty()
            XTextField(
                value = other,
                onValueChange = { otherText.value = otherText.value + (q.id to it) },
                placeholder = if (q.options.isEmpty()) "输入回答" else "其他（可选）",
                modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
            )
            Spacer(Modifier.height(8.dp))
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            XButton("取消", onClick = onCancel, primary = false, enabled = !busy)
            Spacer(Modifier.width(8.dp))
            XButton(
                "提交",
                onClick = {
                    val answers = ask.questions.map { q ->
                        val list = (selections.value[q.id] ?: mutableListOf()).toMutableList()
                        val other = otherText.value[q.id]?.trim().orEmpty()
                        if (other.isNotEmpty()) list.add(other)
                        QuestionAnswer(q.id, list)
                    }
                    onSubmit(answers)
                },
                enabled = !busy,
            )
        }
    }
}

@Composable
fun PlanReviewCardView(ask: PlanReviewAsk, onOpen: () -> Unit, onAnswer: (Boolean, String?) -> Unit, busy: Boolean) {
    val c = LocalXColors.current
    var feedbackMode by remember(ask.requestId) { mutableStateOf(false) }
    var feedback by remember(ask.requestId) { mutableStateOf("") }
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, RoundedCornerShape(16.dp))
            .border(1.dp, c.border, RoundedCornerShape(16.dp))
            .padding(14.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("计划 · Markdown", color = c.muted, fontSize = 12.sp, modifier = Modifier.weight(1f))
            CenteredGlyph("×", color = c.muted, fontSize = MaterialTheme.typography.bodyLarge.fontSize)
        }
        Spacer(Modifier.height(4.dp))
        Text(ask.title.ifEmpty { "计划" }, style = MaterialTheme.typography.titleMedium)
        val preview = ask.plan.lineSequence().filter { it.isNotBlank() }.take(5).joinToString("\n")
        if (preview.isNotBlank()) {
            Spacer(Modifier.height(6.dp))
            Text(preview, style = MaterialTheme.typography.bodyMedium, maxLines = 5, overflow = TextOverflow.Ellipsis)
        }
        Spacer(Modifier.height(6.dp))
        Text("查看全文", color = c.blue, fontSize = 13.sp, modifier = Modifier.clickable { onOpen() })
        if (feedbackMode) {
            Spacer(Modifier.height(8.dp))
            XTextField(
                value = feedback, onValueChange = { feedback = it },
                placeholder = "说明需要修改的地方", singleLine = false, modifier = Modifier.fillMaxWidth(),
            )
        }
        Spacer(Modifier.height(10.dp))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            if (feedbackMode) {
                XButton("返回", onClick = { feedbackMode = false }, primary = false, enabled = !busy)
                Spacer(Modifier.width(8.dp))
                XButton("提交修改要求", onClick = { onAnswer(false, feedback.ifBlank { null }) }, enabled = !busy)
            } else {
                XButton("要求修改", onClick = { feedbackMode = true }, primary = false, enabled = !busy)
                Spacer(Modifier.width(8.dp))
                XButton("同意执行", onClick = { onAnswer(true, null) }, enabled = !busy)
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun AttachmentWrap(namesAndSizes: List<Pair<String, Long?>>, onRemove: ((Int) -> Unit)? = null, onClick: ((Int) -> Unit)? = null) {
    if (namesAndSizes.isEmpty()) return
    val c = LocalXColors.current
    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        namesAndSizes.forEachIndexed { index, (name, size) ->
            Row(
                Modifier
                    .background(c.surface, RoundedCornerShape(8.dp))
                    .border(1.dp, c.border, RoundedCornerShape(8.dp))
                    .clickable(enabled = onClick != null) { onClick?.invoke(index) }
                    .padding(horizontal = 8.dp, vertical = 5.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(name, fontSize = 12.sp, color = c.text, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.width(120.dp))
                if (size != null) {
                    Spacer(Modifier.width(4.dp))
                    Text(formatSize(size), fontSize = 10.sp, color = c.muted)
                }
                if (onRemove != null) {
                    Spacer(Modifier.width(6.dp))
                    CenteredGlyph("×", color = c.muted, fontSize = 14.sp, modifier = Modifier.clickable { onRemove(index) })
                }
            }
        }
    }
}

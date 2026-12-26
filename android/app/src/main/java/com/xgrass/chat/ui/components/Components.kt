package com.xgrass.chat.ui.components

import android.content.Context
import android.text.method.LinkMovementMethod
import android.util.TypedValue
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
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.ExpandMore
import androidx.compose.material.icons.outlined.RadioButtonUnchecked
import androidx.compose.material3.Icon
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
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.xgrass.chat.XgrassApplication
import com.xgrass.chat.data.ApprovalAsk
import com.xgrass.chat.data.AttachmentRef
import com.xgrass.chat.data.PlanCard
import com.xgrass.chat.data.PlanReviewAsk
import com.xgrass.chat.data.PresentedFile
import com.xgrass.chat.data.QuestionAnswer
import com.xgrass.chat.data.QuestionAsk
import com.xgrass.chat.data.ScheduleRecord
import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.data.TaskReportCard
import com.xgrass.chat.data.TodoItem
import com.xgrass.chat.domain.ToolUi
import com.xgrass.chat.ui.LocalOpenPreview
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.XButton
import com.xgrass.chat.ui.XTextField
import com.xgrass.chat.ui.XType
import io.noties.markwon.AbstractMarkwonPlugin
import io.noties.markwon.Markwon
import io.noties.markwon.core.MarkwonTheme
import io.noties.markwon.ext.strikethrough.StrikethroughPlugin
import io.noties.markwon.ext.tables.TablePlugin
import io.noties.markwon.ext.tables.TableTheme
import io.noties.markwon.ext.tasklist.TaskListPlugin
import kotlinx.coroutines.flow.MutableStateFlow

internal class MarkdownRenderer(
    val markwon: Markwon,
    val plugin: MarkdownPreviewPlugin,
)

@Composable
internal fun rememberMarkwon(): MarkdownRenderer {
    val context = LocalContext.current
    val colors = LocalXColors.current
    val container = remember {
        (context.applicationContext as? XgrassApplication)?.container
    }
    val nodeManager = container?.nodeManager
    val fallbackCollapsed = remember { MutableStateFlow(true) }
    val collapsedFlow = container?.settingsRepository?.codeBlockCollapsed ?: fallbackCollapsed
    val defaultCollapsed by collapsedFlow.collectAsState()
    val openPreview = LocalOpenPreview.current
    val expansionState = remember(defaultCollapsed) { MarkdownPreviewState(defaultCollapsed) }
    return remember(
        nodeManager, openPreview, defaultCollapsed, context, expansionState,
        colors.dark, colors.blue, colors.text, colors.codeBg, colors.border, colors.borderStrong,
        colors.tertiary, colors.surfaceStrong, colors.bgSoft,
    ) {
        val builder = Markwon.builder(context)
            .usePlugin(StrikethroughPlugin.create())
            .usePlugin(
                TablePlugin.create(
                    TableTheme.buildWithDefaults(context)
                        .tableCellPadding((8f * context.resources.displayMetrics.density + 0.5f).toInt())
                        .tableBorderColor(colors.borderStrong.toArgb())
                        .tableBorderWidth(1)
                        .tableOddRowBackgroundColor(Color.Transparent.toArgb())
                        .tableEvenRowBackgroundColor(Color.Transparent.toArgb())
                        .tableHeaderRowBackgroundColor(colors.bgSoft.toArgb())
                        .build(),
                ),
            )
            .usePlugin(TaskListPlugin.create(context))
            .usePlugin(object : AbstractMarkwonPlugin() {
                override fun configureTheme(builder: MarkwonTheme.Builder) {
                    builder
                        .linkColor(colors.blue.toArgb())
                        .isLinkUnderlined(true)
                        .codeTextColor(colors.text.toArgb())
                        .codeBackgroundColor(colors.codeBg.toArgb())
                        .codeBlockTextColor(colors.text.toArgb())
                        .codeBlockBackgroundColor(colors.codeBg.toArgb())
                        .blockQuoteColor(colors.borderStrong.toArgb())
                        .thematicBreakColor(colors.border.toArgb())
                        .listItemColor(colors.tertiary.toArgb())
                }
            })
        if (nodeManager != null) {
            for (plugin in MarkdownImages.plugins(nodeManager)) {
                builder.usePlugin(plugin)
            }
        }
        val previewPlugin = MarkdownPreviewPlugin(
            onOpenPreview = openPreview,
            defaultCollapsed = defaultCollapsed,
            actionColor = colors.blue.toArgb(),
            mutedColor = colors.tertiary.toArgb(),
            codeBackground = colors.codeBg.toArgb(),
            borderColor = colors.border.toArgb(),
            blockRadiusPx = 14f * context.resources.displayMetrics.density,
            state = expansionState,
        )
        builder.usePlugin(previewPlugin)
        MarkdownRenderer(builder.build(), previewPlugin)
    }
}

@Composable
fun MarkdownText(text: String, modifier: Modifier = Modifier, selectable: Boolean = true) {
    val renderer = rememberMarkwon()
    val colors = LocalXColors.current
    val spSize = MaterialTheme.typography.bodyLarge.fontSize.value
    val content: @Composable () -> Unit = {
        AndroidView(
            modifier = modifier.fillMaxWidth(),
            factory = { ctx ->
                TextView(ctx).apply {
                    setTextIsSelectable(selectable)
                    movementMethod = LinkMovementMethod.getInstance()
                    includeFontPadding = false
                    setTextColor(colors.text.toArgb())
                    setLinkTextColor(colors.blue.toArgb())
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, spSize)
                    applyLineHeight(this, 1.65f)
                }
            },
            update = { tv ->
                tv.setTextIsSelectable(selectable)
                tv.setTextColor(colors.text.toArgb())
                tv.setLinkTextColor(colors.blue.toArgb())
                tv.setLineSpacing(0f, 1f)
                tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, spSize)
                applyLineHeight(tv, 1.65f)
                renderer.plugin.onRedraw = {
                    renderer.markwon.setMarkdown(tv, text)
                }
                renderer.markwon.setMarkdown(tv, text)
            },
        )
    }
    if (selectable) SelectionContainer { content() } else content()
}

/** Set line height from measured font metrics, not Flutter's raw multiplier. */
private fun applyLineHeight(tv: TextView, ratio: Float) {
    val paint = tv.paint
    val desired = paint.textSize * ratio
    val extra = (desired - paint.fontSpacing).coerceAtLeast(0f)
    tv.setLineSpacing(extra, 1f)
}

@Composable
fun MonospaceText(
    text: String,
    modifier: Modifier = Modifier,
    maxLines: Int = Int.MAX_VALUE,
    maxHeight: Dp? = null,
    selectable: Boolean = true,
) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(UiRadius.md)
    val body: @Composable () -> Unit = {
        Column(
            modifier
                .fillMaxWidth()
                .then(if (maxHeight != null) Modifier.heightIn(max = maxHeight) else Modifier)
                .background(c.codeBg, shape)
                .border(UiRadius.hairline, c.border, shape)
                .verticalScroll(rememberScrollState())
                .horizontalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 12.dp),
        ) {
            Text(
                text,
                style = XType.base(13f, 1.55f).copy(
                    fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace,
                    fontFeatureSettings = "calt 0, liga 0",
                    color = c.text,
                ),
                maxLines = maxLines,
                overflow = TextOverflow.Ellipsis,
                softWrap = maxLines == Int.MAX_VALUE,
            )
        }
    }
    if (selectable) SelectionContainer { body() } else body()
}

fun showAppToast(context: Context, message: String) {
    if (message.isBlank()) return
    Toast.makeText(context, message, Toast.LENGTH_SHORT).show()
}

@Composable
fun ErrorBanner(message: String?, modifier: Modifier = Modifier) {
    if (message.isNullOrBlank()) return
    XNoticeBanner(message, modifier, NoticeTone.Danger)
}

@Composable
fun NoticeBanner(message: String?, modifier: Modifier = Modifier) {
    if (message.isNullOrBlank()) return
    XNoticeBanner(message, modifier, NoticeTone.Info)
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
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier
                .fillMaxWidth()
                .heightIn(min = UiMetrics.processMinHeight.dp)
                .clickable { expanded = !expanded }
                .padding(vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.size(UiMetrics.processLead.dp), contentAlignment = Alignment.Center) {
                Icon(
                    Icons.Outlined.ChevronRight,
                    contentDescription = null,
                    tint = c.tertiary,
                    modifier = Modifier.size(15.dp).rotate(if (expanded) 90f else 0f),
                )
            }
            Spacer(Modifier.width(UiMetrics.processGap.dp))
            Text(
                toolDisplayName(tool.name),
                color = if (tool.isError) c.red else c.tertiary,
                style = XType.micro(),
                maxLines = 1,
                modifier = Modifier.widthIn(min = 36.dp, max = 56.dp),
            )
            Spacer(Modifier.width(6.dp))
            Text(
                toolSubtitle(tool).ifEmpty { if (tool.running) "执行中…" else "完成" },
                color = if (tool.isError) c.red else c.text,
                style = XType.base(13f, 1.45f),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            if (tool.running) {
                Spacer(Modifier.width(6.dp))
                StatusDot(StatusTone.Progress, size = 6)
            }
        }
        if (expanded && (tool.content.isNotBlank() || tool.args.size() > 0 || tool.todos.isNotEmpty())) {
            Column(
                Modifier
                    .fillMaxWidth()
                    .padding(start = 32.dp, top = 2.dp, bottom = 6.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                if (tool.args.size() > 0) {
                    MonospaceText(tool.args.toString(), maxLines = 8, maxHeight = 200.dp)
                }
                if (tool.todos.isNotEmpty()) {
                    TodoChecklist(tool.todos)
                }
                if (tool.content.isNotBlank()) {
                    MonospaceText(tool.content, maxHeight = UiMetrics.processDetailMaxHeight.dp)
                }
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
            val cancelled = item.status == "cancelled"
            val unknown = !done && !active && !cancelled && item.status != "pending"
            Row(
                Modifier.fillMaxWidth().padding(vertical = 3.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(Modifier.size(24.dp), contentAlignment = Alignment.Center) {
                    when {
                        done -> Icon(
                            Icons.Outlined.CheckCircle,
                            contentDescription = "已完成",
                            tint = c.green,
                            modifier = Modifier.size(16.dp),
                        )
                        active -> StatusDot(StatusTone.Progress, size = 7)
                        cancelled -> Icon(
                            Icons.Outlined.Close,
                            contentDescription = "已取消",
                            tint = c.tertiary,
                            modifier = Modifier.size(16.dp),
                        )
                        unknown -> Icon(
                            Icons.Outlined.RadioButtonUnchecked,
                            contentDescription = "未知状态",
                            tint = c.amber,
                            modifier = Modifier.size(16.dp),
                        )
                        else -> Icon(
                            Icons.Outlined.RadioButtonUnchecked,
                            contentDescription = "待处理",
                            tint = c.tertiary,
                            modifier = Modifier.size(16.dp),
                        )
                    }
                }
                Spacer(Modifier.width(6.dp))
                Text(
                    item.content,
                    color = if (done || cancelled) c.tertiary else c.text,
                    style = XType.base(14f, 1.55f),
                    textDecoration = if (done || cancelled) TextDecoration.LineThrough else null,
                )
            }
        }
    }
}

@Composable
fun ReminderCard(
    schedule: ScheduleRecord,
    occurrenceAt: Long?,
    prompt: String,
    onClick: (() -> Unit)? = null,
    modifier: Modifier = Modifier,
) {
    val c = LocalXColors.current
    val time = remember(occurrenceAt) {
        occurrenceAt?.let {
            java.text.SimpleDateFormat("HH:mm", java.util.Locale.getDefault()).format(java.util.Date(it))
        } ?: ""
    }
    Column(
        modifier
            .fillMaxWidth()
            .background(c.surface, RoundedCornerShape(UiRadius.md))
            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
            .then(if (onClick != null) Modifier.clickable { onClick() } else Modifier)
            .padding(14.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(
                Modifier
                    .background(c.amber.copy(alpha = 0.12f), RoundedCornerShape(UiRadius.xs))
                    .padding(horizontal = 6.dp, vertical = 2.dp),
            ) {
                Text("提醒 · 已触发", color = c.amber, style = XType.micro(), fontWeight = FontWeight.Medium)
            }
            Spacer(Modifier.weight(1f))
            if (time.isNotEmpty()) Text(time, color = c.tertiary, style = XType.micro())
        }
        Spacer(Modifier.height(6.dp))
        Text(schedule.title.ifEmpty { "自动提醒" }, style = XType.title16(), color = c.text)
        val detail = listOf(schedule.frequency, schedule.timeZone).filter { it.isNotBlank() }.joinToString(" · ")
        if (detail.isNotBlank()) {
            Spacer(Modifier.height(2.dp))
            Text(detail, color = c.tertiary, style = XType.caption())
        }
        if (prompt.isNotBlank()) {
            Spacer(Modifier.height(6.dp))
            Text(prompt, color = c.text, style = XType.body(), maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}

@Composable
fun AttachmentChip(attachment: AttachmentRef, onClick: () -> Unit) {
    val c = LocalXColors.current
    Row(
        Modifier
            .heightIn(min = 48.dp)
            .background(c.bgSoft, RoundedCornerShape(UiRadius.sm))
            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.sm))
            .clickable { onClick() }
            .padding(horizontal = 10.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Outlined.Description, contentDescription = null, tint = c.tertiary, modifier = Modifier.size(16.dp))
        Spacer(Modifier.width(6.dp))
        Text(
            attachment.name.ifEmpty { "附件" },
            style = XType.caption(),
            color = c.text,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.widthIn(max = 140.dp),
        )
        if (attachment.size != null) {
            Spacer(Modifier.width(6.dp))
            Text(formatSize(attachment.size), color = c.tertiary, style = XType.micro())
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
            .background(c.surface, RoundedCornerShape(UiRadius.md))
            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
            .clickable { onClick(card.taskId) }
            .padding(14.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                "#${card.taskId} ${card.task}",
                style = XType.base(14f, 1.45f, FontWeight.Medium),
                color = c.text,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Spacer(Modifier.width(8.dp))
            TaskStatusPill(card.status)
        }
        if (card.subAgentName.isNotBlank() || card.className.isNotBlank()) {
            Spacer(Modifier.height(6.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    listOf(card.subAgentName, card.className).filter { it.isNotBlank() }.joinToString(" · "),
                    color = c.tertiary,
                    style = XType.caption(),
                    modifier = Modifier.weight(1f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Icon(Icons.Outlined.ChevronRight, contentDescription = null, tint = c.tertiary, modifier = Modifier.size(18.dp))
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
            .padding(horizontal = 12.dp, vertical = 4.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Column(
            Modifier
                .widthIn(max = UiMetrics.composerMaxWidth.dp)
                .fillMaxWidth()
                .background(c.surface, RoundedCornerShape(UiRadius.md))
                .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md)),
        ) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .clickable { onToggle() }
                    .padding(horizontal = 14.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("任务列表", style = XType.base(14f, 1.45f, FontWeight.Medium), color = c.text, modifier = Modifier.weight(1f))
                Text("$runningCount 个运行中", color = c.tertiary, style = XType.caption())
                Spacer(Modifier.width(6.dp))
                Icon(
                    Icons.Outlined.ExpandMore,
                    contentDescription = null,
                    tint = c.tertiary,
                    modifier = Modifier.size(18.dp).rotate(if (expanded) 180f else 0f),
                )
            }
            if (expanded) {
                XCardRowDivider(insetStart = 14.dp)
                for (task in tasks) {
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .heightIn(min = 52.dp)
                            .clickable { onOpenTask(task.taskId) }
                            .padding(horizontal = 14.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        StatusDot(
                            if (task.status == "waiting_user") StatusTone.Warn else StatusTone.Progress,
                            size = 7,
                        )
                        Spacer(Modifier.width(10.dp))
                        Column(Modifier.weight(1f)) {
                            Text(
                                "#${task.taskId} ${task.task}",
                                style = XType.base(14f, 1.45f),
                                color = c.text,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Text(
                                listOf(taskStatusLabel(task.status), task.subAgentName).filter { it.isNotBlank() }.joinToString(" · "),
                                color = c.tertiary,
                                style = XType.micro(),
                            )
                        }
                        Icon(Icons.Outlined.ChevronRight, contentDescription = null, tint = c.tertiary, modifier = Modifier.size(18.dp))
                    }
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
        "completed" -> c.green
        "waiting_user" -> c.amber
        "failed", "interrupted" -> c.red
        else -> c.secondary
    }
    val bg = when (status) {
        "running" -> c.blueSoft
        "completed" -> c.green.copy(alpha = if (c.dark) 0.18f else 0.13f)
        "waiting_user" -> c.amber.copy(alpha = if (c.dark) 0.18f else 0.14f)
        "failed", "interrupted" -> c.red.copy(alpha = if (c.dark) 0.18f else 0.12f)
        else -> c.bubble
    }
    XStatusTag(taskStatusLabel(status), color, bg)
}

@Composable
fun TaskReportCardView(report: TaskReportCard, onClick: (Int) -> Unit) {
    val c = LocalXColors.current
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, RoundedCornerShape(UiRadius.md))
            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
            .clickable { onClick(report.taskId) }
            .padding(14.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                "#${report.taskId} ${report.title ?: report.subAgentName}",
                style = XType.base(14f, 1.45f, FontWeight.Medium),
                color = c.text,
                modifier = Modifier.weight(1f),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            Spacer(Modifier.width(8.dp))
            TaskStatusPill(report.status)
        }
        if (report.summary.isNotBlank()) {
            Spacer(Modifier.height(8.dp))
            MarkdownText(report.summary)
        }
        if (report.task.isNotBlank()) {
            Spacer(Modifier.height(6.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    report.task,
                    color = c.tertiary,
                    style = XType.caption(),
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Icon(Icons.Outlined.ChevronRight, contentDescription = null, tint = c.tertiary, modifier = Modifier.size(18.dp))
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
            .background(c.surface, RoundedCornerShape(UiRadius.md))
            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
            .padding(14.dp),
    ) {
        Text("计划 · Markdown", color = c.tertiary, style = XType.caption())
        Spacer(Modifier.height(4.dp))
        Text(card.title.ifEmpty { "计划" }, style = XType.title16(), color = c.text)
        val preview = (card.plan ?: "").lineSequence().filter { it.isNotBlank() }.take(4).joinToString("\n")
        if (preview.isNotBlank()) {
            Spacer(Modifier.height(6.dp))
            Text(preview, color = c.text, style = XType.body(), maxLines = 4, overflow = TextOverflow.Ellipsis)
        }
        Spacer(Modifier.height(6.dp))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            Box(
                Modifier
                    .heightIn(min = 40.dp)
                    .clickable { onOpen(card) }
                    .padding(horizontal = 8.dp, vertical = 8.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text("查看全文", color = c.blue, style = XType.base(13f, 1.4f, FontWeight.Medium))
            }
        }
    }
}

@Composable
fun PresentedFiles(list: List<PresentedFile>, onOpen: (PresentedFile) -> Unit) {
    if (list.isEmpty()) return
    val c = LocalXColors.current
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, RoundedCornerShape(UiRadius.md))
            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
            .padding(horizontal = 6.dp, vertical = 4.dp),
    ) {
        for (file in list.distinctBy { it.path }) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = 52.dp)
                    .clickable { onOpen(file) }
                    .padding(horizontal = 8.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(Icons.Outlined.Description, contentDescription = null, tint = c.tertiary, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(10.dp))
                Column(Modifier.weight(1f)) {
                    Text(
                        file.path.substringAfterLast('/').substringAfterLast('\\'),
                        style = XType.base(14f, 1.45f),
                        color = c.text,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (!file.description.isNullOrBlank()) {
                        Text(file.description, color = c.tertiary, style = XType.caption())
                    }
                }
                Icon(Icons.Outlined.ChevronRight, contentDescription = null, tint = c.tertiary, modifier = Modifier.size(18.dp))
            }
        }
    }
}

@Composable
private fun XCheckbox(checked: Boolean, tint: Color = LocalXColors.current.blue) {
    val c = LocalXColors.current
    Box(
        Modifier
            .size(20.dp)
            .background(if (checked) tint else Color.Transparent, RoundedCornerShape(UiRadius.xs))
            .border(if (checked) 1.5.dp else 1.dp, if (checked) tint else c.borderStrong, RoundedCornerShape(UiRadius.xs)),
        contentAlignment = Alignment.Center,
    ) {
        if (checked) {
            Icon(
                Icons.Outlined.CheckCircle,
                contentDescription = null,
                tint = Color.White,
                modifier = Modifier.size(14.dp),
            )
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
    var submitted by remember(ask.requestId) { mutableStateOf(false) }
    val disabled = busy || submitted
    fun answer(allowed: Boolean) {
        if (disabled) return
        submitted = true
        onAnswer(allowed, always)
    }
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, RoundedCornerShape(UiRadius.lg))
            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.lg))
            .padding(16.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            StatusDot(StatusTone.Warn, size = 6)
            Spacer(Modifier.width(6.dp))
            Text("等待审批", color = c.amber, style = XType.micro(), fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
            XStatusTag(ask.toolName.ifEmpty { "tool" }, c.secondary, c.bubble)
        }
        Spacer(Modifier.height(8.dp))
        Text("请求权限：${ask.permissions}", style = XType.title14(), color = c.text)
        if (ask.justification.isNotBlank()) {
            Spacer(Modifier.height(4.dp))
            Text(ask.justification, style = XType.body(), color = c.secondary)
        }
        if (!ask.command.isNullOrBlank()) {
            Spacer(Modifier.height(10.dp))
            MonospaceText(ask.command, maxHeight = UiMetrics.processDetailMaxHeight.dp)
        }
        if (ask.rememberable) {
            Spacer(Modifier.height(8.dp))
            Row(
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .clickable(enabled = !disabled) { always = !always },
                verticalAlignment = Alignment.CenterVertically,
            ) {
                XCheckbox(checked = always)
                Spacer(Modifier.width(8.dp))
                Text("总是允许", style = XType.base(14f, 1.55f), color = c.text)
            }
        }
        Spacer(Modifier.height(10.dp))
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            XButton("拒绝", onClick = { answer(false) }, primary = false, enabled = !disabled)
            XButton(if (always) "总是允许" else "允许一次", onClick = { answer(true) }, enabled = !disabled)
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
    var submitted by remember(ask.requestId) { mutableStateOf(false) }
    val disabled = busy || submitted
    val maxBodyHeight = (LocalConfiguration.current.screenHeightDp * 0.42f).dp
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, RoundedCornerShape(UiRadius.lg))
            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.lg))
            .padding(16.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            StatusDot(StatusTone.Progress, size = 6)
            Spacer(Modifier.width(6.dp))
            Text("需要你的回答", color = c.blue, style = XType.micro(), fontWeight = FontWeight.SemiBold)
        }
        Spacer(Modifier.height(6.dp))
        Column(
            Modifier
                .fillMaxWidth()
                .heightIn(max = maxBodyHeight)
                .verticalScroll(rememberScrollState()),
        ) {
            for (q in ask.questions) {
                if (!q.header.isNullOrBlank()) {
                    Text(q.header, color = c.tertiary, style = XType.caption())
                    Spacer(Modifier.height(2.dp))
                }
                Text(q.question, style = XType.base(16f, 1.45f, FontWeight.SemiBold), color = c.text)
                Spacer(Modifier.height(6.dp))
                val selected = selections.value[q.id] ?: mutableListOf()
                for (opt in q.options) {
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .heightIn(min = 44.dp)
                            .clickable(enabled = !disabled) {
                                if (q.multiSelect) {
                                    if (opt.label in selected) selected.remove(opt.label) else selected.add(opt.label)
                                } else {
                                    selected.clear()
                                    selected.add(opt.label)
                                }
                                selections.value = selections.value.toMutableMap()
                            }
                            .padding(vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (q.multiSelect) {
                            XCheckbox(checked = opt.label in selected)
                        } else {
                            Box(Modifier.size(20.dp), contentAlignment = Alignment.Center) {
                                if (opt.label in selected) {
                                    Box(Modifier.size(10.dp).background(c.blue, CircleShape))
                                } else {
                                    Icon(
                                        Icons.Outlined.RadioButtonUnchecked,
                                        contentDescription = null,
                                        tint = c.borderStrong,
                                        modifier = Modifier.size(18.dp),
                                    )
                                }
                            }
                        }
                        Spacer(Modifier.width(10.dp))
                        Column {
                            Text(opt.label, style = XType.base(14f, 1.55f), color = c.text)
                            if (!opt.description.isNullOrBlank()) {
                                Text(opt.description, color = c.tertiary, style = XType.caption())
                            }
                        }
                    }
                }
                val other = otherText.value[q.id].orEmpty()
                XTextField(
                    value = other,
                    onValueChange = { next -> otherText.value = otherText.value + (q.id to next) },
                    placeholder = if (q.options.isEmpty()) "输入回答" else "其他（可选）",
                    modifier = Modifier.fillMaxWidth().padding(top = 6.dp),
                    enabled = !disabled,
                )
                Spacer(Modifier.height(10.dp))
            }
        }
        Spacer(Modifier.height(4.dp))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
            XButton("取消", onClick = onCancel, primary = false, enabled = !disabled)
            XButton(
                "提交",
                onClick = {
                    if (!disabled) {
                        submitted = true
                        val answers = ask.questions.map { q ->
                            val list = (selections.value[q.id] ?: mutableListOf()).toMutableList()
                            val other = otherText.value[q.id]?.trim().orEmpty()
                            if (other.isNotEmpty()) list.add(other)
                            QuestionAnswer(q.id, list)
                        }
                        onSubmit(answers)
                    }
                },
                enabled = !disabled,
            )
        }
    }
}

@Composable
fun PlanReviewCardView(ask: PlanReviewAsk, onOpen: () -> Unit, onAnswer: (Boolean, String?) -> Unit, busy: Boolean) {
    val c = LocalXColors.current
    var feedbackMode by remember(ask.requestId) { mutableStateOf(false) }
    var feedback by remember(ask.requestId) { mutableStateOf("") }
    var submitted by remember(ask.requestId) { mutableStateOf(false) }
    val disabled = busy || submitted
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, RoundedCornerShape(UiRadius.lg))
            .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.lg))
            .padding(16.dp),
    ) {
        Text("计划 · Markdown", color = c.tertiary, style = XType.caption())
        Spacer(Modifier.height(4.dp))
        Text(ask.title.ifEmpty { "计划" }, style = XType.title16(), color = c.text)
        val preview = ask.plan.lineSequence().filter { it.isNotBlank() }.take(5).joinToString("\n")
        if (preview.isNotBlank()) {
            Spacer(Modifier.height(6.dp))
            Text(preview, style = XType.base(14f, 1.55f), color = c.text, maxLines = 5, overflow = TextOverflow.Ellipsis)
        }
        Spacer(Modifier.height(4.dp))
        Row(
            Modifier
                .heightIn(min = 40.dp)
                .clickable { onOpen() }
                .padding(horizontal = 4.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("查看全文", color = c.blue, style = XType.base(13f, 1.4f, FontWeight.Medium))
        }
        if (feedbackMode) {
            Spacer(Modifier.height(8.dp))
            XTextField(
                value = feedback,
                onValueChange = { feedback = it },
                placeholder = "说明需要修改的地方",
                singleLine = false,
                enabled = !disabled,
                modifier = Modifier.fillMaxWidth(),
            )
        }
        Spacer(Modifier.height(10.dp))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
            if (feedbackMode) {
                XButton("返回", onClick = { feedbackMode = false }, primary = false, enabled = !disabled)
                XButton(
                    "提交修改要求",
                    onClick = {
                        if (!disabled) {
                            submitted = true
                            onAnswer(false, feedback.ifBlank { null })
                        }
                    },
                    enabled = !disabled,
                )
            } else {
                XButton("要求修改", onClick = { feedbackMode = true }, primary = false, enabled = !disabled)
                XButton(
                    "同意执行",
                    onClick = {
                        if (!disabled) {
                            submitted = true
                            onAnswer(true, null)
                        }
                    },
                    enabled = !disabled,
                )
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun AttachmentWrap(
    namesAndSizes: List<Pair<String, Long?>>,
    onRemove: ((Int) -> Unit)? = null,
    onClick: ((Int) -> Unit)? = null,
) {
    if (namesAndSizes.isEmpty()) return
    val c = LocalXColors.current
    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        namesAndSizes.forEachIndexed { index, (name, size) ->
            Row(
                Modifier
                    .heightIn(min = 48.dp)
                    .background(c.bgSoft, RoundedCornerShape(UiRadius.sm))
                    .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.sm))
                    .clickable(enabled = onClick != null) { onClick?.invoke(index) },
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Row(
                    Modifier
                        .heightIn(min = 48.dp)
                        .padding(start = 10.dp, end = if (onRemove != null) 0.dp else 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        name,
                        style = XType.caption(),
                        color = c.text,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.widthIn(max = 140.dp),
                    )
                    if (size != null) {
                        Spacer(Modifier.width(6.dp))
                        Text(formatSize(size), style = XType.micro(), color = c.tertiary)
                    }
                }
                if (onRemove != null) {
                    XInlineIconButton(
                        icon = Icons.Outlined.Close,
                        contentDescription = "移除附件",
                        onClick = { onRemove(index) },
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

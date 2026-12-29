package com.xgrass.chat.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Build
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.ExpandMore
import androidx.compose.material.icons.outlined.HelpOutline
import androidx.compose.material.icons.outlined.History
import androidx.compose.material.icons.outlined.List
import androidx.compose.material.icons.outlined.Photo
import androidx.compose.material.icons.outlined.Psychology
import androidx.compose.material.icons.outlined.Schedule
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Terminal
import androidx.compose.material3.Icon
import com.xgrass.chat.ui.LocalXFontScale
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.xgrass.chat.data.TodoItem
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.ToolUi
import com.xgrass.chat.domain.formatProcessDuration
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXChatFontScale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.XType

@Composable
internal fun chatFontScale() = LocalXChatFontScale.current

private val commands = setOf("bash", "powershell", "pwsh", "shell", "exec", "run_command", "terminal")
private val reads = setOf("read", "read_file", "read_image")
private val writes = setOf("write", "write_file")
private val edits = setOf("edit", "edit_file", "apply_patch", "patch")

private fun ToolUi.arg(vararg keys: String): String = keys.firstNotNullOfOrNull { key ->
    args.get(key)?.takeIf { it.isJsonPrimitive }?.asString?.trim()?.takeIf(String::isNotEmpty)
}.orEmpty()

private fun ToolUi.path() = arg("path", "file_path", "filePath", "target")
private fun String.fileName() = substringAfterLast('/').substringAfterLast('\\')

internal fun processToolTitle(tool: ToolUi, en: Boolean): String {
    fun label(zh: String, active: String, done: String) = when {
        en -> if (tool.running) active else done
        tool.running -> "正在$zh"
        else -> zh
    }
    return when (tool.name) {
        in commands -> label("运行命令", "Running command", "Run command")
        "read", "read_file" -> label("读取文件", "Reading file", "Read file")
        "read_image" -> label("读取图片", "Reading image", "Read image")
        "grep", "glob" -> label("搜索代码", "Searching code", "Search code")
        "web_fetch" -> label("访问网页", "Fetching page", "Fetched page").let { if (!en && !tool.running) "已$it" else it }
        "web_search" -> label("搜索网页", "Searching web", "Searched web").let { if (!en && !tool.running) "已$it" else it }
        in writes, in edits -> {
            val name = tool.path().fileName()
            if (tool.name in writes) {
                if (name.isBlank()) label("写入文件", "Writing file", "Write file") else label("写入 $name", "Writing $name", "Wrote $name")
            } else {
                if (name.isBlank()) label("修改文件", "Editing file", "Edit file") else label("修改 $name", "Editing $name", "Edited $name")
            }
        }
        "present", "present_file" -> label("交付文件", "Presenting file", "Present file")
        "ask_user_question" -> if (en) "Question" else "提问"
        "todo_write", "todo" -> label("更新清单", "Updating todos", "Update todos")
        "exit_plan_mode" -> label("更新计划", "Updating plan", "Update plan")
        "dispatch_task", "send_subagent", "subagent", "job" -> tool.title?.takeIf(String::isNotBlank)
            ?: if (tool.running) (if (en) "Coordinating" else "正在协调") else (if (en) "Subagent" else "子智能体")
        else -> tool.title?.takeIf(String::isNotBlank) ?: tool.name.ifEmpty { if (en) "Tool" else "工具" }
    }
}

internal fun processToolSummary(tool: ToolUi): String {
    val path = tool.path()
    val value = when (tool.name) {
        in commands -> tool.arg("description", "command", "script", "cmd")
        in reads, "present", "present_file" -> path
        "grep", "glob" -> tool.arg("pattern", "query").ifBlank { path }
        "web_fetch" -> tool.arg("url", "uri").ifBlank { tool.content }
        "web_search" -> tool.arg("query").ifBlank { tool.content }
        in writes, in edits -> path.fileName().ifBlank { tool.content }
        else -> path.ifBlank { tool.arg("command", "query", "pattern", "url", "name", "title") }
            .ifBlank { tool.title?.takeUnless { it == tool.name }.orEmpty() }.ifBlank { tool.content }
    }
    return value.lineSequence().first().trim().take(80)
}

private fun toolIcon(name: String) = when (name) {
    in commands -> Icons.Outlined.Terminal
    "read_image" -> Icons.Outlined.Photo
    in reads, "web_fetch", "web_search" -> Icons.Outlined.Description
    "glob", "grep" -> Icons.Outlined.Search
    in writes, in edits -> Icons.Outlined.Edit
    "present", "present_file", "todo_write", "todo", "schedule_list", "schedule_view" -> Icons.Outlined.List
    "ask_user_question" -> Icons.Outlined.HelpOutline
    "schedule_create", "schedule_edit", "date" -> Icons.Outlined.Schedule
    "dispatch_task", "send_subagent", "subagent", "job", "agent_class", "sub_agent" -> Icons.Outlined.History
    else -> Icons.Outlined.Build
}

internal fun processCounts(entry: AssistantEntry, en: Boolean): String {
    val summary = entry.processSummary.trim()
    if (summary.startsWith('+')) return summary
    val counts = IntArray(5)
    if (summary.isNotEmpty()) {
        val keys = listOf("思考", "读取", "编辑", "命令", "工具")
        for (part in summary.split(" · ")) {
            val index = keys.indexOf(part.substringBefore(' '))
            val n = part.substringAfter(' ').toIntOrNull()
            if (index < 0 || n == null) return "+ " + summary.replace(" · ", if (en) ", " else "，")
            counts[index] += n
        }
    } else {
        if (entry.thinking.isNotBlank()) counts[0]++
        for (tool in entry.tools) {
            when (tool.name) {
                in reads -> counts[1]++
                in writes, in edits -> counts[2]++
                in commands -> counts[3]++
                "", "job" -> Unit
                else -> counts[4]++
            }
        }
    }
    val words = if (en) listOf("thought", "read", "edit", "command", "tool") else listOf("次思考", "次读取", "次修改", "条命令", "个工具")
    val parts = counts.indices.filter { counts[it] > 0 }.map { i ->
        "${counts[i]} ${words[i]}" + if (en && counts[i] > 1) "s" else ""
    }
    return if (parts.isEmpty()) "" else parts.joinToString(if (en) ", " else "，", prefix = "+ ")
}

internal fun processStatus(entry: AssistantEntry, locale: String): String {
    val en = locale == "en"
    return when {
        entry.live && entry.tools.any { it.running } -> if (en) "Running" else "正在执行"
        entry.live && entry.thinkingRunning -> if (en) "Thinking" else "正在思考"
        entry.live -> if (en) "Working" else "正在处理"
        entry.stopReason == "aborted" -> if (en) "Stopped" else "已停止"
        entry.stopReason == "interrupted" -> if (en) "Paused" else "已暂停"
        entry.stopReason == "error" || (entry.error != null && entry.text.isBlank()) -> if (en) "Failed" else "处理失败"
        entry.durationMs > 0 -> (if (en) "Completed " else "已完成 ") + formatProcessDuration(entry.durationMs)
        else -> if (en) "Completed" else "已完成"
    }
}

internal fun thinkingPreview(text: String, running: Boolean): String =
    if (running) text.trimEnd().substringAfterLast('\n').substringAfterLast('\r').trimStart()
    else text.lineSequence().first()

@Composable
internal fun ChatProcess(
    entry: AssistantEntry,
    todos: List<TodoItem> = emptyList(),
    autoExpandProcess: Boolean = true,
    onRevealProcess: (() -> Unit)? = null,
    pendingContent: @Composable () -> Unit = {},
) {
    val c = LocalXColors.current
    val scale = chatFontScale()
    val locale = LocalAppLocale.current
    val en = locale == "en"
    var expanded by rememberSaveable(entry.id) { mutableStateOf(autoExpandProcess && entry.live) }
    var wasLive by rememberSaveable(entry.id) { mutableStateOf(entry.live) }
    LaunchedEffect(entry.live) {
        if (autoExpandProcess && entry.live && !wasLive) expanded = true
        wasLive = entry.live
    }
    val pending = entry.processSeqs.isNotEmpty() && onRevealProcess != null
    LaunchedEffect(entry.id, expanded, pending) {
        if (expanded && pending) onRevealProcess?.invoke()
    }
    val counts = processCounts(entry, en)
    val statusColor = when {
        entry.stopReason == "aborted" || entry.stopReason == "interrupted" -> c.amber
        entry.stopReason == "error" || (entry.error != null && entry.text.isBlank()) -> c.red
        entry.live -> c.secondary
        else -> c.tertiary
    }
    val canExpand = pending || entry.thinking.isNotBlank() || entry.tools.isNotEmpty() || todos.isNotEmpty()
    val action = if (expanded) (if (en) "Collapse process" else "折叠过程") else (if (en) "Expand process" else "展开过程")
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier.heightIn(min = 32.dp)
                .then(if (canExpand) Modifier.clickable(role = Role.Button, onClickLabel = action) { expanded = !expanded } else Modifier),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(
                processStatus(entry, locale),
                style = XType.base(14f * scale, 1.3f),
                color = statusColor,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (counts.isNotEmpty()) {
                Text(
                    counts,
                    color = c.tertiary,
                    style = XType.base(13f * scale, 1.35f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (canExpand) {
                Icon(
                    Icons.Outlined.ExpandMore,
                    contentDescription = action,
                    tint = statusColor,
                    modifier = Modifier.size(16.dp).rotate(if (expanded) 180f else 0f),
                )
            }
        }
        if (expanded && canExpand) {
            Column(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
                if (entry.thinking.isNotBlank()) {
                    val title = if (entry.thinkingRunning) (if (en) "Thinking" else "思考中") else (if (en) "Thought" else "思考完成")
                    ProcessStep(Icons.Outlined.Psychology, title, thinkingPreview(entry.thinking, entry.thinkingRunning), entry.thinkingRunning) {
                        ChatMarkdownText(entry.thinking, "${entry.id}#thinking", compact = true)
                    }
                }
                for (tool in entry.tools) key(tool.id) { ToolRow(tool) }
                if (todos.isNotEmpty() && entry.tools.none { it.todos.isNotEmpty() }) TodoChecklist(todos)
                if (pending) pendingContent()
            }
        }
    }
}

@Composable
internal fun ProcessToolRow(tool: ToolUi) {
    val c = LocalXColors.current
    val scale = chatFontScale()
    val en = LocalAppLocale.current == "en"
    val title = processToolTitle(tool, en)
    val summary = processToolSummary(tool)
    val hasArgs = tool.args.size() > 0
    ProcessStep(
        toolIcon(tool.name), title, summary.takeUnless { title.endsWith(it) }.orEmpty(), tool.running,
        isError = tool.isError, expandable = hasArgs || tool.content.isNotBlank() || tool.todos.isNotEmpty(),
    ) {
        Column(
            Modifier.fillMaxWidth().background(c.codeBg, RoundedCornerShape(UiRadius.sm))
                .heightIn(max = UiMetrics.processDetailMaxHeight.dp).verticalScroll(rememberScrollState()).padding(10.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (tool.todos.isNotEmpty()) TodoChecklist(tool.todos)
            if (tool.content.isNotBlank()) {
                SelectionContainer {
                    Text(tool.content, color = if (tool.isError) c.red else c.secondary, style = XType.mono(12f, scale))
                }
            }
            if (hasArgs) {
                var showArgs by rememberSaveable(tool.id) { mutableStateOf(tool.content.isBlank() && tool.todos.isEmpty()) }
                val argsLabel = if (showArgs) (if (en) "Hide arguments" else "收起参数") else (if (en) "Show arguments" else "查看参数")
                Text(argsLabel, style = XType.caption(scale), color = c.blue,
                    modifier = Modifier.fillMaxWidth().clickable(role = Role.Button) { showArgs = !showArgs }.padding(vertical = 6.dp))
                if (showArgs) SelectionContainer { Text(tool.args.toString(), style = XType.mono(12f, scale), color = c.secondary) }
            }
        }
    }
}

@Composable
private fun ProcessStep(
    icon: ImageVector,
    title: String,
    summary: String,
    running: Boolean,
    isError: Boolean = false,
    expandable: Boolean = true,
    detail: @Composable () -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val style = XType.base(13f * chatFontScale(), 1.4f)
    val tint = when { isError -> c.red; running -> c.secondary; else -> c.tertiary }
    var open by rememberSaveable { mutableStateOf(false) }
    val state = if (open) (if (en) "Expanded" else "已展开") else (if (en) "Collapsed" else "已折叠")
    Row(
        Modifier.fillMaxWidth().heightIn(min = 28.dp).then(
            if (expandable) Modifier.semantics { stateDescription = state }.clickable(role = Role.Button) { open = !open } else Modifier,
        ),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(if (open && expandable) Icons.Outlined.ExpandMore else icon, null,
            tint = if (running && !open) tint.copy(alpha = 0.55f) else tint, modifier = Modifier.size(16.dp))
        Spacer(Modifier.width(6.dp))
        Text(title, color = tint, style = style, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (summary.isNotEmpty()) {
            Box(Modifier.padding(horizontal = 8.dp).size(2.dp).background(c.caption, CircleShape))
            Text(summary, color = tint, style = style, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
        }
    }
    if (open && expandable) Box(Modifier.fillMaxWidth().padding(top = 4.dp, bottom = 6.dp)) { detail() }
}

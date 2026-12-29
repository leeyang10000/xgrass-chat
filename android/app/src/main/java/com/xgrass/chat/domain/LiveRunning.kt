package com.xgrass.chat.domain

/** Tool kind used by the Tauri live tail (`processKind`). */
internal fun toolProcessKind(name: String): String = when {
    name == "read" -> "read"
    name == "read_image" -> "readImage"
    name == "grep" || name == "glob" || name.endsWith("_inspect") -> "search"
    name == "write" -> "write"
    name == "edit" || name == "apply_patch" -> "edit"
    name == "present" -> "present"
    name == "bash" || name == "powershell" || name == "pwsh" ||
        name == "exec_command" || name == "write_stdin" || name.startsWith("terminal_") -> "commands"
    name == "run_code" || name == "cua_run_code" -> "code"
    name == "web_search" -> "webSearch"
    name == "web_fetch" -> "webFetch"
    name == "subagent" || name.startsWith("subagent_") || name == "agent_class" ||
        name == "sub_agent" || name == "dispatch_task" || name == "send_subagent" -> "subagents"
    name == "todo_write" || name == "create_goal" || name == "update_goal" || name == "get_goal" -> "plan"
    name == "ask_user_question" || name == "request_user_input" -> "questions"
    else -> "tools"
}

private val KIND_ORDER = listOf(
    "commands", "edit", "write", "present", "read", "readImage", "search",
    "webFetch", "webSearch", "code", "plan", "subagents", "questions", "tools",
)

private fun liveLabel(kind: String, en: Boolean): String = when (kind) {
    "read" -> if (en) "Reading file" else "正在读取"
    "readImage" -> if (en) "Reading image" else "正在读取"
    "write" -> if (en) "Writing file" else "正在写入"
    "edit" -> if (en) "Editing file" else "正在修改"
    "present" -> if (en) "Delivering files" else "正在交付"
    "search" -> if (en) "Searching code" else "正在搜索"
    "commands" -> if (en) "Running command" else "正在运行"
    "code" -> if (en) "Running code" else "正在运行"
    "webSearch" -> if (en) "Searching web" else "正在搜索"
    "webFetch" -> if (en) "Fetching web page" else "正在访问"
    "plan" -> if (en) "Updating plan" else "正在更新"
    "subagents" -> if (en) "Coordinating subagents" else "正在协调"
    "questions" -> if (en) "Waiting for you" else "等待操作"
    else -> if (en) "Calling tool" else "正在调用"
}

private fun doneLabel(kind: String, tools: List<ToolUi>, en: Boolean): String {
    if (kind != "tools") {
        return when (kind) {
            "read" -> if (en) "Read file" else "已读取文件"
            "readImage" -> if (en) "Read image" else "已读取图片"
            "write" -> if (en) "Wrote file" else "已写入文件"
            "edit" -> if (en) "Edited file" else "修改了文件"
            "present" -> if (en) "Delivered files" else "已交付文件"
            "search" -> if (en) "Searched code" else "已搜索代码"
            "commands" -> if (en) "Ran command" else "执行了命令"
            "code" -> if (en) "Ran code" else "运行了代码"
            "webSearch" -> if (en) "Searched web" else "已搜索网页"
            "webFetch" -> if (en) "Fetched web page" else "已访问网页"
            "plan" -> if (en) "Updated plan" else "更新了计划"
            "subagents" -> if (en) "Coordinated subagents" else "已协调子智能体"
            "questions" -> if (en) "Asked the user" else "向用户提出了问题"
            else -> if (en) "Called tool" else "已调用工具"
        }
    }
    val names = tools.filter { toolProcessKind(it.name) == "tools" }.map { it.name }.toSet()
    if (names.size != 1) return if (en) "Called tool" else "已调用工具"
    val name = names.first()
    return tools.firstOrNull { it.name == name }?.title?.takeIf { it.isNotBlank() }
        ?: name.ifEmpty { if (en) "Called tool" else "已调用工具" }
}

private fun continuation(label: String): String =
    if (label.startsWith("已")) label.drop(1) else label.replaceFirstChar { it.lowercase() }

private fun joinTwo(first: String, second: String, en: Boolean): String =
    if (en) "$first and ${continuation(second)}" else "${first}并${continuation(second)}"

private fun settledGroupTitle(tools: List<ToolUi>, en: Boolean): String {
    val ranked = tools.groupingBy { toolProcessKind(it.name) }.eachCount()
        .entries
        .sortedWith(compareByDescending<Map.Entry<String, Int>> { it.value }.thenBy { KIND_ORDER.indexOf(it.key) })
    val labels = ranked.take(3).map { doneLabel(it.key, tools, en) }
    val first = labels.firstOrNull() ?: return if (en) "Thought" else "思考完成"
    val second = labels.getOrNull(1) ?: return first
    if (labels.size == 2) return joinTwo(first, second, en)
    val title = (listOf(first) + labels.drop(1).map(::continuation)).joinToString(if (en) ", " else "，")
    return if (ranked.size > 3) {
        if (en) "$title, etc." else "${title}等"
    } else title
}

private fun runningKind(tools: List<ToolUi>): String? {
    var last: String? = null
    for (tool in tools.asReversed()) {
        if (!tool.running) continue
        val kind = toolProcessKind(tool.name)
        if (kind == "questions") return kind
        if (last == null) last = kind
    }
    return last
}

/** Live tail title, matching Tauri `liveGroupTitle`. */
fun liveRunningTitle(entry: AssistantEntry, locale: String = "zh"): String {
    val en = locale == "en"
    runningKind(entry.tools)?.let { return liveLabel(it, en) }
    if (entry.tools.isEmpty()) return if (en) "Analyzing request" else "正在思考"
    val title = settledGroupTitle(entry.tools, en)
    return if (en) "$title, thinking about the next step" else "${title}，正在思考下一步"
}

fun runningStatusDuration(startedAt: Long, now: Long): String =
    TurnMetrics.formatWallDuration(maxOf(1000L, now - startedAt))

fun runningStatusLabel(entry: AssistantEntry, now: Long, locale: String = "zh"): String {
    val title = liveRunningTitle(entry, locale)
    val duration = runningStatusDuration(entry.timestamp, now)
    return "$title $duration ···"
}

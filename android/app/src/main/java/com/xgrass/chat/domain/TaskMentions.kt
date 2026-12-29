package com.xgrass.chat.domain

import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.data.TaskReportCard

/** Compact dispatch/report fields used to highlight a task in the reply. */
data class TaskMentionRef(
    val taskId: Int,
    val subAgentName: String = "",
    val task: String = "",
    val title: String? = null,
    val status: String = "",
    val subAgentId: Int = 0,
    val classId: Int = 0,
    val className: String = "",
    val sessionId: String? = null,
)

sealed interface TaskMentionPart {
    data class Text(val value: String) : TaskMentionPart
    data class Task(val task: TaskMentionRef) : TaskMentionPart
}

/** `任务 #13` / `Task #13`, optional ` · name`, or a bare `#13` that matches a known task. */
private val TASK_REF =
    Regex("""(?:任务|Task)\s*#(\d+)(?:\s*[·•]\s*[^\s,，。.!！;；:：]+)?|(?<![\w#])#(\d+)\b""", RegexOption.IGNORE_CASE)

fun taskMentionsFromEntry(
    taskCards: List<TaskCard>,
    taskReports: List<TaskReportCard>,
): List<TaskMentionRef> {
    val byId = LinkedHashMap<Int, TaskMentionRef>()
    for (card in taskCards) {
        byId[card.taskId] = TaskMentionRef(
            taskId = card.taskId,
            subAgentName = card.subAgentName,
            task = card.task,
            title = card.title.takeIf { it.isNotBlank() },
            status = card.status,
            subAgentId = card.subAgentId,
            classId = card.classId,
            className = card.className,
            sessionId = card.sessionId,
        )
    }
    for (report in taskReports) {
        val previous = byId[report.taskId]
        byId[report.taskId] = TaskMentionRef(
            taskId = report.taskId,
            subAgentName = report.subAgentName.ifBlank { previous?.subAgentName.orEmpty() },
            task = report.task.ifBlank { previous?.task.orEmpty() },
            title = report.shortTitle?.takeIf { it.isNotBlank() } ?: previous?.title,
            status = report.status,
            subAgentId = previous?.subAgentId ?: 0,
            classId = previous?.classId ?: 0,
            className = previous?.className.orEmpty(),
            sessionId = previous?.sessionId,
        )
    }
    return byId.values.toList()
}

fun splitTaskMentions(text: String, tasks: List<TaskMentionRef>): List<TaskMentionPart> {
    if (text.isEmpty() || tasks.isEmpty()) return listOf(TaskMentionPart.Text(text))
    val byId = tasks.associateBy { it.taskId }
    val parts = ArrayList<TaskMentionPart>()
    var cursor = 0
    for (match in TASK_REF.findAll(text)) {
        val id = match.groupValues[1].ifEmpty { match.groupValues[2] }.toIntOrNull() ?: continue
        val task = byId[id] ?: continue
        if (match.range.first > cursor) {
            parts.add(TaskMentionPart.Text(text.substring(cursor, match.range.first)))
        }
        parts.add(TaskMentionPart.Task(task))
        cursor = match.range.last + 1
    }
    if (cursor < text.length) parts.add(TaskMentionPart.Text(text.substring(cursor)))
    return parts.ifEmpty { listOf(TaskMentionPart.Text(text)) }
}

fun mentionedTaskIds(text: String, tasks: List<TaskMentionRef>): Set<Int> {
    val ids = LinkedHashSet<Int>()
    for (part in splitTaskMentions(text, tasks)) {
        if (part is TaskMentionPart.Task) ids.add(part.task.taskId)
    }
    return ids
}

/** Href used in Markdown so Markwon can style and open the task chip. */
const val TASK_MENTION_HREF_PREFIX = "xgrass-task://"

/**
 * Replace known `任务 #id` runs with Markdown links so the rest of the
 * paragraph still goes through Markwon (`code`, emphasis, lists).
 */
fun withTaskMentionMarkdown(text: String, tasks: List<TaskMentionRef>, locale: String): String {
    if (text.isEmpty() || tasks.isEmpty()) return text
    val parts = splitTaskMentions(text, tasks)
    if (parts.none { it is TaskMentionPart.Task }) return text
    return buildString {
        for (part in parts) {
            when (part) {
                is TaskMentionPart.Text -> append(part.value)
                is TaskMentionPart.Task -> {
                    val label = taskMentionLabel(part.task, locale)
                    append('[')
                    append(escapeMarkdownLinkText(label))
                    append("](")
                    append(TASK_MENTION_HREF_PREFIX)
                    append(part.task.taskId)
                    append(')')
                }
            }
        }
    }
}

private fun escapeMarkdownLinkText(value: String): String =
    value.replace("\\", "\\\\").replace("[", "\\[").replace("]", "\\]")

fun taskMentionLabel(task: TaskMentionRef, locale: String): String {
    val en = locale == "en"
    return if (task.subAgentName.isNotBlank()) {
        if (en) "Task #${task.taskId} · ${task.subAgentName}" else "任务 #${task.taskId} · ${task.subAgentName}"
    } else {
        if (en) "Task #${task.taskId}" else "任务 #${task.taskId}"
    }
}

/** Trailing copy after an inline report chip when the reply body did not mention the task. */
fun taskReportFollowOn(status: String, locale: String): String {
    val en = locale == "en"
    return when (status) {
        "failed", "interrupted", "aborted" -> if (en) " was stopped." else " 已被停止。"
        "completed" -> if (en) " completed." else " 已完成。"
        else -> ""
    }
}

/** Compact wall-clock duration used on the Tauri process fold (`12s`, `500ms`). */
fun formatProcessDuration(ms: Long): String {
    if (ms <= 0) return ""
    if (ms < 1000) return "${ms}ms"
    var remaining = ((ms + 500) / 1000)
    val days = remaining / 86_400
    remaining %= 86_400
    val hours = remaining / 3_600
    remaining %= 3_600
    val minutes = remaining / 60
    val seconds = remaining % 60
    val parts = ArrayList<String>(4)
    if (days > 0) parts.add("${days}d")
    if (hours > 0) parts.add("${hours}h")
    if (minutes > 0) parts.add("${minutes}m")
    if (seconds > 0 || parts.isEmpty()) parts.add("${seconds}s")
    return parts.joinToString(" ")
}

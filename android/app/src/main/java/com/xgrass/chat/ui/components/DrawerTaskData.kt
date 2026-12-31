package com.xgrass.chat.ui.components

import com.xgrass.chat.data.TaskCard

data class DrawerTaskSummary(
    val tasks: List<TaskCard>,
    val running: Int,
    val total: Int,
)

private val runningTaskStatuses = setOf("pending", "running", "waiting_user", "sleeping")

private fun drawerStatusSearchText(status: String, en: Boolean): String =
    if (!en) taskStatusLabel(status) else status.replace('_', ' ')

fun deriveDrawerTaskSummary(
    baseTasks: List<TaskCard>,
    query: String,
    en: Boolean,
    remoteTotal: Int,
): DrawerTaskSummary {
    val needle = query.trim().lowercase()
    val tasks = if (needle.isEmpty()) baseTasks else baseTasks.filter { task ->
        listOf(
            task.title, task.task, task.subAgentName, task.className,
            "#${task.taskId}", task.status, taskStatusLabel(task.status),
            drawerStatusSearchText(task.status, en),
        ).joinToString("\n").lowercase().contains(needle)
    }
    val running = baseTasks.count { it.status in runningTaskStatuses }
    return DrawerTaskSummary(tasks = tasks, running = running, total = maxOf(remoteTotal, baseTasks.size))
}

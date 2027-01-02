package com.xgrass.chat.ui.components

import com.xgrass.chat.data.ChatEvent
import com.xgrass.chat.data.CreatedTask
import com.xgrass.chat.data.HarnessError
import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.data.TaskListPage
import com.xgrass.chat.data.TaskPreviewPayload
import com.xgrass.chat.data.int
import com.xgrass.chat.data.str
import com.xgrass.chat.data.strOrNull
import com.xgrass.chat.domain.isDraftTaskStatus
import com.xgrass.chat.domain.startsDraftTask
import com.xgrass.chat.domain.taskDisplayTitle
import com.xgrass.chat.domain.taskEventId
import com.xgrass.chat.domain.taskFirstLine
import java.time.Instant
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive

data class DrawerTaskSummary(
    val tasks: List<TaskCard>,
    val running: Int,
    val total: Int,
)

// Matches the desktop sidebar's `isRunningTaskStatus`.
private val runningTaskStatuses = setOf("running", "working", "retrying", "waiting_user")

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
            "#${task.taskId}", task.status, task.status.replace('_', ' '), taskStatusLabel(task.status),
            drawerTaskStatus(task.status, en),
        ).joinToString("\n").lowercase().contains(needle)
    }
    val running = baseTasks.count { it.status in runningTaskStatuses }
    return DrawerTaskSummary(tasks = tasks, running = running, total = maxOf(remoteTotal, baseTasks.size))
}

internal fun drawerSummaryLabel(running: Int, total: Int, en: Boolean): String = when {
    running > 0 -> if (en) "$running in progress" else "$running 进行中"
    else -> if (en) "$total tasks" else "$total 项"
}

internal enum class DrawerTaskMark { Idle, Running, Done, Cancelled }

internal fun drawerTaskMark(status: String): DrawerTaskMark = when (status) {
    "completed" -> DrawerTaskMark.Done
    "failed", "interrupted", "aborted" -> DrawerTaskMark.Cancelled
    in runningTaskStatuses -> DrawerTaskMark.Running
    else -> DrawerTaskMark.Idle
}

internal fun drawerTaskStatus(status: String, en: Boolean): String = when (status) {
    "draft" -> if (en) "Not started" else "未开始"
    "pending" -> if (en) "Queued" else "排队中"
    "running", "working" -> if (en) "Working" else "运行中"
    "retrying" -> if (en) "Retrying…" else "正在重试…"
    "waiting_user" -> if (en) "Waiting for you" else "等待用户"
    "interrupted", "aborted" -> if (en) "Interrupted" else "已中断"
    "sleeping" -> if (en) "Sleeping" else "空闲"
    "completed" -> if (en) "Completed" else "已完成"
    "failed" -> if (en) "Failed" else "失败"
    else -> if (en) status.replaceFirstChar { it.uppercase() } else taskStatusLabel(status)
}

/** `#id` plus the short title, else the first line of the instruction. */
internal fun drawerTaskTitle(task: TaskCard): String {
    val label = taskDisplayTitle(task.title, task.task)
    return if (label.isEmpty()) "#${task.taskId}" else "#${task.taskId} $label"
}

internal fun drawerTaskMeta(task: TaskCard, en: Boolean, zone: ZoneId = ZoneId.systemDefault()): String =
    listOfNotNull(task.subAgentName, drawerTaskStatus(task.status, en), drawerTaskTime(task.createdAt, zone))
        .filter { it.isNotBlank() }.joinToString(" · ")

private val drawerTimeFormat = DateTimeFormatter.ofPattern("M/d HH:mm", Locale.ROOT)

/** `M/d HH:mm`, the desktop sidebar's stamp. */
internal fun drawerTaskTime(raw: String?, zone: ZoneId = ZoneId.systemDefault()): String? {
    val text = raw?.trim().orEmpty()
    if (text.isEmpty()) return null
    val millis = text.toLongOrNull()
    val instant = if (millis != null) {
        if (millis <= 0) return null
        Instant.ofEpochMilli(millis)
    } else {
        runCatching { OffsetDateTime.parse(text).toInstant() }.getOrNull() ?: return null
    }
    return drawerTimeFormat.format(instant.atZone(zone))
}

internal fun newTaskLabel(en: Boolean): String = if (en) "New task" else "新建任务"

internal fun newTaskPlaceholder(en: Boolean): String = if (en) "New task" else "新任务"

internal fun newTaskFailedLabel(en: Boolean): String = if (en) "Couldn't create task" else "新建任务失败"

/** Run one create request; outcomes for a connection that is no longer current are dropped. */
internal suspend fun createDrawerTask(
    create: suspend () -> CreatedTask,
    isCurrent: () -> Boolean,
    onCreated: (CreatedTask) -> Unit,
    onFailed: () -> Unit,
) {
    val created = try {
        create()
    } catch (e: CancellationException) {
        throw e
    } catch (e: Exception) {
        currentCoroutineContext().ensureActive()
        if (isCurrent() && !(e is HarnessError && e.stale)) onFailed()
        return
    }
    currentCoroutineContext().ensureActive()
    if (isCurrent()) onCreated(created)
}

/** Replace a known row in place, or insert a new one keeping newest-first order. */
internal fun mergeDrawerTask(tasks: List<TaskCard>, task: TaskCard): List<TaskCard> {
    val known = tasks.indexOfFirst { it.taskId == task.taskId }
    if (known >= 0) return tasks.toMutableList().also { it[known] = task }
    val at = tasks.indexOfFirst { it.taskId < task.taskId }.let { if (it < 0) tasks.size else it }
    return tasks.toMutableList().also { it.add(at, task) }
}

internal fun drawerTotalAfterCreate(tasks: List<TaskCard>, total: Int, created: CreatedTask): Int {
    val added = !created.reused && tasks.none { it.taskId == created.task.taskId }
    val size = tasks.size + if (tasks.any { it.taskId == created.task.taskId }) 0 else 1
    return maxOf(if (added) total + 1 else total, size)
}

/** Apply a refetched first page while keeping older pages already loaded. */
internal fun mergeRefreshedDrawerPage(current: TaskListPage, fresh: TaskListPage): TaskListPage {
    val freshIds = fresh.tasks.map { it.taskId }.toSet()
    val oldest = fresh.tasks.minOfOrNull { it.taskId }
    val older = if (fresh.hasMore && oldest != null) {
        current.tasks.filter { it.taskId < oldest && it.taskId !in freshIds }
    } else emptyList()
    val keepCursor = older.isNotEmpty() && current.beforeId != null
    val tasks = fresh.tasks + older
    return TaskListPage(
        tasks = tasks,
        hasMore = if (keepCursor) current.hasMore else fresh.hasMore,
        beforeId = if (keepCursor) current.beforeId else fresh.beforeId,
        total = maxOf(fresh.total, tasks.size),
    )
}

/** Fold preview metadata into a row that sits outside the refetched first page. */
internal fun mergeDrawerTaskMeta(task: TaskCard, meta: TaskPreviewPayload, subAgentId: Int): TaskCard =
    if (meta.taskId != task.taskId) task else task.copy(
        task = meta.taskText.ifBlank { task.task },
        title = meta.title.ifBlank { task.title },
        status = meta.status.ifBlank { task.status },
        subAgentId = if (subAgentId > 0) subAgentId else task.subAgentId,
        subAgentName = meta.subAgentName.ifBlank { task.subAgentName },
    )

/** Result of a live update: [tasks] to show now, and whether to refetch the first page. */
internal data class DrawerDraftUpdate(val tasks: List<TaskCard>, val refresh: Boolean)

private val drawerRefreshEvents = setOf(
    "message", "turn-start", "waiting-user", "question-answered", "question-unanswered", "interrupted",
)

/**
 * Follows tasks that were drafts on this connection, so their rows pick up the
 * status and title the node assigns once the first message starts them.
 */
internal class DrawerDraftWatch {
    private val watched = HashSet<Int>()
    /** Started locally but possibly still reported as a draft by the node. */
    private val starting = HashMap<Int, TaskCard>()

    val isEmpty: Boolean get() = watched.isEmpty()

    fun observe(tasks: List<TaskCard>) {
        for (task in tasks) if (isDraftTaskStatus(task.status)) watched.add(task.taskId)
    }

    fun onSent(tasks: List<TaskCard>, taskId: Int, text: String): DrawerDraftUpdate? {
        val row = watchedRow(tasks, taskId) ?: return null
        if (!isDraftTaskStatus(row.status)) return DrawerDraftUpdate(tasks, refresh = true)
        return DrawerDraftUpdate(start(tasks, row, text, "", "running"), refresh = true)
    }

    fun onEvent(tasks: List<TaskCard>, event: ChatEvent): DrawerDraftUpdate? {
        if (watched.isEmpty()) return null
        val taskId = taskEventId(event) ?: return null
        val row = watchedRow(tasks, taskId) ?: return null
        val agent = event.agent
        if (event.type != "subagent" || agent == null) return DrawerDraftUpdate(tasks, refresh = true)
        val kind = agent.str("event")
        val text = agent.str("task").ifBlank { if (kind == "message") agent.str("text") else "" }
        val title = agent.str("title")
        if (isDraftTaskStatus(row.status)) {
            if (!startsDraftTask(agent)) return null
            val status = when {
                kind == "waiting-user" -> "waiting_user"
                agent.str("status") == "retrying" -> "retrying"
                else -> "running"
            }
            val patched = row.copy(
                subAgentId = agent.int("subAgentId").takeIf { it > 0 } ?: row.subAgentId,
                subAgentName = agent.str("name").ifBlank { row.subAgentName },
                sessionId = agent.strOrNull("childId")?.takeIf { it.isNotBlank() } ?: row.sessionId,
            )
            return DrawerDraftUpdate(start(tasks, patched, text, title, status), refresh = true)
        }
        if (kind !in drawerRefreshEvents) return null
        if (row.task.isBlank() && text.isNotBlank()) {
            return DrawerDraftUpdate(start(tasks, row, text, title, row.status), refresh = true)
        }
        return DrawerDraftUpdate(tasks, refresh = true)
    }

    private fun watchedRow(tasks: List<TaskCard>, taskId: Int): TaskCard? =
        if (taskId in watched) tasks.firstOrNull { it.taskId == taskId } else null

    private fun start(tasks: List<TaskCard>, row: TaskCard, text: String, title: String, status: String): List<TaskCard> {
        val next = row.copy(
            status = status,
            task = text.ifBlank { row.task },
            title = title.ifBlank { taskFirstLine(text).ifEmpty { row.title } },
        )
        starting[row.taskId] = next
        return tasks.map { if (it.taskId == row.taskId) next else it }
    }

    /** Watched rows the refetched first page did not cover. */
    fun uncovered(tasks: List<TaskCard>, fresh: TaskListPage): List<Int> {
        val freshIds = fresh.tasks.map { it.taskId }.toSet()
        return tasks.filter { it.taskId in watched && it.taskId !in freshIds }.map { it.taskId }
    }

    /**
     * Keep locally started rows when the node still reports them as drafts.
     * Returns the rows and whether any start is still unconfirmed.
     */
    fun reconcile(tasks: List<TaskCard>, giveUp: Boolean = false): Pair<List<TaskCard>, Boolean> {
        if (starting.isEmpty()) {
            observe(tasks)
            return tasks to false
        }
        var pending = false
        val next = tasks.map { task ->
            val local = starting[task.taskId] ?: return@map task
            if (isDraftTaskStatus(task.status) && !giveUp) {
                pending = true
                local
            } else {
                starting.remove(task.taskId)
                task
            }
        }
        if (giveUp) starting.clear()
        observe(next)
        return next to pending
    }
}

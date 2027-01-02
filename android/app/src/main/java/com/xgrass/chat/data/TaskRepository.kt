package com.xgrass.chat.data

import com.google.gson.JsonObject
import com.xgrass.chat.domain.TASK_STATUS_DRAFT
import com.xgrass.chat.domain.isDraftTaskStatus
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.asSharedFlow

internal data class TaskDetailResponse(
    val payload: TaskPreviewPayload,
    val subAgentId: Int = 0,
    val subAgentStatus: String = "",
) {
    companion object {
        fun fromJson(raw: JsonObject): TaskDetailResponse {
            val agent = raw.obj("subAgent")
            val payload = TaskPreviewPayload.fromJson(raw)
            return TaskDetailResponse(
                payload.copy(classId = raw.obj("class")?.intOrNull("id") ?: payload.classId),
                agent?.intOrNull("id") ?: raw.obj("task")?.int("subAgentId") ?: 0,
                agent?.str("status").orEmpty(),
            )
        }
    }
}

/**
 * Read-only task preview loader. Live task deltas arrive through ChatController's
 * single SSE stream (see TaskDetailController in ui/tasks). This repository only
 * calls GET /api/tasks/{taskId}/preview; it never mutates tasks.
 *
 * Views:
 * - outline (`view=outline`): replies, process counts and summary, no tool bodies;
 * - meta (`view=meta`): task/class metadata only, parallel fallback without a hint;
 * - turn (`view=turn&seq=…`): one expanded process row's thinking and tool bodies.
 * The default full fetch is no longer used by the app.
 */
data class TaskListPage(
    val tasks: List<TaskCard> = emptyList(),
    val hasMore: Boolean = false,
    val beforeId: Int? = null,
    val total: Int = 0,
)

/** Result of `POST /api/tasks/new`; [reused] means an untouched draft already existed. */
data class CreatedTask(
    val task: TaskCard,
    val reused: Boolean = false,
)

/** A message this client delivered to [taskId] on connection [generation]. */
data class TaskMessageSent(
    val generation: Long,
    val taskId: Int,
    val text: String,
)

private fun staleConnection() =
    HarnessError("连接已切换，旧响应已丢弃", code = "stale_connection", stale = true, aborted = true)

class TaskRepository(private val nodeManager: NodeSessionManager) {
    private val _sentMessages = MutableSharedFlow<TaskMessageSent>(extraBufferCapacity = 16)
    /** Lets the task list refresh after a send even when the event stream is down. */
    val sentMessages: SharedFlow<TaskMessageSent> = _sentMessages.asSharedFlow()

    private val draftLock = Any()
    private var draftGeneration = -1L
    private val createdDrafts = HashMap<Int, TaskCard>()

    suspend fun listTasks(beforeId: Int? = null): TaskListPage {
        val gen = nodeManager.current()?.generation
        val path = if (beforeId != null) "/api/tasks?beforeId=$beforeId" else "/api/tasks"
        val raw = getRawJson(path)
        val page = TaskListPage(
            tasks = raw.arr("tasks").objects().map { TaskCard.fromJson(it) },
            hasMore = raw.bool("hasMore", false),
            beforeId = raw.intOrNull("beforeId"),
            total = raw.int("total", 0).coerceAtLeast(0),
        )
        if (gen == null || !nodeManager.isCurrent(gen)) {
            throw HarnessError("连接已切换，旧响应已丢弃", code = "stale_connection", stale = true, aborted = true)
        }
        return page
    }

    suspend fun load(taskId: Int): TaskPreviewPayload = loadView(taskId, "full")

    suspend fun startWorkerTask(text: String, title: String): Int {
        val raw = postRaw("/api/tasks/start", Json.obj("text" to text, "title" to title))
            ?: throw HarnessError("创建任务失败", code = "task_create_failed")
        if (raw.has("ok") && !raw.bool("ok", true)) {
            throw HarnessError(raw.str("error", "创建任务失败"), code = "task_create_failed")
        }
        val taskId = raw.int("taskId")
        if (taskId <= 0) throw HarnessError("创建任务失败", code = "task_create_failed")
        return taskId
    }

    /**
     * Create (or reuse) a blank draft task. [expectedGeneration] pins the call to
     * the connection the caller saw, so it never lands on a newly switched node.
     */
    suspend fun createBlankTask(title: String, expectedGeneration: Long? = null): CreatedTask {
        val gen = nodeManager.current()?.generation ?: throw HarnessError("尚未连接节点", code = "not_connected")
        if (expectedGeneration != null && expectedGeneration != gen) throw staleConnection()
        val placeholder = title.trim()
        val body = if (placeholder.isEmpty()) JsonObject() else Json.obj("title" to placeholder)
        val raw = try {
            postRaw("/api/tasks/new", body, expectedGeneration = gen)
        } catch (e: HarnessError) {
            if (!nodeManager.isCurrent(gen)) throw staleConnection()
            throw e
        }
        if (!nodeManager.isCurrent(gen)) throw staleConnection()
        val created = parseCreatedTask(raw, placeholder)
        synchronized(draftLock) {
            if (draftGeneration != gen) {
                createdDrafts.clear()
                draftGeneration = gen
            }
            if (isDraftTaskStatus(created.task.status)) createdDrafts[created.task.taskId] = created.task
        }
        return created
    }

    /** Draft created through [createBlankTask] on [generation] and not yet started from here. */
    fun createdDraft(taskId: Int, generation: Long): TaskCard? = synchronized(draftLock) {
        if (draftGeneration == generation) createdDrafts[taskId] else null
    }

    suspend fun sendTaskMessage(
        taskId: Int,
        text: String,
        mentions: List<WorkspaceEntry> = emptyList(),
        plan: Boolean = false,
        now: Boolean = false,
    ) {
        if (taskId <= 0) throw HarnessError("任务 ID 无效", code = "invalid_task")
        val gen = nodeManager.currentGeneration()
        postRaw("/api/tasks/$taskId/message", Json.obj(
            "text" to text,
            "mentions" to mentions.map { Json.obj("path" to it.path, "kind" to it.kind) },
            "plan" to plan,
            "now" to now,
        ))
        synchronized(draftLock) {
            if (draftGeneration == gen) createdDrafts.remove(taskId)
        }
        _sentMessages.tryEmit(TaskMessageSent(gen, taskId, text))
    }

    suspend fun setTaskMode(taskId: Int, active: Boolean): JsonObject {
        if (taskId <= 0) throw HarnessError("任务 ID 无效", code = "invalid_task")
        return postRaw("/api/tasks/$taskId/mode", Json.obj("active" to active)) ?: JsonObject()
    }

    suspend fun compactTask(taskId: Int) {
        if (taskId <= 0) throw HarnessError("任务 ID 无效", code = "invalid_task")
        postRaw("/api/tasks/$taskId/compact", JsonObject())
    }

    suspend fun interruptSubAgent(subAgentId: Int) {
        if (subAgentId <= 0) return
        postRaw(
            "/api/sub-agents/$subAgentId/interrupt",
            JsonObject().apply { addProperty("mode", "stop") },
        )
    }

    private suspend fun postRaw(path: String, body: JsonObject, expectedGeneration: Long? = null): JsonObject? {
        val session = nodeManager.current() ?: throw HarnessError("尚未连接节点", code = "not_connected")
        val gen = session.generation
        if (expectedGeneration != null && expectedGeneration != gen) throw staleConnection()
        try {
            val payload = session.api.postJson(path, body)
            if (!nodeManager.isCurrent(gen)) {
                throw HarnessError("连接已切换，旧响应已丢弃", code = "stale_connection", stale = true, aborted = true)
            }
            return payload
        } catch (e: HarnessError) {
            if (e.isNodeAuthRejected && nodeManager.isCurrent(gen)) {
                nodeManager.reportAuthFailure(gen, 401, source = e.source, phase = e.phase, code = e.code, message = e.message)
            }
            throw e
        }
    }

    /** Load one cited knowledge-base page through the current node client. */
    suspend fun loadKbPage(docId: String, pageNo: Int): KbPage {
        if (docId.isBlank() || pageNo <= 0) throw HarnessError("无效的知识库页面", code = "invalid_kb_page")
        val session = nodeManager.current() ?: throw HarnessError("尚未连接节点", code = "not_connected")
        val gen = session.generation
        val encodedDoc = java.net.URLEncoder.encode(docId, "UTF-8").replace("+", "%20")
        val raw = session.api.getJson("/api/kb/page?docId=$encodedDoc&page=$pageNo")
            ?: throw HarnessError("知识库页面响应为空", code = "empty_kb_page")
        if (!nodeManager.isCurrent(gen)) {
            throw HarnessError("连接已切换，响应已丢弃", code = "stale_connection", stale = true, aborted = true)
        }
        return KbPage.fromJson(raw)
    }

    suspend fun loadOutline(taskId: Int): TaskPreviewPayload = loadView(taskId, "outline")

    suspend fun loadMeta(taskId: Int): TaskPreviewPayload = loadView(taskId, "meta")

    private suspend fun loadView(taskId: Int, view: String): TaskPreviewPayload = loadDetail(taskId, view).payload

    internal suspend fun loadDetail(taskId: Int, view: String): TaskDetailResponse {
        require(view == "meta" || view == "outline" || view == "full")
        return TaskDetailResponse.fromJson(getTaskJson(taskId, "/api/tasks/$taskId/preview?view=$view"))
    }

    suspend fun loadTurn(taskId: Int, seq: Int): TaskPreviewTurnPayload {
        val raw = getTaskJson(taskId, "/api/tasks/$taskId/preview?view=turn&seq=$seq")
        return normalizePreviewTurn(raw, seq)
    }

    private suspend fun getTaskJson(taskId: Int, path: String): JsonObject {
        if (taskId <= 0) throw HarnessError("任务 ID 无效", code = "invalid_task")
        return getRawJson(path, notFoundMessage = "任务不存在或已删除")
    }

    private suspend fun getRawJson(path: String, notFoundMessage: String = "响应为空"): JsonObject {
        val session = nodeManager.current() ?: throw HarnessError("尚未连接节点", code = "not_connected")
        val gen = session.generation
        try {
            val payload = session.api.getJson(path)
                ?: throw HarnessError(notFoundMessage, status = 404, code = "not_found")
            if (!nodeManager.isCurrent(gen)) {
                throw HarnessError("连接已切换，旧响应已丢弃", code = "stale_connection", stale = true, aborted = true)
            }
            return payload
        } catch (e: HarnessError) {
            if (e.isNodeAuthRejected && nodeManager.isCurrent(gen)) {
                nodeManager.reportAuthFailure(
                    gen, 401, source = e.source, phase = e.phase,
                    code = e.code, message = e.message,
                )
            }
            throw e
        }
    }

    companion object {
        /** Parse a `POST /api/tasks/new` response; anything but a usable task id is a failure. */
        fun parseCreatedTask(raw: JsonObject?, placeholder: String = ""): CreatedTask {
            if (raw == null || !raw.bool("ok", false)) {
                val message = raw?.str("error").orEmpty().ifBlank { "新建任务失败" }
                throw HarnessError(message, code = "task_create_failed")
            }
            val item = raw.obj("task")
            val parsed = item?.let { TaskCard.fromJson(it) }
            val taskId = raw.int("taskId").takeIf { it > 0 } ?: parsed?.taskId ?: 0
            if (taskId <= 0) throw HarnessError("新建任务失败", code = "task_create_failed")
            val card = parsed ?: TaskCard(taskId = taskId)
            return CreatedTask(
                task = card.copy(
                    taskId = taskId,
                    title = card.title.ifBlank { if (card.task.isBlank()) placeholder else "" },
                    status = item?.str("status").orEmpty().ifBlank { TASK_STATUS_DRAFT },
                ),
                reused = raw.bool("reused", false),
            )
        }

        /** Accept a turn payload, or extract one assistant row if the server ignored `view=turn`. */
        fun normalizePreviewTurn(raw: JsonObject, seq: Int): TaskPreviewTurnPayload {
            val messages = raw.arr("messages")
            if (messages.size() > 0 || raw.has("messages")) {
                val item = messages.objects().firstOrNull { it.str("role") == "assistant" && it.intOrNull("seq") == seq }
                return TaskPreviewTurnPayload(
                    seq = seq,
                    thinking = item?.str("thinking").orEmpty(),
                    tools = item?.arr("tools")?.objects().orEmpty(),
                    raw = raw,
                )
            }
            return TaskPreviewTurnPayload(
                seq = raw.intOrNull("seq") ?: seq,
                thinking = raw.str("thinking"),
                tools = raw.arr("tools").objects(),
                raw = raw,
            )
        }
    }
}

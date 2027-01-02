package com.xgrass.chat.data

import com.google.gson.JsonObject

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

class TaskRepository(private val nodeManager: NodeSessionManager) {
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

    suspend fun sendTaskMessage(
        taskId: Int,
        text: String,
        mentions: List<WorkspaceEntry> = emptyList(),
        plan: Boolean = false,
        now: Boolean = false,
    ) {
        if (taskId <= 0) throw HarnessError("任务 ID 无效", code = "invalid_task")
        postRaw("/api/tasks/$taskId/message", Json.obj(
            "text" to text,
            "mentions" to mentions.map { Json.obj("path" to it.path, "kind" to it.kind) },
            "plan" to plan,
            "now" to now,
        ))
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

    private suspend fun postRaw(path: String, body: JsonObject): JsonObject? {
        val session = nodeManager.current() ?: throw HarnessError("尚未连接节点", code = "not_connected")
        val gen = session.generation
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

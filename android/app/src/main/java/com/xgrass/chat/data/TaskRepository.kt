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
class TaskRepository(private val nodeManager: NodeSessionManager) {
    suspend fun load(taskId: Int): TaskPreviewPayload = loadView(taskId, "full")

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
        val session = nodeManager.current() ?: throw HarnessError("尚未连接节点", code = "not_connected")
        val gen = session.generation
        try {
            val payload = session.api.getJson(path)
                ?: throw HarnessError("任务不存在或已删除", status = 404, code = "not_found")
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

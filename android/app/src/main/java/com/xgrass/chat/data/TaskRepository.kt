package com.xgrass.chat.data

import com.xgrass.chat.domain.ChatState

/**
 * Read-only task preview loader. Live task deltas arrive through ChatController's
 * single SSE stream (see TaskDetailController in ui/tasks). This repository only
 * calls GET /api/tasks/{taskId}/preview; it never mutates tasks.
 */
class TaskRepository(private val nodeManager: NodeSessionManager) {
    suspend fun load(taskId: Int): TaskPreviewPayload {
        if (taskId <= 0) throw HarnessError("任务 ID 无效", code = "invalid_task")
        val session = nodeManager.current() ?: throw HarnessError("尚未连接节点", code = "not_connected")
        val gen = session.generation
        try {
            val payload = session.api.getJson("/api/tasks/$taskId/preview")
                ?: throw HarnessError("任务不存在或已删除", status = 404, code = "not_found")
            if (!nodeManager.isCurrent(gen)) {
                throw HarnessError("连接已切换，旧响应已丢弃", code = "stale_connection", stale = true, aborted = true)
            }
            return TaskPreviewPayload.fromJson(payload)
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
}

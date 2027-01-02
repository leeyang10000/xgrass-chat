package com.xgrass.chat.domain

import com.google.gson.JsonObject
import com.xgrass.chat.data.ChatEvent
import com.xgrass.chat.data.int
import com.xgrass.chat.data.intOrNull
import com.xgrass.chat.data.obj
import com.xgrass.chat.data.str

/** Blank task created by `POST /api/tasks/new`; no worker runs until the first message. */
const val TASK_STATUS_DRAFT = "draft"

fun isDraftTaskStatus(status: String?): Boolean = status == TASK_STATUS_DRAFT

/** First non-empty line of a task instruction. */
fun taskFirstLine(task: String): String =
    task.lineSequence().map { it.trim() }.firstOrNull { it.isNotEmpty() }.orEmpty()

/** Short task label: the stored title, else the first instruction line. */
fun taskDisplayTitle(title: String, task: String): String = title.trim().ifEmpty { taskFirstLine(task) }

private val draftStartEvents = setOf(
    "message", "turn-start", "step-start", "retry", "text-delta", "reasoning-delta",
    "tool-start", "tool-end", "turn-end", "waiting-user", "workspace-changes",
)

/**
 * Whether a `subagent` event means a draft's worker has started. Changing the
 * plan mode of a draft also emits a `subagent` event, which must not start it.
 */
fun startsDraftTask(agent: JsonObject): Boolean {
    val kind = agent.str("event")
    val status = agent.str("status")
    if (kind == "mode" || isDraftTaskStatus(status)) return false
    return kind in draftStartEvents || status == "working" || status == "running" || status == "retrying"
}

/** Task id carried by a worker event, or by a task-scoped event this client does not model. */
fun taskEventId(event: ChatEvent): Int? {
    val id = when (event.type) {
        "subagent", "subagent-settled", "subagent-summary" -> event.agent?.let { agentTaskId(it) }
        "subagent-report" -> event.taskId ?: event.taskReport?.taskId
        else -> if (event.type.startsWith("task")) {
            agentTaskId(event.raw) ?: event.raw.obj("task")?.let { agentTaskId(it) ?: it.intOrNull("id") }
        } else null
    }
    return id?.takeIf { it > 0 }
}

private fun agentTaskId(o: JsonObject): Int? = when {
    o.has("taskId") -> o.int("taskId")
    o.has("task_id") -> o.int("task_id")
    else -> null
}

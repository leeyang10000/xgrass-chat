package com.xgrass.chat.ui.tasks

import com.google.gson.JsonObject
import com.xgrass.chat.data.TaskDetailResponse
import com.xgrass.chat.data.TaskPreviewPayload
import com.xgrass.chat.data.bool
import com.xgrass.chat.data.int
import com.xgrass.chat.data.str
import com.xgrass.chat.domain.ChatEntry
import com.xgrass.chat.domain.UserEntry
import com.xgrass.chat.domain.isDraftTaskStatus
import com.xgrass.chat.domain.startsDraftTask
import com.xgrass.chat.domain.taskDisplayTitle
import com.xgrass.chat.domain.taskFirstLine

internal const val STARTING_USER_ID = "task-user-starting"

internal val TaskDetailState.isDraftTask: Boolean
    get() = isDraftTaskStatus(status.ifBlank { payload?.status.orEmpty() })

/** Interrupt is only offered once a worker exists for the task. */
internal fun canInterruptTask(status: String, subAgentId: Int): Boolean =
    subAgentId > 0 && !isDraftTaskStatus(status)

internal fun draftTaskHint(en: Boolean): String =
    if (en) "Send a message to start this task" else "发送第一条消息开始这个任务"

internal data class TaskHeaderText(val title: String, val subtitle: String?)

internal fun taskHeaderText(
    taskId: Int,
    payload: TaskPreviewPayload?,
    statusLabel: String?,
    en: Boolean,
): TaskHeaderText {
    val fallback = if (en) "Task #$taskId" else "任务 #$taskId"
    val label = payload?.let { taskDisplayTitle(it.title, it.taskText) }.orEmpty()
    if (label.isEmpty()) return TaskHeaderText(fallback, statusLabel)
    val subtitle = listOfNotNull("#$taskId", statusLabel?.takeIf { it.isNotBlank() }).joinToString(" · ")
    return TaskHeaderText(label, subtitle)
}

private fun TaskPreviewPayload.started(text: String, title: String, status: String): TaskPreviewPayload = copy(
    status = status,
    taskText = text.ifBlank { taskText },
    title = title.trim().ifEmpty { taskFirstLine(text).ifEmpty { this.title } },
)

/**
 * Move a draft to running as soon as its first message is accepted. The node
 * assigns the final title, which [applyStartedDraftMeta] picks up.
 */
internal fun TaskDetailState.startDraft(
    text: String,
    now: Long,
    title: String = "",
    addUserEntry: Boolean = true,
): TaskDetailState {
    if (!isDraftTask && !startingDraft) return this
    val nextEntries = if (addUserEntry && text.isNotBlank() && entries.none { it is UserEntry }) {
        listOf<ChatEntry>(UserEntry(STARTING_USER_ID, text, now, plan = planModeActive)) + entries
    } else entries
    if (!isDraftTask) {
        // The worker announced itself before this send returned.
        val current = payload
        return copy(
            payload = if (current != null && current.taskText.isBlank()) current.started(text, title, current.status) else current,
            entries = nextEntries,
        )
    }
    return copy(
        payload = payload?.started(text, title, "running"),
        entries = nextEntries,
        status = "running",
        live = true,
        error = null,
        startingDraft = true,
    )
}

/**
 * Prepare state for a `subagent` event. Returns null when the event must be
 * ignored because it does not start the draft.
 */
internal fun TaskDetailState.beforeAgentEvent(agent: JsonObject, now: Long): TaskDetailState? {
    val kind = agent.str("event")
    val text = agent.str("task").ifBlank { if (kind == "message") agent.str("text") else "" }
    val title = agent.str("title")
    if (isDraftTask) {
        if (kind == "mode") return copy(planModeActive = agent.bool("active", planModeActive))
        if (!startsDraftTask(agent)) return null
        // The regular "message" handler appends the user row itself.
        val started = startDraft(text, now, title, addUserEntry = kind != "message")
        return started.withAgent(agent)
    }
    if (!startingDraft) return this
    val current = payload ?: return withAgent(agent)
    val next = if (current.taskText.isBlank() && text.isNotBlank()) current.started(text, title, current.status)
    else if (title.isNotBlank()) current.copy(title = title.trim())
    else current
    return copy(payload = next).withAgent(agent)
}

private fun TaskDetailState.withAgent(agent: JsonObject): TaskDetailState {
    val id = agent.int("subAgentId").takeIf { it > 0 } ?: subAgentId
    val name = agent.str("name")
    val current = payload
    return copy(
        subAgentId = id,
        payload = if (current != null && name.isNotBlank() && current.subAgentName != name) {
            current.copy(subAgentName = name)
        } else current,
    )
}

/** Replace the provisional first message with the node's echo instead of repeating it. */
internal fun replaceStartingUser(entries: List<ChatEntry>, text: String): List<ChatEntry>? {
    val index = entries.indexOfFirst { it is UserEntry && it.id == STARTING_USER_ID }
    if (index < 0) return null
    val user = entries[index] as UserEntry
    return entries.toMutableList().also { it[index] = user.copy(id = "$STARTING_USER_ID-echo", text = text) }
}

/** A follow-up is being sent, so a later echo can no longer be assumed to be the first message. */
internal fun sealStartingUser(entries: List<ChatEntry>): List<ChatEntry> =
    if (entries.none { it.id == STARTING_USER_ID }) entries
    else entries.map { if (it is UserEntry && it.id == STARTING_USER_ID) it.copy(id = "$STARTING_USER_ID-echo") else it }

private fun awaitingWorker(status: String): Boolean =
    status.isBlank() || isDraftTaskStatus(status) || status == "pending"

/** True once the node reports the started draft with its assigned text. */
internal fun startedDraftConfirmed(meta: TaskPreviewPayload): Boolean =
    !awaitingWorker(meta.status) && meta.taskText.isNotBlank()

private fun mergeStartedMeta(local: TaskPreviewPayload?, meta: TaskPreviewPayload): TaskPreviewPayload {
    if (local == null) return meta
    val unassigned = isDraftTaskStatus(meta.status) || meta.taskText.isBlank()
    return meta.copy(
        taskText = meta.taskText.ifBlank { local.taskText },
        title = if (unassigned) local.title.ifBlank { meta.title } else meta.title.ifBlank { local.title },
        status = if (awaitingWorker(meta.status)) local.status else meta.status,
        subAgentName = meta.subAgentName.ifBlank { local.subAgentName },
    )
}

/** Fold refetched metadata into a just-started draft without touching its transcript. */
internal fun TaskDetailState.applyStartedDraftMeta(detail: TaskDetailResponse): TaskDetailState {
    val meta = detail.payload
    if (meta.taskId != taskId) return this
    val merged = mergeStartedMeta(payload, meta).copy(messages = payload?.messages ?: meta.messages)
    return copy(
        payload = merged,
        subAgentId = if (detail.subAgentId > 0) detail.subAgentId else subAgentId,
        subAgentStatus = detail.subAgentStatus.ifBlank { subAgentStatus },
    )
}

/** A buffered echo of the first message that the reloaded transcript already contains. */
internal fun isReplayedFirstMessage(entries: List<ChatEntry>, agent: JsonObject): Boolean {
    if (agent.str("event") != "message") return false
    val first = entries.firstOrNull { it is UserEntry } as? UserEntry ?: return false
    return first.id != STARTING_USER_ID && first.text.trim() == agent.str("text").trim()
}

/** Keep a just-started draft's provisional state when a full reload raced ahead of the worker. */
internal fun TaskDetailState.reconcileLoaded(loaded: TaskDetailState): TaskDetailState {
    val incoming = loaded.payload ?: return loaded
    if (isDraftTaskStatus(incoming.status) && !startingDraft) {
        return loaded.copy(
            live = false,
            pendingQuestion = null,
            planModeActive = incoming.planMode ?: loaded.planModeActive,
        )
    }
    if (!startingDraft) return loaded
    val merged = mergeStartedMeta(payload, incoming)
    val waiting = awaitingWorker(incoming.status)
    val keepLocal = loaded.entries.isEmpty() && entries.isNotEmpty()
    return loaded.copy(
        payload = merged,
        entries = if (keepLocal) entries else loaded.entries,
        status = if (waiting) status else loaded.status,
        live = if (waiting) live else loaded.live,
        subAgentId = if (loaded.subAgentId > 0) loaded.subAgentId else subAgentId,
        startingDraft = keepLocal || !startedDraftConfirmed(incoming),
    )
}

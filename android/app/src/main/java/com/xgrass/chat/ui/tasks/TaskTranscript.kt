package com.xgrass.chat.ui.tasks

import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.data.TaskDetailResponse
import com.xgrass.chat.data.TaskPreviewPayload
import com.xgrass.chat.data.WorkerSummaryCard
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.ChatEntry
import com.xgrass.chat.domain.ChatState
import com.xgrass.chat.domain.UserEntry
import com.xgrass.chat.domain.mergePresentedFiles

internal fun taskHint(taskId: Int, chat: ChatState, created: TaskCard? = null): TaskDetailResponse? {
    val assistants = chat.entries.asSequence().filterIsInstance<AssistantEntry>()
    val card = chat.allTasks.firstOrNull { it.taskId == taskId } ?: created?.takeIf { it.taskId == taskId }
    val report = assistants.flatMap { it.taskReports.asSequence() }.firstOrNull { it.taskId == taskId }
    if (card == null && report == null) return null
    return TaskDetailResponse(
        TaskPreviewPayload(
            taskId = taskId,
            taskText = card?.task ?: report?.task.orEmpty(),
            status = card?.status ?: report?.status.orEmpty(),
            createdAt = "",
            updatedAt = "",
            subAgentName = card?.subAgentName ?: report?.subAgentName.orEmpty(),
            classId = card?.classId ?: 0,
            className = card?.className.orEmpty(),
            classDescription = "",
            messages = emptyList(),
            summary = null,
            summaryTitle = null,
            summaryFiles = emptyList(),
            pendingQuestion = null,
            title = card?.title ?: report?.shortTitle.orEmpty(),
        ),
        subAgentId = card?.subAgentId ?: 0,
    )
}

internal fun TaskDetailState.toChatState(transcript: List<ChatEntry>): ChatState {
    // A draft has no transcript to wait for, so its composer opens right away.
    val draftTask = isDraftTask
    val loadingTranscript = loading && payload == null ||
        (!draftTask && !full && error == null && transcript.isEmpty())
    val busy = !draftTask && (live || status == "running" || status == "retrying")
    return ChatState(
        entries = transcript,
        busy = busy,
        streamStatus = if (busy) "open" else "idle",
        streamGeneration = generation,
        questions = if (draftTask) emptyList() else listOfNotNull(pendingQuestion),
        submitting = sendingFirstMessage,
        todos = latestTodos,
        planModeActive = planModeActive,
        draft = draft,
        historyError = if (payload != null) error else null,
        loadingHistory = loadingTranscript,
        notice = null,
    )
}

internal fun skipDuplicateTaskUser(entries: List<ChatEntry>, taskText: String): List<ChatEntry> {
    if (taskText.isBlank()) return entries
    val index = entries.indexOfFirst { it is UserEntry }
    val user = entries.getOrNull(index) as? UserEntry ?: return entries
    if (user.text.trim() != taskText.trim()) return entries
    return entries.toMutableList().apply {
        if (user.attachments.isEmpty()) removeAt(index) else set(index, user.copy(text = ""))
    }
}

internal fun attachTrailingSummary(entries: List<ChatEntry>, payload: TaskPreviewPayload): List<ChatEntry> {
    if (entries.any { it is AssistantEntry && it.workerSummary != null }) return entries
    if (payload.summary.isNullOrBlank() && payload.summaryFiles.isEmpty()) return entries
    return entries + AssistantEntry(
        id = "task-summary-${payload.taskId}", timestamp = System.currentTimeMillis(), finalized = true,
        presented = mergePresentedFiles(emptyList(), payload.summaryFiles),
        workerSummary = WorkerSummaryCard(
            payload.summaryTitle,
            payload.summary.orEmpty(),
            payload.summaryFiles,
            citations = payload.summaryCitations,
        ),
    )
}

internal fun applyWorkerSummary(entries: List<ChatEntry>, summary: WorkerSummaryCard): List<ChatEntry> {
    val index = entries.indexOfLast { it is AssistantEntry }
    if (index < 0) return entries + AssistantEntry(
        id = "task-summary-live", timestamp = System.currentTimeMillis(), finalized = true,
        presented = mergePresentedFiles(emptyList(), summary.files),
        workerSummary = summary,
    )
    val assistant = entries[index] as AssistantEntry
    val effective = if (summary.citations.isEmpty() && assistant.citations.isNotEmpty()) {
        summary.copy(citations = assistant.citations)
    } else summary
    return entries.toMutableList().apply {
        set(
            index,
            assistant.copy(
                presented = mergePresentedFiles(assistant.presented, effective.files),
                workerSummary = effective,
            ),
        )
    }
}

package com.xgrass.chat.ui.tasks

import com.google.gson.JsonObject
import com.xgrass.chat.data.Citation
import com.xgrass.chat.data.PresentedFile
import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.data.TaskPreviewPayload
import com.xgrass.chat.data.TaskReportCard
import com.xgrass.chat.data.WorkerSummaryCard
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.ChatState
import com.xgrass.chat.domain.UserEntry
import com.xgrass.chat.domain.reopenLiveAssistant
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TaskTranscriptTest {
    private val assistant = AssistantEntry("a1", 1,
        taskCards = listOf(TaskCard(7, subAgentId = 2, classId = 1, task = "fix bug", status = "running")),
        taskReports = listOf(TaskReportCard(7, summary = "ok")),
    )

    @Test
    fun hintUsesTimelineCardWithoutPrematureSummary() {
        val chat = ChatState(entries = listOf(assistant))
        val hint = requireNotNull(taskHint(7, chat))
        assertEquals(2, hint.subAgentId)
        assertEquals(1, hint.payload.classId)
        assertEquals("fix bug", hint.payload.taskText)
        assertEquals("running", hint.payload.status)
        assertNull(hint.payload.summary)
        assertNull(taskHint(99, chat))
    }

    @Test
    fun taskChatStateUsesTheMainAgentTranscriptShape() {
        val user = UserEntry("u", "fix bug", 1)
        val state = TaskDetailState(
            taskId = 7,
            generation = 3,
            payload = TaskPreviewPayload.fromJson(JsonObject()).copy(taskText = "fix bug", status = "running"),
            entries = listOf(user, assistant),
            loading = false,
            status = "running",
            live = true,
            full = true,
            draft = "follow up",
            planModeActive = true,
        )
        val chat = state.toChatState(state.entries)
        assertEquals(listOf(user.id, assistant.id), chat.entries.map { it.id })
        assertEquals(true, chat.busy)
        assertEquals("open", chat.streamStatus)
        assertEquals("follow up", chat.draft)
        assertEquals(true, chat.planModeActive)
        assertEquals(3L, chat.streamGeneration)
    }

    @Test
    fun resumeIfRunningDropsStaleInterruptedLabel() {
        val paused = assistant.copy(live = false, finalized = true, stopReason = "interrupted")
        val resumed = reopenLiveAssistant(paused)
        assertEquals(true, resumed.live)
        assertEquals(false, resumed.finalized)
        assertEquals("stop", resumed.stopReason)
    }

    @Test
    fun skipsOnlyTheFirstMatchingTaskMessage() {
        val user = UserEntry("u", "fix bug", 1)
        val entries = listOf(user, assistant, user.copy(id = "next"))
        assertEquals(entries.drop(1), skipDuplicateTaskUser(entries, " fix bug\n"))
        assertEquals(entries, skipDuplicateTaskUser(entries, "other"))
    }

    @Test
    fun summaryIsAttachedOnceAndLiveUpdatesReplaceTheLastRound() {
        val payload = TaskPreviewPayload.fromJson(JsonObject()).copy(summary = "ok")
        val rows = attachTrailingSummary(emptyList(), payload)
        assertEquals("ok", (rows.single() as AssistantEntry).workerSummary?.summary)
        assertEquals(rows, attachTrailingSummary(rows, payload))
        val summary = WorkerSummaryCard("final", "done", listOf(PresentedFile("a.md")))
        val updated = applyWorkerSummary(rows + assistant, summary)
        assertEquals(2, updated.size)
        assertEquals(summary, (updated.last() as AssistantEntry).workerSummary)
        assertEquals(rows.first(), updated.first())
        assertEquals(summary, (applyWorkerSummary(emptyList(), summary).single() as AssistantEntry).workerSummary)
    }


    @Test
    fun trailingAndLiveSummariesCarryTheirOwnCitationSnapshots() {
        val snapshot = listOf(Citation(index = 1, kind = "web", url = "https://snapshot.test/1"))
        val payload = TaskPreviewPayload.fromJson(JsonObject()).copy(
            summary = "done [1]",
            summaryCitations = snapshot,
        )
        val rows = attachTrailingSummary(emptyList(), payload)
        val row = rows.single() as AssistantEntry
        assertEquals(snapshot, row.workerSummary?.citations)

        val live = WorkerSummaryCard("live", "done [1]", emptyList())
        val withFallback = applyWorkerSummary(
            listOf(AssistantEntry("a", 1, finalized = true, citations = snapshot)),
            live,
        )
        assertEquals(snapshot, (withFallback.single() as AssistantEntry).workerSummary?.citations)
    }
}

package com.xgrass.chat.ui.tasks

import com.google.gson.JsonObject
import com.xgrass.chat.data.Json
import com.xgrass.chat.data.QuestionAsk
import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.data.TaskDetailResponse
import com.xgrass.chat.data.TaskPreviewPayload
import com.xgrass.chat.domain.ChatState
import com.xgrass.chat.domain.UserEntry
import com.xgrass.chat.ui.composerSeats
import com.xgrass.chat.ui.composerSendEnabled
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class TaskDraftStateTest {
    private val payload = TaskPreviewPayload.fromJson(JsonObject())
        .copy(taskId = 17, status = "draft", title = "新任务", subAgentName = "agent-3")
    private val draft = TaskDetailState(
        taskId = 17, generation = 2, payload = payload, loading = false,
        status = "draft", full = true, subAgentId = 3,
    )
    private val assigned = payload.copy(status = "running", taskText = "写周报\n汇总本周", title = "本周周报")

    @Test
    fun draftLabelsAndHintAreLocalized() {
        assertEquals("未开始", statusLabel("draft", false))
        assertEquals("Not started", statusLabel("draft", true))
        assertEquals("发送第一条消息开始这个任务", draftTaskHint(false))
        assertEquals("Send a message to start this task", draftTaskHint(true))
    }

    @Test
    fun draftComposerIsEnabledAndIdle() {
        val state = draft.copy(full = false, live = true, draft = "hello", pendingQuestion = QuestionAsk("q", emptyList()))
        val chat = state.toChatState(state.entries)
        assertFalse(chat.awaitingSessionData)
        assertFalse(chat.busy)
        assertEquals("idle", chat.streamStatus)
        assertTrue(chat.questions.isEmpty())
        val seats = composerSeats(chat.busy, canSend = true, speechAvailable = true, recording = false)
        assertTrue(seats.showSend)
        assertFalse(seats.sendIsStop)
        assertTrue(composerSendEnabled(true, chat.submitting))
        assertFalse(composerSeats(chat.busy, canSend = false, speechAvailable = true, recording = false).sendIsStop)
        assertTrue(draft.copy(sendingFirstMessage = true).toChatState(emptyList()).submitting)
    }

    @Test
    fun interruptIsHiddenForDrafts() {
        assertFalse(canInterruptTask("draft", 3))
        assertTrue(canInterruptTask("running", 3))
        assertFalse(canInterruptTask("running", 0))
    }

    @Test
    fun createdDraftSeedsTheDetailHint() {
        val card = TaskCard(taskId = 17, subAgentId = 3, title = "新任务", status = "draft")
        val hint = requireNotNull(taskHint(17, ChatState(), card))
        assertEquals("draft", hint.payload.status)
        assertEquals("新任务", hint.payload.title)
        assertEquals(3, hint.subAgentId)
        assertNull(taskHint(18, ChatState(), card))
    }

    @Test
    fun headerShowsTheTaskTitle() {
        assertEquals(TaskHeaderText("新任务", "#17 · 未开始"), taskHeaderText(17, payload, "未开始", false))
        assertEquals(TaskHeaderText("本周周报", "#17"), taskHeaderText(17, assigned, null, false))
        assertEquals("写周报", taskHeaderText(17, assigned.copy(title = ""), null, false).title)
        assertEquals(TaskHeaderText("Task #17", "Running"), taskHeaderText(17, null, "Running", true))
    }

    @Test
    fun firstMessageStartsTheDraftAndAdoptsTheAssignedTitle() {
        val started = draft.startDraft("写周报\n汇总本周", now = 5)
        assertFalse(started.isDraftTask)
        assertEquals("running", started.status)
        assertTrue(started.toChatState(started.entries).busy)
        assertEquals("写周报", started.payload?.title)
        assertEquals("写周报\n汇总本周", (started.entries.single() as UserEntry).text)
        assertEquals(started, started.startDraft("again", now = 6))
        val ordinary = draft.copy(status = "completed")
        assertSame(ordinary, ordinary.startDraft("again", now = 6))

        val echoed = requireNotNull(replaceStartingUser(started.entries, "写周报\n汇总本周"))
        assertEquals(1, echoed.size)
        assertNull(replaceStartingUser(echoed, "next"))

        val early = started.applyStartedDraftMeta(TaskDetailResponse(payload, subAgentId = 3))
        assertFalse(startedDraftConfirmed(payload))
        assertEquals("写周报", early.payload?.title)
        assertEquals("running", early.payload?.status)

        val confirmed = started.applyStartedDraftMeta(TaskDetailResponse(assigned, subAgentId = 4))
        assertTrue(startedDraftConfirmed(assigned))
        assertEquals("本周周报", confirmed.payload?.title)
        assertEquals(4, confirmed.subAgentId)
        assertEquals(started.entries, confirmed.entries)
    }

    @Test
    fun onlyWorkEventsStartADraft() {
        val mode = requireNotNull(draft.beforeAgentEvent(Json.obj("event" to "mode", "status" to "sleeping", "active" to true), 1))
        assertTrue(mode.isDraftTask)
        assertTrue(mode.planModeActive)
        assertNull(draft.beforeAgentEvent(Json.obj("event" to "context", "status" to "draft"), 1))
        assertNull(draft.beforeAgentEvent(Json.obj("event" to "context"), 1))

        val announced = requireNotNull(draft.beforeAgentEvent(Json.obj("status" to "working", "subAgentId" to 4, "name" to "agent-4"), 1))
        assertEquals("running", announced.status)
        assertEquals(4, announced.subAgentId)
        assertEquals("agent-4", announced.payload?.subAgentName)
        assertTrue(announced.entries.isEmpty())
        val filled = requireNotNull(announced.beforeAgentEvent(Json.obj("event" to "message", "status" to "working", "text" to "fix lint"), 2))
        assertEquals("fix lint", filled.payload?.title)
        val acknowledged = announced.startDraft("fix lint", now = 2)
        assertEquals("fix lint", acknowledged.payload?.title)
        assertEquals(1, acknowledged.entries.size)

        val direct = requireNotNull(draft.beforeAgentEvent(Json.obj("event" to "message", "text" to "fix lint"), 1))
        assertTrue(direct.startingDraft)
        assertTrue(direct.entries.isEmpty())

        val ordinary = draft.copy(status = "completed")
        assertSame(ordinary, ordinary.beforeAgentEvent(Json.obj("event" to "turn-start"), 1))
    }

    @Test
    fun reloadKeepsAJustStartedDraft() {
        val started = draft.startDraft("写周报", now = 5)
        val raced = started.reconcileLoaded(started.copy(payload = payload, entries = emptyList(), status = "draft", live = false))
        assertEquals("running", raced.status)
        assertTrue(raced.live)
        assertTrue(raced.startingDraft)
        assertEquals(started.entries, raced.entries)
        assertEquals("写周报", raced.payload?.title)

        val server = listOf(UserEntry("u1", "写周报", 4))
        val settled = started.reconcileLoaded(started.copy(payload = assigned, entries = server, status = "running", live = true))
        assertFalse(settled.startingDraft)
        assertEquals(server, settled.entries)
        assertEquals("本周周报", settled.payload?.title)
        assertTrue(isReplayedFirstMessage(server, Json.obj("event" to "message", "text" to "写周报")))
        assertFalse(isReplayedFirstMessage(server, Json.obj("event" to "message", "text" to "other")))
        assertFalse(isReplayedFirstMessage(started.entries, Json.obj("event" to "message", "text" to "写周报")))
    }

    @Test
    fun loadingADraftRestoresItsPlanMode() {
        val loaded = draft.reconcileLoaded(draft.copy(payload = payload.copy(planMode = true), live = true))
        assertTrue(loaded.planModeActive)
        assertFalse(loaded.live)
        val ordinary = draft.copy(payload = assigned.copy(planMode = true), status = "running", live = true)
        assertSame(ordinary, ordinary.reconcileLoaded(ordinary))
    }
}

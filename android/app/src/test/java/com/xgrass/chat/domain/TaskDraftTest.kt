package com.xgrass.chat.domain

import com.google.gson.JsonParser
import com.xgrass.chat.data.ChatEvent
import com.xgrass.chat.data.Json
import com.xgrass.chat.data.TaskCard
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TaskDraftTest {
    private fun event(json: String): ChatEvent = ChatEvent.parse(JsonParser.parseString(json).asJsonObject)!!

    private val state = ChatState(entries = listOf(
        AssistantEntry("a1", 1, finalized = true, taskCards = listOf(TaskCard(taskId = 17, title = "新任务", status = "draft"))),
    ))

    @Test
    fun displayTitleUsesTitleOrFirstLine() {
        assertEquals("Short", taskDisplayTitle(" Short ", "long text"))
        assertEquals("first", taskDisplayTitle("", "\r\n  first\r\nsecond"))
        assertEquals("", taskDisplayTitle("", "  \n "))
    }

    @Test
    fun draftCardsAreNotRunningAndIgnoreModeChanges() {
        assertTrue(state.runningTasks.isEmpty())
        val next = ChatReducer.reduce(state, event("""{"type":"subagent","agent":{"taskId":17,"childId":null,"status":"sleeping","event":"mode","active":true}}"""))
        assertEquals("draft", next.allTasks.single().status)

        val unknown = ChatReducer.reduce(ChatState(), event("""{"type":"subagent","agent":{"taskId":18,"childId":null,"status":"draft","event":"mode","active":true}}"""))
        assertTrue(unknown.allTasks.isEmpty())
    }

    @Test
    fun liveEventsMoveADraftCardToRunning() {
        var next = ChatReducer.reduce(state, event("""{"type":"subagent","agent":{"taskId":17,"subAgentId":4,"name":"agent-4","childId":"s1","status":"working"}}"""))
        assertEquals("running", next.runningTasks.single().status)
        assertEquals(4, next.allTasks.single().subAgentId)
        assertEquals("s1", next.allTasks.single().sessionId)

        next = ChatReducer.reduce(next, event("""{"type":"subagent","agent":{"taskId":17,"status":"working","event":"message","text":"fix lint\nnow"}}"""))
        assertEquals("fix lint\nnow", next.allTasks.single().task)
        assertEquals("fix lint", next.allTasks.single().title)

        val direct = ChatReducer.reduce(state, event("""{"type":"subagent","agent":{"taskId":17,"status":"working","event":"message","text":"fix lint"}}"""))
        assertEquals("fix lint", direct.runningTasks.single().title)
    }

    @Test
    fun classifiesStartEventsAndTaskIds() {
        assertTrue(startsDraftTask(Json.obj("event" to "turn-start")))
        assertTrue(startsDraftTask(Json.obj("status" to "working")))
        assertFalse(startsDraftTask(Json.obj("event" to "mode", "status" to "working")))
        assertFalse(startsDraftTask(Json.obj("event" to "message", "status" to "draft")))
        assertFalse(startsDraftTask(Json.obj("event" to "context")))

        assertEquals(17, taskEventId(event("""{"type":"subagent","agent":{"taskId":17}}""")))
        assertEquals(17, taskEventId(event("""{"type":"subagent-report","task_id":17}""")))
        assertEquals(17, taskEventId(event("""{"type":"task-updated","task":{"id":17}}""")))
        assertNull(taskEventId(event("""{"type":"done","taskId":17}""")))
        assertNull(taskEventId(event("""{"type":"subagent","agent":{}}""")))
    }
}

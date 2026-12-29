package com.xgrass.chat.domain

import com.xgrass.chat.data.ChatEvent
import com.xgrass.chat.data.HistoryPayload
import com.xgrass.chat.data.Json
import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.data.TaskReportCard
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant
import java.time.ZoneOffset

class SessionParityTest {
    private fun history(json: String) = HistoryPayload.fromJson(requireNotNull(Json.parseObject(json)))
    private fun ChatState.event(type: String, vararg fields: Pair<String, Any>) =
        ChatReducer.reduce(this, requireNotNull(ChatEvent.parse(Json.obj("type" to type, *fields))))

    @Test
    fun wholeSessionTotalsSurvivePagingAndRefreshFromLatestHistory() {
        val payload = history("""{"stats":{"turns":19,"steps":25,"decodeTokens":2220,"decodeMs":10000,
            "inputTokens":44800,"cacheReadTokens":133200,"cacheWriteTokens":2000,"outputTokens":8000,
            "contextWindow":128000,"pressureTokens":10000}}""")
        val state = ChatReducer.fromHistory(payload, 1)
        val stats = state.stats
        assertEquals(19, stats.turns)
        assertEquals(25, stats.steps)
        assertEquals(222.0, stats.tokensPerSecond!!, 0.001)
        assertEquals("188K", TurnMetrics.formatCompactTokens(TurnMetrics.totalTokens(stats.metrics)))
        assertEquals(8, stats.contextPercent)
        val next = state.event("step-start", "turn" to 19)
        assertEquals(19, next.stats.turns)
        assertEquals(26, next.stats.steps)
        assertEquals(next.stats, ChatReducer.prependHistory(next, payload).stats)
        assertEquals(stats, ChatReducer.reconcileHistory(next, payload).stats)
    }

    @Test
    fun splitUsageAndTimingPairInEitherOrderAndDoneDoesNotRepeatTotals() {
        val state = ChatState().event("turn-start", "turn" to 1).event("step-start", "turn" to 1)
            .event("context", "input_tokens" to 100, "cache_read_tokens" to 50, "cache_write_tokens" to 10, "output_tokens" to 20)
            .event("context", "decode_ms" to 500).event("step-start", "turn" to 1)
            .event("context", "decode_ms" to 250)
            .event("context", "input_tokens" to 30, "cache_read_tokens" to 70, "output_tokens" to 40)
            .event("done", "input_tokens" to 999, "output_tokens" to 60, "pressure_tokens" to 200, "context_window" to 1000)
        assertEquals(1, state.stats.turns)
        assertEquals(2, state.stats.steps)
        assertEquals(320L, TurnMetrics.totalTokens(state.stats.metrics))
        assertEquals(80.0, state.stats.tokensPerSecond!!, 0.001)
        assertEquals(20, state.contextPercent)
        val next = state.event("turn-start", "turn" to 2).event("done", "input_tokens" to 15, "output_tokens" to 5)
        assertEquals(340L, TurnMetrics.totalTokens(next.stats.metrics))
        assertEquals(2, next.stats.turns)
    }

    @Test
    fun fallbackAllowsLateOccupancyButNotDuplicateUsage() {
        assertFalse(ChatState().stats.hasData)
        val state = ChatState().event("turn-start", "turn" to 1)
            .event("done", "input_tokens" to 90, "output_tokens" to 10, "decode_ms" to 500)
        assertTrue(state.stats.hasData)
        assertNull(state.contextPercent)
        val late = state.event("context", "input_tokens" to 90, "output_tokens" to 10, "decode_ms" to 500,
            "pressure_tokens" to 110, "context_window" to 100)
        assertEquals(100L, TurnMetrics.totalTokens(late.stats.metrics))
        assertEquals(20.0, late.stats.tokensPerSecond!!, 0.001)
        assertEquals(100, late.contextPercent)
        assertEquals(0, late.event("context", "pressure_tokens" to 0).contextPercent)
    }

    @Test
    fun recentTasksMergeReportsAndDispatchCardsAcrossPages() {
        val state = ChatState(entries = listOf(
            AssistantEntry("cards", 1L, taskCards = listOf(TaskCard(12, task = "Newest", status = "running"),
                TaskCard(8, task = "Draft", subAgentName = "writer"), TaskCard(0))),
            AssistantEntry("reports", 2L, taskReports = listOf(TaskReportCard(10, title = "Only report", status = "failed"),
                TaskReportCard(8, status = "completed"))),
        ))
        assertEquals(listOf(12, 10, 8), state.recentTasks.map { it.taskId })
        assertEquals(listOf("Newest", "Only report", "Draft"), state.recentTasks.map { it.task })
        assertEquals(listOf("running", "failed", "completed"), state.recentTasks.map { it.status })
        assertEquals("writer", state.recentTasks.last().subAgentName)
        assertTrue(ChatState().recentTasks.isEmpty())
    }

    @Test
    fun doneKeepsTaskOnlyAndThinkingRowsButDropsEmptyPlaceholders() {
        val active = ChatState(entries = listOf(
            AssistantEntry("task", 1, live = true, taskCards = listOf(TaskCard(5))),
            AssistantEntry("thinking", 2, live = true, thinking = "Thinking"),
            AssistantEntry("empty", 3, live = true),
        ))
        val done = active.event("done")
        assertEquals(listOf("task", "thinking"), done.entries.map { it.id })
        assertEquals(5, done.recentTasks.single().taskId)
        assertTrue(done.entries.all { it is AssistantEntry && !it.live })
    }

    @Test
    fun serverEchoReplacesOptimisticAttachmentWithPreviewablePath() {
        val local = UserEntry("local-1", "", 1, listOf(com.xgrass.chat.data.AttachmentRef("photo.jpg", "")))
        val state = ChatState(entries = listOf(local)).event("user", "id" to "u1", "text" to "",
            "attachments" to listOf(Json.obj("name" to "photo.jpg", "path" to "node/photo.jpg")))
        assertEquals("node/photo.jpg", (state.entries.single() as UserEntry).attachments.single().path)
    }

    @Test
    fun reportSummaryIsRenderedAndCopiedOnlyOnce() {
        val payload = history("""{"messages":[{"role":"assistant","seq":2,"text":"summary",
            "taskReport":{"taskId":4,"title":"Title","summary":"summary"}}]}""")
        val state = ChatReducer.fromHistory(payload, 1)
        assertEquals("summary", (state.entries.single() as AssistantEntry).text)
        assertEquals("summary\n\nTitle", deriveTurnFooters(state.entries).values.single().text)
    }

    @Test
    fun resumePreservesLocalSessionAndOlderCursorWithoutDuplicatingRows() {
        val older = history("""{"messages":[{"role":"user","seq":1,"text":"old"},
            {"role":"assistant","seq":2,"text":"old reply"}],"hasMore":false,"beforeSeq":1}""")
        val latest = history("""{"messages":[{"role":"user","seq":3,"text":"new"},
            {"role":"assistant","seq":4,"text":"new reply"}],"hasMore":true,"beforeSeq":3}""")
        val state = ChatReducer.prependHistory(ChatReducer.fromHistory(latest, 1), older, 3)
            .event("turn-start").event("text-delta", "delta" to "streaming")
            .event("approval-ask", "request_id" to "approval").copy(planModeActive = true, draft = "keep me")
        val resumed = ChatReducer.reconcileHistory(state, latest)
        assertTrue(resumed.planModeActive)
        assertEquals("keep me", resumed.draft)
        assertEquals(state.entries, resumed.entries)
        assertEquals(state.approvals, resumed.approvals)
        assertFalse(resumed.hasMore)
        assertEquals(1, resumed.beforeSeq)
        val updated = ChatReducer.applyMode(resumed, Json.obj("mode" to Json.obj("active" to false, "pending" to true)))
        assertFalse(updated.planModeActive)
        assertTrue(updated.planModePending)
    }

    @Test
    fun timestampsUseCalendarBoundariesAndToggleSeconds() {
        val now = Instant.parse("2026-12-28T00:01:00Z").toEpochMilli()
        fun label(age: Long, locale: String, exact: Boolean = false) = replyTimestamp(now - age, locale, exact, now, ZoneOffset.UTC)
        assertEquals("刚刚", label(59000, "zh"))
        assertEquals("Today 00:00", label(60000, "en"))
        assertEquals("昨天 23:59", label(61000, "zh"))
        assertEquals("2026-12-27 23:59:59", label(61000, "en", true))
    }
}

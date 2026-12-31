package com.xgrass.chat.domain

import com.google.gson.JsonParser
import com.xgrass.chat.data.ChatEvent
import com.xgrass.chat.data.HistoryPayload
import com.xgrass.chat.data.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ChatDomainRegressionTest {
    private fun history(json: String) = HistoryPayload.fromJson(JsonParser.parseString(json).asJsonObject)
    private fun event(json: String): ChatEvent = ChatEvent.parse(JsonParser.parseString(json).asJsonObject)!!

    @Test
    fun historyPagesUseStableIdsAndDuplicatePagesDoNotDuplicateRows() {
        val older = history(
            """
            {"messages":[
              {"role":"user","seq":11,"text":"q1","timestamp":1000},
              {"role":"assistant","seq":12,"text":"a1","timestamp":2000}
            ],"hasMore":true,"beforeSeq":10}
            """.trimIndent(),
        )
        val latest = history(
            """
            {"messages":[
              {"role":"user","seq":21,"text":"q2","timestamp":3000},
              {"role":"assistant","seq":22,"text":"a2","timestamp":4000}
            ],"hasMore":true,"beforeSeq":20}
            """.trimIndent(),
        )
        var state = ChatReducer.fromHistory(latest, generation = 1)
        val latestIds = state.entries.map { it.id }
        state = ChatReducer.prependHistory(state, older, pageBoundary = 20)
        state = ChatReducer.prependHistory(state, older, pageBoundary = 20)
        assertEquals(4, state.entries.size)
        assertEquals(state.entries.size, state.entries.map { it.id }.toSet().size)
        assertEquals(listOf("q1", "a1", "q2", "a2"), state.entries.mapNotNull {
            when (it) {
                is UserEntry -> it.text
                is AssistantEntry -> it.text
                else -> null
            }
        })
        // Latest page ids are deterministic for the same cursor/page boundary.
        val again = ChatReducer.fromHistory(latest, generation = 1, pageBoundary = 20)
        assertEquals(latestIds, again.entries.map { it.id })
        assertTrue(latestIds.isNotEmpty())
    }

    @Test
    fun successfulShortPageAdvancesCursorWhileEmptyAndDuplicatePagesStop() {
        val latest = history(
            """{"messages":[{"role":"user","seq":21,"text":"q2","timestamp":3000}],"hasMore":true,"beforeSeq":20}""",
        )
        val shortOlder = history(
            """{"messages":[{"role":"user","seq":11,"text":"q1","timestamp":1000}],"hasMore":true,"beforeSeq":10}""",
        )
        val advancing = ChatReducer.prependHistory(ChatReducer.fromHistory(latest, 1), shortOlder, pageBoundary = 20)
        assertTrue(advancing.hasMore)
        assertEquals(10, advancing.beforeSeq)
        assertFalse(advancing.loadingOlder)
        assertEquals(2, advancing.entries.size)

        val duplicateWithNewCursor = history(
            """{"messages":[{"role":"user","seq":21,"text":"q2","timestamp":3000}],"hasMore":true,"beforeSeq":9}""",
        )
        val stalledDuplicate = ChatReducer.prependHistory(advancing, duplicateWithNewCursor, pageBoundary = 10)
        assertFalse(stalledDuplicate.hasMore)
        assertEquals(10, stalledDuplicate.beforeSeq)
        assertEquals(2, stalledDuplicate.entries.size)

        val emptyPage = history("""{"messages":[],"hasMore":true,"beforeSeq":8}""")
        val stalledEmpty = ChatReducer.prependHistory(advancing, emptyPage, pageBoundary = 10)
        assertFalse(stalledEmpty.hasMore)
        assertEquals(10, stalledEmpty.beforeSeq)
        assertEquals(2, stalledEmpty.entries.size)
    }

    @Test
    fun historyWithoutServerIdsFallsBackToPageBoundaryRoleAndOrdinal() {
        val page1 = history(
            """{"messages":[{"role":"user","text":"same","timestamp":1},{"role":"assistant","text":"reply","timestamp":2}],"hasMore":true,"beforeSeq":50}""",
        )
        val page2 = history(
            """{"messages":[{"role":"user","text":"same","timestamp":3},{"role":"assistant","text":"reply","timestamp":4}],"hasMore":false,"beforeSeq":40}""",
        )
        var state = ChatReducer.fromHistory(page1, generation = 1, pageBoundary = 60)
        state = ChatReducer.prependHistory(state, page2, pageBoundary = 50)
        assertEquals(4, state.entries.size)
        assertEquals(4, state.entries.map { it.id }.toSet().size)
    }

    @Test
    fun stalledCursorStopsPagingAndClearsLoadingState() {
        val page = history(
            """{"messages":[{"role":"user","text":"q","timestamp":1}],"hasMore":true,"beforeSeq":7}""",
        )
        val state = ChatState(
            entries = listOf(UserEntry("u", "newer", 2)),
            hasMore = true,
            beforeSeq = 7,
            loadingOlder = true,
        )
        val stalled = ChatReducer.prependHistory(state, page, pageBoundary = 7)
        assertFalse(stalled.hasMore)
        assertFalse(stalled.loadingOlder)
        assertEquals(7, stalled.beforeSeq)
    }

    @Test
    fun historyUsageRollsUpConsecutiveAssistantRows() {
        val payload = history(
            """
            {"messages":[
              {"role":"user","seq":1,"text":"q","timestamp":100},
              {"role":"assistant","seq":2,"text":"a","timestamp":200,"usage":{"inputTokens":10,"cacheReadTokens":20,"outputTokens":5,"totalTokens":35,"firstTokenMs":50,"decodeMs":200,"durationMs":800}},
              {"role":"assistant","seq":3,"text":"b","timestamp":300,"usage":{"inputTokens":1,"outputTokens":2,"totalTokens":3,"decodeMs":100}}
            ]}
            """.trimIndent(),
        )
        val state = ChatReducer.fromHistory(payload, generation = 1)
        val assistant = state.entries.filterIsInstance<AssistantEntry>().single()
        assertEquals("a\nb", assistant.text)
        val metrics = assistant.metrics!!
        assertEquals(11L, metrics.inputTokens)
        assertEquals(20L, metrics.cacheReadTokens)
        assertEquals(7L, metrics.outputTokens)
        assertEquals(38L, metrics.totalTokens)
        assertEquals(50L, metrics.firstTokenMs)
        assertEquals(300L, metrics.decodeMs)
    }

    @Test
    fun contextThenDoneDoesNotDoubleCountAndDoneFallbackWorks() {
        var state = ChatReducer.reduce(ChatState(streamGeneration = 1), event("""{"type":"turn-start"}"""))
        state = ChatReducer.reduce(state, event("""{"type":"text-delta","delta":"hi"}"""))
        state = ChatReducer.reduce(state, event("""{"type":"context","input_tokens":10,"cache_read_tokens":20,"output_tokens":3,"provider":"p","model":"m","first_token_ms":40,"decode_ms":150}"""))
        state = ChatReducer.reduce(state, event("""{"type":"context","input_tokens":2,"output_tokens":1,"decode_ms":50}"""))
        state = ChatReducer.reduce(state, event("""{"type":"done","duration_ms":500,"input_tokens":999,"output_tokens":999}"""))
        val settled = state.entries.filterIsInstance<AssistantEntry>().last()
        val metrics = settled.metrics!!
        assertEquals(12L, metrics.inputTokens)
        assertEquals(20L, metrics.cacheReadTokens)
        assertEquals(4L, metrics.outputTokens)
        assertEquals(36L, metrics.totalTokens)
        assertEquals(40L, metrics.firstTokenMs)
        assertEquals(200L, metrics.decodeMs)
        assertEquals(500L, settled.durationMs)

        // A run with no context notes falls back to done usage.
        var fallback = ChatReducer.reduce(ChatState(streamGeneration = 1), event("""{"type":"turn-start"}"""))
        fallback = ChatReducer.reduce(fallback, event("""{"type":"text-delta","delta":"ok"}"""))
        fallback = ChatReducer.reduce(fallback, event("""{"type":"done","duration_ms":300,"input_tokens":6,"output_tokens":4,"total_tokens":10,"model":"m"}"""))
        val row = fallback.entries.filterIsInstance<AssistantEntry>().last()
        assertEquals(10L, row.metrics!!.totalTokens)
        assertEquals(6L, row.metrics!!.inputTokens)
        assertEquals("m", row.metrics!!.model)
    }

    @Test
    fun outlineTaskPreviewMapsProcessPendingToSeq() {
        val payload = history(
            """
            {"messages":[
              {"role":"user","text":"task","timestamp":1},
              {"role":"assistant","seq":42,"text":"reply","timestamp":2,"tools":[],"usage":{"inputTokens":1,"outputTokens":2,"totalTokens":3},"process":{"commands":1,"thoughts":1,"pending":true}}
            ]}
            """.trimIndent(),
        )
        val state = ChatReducer.fromHistory(payload, generation = 1)
        val assistant = state.entries.filterIsInstance<AssistantEntry>().single()
        assertEquals(listOf(42), assistant.processSeqs)
        assertTrue(assistant.processPending)
        assertEquals("+ 1 条命令，1 次思考", assistant.processSummary)
        assertNotNull(assistant.metrics)
    }

    @Test
    fun emptyChatAwaitsSessionDataUntilHistoryOrStreamReady() {
        assertTrue(ChatState(loadingHistory = true, streamStatus = "connecting").awaitingSessionData)
        assertTrue(ChatState(loadingHistory = false, streamStatus = "connecting").awaitingSessionData)
        assertTrue(ChatState(loadingHistory = false, streamStatus = "reconnecting").awaitingSessionData)
        assertFalse(ChatState(loadingHistory = false, streamStatus = "open").awaitingSessionData)
        assertFalse(ChatState(loadingHistory = false, streamStatus = "connecting", historyError = "超时").awaitingSessionData)
        val withRow = ChatReducer.fromHistory(
            history("""{"messages":[{"role":"user","seq":1,"text":"hi","timestamp":1}]}"""),
            generation = 1,
        )
        assertFalse(withRow.copy(loadingHistory = true, streamStatus = "connecting").awaitingSessionData)
    }
}

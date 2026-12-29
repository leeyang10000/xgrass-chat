package com.xgrass.chat.domain

import com.google.gson.JsonObject
import com.xgrass.chat.data.ChatEvent
import com.xgrass.chat.data.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SessionStatsTest {
    private fun event(type: String, vararg pairs: Pair<String, Any?>): ChatEvent {
        val raw = Json.obj(*pairs)
        val turn = raw.get("turn")?.takeIf { it.isJsonPrimitive }?.asInt
        return ChatEvent(type = type, turn = turn, raw = raw)
    }

    @Test
    fun contextAndDoneFoldTimingAndCompositionTokens() {
        var stats = SessionStats()
        stats = stats.start(event("turn-start", "turn" to 1))
        stats = stats.start(event("step-start", "turn" to 1))
        stats = stats.record(event(
            "context",
            "input_tokens" to 100,
            "cache_read_tokens" to 50,
            "cache_write_tokens" to 10,
            "output_tokens" to 20,
            "first_token_ms" to 120,
            "decode_ms" to 500,
            "duration_ms" to 900,
            "pressure_tokens" to 160,
            "context_window" to 1000,
            "system_tokens" to 20,
            "tools_tokens" to 30,
            "skills_tokens" to 5,
            "mcp_tokens" to 6,
            "subagent_tokens" to 7,
            "message_tokens" to 40,
        ))
        assertEquals(1, stats.turns)
        assertEquals(1, stats.steps)
        assertEquals(900L, stats.llmMs)
        assertEquals(120L, stats.ttftMs)
        assertEquals(1, stats.ttftSteps)
        assertEquals(120.0, stats.firstTokenMs!!, 0.001)
        assertEquals(16, stats.contextPercent)
        val rows = stats.contextRows()
        assertEquals(listOf("system", "tools", "skills", "mcp", "subagent", "messages"), rows.map { it.key })
        val segments = stats.contextSegments(stats.contextPercent!!)
        assertEquals(rows.map { it.key }, segments.map { it.key })
        assertEquals(stats.contextPercent!!.toFloat(), segments.sumOf { it.width.toDouble() }.toFloat(), 0.01f)
        assertTrue(segments.all { it.width > 0f })
    }

    @Test
    fun historyReadsCamelCaseAndSnakeCaseStats() {
        val camel = SessionStats.fromHistory(
            Json.parseObject("""{"turns":2,"steps":5,"llmMs":1500,"ttftMs":300,"ttftSteps":3,"systemTokens":10,"toolsTokens":20,"contextWindow":200,"pressureTokens":20}"""),
        )
        assertEquals(1500L, camel.llmMs)
        assertEquals(100.0, camel.firstTokenMs!!, 0.001)
        assertEquals(2, camel.contextRows().size)
        assertEquals(10, camel.contextPercent)

        val snake = SessionStats.fromHistory(
            Json.parseObject("""{"turns":1,"llm_ms":400,"ttft_ms":90,"ttft_steps":1,"message_tokens":8}"""),
        )
        assertEquals(400L, snake.llmMs)
        assertEquals(90.0, snake.firstTokenMs!!, 0.001)
        assertEquals("messages", snake.contextRows().single().key)
    }

    @Test
    fun missingBreakdownFallsBackToSingleFillSegment() {
        val stats = SessionStats(pressureTokens = 30, contextWindow = 100)
        val percent = stats.contextPercent!!
        assertEquals(30, percent)
        val segments = stats.contextSegments(percent)
        assertEquals(1, segments.size)
        assertEquals("fill", segments.single().key)
        assertEquals(30f, segments.single().width, 0.001f)
    }
}

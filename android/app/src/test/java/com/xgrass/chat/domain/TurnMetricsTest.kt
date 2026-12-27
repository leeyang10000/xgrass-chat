package com.xgrass.chat.domain

import com.google.gson.JsonParser
import com.xgrass.chat.data.AssistantMetrics
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TurnMetricsTest {
    private fun obj(json: String) = JsonParser.parseString(json).asJsonObject

    @Test
    fun billedInputAddsDisjointBucketsAndTotalPrefersServerValue() {
        val metrics = AssistantMetrics(
            inputTokens = 100,
            cacheReadTokens = 800,
            cacheWriteTokens = 50,
            outputTokens = 30,
            totalTokens = 1_234,
        )
        assertEquals(950L, TurnMetrics.billedInputTokens(metrics))
        assertEquals(1_234L, TurnMetrics.totalTokens(metrics))
        assertEquals(980L, TurnMetrics.totalTokens(metrics.copy(totalTokens = null)))
    }

    @Test
    fun contextNotesAccumulateTokensAndKeepFirstTtft() {
        val first = TurnMetrics.applyContext(
            null,
            live = true,
            raw = obj("""{"input_tokens":10,"cache_read_tokens":90,"cache_write_tokens":5,"output_tokens":4,"provider":"p","model":"m","first_token_ms":120,"decode_ms":300}"""),
        )!!
        val second = TurnMetrics.applyContext(
            first,
            live = true,
            raw = obj("""{"input_tokens":1,"cache_read_tokens":2,"cache_write_tokens":3,"output_tokens":6,"provider":"other","model":"other","first_token_ms":999,"decode_ms":100}"""),
        )!!
        assertEquals(11L, second.inputTokens)
        assertEquals(92L, second.cacheReadTokens)
        assertEquals(8L, second.cacheWriteTokens)
        assertEquals(10L, second.outputTokens)
        assertEquals(121L, second.totalTokens)
        assertEquals("p", second.provider)
        assertEquals("m", second.model)
        assertEquals(120L, second.firstTokenMs)
        assertEquals(400L, second.decodeMs)
    }

    @Test
    fun settledRowSkipsLateContextButAcceptsTimingOnlyRowTokens() {
        val settled = AssistantMetrics(inputTokens = 5, totalTokens = 100, firstTokenMs = 50)
        assertEquals(settled, TurnMetrics.applyContext(settled, live = false, raw = obj("""{"input_tokens":99,"output_tokens":99}""")))
        val timingOnly = AssistantMetrics(totalTokens = null, firstTokenMs = 50)
        val merged = TurnMetrics.applyContext(timingOnly, live = false, raw = obj("""{"input_tokens":5,"output_tokens":2}"""))!!
        assertEquals(5L, merged.inputTokens)
        assertEquals(2L, merged.outputTokens)
        assertEquals(7L, merged.totalTokens)
        assertEquals(50L, merged.firstTokenMs)
    }

    @Test
    fun doneFallbackDoesNotDoubleCountPerCallContext() {
        val fromContext = TurnMetrics.applyContext(
            null,
            live = true,
            raw = obj("""{"input_tokens":10,"output_tokens":5,"first_token_ms":80,"decode_ms":200}"""),
        )!!
        assertEquals(fromContext, TurnMetrics.applyDone(fromContext, obj("""{"input_tokens":10,"output_tokens":5,"duration_ms":500}""")))
        val onlyDone = TurnMetrics.applyDone(null, obj("""{"input_tokens":7,"cache_read_tokens":3,"output_tokens":2,"model":"m","duration_ms":500}"""))!!
        assertEquals(12L, TurnMetrics.totalTokens(onlyDone))
        assertEquals("m", onlyDone.model)
        // A done with no usage fields must not stamp a zero-token chip.
        assertNull(TurnMetrics.applyDone(null, obj("""{"duration_ms":500,"provider":"p"}""")))
        assertFalse(TurnMetrics.hasMetrics(onlyDone.copy(totalTokens = 0, outputTokens = 0)))
        assertTrue(TurnMetrics.hasMetrics(onlyDone))
    }

    @Test
    fun historyUsageParsesCamelCaseAndDuration() {
        val usage = obj("""{"inputTokens":12,"cacheReadTokens":88,"cacheWriteTokens":4,"outputTokens":9,"totalTokens":113,"provider":"p","model":"m","firstTokenMs":42,"decodeMs":300,"durationMs":900}""")
        val metrics = TurnMetrics.fromHistory(usage)!!
        assertEquals(12L, metrics.inputTokens)
        assertEquals(88L, metrics.cacheReadTokens)
        assertEquals(4L, metrics.cacheWriteTokens)
        assertEquals(9L, metrics.outputTokens)
        assertEquals(113L, metrics.totalTokens)
        assertEquals(42L, metrics.firstTokenMs)
        assertEquals(300L, metrics.decodeMs)
        assertEquals(900L, TurnMetrics.historyDurationMs(usage))
        val merged = TurnMetrics.addMetrics(metrics, metrics)
        assertEquals(600L, merged.decodeMs)
        assertEquals(42L, merged.firstTokenMs)
        assertEquals(226L, merged.totalTokens)
    }

    @Test
    fun mergingHistoryCountsBucketsWhenATotalIsMissing() {
        val first = AssistantMetrics(inputTokens = 25, cacheReadTokens = 12, outputTokens = 3)
        val second = AssistantMetrics(inputTokens = 1, totalTokens = 10)
        assertEquals(50L, TurnMetrics.totalTokens(TurnMetrics.addMetrics(first, second)))
        assertNull(TurnMetrics.addMetrics(null, AssistantMetrics(decodeMs = 1)).totalTokens)
    }

    @Test
    fun formattingMatchesWebMetricsRules() {
        assertEquals("1,234,567", TurnMetrics.formatExactTokens(1_234_567))
        assertEquals("517", TurnMetrics.formatCompactTokens(517))
        assertEquals("12.2K", TurnMetrics.formatCompactTokens(12_200))
        assertEquals("517K", TurnMetrics.formatCompactTokens(517_000))
        assertEquals("1.2M", TurnMetrics.formatCompactTokens(1_200_000))
        assertEquals("198 ms", TurnMetrics.formatDuration(198))
        assertEquals("1.97 s", TurnMetrics.formatDuration(1_970))
        assertEquals("100", TurnMetrics.cacheHitPercent(100, 100))
        assertEquals("50", TurnMetrics.cacheHitPercent(1, 2))
        assertEquals("0", TurnMetrics.cacheHitPercent(0, 100))
        assertNull(TurnMetrics.cacheHitPercent(0, 0))
        // 999/1000 is a partial hit, never rounded up to 100%.
        assertTrue(TurnMetrics.cacheHitPercent(999, 1000)!!.startsWith("99.9"))
        assertEquals("153", TurnMetrics.formatTokensPerSecond(152.6))
        assertEquals("3.5", TurnMetrics.formatTokensPerSecond(3.45))
        assertEquals("0", TurnMetrics.formatTokensPerSecond(0.0))
    }
}

package com.xgrass.chat.domain

import com.google.gson.JsonObject
import com.xgrass.chat.data.AssistantMetrics
import com.xgrass.chat.data.ChatEvent
import com.xgrass.chat.data.int
import com.xgrass.chat.data.intOrNull
import com.xgrass.chat.data.long
import com.xgrass.chat.data.longOrNull
import kotlin.math.roundToInt

data class ContextRow(val key: String, val tokens: Long)
data class ContextSegment(val key: String, val width: Float)

/** History's stats already cover all pages, not just the visible transcript. */
data class SessionStats(
    val turns: Int = 0,
    val steps: Int = 0,
    val metrics: AssistantMetrics = AssistantMetrics(),
    val pressureTokens: Long? = null,
    val contextWindow: Long = 0,
    val llmMs: Long = 0,
    val ttftMs: Long = 0,
    val ttftSteps: Int = 0,
    val systemTokens: Long? = null,
    val toolsTokens: Long? = null,
    val messageTokens: Long? = null,
    val skillsTokens: Long? = null,
    val mcpTokens: Long? = null,
    val subagentTokens: Long? = null,
    private val lastTurn: Int? = null,
    private val decodeTokens: Long = 0,
    private val pendingOutput: Long? = null,
    private val awaitingOutput: Boolean = false,
    private val runUsageSeen: Boolean = false,
    private val usedDoneFallback: Boolean = false,
) {
    companion object {
        private fun opt(raw: JsonObject, camel: String, snake: String): Long? =
            raw.longOrNull(camel)?.coerceAtLeast(0) ?: raw.longOrNull(snake)?.coerceAtLeast(0)

        fun fromHistory(raw: JsonObject?): SessionStats {
            if (raw == null) return SessionStats()
            val turns = raw.int("turns").coerceAtLeast(0)
            return SessionStats(
                turns = turns,
                steps = raw.int("steps").coerceAtLeast(0),
                metrics = TurnMetrics.fromHistory(raw)?.copy(totalTokens = null) ?: AssistantMetrics(),
                pressureTokens = raw.longOrNull("pressureTokens"),
                contextWindow = raw.long("contextWindow").coerceAtLeast(0),
                llmMs = raw.long("llmMs").let { if (it == 0L) raw.long("llm_ms") else it }.coerceAtLeast(0),
                ttftMs = raw.long("ttftMs").let { if (it == 0L) raw.long("ttft_ms") else it }.coerceAtLeast(0),
                ttftSteps = raw.int("ttftSteps").let { if (it == 0) raw.int("ttft_steps") else it }.coerceAtLeast(0),
                systemTokens = opt(raw, "systemTokens", "system_tokens"),
                toolsTokens = opt(raw, "toolsTokens", "tools_tokens"),
                messageTokens = opt(raw, "messageTokens", "message_tokens"),
                skillsTokens = opt(raw, "skillsTokens", "skills_tokens"),
                mcpTokens = opt(raw, "mcpTokens", "mcp_tokens"),
                subagentTokens = opt(raw, "subagentTokens", "subagent_tokens"),
                lastTurn = raw.intOrNull("lastTurn") ?: turns.takeIf { it > 0 },
                decodeTokens = raw.long("decodeTokens").coerceAtLeast(0),
                pendingOutput = raw.longOrNull("lastOutputTokens"),
            )
        }
    }

    val contextPercent: Int?
        get() = if (pressureTokens == null || contextWindow <= 0) null
        else (pressureTokens.toDouble() / contextWindow * 100).roundToInt().coerceIn(0, 100)

    val tokensPerSecond: Double?
        get() = metrics.decodeMs?.takeIf { it > 0 && decodeTokens > 0 }?.let { decodeTokens * 1000.0 / it }

    /** Average first-token latency across the steps that reported it. */
    val firstTokenMs: Double?
        get() = if (ttftSteps <= 0) null else ttftMs.toDouble() / ttftSteps

    val hasData: Boolean get() = steps > 0 || TurnMetrics.hasTokenTotal(metrics) || contextPercent != null

    fun contextRows(): List<ContextRow> = listOf(
        ContextRow("system", systemTokens ?: 0),
        ContextRow("tools", toolsTokens ?: 0),
        ContextRow("skills", skillsTokens ?: 0),
        ContextRow("mcp", mcpTokens ?: 0),
        ContextRow("subagent", subagentTokens ?: 0),
        ContextRow("messages", messageTokens ?: 0),
    ).filter { it.tokens > 0 }

    fun contextSegments(occupancy: Int): List<ContextSegment> {
        if (occupancy <= 0) return emptyList()
        val rows = contextRows()
        val total = rows.sumOf { it.tokens }
        if (total <= 0) return listOf(ContextSegment("fill", occupancy.toFloat()))
        return rows.map { ContextSegment(it.key, occupancy * it.tokens.toFloat() / total.toFloat()) }
    }

    fun start(event: ChatEvent): SessionStats {
        val newTurn = event.turn != null && event.turn != lastTurn
        val newRun = event.type == "turn-start" || newTurn
        return copy(
            turns = if (newTurn) turns + 1 else turns,
            steps = if (event.type == "step-start") steps + 1 else steps,
            lastTurn = event.turn ?: lastTurn,
            runUsageSeen = !newRun && runUsageSeen,
            usedDoneFallback = !newRun && usedDoneFallback,
            pendingOutput = if (newRun) null else pendingOutput,
            awaitingOutput = !newRun && awaitingOutput,
        )
    }

    fun record(event: ChatEvent): SessionStats {
        val raw = event.raw
        val done = event.type == "done"
        val input = raw.longOrNull("input_tokens")
        val read = raw.longOrNull("cache_read_tokens")
        val write = raw.longOrNull("cache_write_tokens")
        val output = raw.longOrNull("output_tokens")?.coerceAtLeast(0)
        val hasUsage = input != null || read != null || write != null || output != null || raw.longOrNull("total_tokens") != null
        // done repeats the run totals, but still carries a fresh occupancy sample.
        val include = hasUsage && !usedDoneFallback && !(done && runUsageSeen)
        val sample = if (include) AssistantMetrics(
            inputTokens = (input ?: 0L).coerceAtLeast(0),
            cacheReadTokens = (read ?: 0L).coerceAtLeast(0),
            cacheWriteTokens = (write ?: 0L).coerceAtLeast(0),
            outputTokens = output ?: 0L,
        ) else null
        val pending = if (include && output != null) output else pendingOutput
        val includeTime = if (done) (metrics.decodeMs ?: 0L) == 0L else !usedDoneFallback || pending != null
        val ms = if (includeTime) raw.longOrNull("decode_ms")?.coerceAtLeast(0) else null
        // Output and decode time can arrive in separate context events, in either order.
        val timed = awaitingOutput || ms != null
        val totals = if (sample == null) metrics else TurnMetrics.addMetrics(metrics, sample).copy(totalTokens = null)
        val firstToken = if (includeTime) raw.longOrNull("first_token_ms")?.coerceAtLeast(0) ?: raw.longOrNull("firstTokenMs")?.coerceAtLeast(0) else null
        val duration = if (includeTime) raw.longOrNull("duration_ms")?.coerceAtLeast(0) ?: raw.longOrNull("durationMs")?.coerceAtLeast(0) else null
        fun context(name: String): Long? =
            raw.longOrNull("${name}_tokens")?.coerceAtLeast(0) ?: raw.longOrNull("${name}Tokens")?.coerceAtLeast(0)
        return copy(
            metrics = if (ms == null) totals else totals.copy(decodeMs = (totals.decodeMs ?: 0L) + ms),
            pressureTokens = raw.longOrNull("pressure_tokens")?.coerceAtLeast(0)
                ?: sample?.let(TurnMetrics::billedInputTokens) ?: pressureTokens,
            contextWindow = raw.longOrNull("context_window")?.coerceAtLeast(0) ?: contextWindow,
            decodeTokens = if (timed && pending != null) decodeTokens + pending else decodeTokens,
            pendingOutput = if (timed) null else pending,
            awaitingOutput = timed && pending == null,
            runUsageSeen = runUsageSeen || include,
            usedDoneFallback = usedDoneFallback || (include && done),
            ttftMs = if (firstToken != null) ttftMs + firstToken else ttftMs,
            ttftSteps = if (firstToken != null) ttftSteps + 1 else ttftSteps,
            llmMs = if (duration != null) llmMs + duration else llmMs,
            systemTokens = context("system") ?: systemTokens,
            toolsTokens = context("tools") ?: toolsTokens,
            messageTokens = context("message") ?: messageTokens,
            skillsTokens = context("skills") ?: skillsTokens,
            mcpTokens = context("mcp") ?: mcpTokens,
            subagentTokens = context("subagent") ?: subagentTokens,
        )
    }
}

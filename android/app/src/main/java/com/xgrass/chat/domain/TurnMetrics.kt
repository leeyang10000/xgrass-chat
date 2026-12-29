package com.xgrass.chat.domain

import com.google.gson.JsonObject
import com.xgrass.chat.data.AssistantMetrics
import java.util.Locale
import kotlin.math.ceil
import kotlin.math.floor

/**
 * Per-turn usage math mirroring `ui/src/metrics.ts`:
 * `input_tokens` is already the uncached remainder; billed input is
 * uncached + cache read + cache write. `context` notes accumulate over every
 * LLM call in the turn, while `done` is only a fallback when no per-call note
 * produced a token total.
 */
object TurnMetrics {
    private fun nonNegative(value: Long?): Long = (value ?: 0L).coerceAtLeast(0L)

    fun billedInputTokens(metrics: AssistantMetrics): Long =
        nonNegative(metrics.inputTokens) + nonNegative(metrics.cacheReadTokens) + nonNegative(metrics.cacheWriteTokens)

    fun totalTokens(metrics: AssistantMetrics): Long =
        metrics.totalTokens?.let(::nonNegative) ?: (billedInputTokens(metrics) + nonNegative(metrics.outputTokens))

    fun hasTokenTotal(metrics: AssistantMetrics?): Boolean = metrics != null && totalTokens(metrics) > 0

    private fun number(raw: JsonObject, vararg names: String): Long? {
        for (name in names) {
            val value = raw.get(name) ?: continue
            if (value.isJsonNull || !value.isJsonPrimitive) continue
            val parsed = runCatching { value.asLong }.getOrNull()
            if (parsed != null) return parsed
            val asDouble = runCatching { value.asDouble }.getOrNull()
            if (asDouble != null && asDouble.isFinite()) return Math.round(asDouble)
        }
        return null
    }

    private fun string(raw: JsonObject, vararg names: String): String? {
        for (name in names) {
            val value = raw.get(name) ?: continue
            if (value.isJsonNull || !value.isJsonPrimitive) continue
            val text = runCatching { value.asString }.getOrNull()
            if (!text.isNullOrBlank()) return text
        }
        return null
    }

    fun hasContextUsage(raw: JsonObject): Boolean =
        number(raw, "input_tokens", "inputTokens") != null ||
            number(raw, "cache_read_tokens", "cacheReadTokens") != null ||
            number(raw, "cache_write_tokens", "cacheWriteTokens") != null ||
            number(raw, "total_tokens", "totalTokens") != null ||
            number(raw, "output_tokens", "outputTokens") != null ||
            number(raw, "first_token_ms", "firstTokenMs") != null ||
            number(raw, "decode_ms", "decodeMs") != null

    private fun eventTotal(raw: JsonObject): Long {
        val total = number(raw, "total_tokens", "totalTokens")
        if (total != null) return nonNegative(total)
        return nonNegative(number(raw, "input_tokens", "inputTokens")) +
            nonNegative(number(raw, "cache_read_tokens", "cacheReadTokens")) +
            nonNegative(number(raw, "cache_write_tokens", "cacheWriteTokens")) +
            nonNegative(number(raw, "output_tokens", "outputTokens"))
    }

    /** Fold one `context` usage note into a turn's metrics. */
    fun addUsage(current: AssistantMetrics?, raw: JsonObject): AssistantMetrics {
        val base = current ?: AssistantMetrics()
        val decode = base.decodeMs
        val eventDecode = number(raw, "decode_ms", "decodeMs")
        val next = AssistantMetrics(
            inputTokens = nonNegative(base.inputTokens) + nonNegative(number(raw, "input_tokens", "inputTokens")),
            outputTokens = nonNegative(base.outputTokens) + nonNegative(number(raw, "output_tokens", "outputTokens")),
            cacheReadTokens = nonNegative(base.cacheReadTokens) + nonNegative(number(raw, "cache_read_tokens", "cacheReadTokens")),
            cacheWriteTokens = nonNegative(base.cacheWriteTokens) + nonNegative(number(raw, "cache_write_tokens", "cacheWriteTokens")),
            totalTokens = (if (current != null) totalTokens(base) else 0L) + eventTotal(raw),
            provider = base.provider ?: string(raw, "provider"),
            model = base.model ?: string(raw, "model"),
            firstTokenMs = base.firstTokenMs ?: number(raw, "first_token_ms", "firstTokenMs")?.let(::nonNegative),
            decodeMs = when {
                decode != null && eventDecode != null -> decode + nonNegative(eventDecode)
                decode != null -> decode
                eventDecode != null -> nonNegative(eventDecode)
                else -> null
            },
        )
        return next
    }

    /**
     * `context` always accumulates on a live turn; a settled row that already
     * has a token total skips so a late note cannot double-count.
     */
    fun applyContext(current: AssistantMetrics?, live: Boolean, raw: JsonObject): AssistantMetrics? {
        if (!live && hasTokenTotal(current)) return current
        if (!hasContextUsage(raw) && string(raw, "provider", "model") == null) {
            return current
        }
        return addUsage(current, raw)
    }

    /**
     * `done` is the run-level fallback: a row that already has a token total
     * skips it. A `done` with no usage fields leaves notes untouched.
     */
    fun applyDone(current: AssistantMetrics?, raw: JsonObject): AssistantMetrics? {
        if (hasTokenTotal(current)) return current
        if (!hasContextUsage(raw) && current == null) return current
        if (!hasContextUsage(raw)) {
            // Provider/model may still be copied onto existing timing metrics.
            val provider = current?.provider ?: string(raw, "provider")
            val model = current?.model ?: string(raw, "model")
            if (provider == current?.provider && model == current?.model) return current
            return current?.copy(provider = provider, model = model)
        }
        return addUsage(current, raw)
    }

    /** Parse a history `usage` object (camelCase) into metrics. */
    fun fromHistory(raw: JsonObject?): AssistantMetrics? {
        if (raw == null) return null
        return AssistantMetrics(
            inputTokens = nonNegative(number(raw, "inputTokens", "input_tokens")),
            outputTokens = nonNegative(number(raw, "outputTokens", "output_tokens")),
            cacheReadTokens = nonNegative(number(raw, "cacheReadTokens", "cache_read_tokens")),
            cacheWriteTokens = nonNegative(number(raw, "cacheWriteTokens", "cache_write_tokens")),
            totalTokens = number(raw, "totalTokens", "total_tokens")?.let(::nonNegative),
            provider = string(raw, "provider"),
            model = string(raw, "model"),
            firstTokenMs = number(raw, "firstTokenMs", "first_token_ms")?.let(::nonNegative),
            decodeMs = number(raw, "decodeMs", "decode_ms")?.let(::nonNegative),
        )
    }

    fun historyDurationMs(raw: JsonObject?): Long? =
        raw?.let { number(it, "durationMs", "duration_ms")?.let(::nonNegative) }

    /** Merge a later history row into the preceding assistant row of the same turn. */
    fun addMetrics(first: AssistantMetrics?, second: AssistantMetrics): AssistantMetrics {
        val decode = if (first?.decodeMs != null || second.decodeMs != null) {
            (first?.decodeMs ?: 0L) + (second.decodeMs ?: 0L)
        } else null
        return AssistantMetrics(
            inputTokens = (first?.inputTokens ?: 0L) + second.inputTokens,
            outputTokens = (first?.outputTokens ?: 0L) + second.outputTokens,
            cacheReadTokens = (first?.cacheReadTokens ?: 0L) + second.cacheReadTokens,
            cacheWriteTokens = (first?.cacheWriteTokens ?: 0L) + second.cacheWriteTokens,
            totalTokens = ((first?.let(::totalTokens) ?: 0L) + totalTokens(second)).takeIf { it > 0 },
            provider = first?.provider ?: second.provider,
            model = first?.model ?: second.model,
            firstTokenMs = first?.firstTokenMs ?: second.firstTokenMs,
            decodeMs = decode,
        )
    }

    fun hasMetrics(metrics: AssistantMetrics?): Boolean {
        if (metrics == null) return false
        return totalTokens(metrics) > 0 || nonNegative(metrics.outputTokens) > 0 ||
            metrics.firstTokenMs != null || metrics.decodeMs != null
    }

    fun formatExactTokens(value: Long): String {
        val count = nonNegative(value)
        val text = count.toString()
        val out = StringBuilder()
        for ((index, ch) in text.withIndex()) {
            if (index > 0 && (text.length - index) % 3 == 0) out.append(',')
            out.append(ch)
        }
        return out.toString()
    }

    fun formatCompactTokens(value: Long): String {
        val count = nonNegative(value)
        fun scaled(candidate: Double): String {
            val rounded = if (candidate >= 100) Math.round(candidate).toDouble() else Math.round(candidate * 10) / 10.0
            return if (rounded == Math.floor(rounded)) rounded.toLong().toString() else rounded.toString()
        }
        return when {
            count < 1_000 -> count.toString()
            count < 1_000_000 -> scaled(count / 1_000.0) + "K"
            else -> scaled(count / 1_000_000.0) + "M"
        }
    }

    fun formatDuration(milliseconds: Long): String {
        val rounded = nonNegative(milliseconds)
        if (rounded < 1000) return "$rounded ms"
        return String.format(Locale.US, "%.2f s", rounded / 1000.0)
    }

    /** Wall-clock time converted into compact d / h / m / s units. */
    fun formatWallDuration(milliseconds: Long): String {
        val rounded = nonNegative(milliseconds)
        if (rounded < 1000) return "${rounded}ms"
        var remaining = Math.round(rounded / 1000.0)
        val days = remaining / 86_400; remaining %= 86_400
        val hours = remaining / 3_600; remaining %= 3_600
        val minutes = remaining / 60
        val seconds = remaining % 60
        val parts = ArrayList<String>()
        if (days > 0) parts.add("${days}d")
        if (hours > 0) parts.add("${hours}h")
        if (minutes > 0) parts.add("${minutes}m")
        if (seconds > 0 || parts.isEmpty()) parts.add("${seconds}s")
        return parts.joinToString(" ")
    }

    /**
     * Cache-read share without rounding a partial hit to 100%, mirroring
     * `formatCacheHitPercent(cacheRead, prompt, 0)`.
     */
    fun cacheHitPercent(cacheReadTokens: Long, promptTokens: Long): String? {
        val cacheRead = nonNegative(cacheReadTokens)
        val prompt = nonNegative(promptTokens)
        if (prompt == 0L) return null
        val missed = prompt - cacheRead
        if (missed == 0L) return "100"
        var lower = 0L
        var upper = 100L
        val doubledScale = 200L
        val quotient = prompt / doubledScale
        val remainder = prompt % doubledScale
        while (lower < upper) {
            val candidate = (lower + upper + 1) / 2
            val factor = candidate * 2 - 1
            val threshold = factor * quotient + ceil(factor * remainder.toDouble() / doubledScale).toLong()
            if (cacheRead >= threshold) lower = candidate else upper = candidate - 1
        }
        if (lower < 100) return lower.toString()
        var distinguishingPlaces = 1
        var scaledDoubleGap = missed * 200
        val denominatorTens = prompt / 10
        while (scaledDoubleGap <= denominatorTens) {
            scaledDoubleGap *= 10
            distinguishingPlaces += 1
        }
        val denominatorOnes = prompt % 10
        var roundedLoss = 5L
        for (loss in 1L until 5L) {
            val factor = loss * 2 + 1
            val threshold = factor * denominatorTens + floor((factor * denominatorOnes) / 10.0).toLong()
            if (scaledDoubleGap <= threshold) {
                roundedLoss = loss
                break
            }
        }
        return "99." + "9".repeat(distinguishingPlaces - 1) + (10 - roundedLoss)
    }

    fun formatTokensPerSecond(tokensPerSecond: Double): String {
        if (!tokensPerSecond.isFinite() || tokensPerSecond <= 0.0) return "0"
        return if (tokensPerSecond >= 10) {
            Math.round(tokensPerSecond).toString()
        } else {
            val rounded = Math.round(tokensPerSecond * 10) / 10.0
            if (rounded == Math.floor(rounded)) rounded.toLong().toString() else rounded.toString()
        }
    }
}

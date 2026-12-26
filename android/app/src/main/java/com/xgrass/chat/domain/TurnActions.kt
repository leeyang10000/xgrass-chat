package com.xgrass.chat.domain

import com.xgrass.chat.data.AssistantMetrics

/**
 * Per-turn trailing metadata derived purely in the presentation layer.
 * The reducer/domain entries stay untouched; this only decides where the
 * single reply action row (copy/share/select) and footnote belong.
 */
data class TurnFooterTarget(
    val entryId: String,
    /** Exact assistant text used by copy/share/select (original newlines + Markdown). */
    val text: String,
    /** Only > 0 is displayed; never estimated from text. */
    val durationMs: Long,
    /** Count of real tool steps (background `job` pseudo-tools excluded). */
    val toolSteps: Int,
    /** Whether there is a process block (thinking or tools) worth toggling. */
    val hasProcess: Boolean,
    /** Per-turn usage (history `usage`, live `context`, `done` fallback). */
    val metrics: AssistantMetrics? = null,
    /** Stable key of the assistant entry that owns the turn. */
    val stopReason: String = "stop",
    val error: String? = null,
)

/**
 * Derive one footer target per turn, keyed by the assistant entry that owns
 * the actions.
 *
 * Rules:
 * - A user message starts a new turn (also reminder/compaction/history edges
 *   break turns so later report/reminder cards never steal the body).
 * - The target is the last assistant entry of that turn with non-blank text
 *   and no separate task-report payload. Pure cards, pure tools, pure errors
 *   and task report entries never become targets.
 * - A turn that still contains a live assistant entry (streaming) shows no
 *   actions; completed historical turns keep theirs.
 * - Exactly one target per turn: no duplicate rows across splits, merges,
 *   pagination boundaries or appended event cards.
 */
fun deriveTurnFooters(entries: List<ChatEntry>): Map<String, TurnFooterTarget> {
    val targets = LinkedHashMap<String, TurnFooterTarget>()
    val turn = ArrayList<AssistantEntry>()

    fun flush() {
        if (turn.isEmpty()) return
        val generating = turn.any { it.live }
        if (!generating) {
            val candidate = turn.lastOrNull { entry ->
                entry.text.isNotBlank() && entry.taskReports.isEmpty()
            }
            if (candidate != null) {
                targets[candidate.id] = TurnFooterTarget(
                    entryId = candidate.id,
                    text = candidate.text,
                    durationMs = candidate.durationMs.coerceAtLeast(0L),
                    toolSteps = candidate.tools.count { it.name.isNotBlank() && it.name != "job" },
                    hasProcess = candidate.thinking.isNotBlank() || candidate.tools.isNotEmpty() ||
                        candidate.processSeqs.isNotEmpty(),
                    metrics = candidate.metrics,
                    stopReason = candidate.stopReason,
                    error = candidate.error,
                )
            }
        }
        turn.clear()
    }

    for (entry in entries) {
        when (entry) {
            is AssistantEntry -> turn.add(entry)
            is UserEntry, is ReminderEntry, is CompactEntry -> {
                flush()
                when (entry) {
                    is UserEntry, is ReminderEntry -> turn.clear()
                    else -> Unit
                }
            }
            is JobEntry -> Unit
        }
    }
    flush()
    return targets
}

/** Format a measured duration without estimation. */
fun formatTurnDuration(ms: Long, locale: String = "zh"): String {
    if (ms <= 0) return ""
    val en = locale == "en"
    if (ms < 1000) return if (en) "${ms}ms" else "${ms} 毫秒"
    if (ms < 60_000) {
        val seconds = ms / 1000.0
        val text = if (seconds >= 10) "%.0f".format(seconds) else "%.1f".format(seconds).trimEnd('0').trimEnd('.')
        return if (en) "${text}s" else "${text} 秒"
    }
    val totalSeconds = (ms / 1000.0).toLong()
    val minutes = totalSeconds / 60
    val seconds = totalSeconds % 60
    return if (en) "${minutes}m ${seconds}s" else "${minutes} 分 ${seconds} 秒"
}

/** Compose the real footnote label from available measured data only. */
fun turnFootnoteLabel(durationMs: Long, toolSteps: Int, locale: String = "zh"): String {
    val parts = ArrayList<String>(2)
    if (durationMs > 0) parts.add(formatTurnDuration(durationMs, locale))
    if (toolSteps > 0) parts.add(if (locale == "en") "$toolSteps steps" else "$toolSteps 步")
    return parts.joinToString(" · ")
}

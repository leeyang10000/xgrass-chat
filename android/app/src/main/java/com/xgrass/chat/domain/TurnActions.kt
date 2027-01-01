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
    val stopReason: String = "stop",
    val error: String? = null,
    val timestamp: Long = 0L,
)

internal fun AssistantEntry.copyText(): String = buildList {
    if (text.isNotBlank()) add(stripCitationsForCopy(text))
    for (report in taskReports) {
        report.title?.trim()?.takeIf { it.isNotEmpty() }?.let { add(stripCitationsForCopy(it)) }
        report.summary.trim().takeIf { it.isNotEmpty() && it != text.trim() }?.let { add(stripCitationsForCopy(it)) }
    }
    workerSummary?.let { worker ->
        worker.title?.trim()?.takeIf { it.isNotEmpty() }?.let { add(stripCitationsForCopy(it)) }
        worker.summary.trim().takeIf { it.isNotEmpty() }?.let { add(stripCitationsForCopy(it)) }
    }
}.joinToString("\n\n")

/** A settled body takes priority over a trailing report. A live sibling never owns the footer. */
fun deriveTurnFooters(entries: List<ChatEntry>): Map<String, TurnFooterTarget> {
    val targets = LinkedHashMap<String, TurnFooterTarget>()
    val turn = ArrayList<AssistantEntry>()

    fun flush() {
        if (turn.isEmpty()) return
        val candidate = turn.lastOrNull { !it.live && it.text.isNotBlank() && it.taskReports.isEmpty() }
            ?: turn.lastOrNull { !it.live && it.copyText().isNotBlank() }
        if (candidate != null) {
            targets[candidate.id] = TurnFooterTarget(
                entryId = candidate.id,
                text = candidate.copyText(),
                durationMs = candidate.durationMs.coerceAtLeast(0L),
                toolSteps = candidate.tools.count { it.name.isNotBlank() && it.name != "job" },
                hasProcess = candidate.thinking.isNotBlank() || candidate.tools.isNotEmpty() || candidate.processSeqs.isNotEmpty(),
                metrics = candidate.metrics,
                stopReason = candidate.stopReason,
                error = candidate.error,
                timestamp = candidate.timestamp,
            )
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

/** Index of the last user prompt, or -1 when the transcript has no user row. */
fun lastUserEntryIndex(entries: List<ChatEntry>): Int = entries.indexOfLast { it is UserEntry }

/**
 * First row of the latest conversation round: the last user prompt, or the
 * first row after a trailing compact/reminder separator. Matches Tauri
 * `transcriptRoundMarkers` so “back to bottom” waits until that round is gone.
 */
fun lastTurnStartIndex(entries: List<ChatEntry>): Int {
    if (entries.isEmpty()) return 0
    for (i in entries.indices.reversed()) {
        when (entries[i]) {
            is UserEntry -> return i
            is ReminderEntry, is CompactEntry ->
                return if (i == entries.lastIndex) i else (i + 1).coerceAtMost(entries.lastIndex)
            else -> Unit
        }
    }
    return 0
}

data class TimelineItemBounds(val index: Int, val offset: Int, val size: Int)

/** True when no laid-out row of the last round intersects the viewport. */
fun lastTurnHidden(
    turnStart: Int,
    lastIndex: Int,
    viewportStart: Int,
    viewportEnd: Int,
    visible: List<TimelineItemBounds>,
): Boolean {
    if (lastIndex < 0) return false
    return visible.none { item ->
        item.index in turnStart..lastIndex &&
            item.offset < viewportEnd &&
            item.offset + item.size > viewportStart
    }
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

data class TurnJumpItem(val id: String, val index: Int, val preview: String)

/** User turns as a pick list, replacing desktop TurnRail hover. */
fun turnJumpItems(entries: List<ChatEntry>): List<TurnJumpItem> {
    val out = ArrayList<TurnJumpItem>()
    var n = 0
    for (entry in entries) {
        val user = entry as? UserEntry ?: continue
        n += 1
        val trimmed = user.text.trim()
        val preview = when {
            trimmed.isNotEmpty() -> trimmed.take(80)
            user.attachments.isNotEmpty() -> "（附件）"
            else -> ""
        }
        out.add(TurnJumpItem(user.id, n, preview))
    }
    return out
}

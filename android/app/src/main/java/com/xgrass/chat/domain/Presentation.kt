package com.xgrass.chat.domain

/**
 * Work-details presentation derived from General settings.
 * Capability table matches Tauri `ui/src/lib/presentation.ts`.
 */
data class PresentationPolicy(
    val mode: String,
    val collapseTiming: String,
    val foldedReplies: String,
    val foldCompletedTurns: Boolean,
    val liveProcessDetail: Boolean,
    val settledReasoningPreview: Boolean,
    val programCallsOpen: Boolean,
) {
    val foldNonFinalReplies: Boolean get() = foldedReplies == FOLDED_REPLIES_FINAL
}

private val MODE_POLICIES = mapOf(
    "compact" to Triple(true, false, false),
    "standard" to Triple(true, true, true),
    "detailed" to Triple(true, true, true),
    "verbose" to Triple(false, false, true),
)

const val TRANSCRIPT_VIEW_COMPACT = "compact"
const val TRANSCRIPT_VIEW_STANDARD = "standard"
const val TRANSCRIPT_VIEW_DETAILED = "detailed"
const val TRANSCRIPT_VIEW_VERBOSE = "verbose"
const val COLLAPSE_TIMING_COMPLETION = "completion"
const val COLLAPSE_TIMING_NEXT_INPUT = "next-input"
const val FOLDED_REPLIES_ALL = "all"
const val FOLDED_REPLIES_FINAL = "final"

const val DEFAULT_TRANSCRIPT_VIEW = TRANSCRIPT_VIEW_COMPACT
const val DEFAULT_COLLAPSE_TIMING = COLLAPSE_TIMING_COMPLETION
const val DEFAULT_FOLDED_REPLIES = FOLDED_REPLIES_FINAL

fun normalizeTranscriptView(value: String?): String = when (value) {
    "compact", "standard", "detailed", "verbose" -> value
    "normal", "expanded" -> TRANSCRIPT_VIEW_DETAILED
    else -> DEFAULT_TRANSCRIPT_VIEW
}

fun normalizeCollapseTiming(value: String?): String =
    if (value == COLLAPSE_TIMING_NEXT_INPUT) COLLAPSE_TIMING_NEXT_INPUT else DEFAULT_COLLAPSE_TIMING

fun normalizeFoldedReplies(value: String?): String = when (value) {
    FOLDED_REPLIES_ALL, FOLDED_REPLIES_FINAL -> value
    else -> DEFAULT_FOLDED_REPLIES
}

fun presentationPolicyFor(
    mode: String = DEFAULT_TRANSCRIPT_VIEW,
    collapseTiming: String = DEFAULT_COLLAPSE_TIMING,
    foldedReplies: String = DEFAULT_FOLDED_REPLIES,
): PresentationPolicy {
    val normalizedMode = normalizeTranscriptView(mode)
    val (fold, liveDetail, settledPreview) = MODE_POLICIES[normalizedMode]
        ?: MODE_POLICIES.getValue(DEFAULT_TRANSCRIPT_VIEW)
    return PresentationPolicy(
        mode = normalizedMode,
        collapseTiming = normalizeCollapseTiming(collapseTiming),
        foldedReplies = normalizeFoldedReplies(foldedReplies),
        foldCompletedTurns = fold,
        liveProcessDetail = liveDetail && normalizedMode != TRANSCRIPT_VIEW_VERBOSE,
        settledReasoningPreview = settledPreview,
        programCallsOpen = normalizedMode == TRANSCRIPT_VIEW_VERBOSE,
    )
}

/**
 * History marks an open turn as `interrupted` so a dead reload looks paused.
 * A still-running task then hydrates that row as live; the paused label must
 * not follow it.
 */
fun reopenLiveAssistant(entry: AssistantEntry): AssistantEntry {
    if (entry.live && !entry.finalized && entry.stopReason != "interrupted" && entry.stopReason != "aborted") {
        return entry
    }
    return entry.copy(live = true, finalized = false, stopReason = "stop")
}

/** Native live turns keep the process body open so thinking can stream. */
fun defaultProcessExpanded(policy: PresentationPolicy, live: Boolean, isLatest: Boolean): Boolean {
    if (!policy.foldCompletedTurns) return true
    if (live) return true
    return policy.collapseTiming == COLLAPSE_TIMING_NEXT_INPUT && isLatest
}

fun replyPartsOf(text: String, existing: List<String> = emptyList()): List<String> {
    if (existing.isNotEmpty()) return existing
    return listOfNotNull(text.takeIf { it.isNotBlank() })
}

fun mergeReplyParts(prev: AssistantEntry, incoming: AssistantEntry): List<String> =
    replyPartsOf(prev.text, prev.replyParts) + replyPartsOf(incoming.text, incoming.replyParts)

/**
 * Hide earlier assistant replies; they stay inside the process rows.
 * [processExpanded] is kept so callers match the previous API; expansion no
 * longer unhides process-owned commentary.
 */
fun visibleReplyText(
    entry: AssistantEntry,
    policy: PresentationPolicy,
    @Suppress("UNUSED_PARAMETER") processExpanded: Boolean,
): String {
    if (!policy.foldNonFinalReplies) return entry.text
    val running = entry.live && (entry.thinkingRunning || entry.tools.any { it.running })
    if (running) return ""
    val parts = entry.replyParts.filter { it.isNotBlank() }
    return if (parts.size > 1) parts.last() else entry.text
}

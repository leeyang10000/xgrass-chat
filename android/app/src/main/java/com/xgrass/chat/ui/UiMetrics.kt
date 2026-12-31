package com.xgrass.chat.ui

import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** Shared mobile dimensions in dp; Android touch targets remain at least 48dp. */
object UiSpace {
    val xxs: Dp = 2.dp
    val xs: Dp = 4.dp
    val sm: Dp = 6.dp
    val md: Dp = 8.dp
    val lg: Dp = 12.dp
    val xl: Dp = 16.dp
    val xxl: Dp = 20.dp
    val xxxl: Dp = 24.dp
    val huge: Dp = 32.dp

    /** Page gutter (16). */
    val gutter: Dp = 16.dp

    /** Floating chrome / composer / drawer inset (12). */
    val floatInset: Dp = 12.dp

    /** Same-turn gap between process rows and the answer (8). */
    val inTurn: Dp = 8.dp

    val betweenTurns: Dp = 32.dp

    /** Card inner padding (14–16). */
    val cardPadding: Dp = 14.dp
    val cardPaddingWide: Dp = 16.dp

    /** Maximum reading column width in dp (720). */
    const val readingWidth: Float = 720f
}

object UiRadius {
    /** Inline code / badges (4). */
    val xs: Dp = 4.dp

    /** Tags, small buttons, inputs (6). */
    val sm: Dp = 6.dp

    /** Cards, forms, code blocks, buttons (8). */
    val md: Dp = 8.dp

    /** Lists, tabs, setting rows (10). */
    val lg: Dp = 10.dp

    /** Sheet/dialog cards (14). */
    val xl: Dp = 14.dp

    /** Setting groups (12). */
    val group: Dp = 12.dp

    /** User bubbles and approval cards (12). */
    val bubble: Dp = 12.dp

    /** Composer card (16). */
    val composer: Dp = 16.dp

    val pill: Dp = 999.dp

    /** Hairline border width used across glass-like surfaces. */
    val hairline: Dp = 0.5.dp
}

object UiMetrics {
    /** Chat header bar under the status bar. */
    const val headerHeight: Float = 56f
    const val headerKey: Float = 44f
    const val headerKeyVisual: Float = 44f
    const val headerIcon: Float = 22f
    /** Left drawer. */
    const val drawerWidth: Float = 320f
    const val drawerMinResidual: Float = 56f
    /** Chat stays full size while the drawer is open; only translation + radius. */
    const val drawerCardScale: Float = 1f
    const val drawerCardRadius: Float = 16f

    /** Chat timeline. */
    const val readingMaxWidth: Float = 720f
    const val readingGutter: Float = 16f
    const val readingVerticalPadding: Float = 8f
    /** Bottom inset so the last transcript row sits above the composer fade. */
    const val transcriptBottomFade: Float = 16f
    const val userBubbleMaxFraction: Float = 0.70f
    const val processLead: Float = 24f
    const val processGap: Float = 8f
    const val processIndent: Float = 32f
    const val processMinHeight: Float = 32f
    const val processDetailMaxHeight: Float = 280f
    const val actionButtonVisual: Float = 36f
    const val actionIcon: Float = 20f
    const val actionBleed: Float = 8f
    const val footnoteMinHeight: Float = 36f

    /** Composer. */
    const val composerMaxWidth: Float = 696f
    const val composerInset: Float = readingGutter
    const val composerRadius: Float = 16f
    const val composerMultilineRadius: Float = 16f
    const val composerInnerPadding: Float = 6f
    const val composerLeadingInset: Float = 6f
    const val composerNoLeadingInset: Float = 18f
    const val composerInputMinHeight: Float = 48f
    const val composerKey: Float = 34f
    /** Doubao-like chat body: 16sp / 24px line, system UI face, no extra tracking. */
    const val chatTextSize: Float = 16f
    const val chatLineRatio: Float = 1.5f
    const val composerAttachmentHeight: Float = 64f
    const val composerMaxLinesMin: Int = 2
    const val composerMaxLinesMax: Int = 6
    const val composerMaxHeightFraction: Float = 0.4f
    const val composerAttachmentMaxWidth: Float = 220f
    /** Doubao-like floating pill: large soft halo, not a tight Material blob. */
    const val composerShadow: Float = 22f
    const val composerShadowY: Float = 6f
    const val composerShadowAlphaLight: Float = 0.22f
    const val composerShadowAlphaDark: Float = 0.42f
    const val composerPadTop: Float = 12f
    const val composerPadBottom: Float = 20f
    /** Surface alpha over the floating composer so transcript rows show through. */
    const val composerFillOpacity: Float = 0.72f
    const val composerDockOpacity: Float = 0.28f

    fun transcriptReserve(overlayHeightDp: Float): Float =
        maxOf(transcriptBottomFade, overlayHeightDp)

    fun jumpToBottomLift(overlayHeightDp: Float): Float =
        maxOf(transcriptBottomFade, overlayHeightDp - composerPadTop + 8f)

    fun composerShadowAlpha(dark: Boolean): Float =
        if (dark) composerShadowAlphaDark else composerShadowAlphaLight

    /** Settings. */
    const val settingsInset: Float = 16f
    const val settingsGroupGap: Float = 24f
    const val settingsGroupTitleInset: Float = 8f
    const val settingsGroupTitleBottom: Float = 8f
    const val settingsIcon: Float = 32f
    const val settingsIconGlyph: Float = 18f
    const val settingsLineGlyph: Float = 20f
    const val settingsIconGap: Float = 12f
    const val settingsRowMinHeight: Float = 52f
    const val settingsRowTwoLine: Float = 64f
    const val settingsTitleSize: Float = 15f
    const val settingsTitleLine: Float = 1.4f

    /** Touch target (never compressed below this). */
    const val touchTarget: Float = 48f

    // ---------------------------------------------------------------- pure helpers

    /** Inner content width of the reading column for a given viewport width. */
    fun readingContentWidth(viewportWidth: Float): Float {
        if (viewportWidth <= 0f) return 0f
        return minOf(readingMaxWidth, (viewportWidth - readingGutter * 2f).coerceAtLeast(0f))
    }

    /** Drawer width: min(320 + left safe area, window width - 56). */
    fun drawerWidth(windowWidth: Float, leftInset: Float = 0f): Float {
        if (windowWidth <= 0f) return 0f
        val desired = drawerWidth + leftInset.coerceAtLeast(0f)
        return minOf(desired, (windowWidth - drawerMinResidual).coerceAtLeast(0f))
    }

    const val drawerSettleVelocity: Float = 700f

    /** Interactive drawer progress 0..1 from a horizontal drag. */
    fun drawerProgress(open: Boolean, translationPx: Float, widthPx: Float): Float {
        if (widthPx <= 0f) return if (open) 1f else 0f
        val base = if (open) 1f else 0f
        return (base + translationPx / widthPx).coerceIn(0f, 1f)
    }

    /** Fling follows velocity; otherwise snap at the midpoint. */
    fun drawerShouldOpen(progress: Float, velocityPxPerSec: Float): Boolean {
        if (kotlin.math.abs(velocityPxPerSec) >= drawerSettleVelocity) return velocityPxPerSec > 0f
        return progress >= 0.5f
    }

    /** Accumulates one drag delta directly into the displayed progress (clamped 0..1). */
    fun drawerDragProgress(current: Float, deltaPx: Float, widthPx: Float): Float {
        val base = current.coerceIn(0f, 1f)
        if (widthPx <= 0f) return base
        return (base + deltaPx / widthPx).coerceIn(0f, 1f)
    }

    /**
     * Composer input max lines derived from the keyboard-adjusted available
     * height (40% of it), clamped to 2..6.
     */
    fun composerMaxLines(availableHeightDp: Float, lineHeightDp: Float): Int {
        if (lineHeightDp <= 0f || availableHeightDp <= 0f) return composerMaxLinesMin
        val lines = (availableHeightDp * composerMaxHeightFraction / lineHeightDp).toInt()
        return lines.coerceIn(composerMaxLinesMin, composerMaxLinesMax)
    }

    const val userBubblePaddingH: Float = 12f
    const val userBubblePaddingV: Float = 8f
    const val userBubbleRadius: Float = 12f
    const val userBubbleAttachmentGap: Float = 8f
}

/**
 * Full-screen drawer swipe: claim a horizontal pan unless a child already
 * consumed it (horizontally overflowing tables, chips, code).
 */
object DrawerSwipePolicy {
    fun isHorizontalIntent(dx: Float, dy: Float): Boolean = kotlin.math.abs(dx) >= kotlin.math.abs(dy)

    /**
     * `null` while still under slop; `true` when this pan should drive the
     * drawer; `false` when it is vertical or a child scroller already took it.
     */
    fun shouldClaim(dx: Float, dy: Float, slop: Float, childConsumed: Boolean): Boolean? {
        if (maxOf(kotlin.math.abs(dx), kotlin.math.abs(dy)) < slop) return null
        if (!isHorizontalIntent(dx, dy)) return false
        if (childConsumed) return false
        return true
    }
}

/** Tracks one interactive drawer gesture without launching work per delta. */
class DrawerDragTracker(initialProgress: Float = 0f) {
    var progress: Float = initialProgress.coerceIn(0f, 1f)
        private set
    var dragging: Boolean = false
        private set
    var lastValidProgress: Float = progress
        private set

    fun startDrag() {
        dragging = true
        lastValidProgress = progress
    }

    fun dragBy(deltaPx: Float, widthPx: Float) {
        if (!dragging) return
        progress = UiMetrics.drawerDragProgress(progress, deltaPx, widthPx)
        lastValidProgress = progress
    }

    fun cancelDrag() {
        dragging = false
        lastValidProgress = progress
    }

    fun settle(velocityPxPerSec: Float): Boolean {
        dragging = false
        return UiMetrics.drawerShouldOpen(lastValidProgress, velocityPxPerSec)
    }
}

/**
 * Incremental per-key height tracker for the prefetch estimate. Keys come from the
 * laid-out Lazy item, never from re-indexing a freshly prepended list.
 */
class TimelineHeightTracker(private val maxEntries: Int = 320) {
    private val heights = LinkedHashMap<String, Int>()
    private var totalPx: Long = 0L

    val size: Int get() = heights.size

    fun record(key: String?, heightPx: Int) {
        if (key.isNullOrEmpty() || heightPx <= 0) return
        heights.remove(key)?.let { totalPx -= it }
        heights[key] = heightPx
        totalPx += heightPx
        while (heights.size > maxEntries) {
            val iterator = heights.entries.iterator()
            if (!iterator.hasNext()) break
            totalPx -= iterator.next().value
            iterator.remove()
        }
    }

    fun averageOrNull(): Float? =
        if (heights.isEmpty()) null else totalPx.toFloat() / heights.size

    fun clear() {
        heights.clear()
        totalPx = 0L
    }
}

/** Prefetch zone gate: one attempt per cursor until leaving the zone or advancing the cursor. */
class ChatPrefetchGate {
    private var attemptedCursor: Int? = null

    fun shouldRequest(withinZone: Boolean, cursor: Int?, enabled: Boolean): Boolean {
        if (!withinZone) {
            attemptedCursor = null
            return false
        }
        if (!enabled || cursor == null) return false
        if (attemptedCursor == cursor) return false
        attemptedCursor = cursor
        return true
    }

    fun reset() {
        attemptedCursor = null
    }
}

/** Composer primary action resolved from chat state (pure, unit tested). */
enum class ComposerAction { Stop, Voice, Send }

/** Desktop seats: idle empty = mic; idle draft = send; running empty =
 * secondary mic + stop; running draft = secondary mic + send (queue/now). */
data class ComposerSeats(
    val showMic: Boolean,
    val micPrimary: Boolean,
    val showSend: Boolean,
    val sendIsStop: Boolean,
)

fun composerSeats(
    busy: Boolean,
    canSend: Boolean,
    speechAvailable: Boolean,
    recording: Boolean,
): ComposerSeats {
    if (recording) {
        return ComposerSeats(showMic = true, micPrimary = true, showSend = false, sendIsStop = false)
    }
    return ComposerSeats(
        showMic = speechAvailable && (!canSend || busy),
        micPrimary = !busy && !canSend,
        showSend = canSend || busy,
        sendIsStop = busy && !canSend,
    )
}

fun composerAction(busy: Boolean, canSend: Boolean, recording: Boolean, speechAvailable: Boolean = true): ComposerAction {
    val seats = composerSeats(busy, canSend, speechAvailable, recording)
    return when {
        seats.sendIsStop -> ComposerAction.Stop
        seats.showSend -> ComposerAction.Send
        else -> ComposerAction.Voice
    }
}

fun composerSendEnabled(canSend: Boolean, submitting: Boolean): Boolean = canSend && !submitting

/** Row classes used for timeline vertical spacing. */
enum class TimelineRowKind { HistoryEdge, User, AssistantBody, AssistantProcess, AssistantCard, TurnActions, Reminder, Compact, TaskOrReport }

/**
 * Vertical gap before [current] given the previous row kind. Returns dp.
 * Gap rules: new turn 32 (user, or consecutive assistant bodies); same-turn
 * body/process 8; consecutive process 0; card/card-like 12; turn actions 4
 * after body/card; first row / history edge 8.
 */
fun timelineGapBefore(previous: TimelineRowKind?, current: TimelineRowKind): Float {
    if (previous == null || previous == TimelineRowKind.HistoryEdge) return 8f
    return when (current) {
        TimelineRowKind.HistoryEdge -> 8f
        TimelineRowKind.TurnActions -> 4f
        TimelineRowKind.User -> UiSpace.betweenTurns.value
        TimelineRowKind.Reminder, TimelineRowKind.Compact -> 16f
        TimelineRowKind.TaskOrReport -> if (previous == TimelineRowKind.TaskOrReport) 8f else 12f
        TimelineRowKind.AssistantProcess -> when (previous) {
            TimelineRowKind.AssistantProcess -> 0f
            else -> 8f
        }
        TimelineRowKind.AssistantBody -> when (previous) {
            TimelineRowKind.AssistantBody, TimelineRowKind.TurnActions -> UiSpace.betweenTurns.value
            else -> 8f
        }
        TimelineRowKind.AssistantCard -> if (previous == TimelineRowKind.AssistantCard) 8f else 12f
    }
}

/** Bundled Geist for chrome; transcript body falls back to the system UI font. */
val GeistFamily: FontFamily = FontFamily(
    Font(com.xgrass.chat.R.font.geist_regular, FontWeight.Normal),
    Font(com.xgrass.chat.R.font.geist_medium, FontWeight.Medium),
    Font(com.xgrass.chat.R.font.geist_semibold, FontWeight.SemiBold),
    Font(com.xgrass.chat.R.font.geist_bold, FontWeight.Bold),
)

/** Reference typography helpers (Geist chrome, system sans for chat body, 400/600). */
object XType {
    private const val LINE_TRIM = 1f
    fun base(
        size: Float,
        lineHeightRatio: Float,
        weight: FontWeight = FontWeight.Normal,
        fontFamily: FontFamily = GeistFamily,
    ) = TextStyle(
        fontFamily = fontFamily,
        fontSize = size.sp,
        lineHeight = (size * lineHeightRatio).sp,
        fontWeight = weight,
        lineHeightStyle = LineHeightStyle(
            alignment = LineHeightStyle.Alignment.Center,
            trim = LineHeightStyle.Trim.None,
        ),
    )

    fun chatBody(scale: Float = 1f) = base(
        UiMetrics.chatTextSize * scale,
        UiMetrics.chatLineRatio,
        FontWeight.Normal,
        FontFamily.Default,
    ).copy(
        letterSpacing = 0.sp,
        platformStyle = PlatformTextStyle(includeFontPadding = false),
    )
    fun body(scale: Float = 1f) = base(14f * scale, 1.55f)
    fun caption(scale: Float = 1f) = base(12f * scale, 1.5f)
    fun micro(scale: Float = 1f) = base(11f * scale, 1.35f)
    fun title20(scale: Float = 1f) = base(20f * scale, 1.35f, FontWeight.SemiBold)
    fun title18(scale: Float = 1f) = base(18f * scale, 1.4f, FontWeight.SemiBold)
    fun title16(scale: Float = 1f) = base(16f * scale, 1.45f, FontWeight.SemiBold)
    fun title14(scale: Float = 1f) = base(14f * scale, 1.45f, FontWeight.SemiBold)

    /** Monospace style: programming ligatures disabled; falls back to system mono. */
    fun mono(size: Float = 13f, scale: Float = 1f) = base(size * scale, 1.55f).copy(
        fontFamily = FontFamily.Monospace,
        fontFeatureSettings = "calt 0, liga 0",
    )
}

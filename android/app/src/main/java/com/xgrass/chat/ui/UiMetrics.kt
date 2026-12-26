package com.xgrass.chat.ui

import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/**
 * Shared visual metrics for the Xgrass Android UI.
 *
 * Values are the Android `dp` equivalents of the reference Flutter logical
 * pixels. Everything is expressed once here so pages do not grow private
 * dimension tables.
 */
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

    /** Gap between turns (24). */
    val betweenTurns: Dp = 24.dp

    /** Card inner padding (14–16). */
    val cardPadding: Dp = 14.dp
    val cardPaddingWide: Dp = 16.dp

    /** Maximum reading column width in dp (720). */
    const val readingWidth: Float = 720f
}

object UiRadius {
    /** Inline code / badges. */
    val xs: Dp = 6.dp

    /** Tags, small buttons. */
    val sm: Dp = 10.dp

    /** Cards, forms, code blocks. */
    val md: Dp = 14.dp

    /** User bubbles, approvals, settings groups. */
    val lg: Dp = 20.dp

    /** Composer, dialogs, bottom sheet top corners. */
    val xl: Dp = 28.dp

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
    const val titlePillMinHeight: Float = 44f
    const val titlePillPaddingHorizontal: Float = 16f
    const val titlePillTitleSize: Float = 15f
    const val titlePillTitleLine: Float = 1.3f
    const val titlePillStatusSize: Float = 11f
    const val titlePillStatusLine: Float = 1.25f

    /** Left drawer. */
    const val drawerWidth: Float = 320f
    const val drawerMinResidual: Float = 56f
    /** Identity bar padding: start / top / end / bottom = 10 / 9 / 10 / 13. */
    const val identityBarStart: Float = 10f
    const val identityBarTop: Float = 9f
    const val identityBarEnd: Float = 10f
    const val identityBarBottom: Float = 13f
    const val identityBarKey: Float = 44f

    /** Chat timeline. */
    const val readingMaxWidth: Float = 720f
    const val readingGutter: Float = 16f
    const val readingVerticalPadding: Float = 8f
    const val userBubbleMaxFraction: Float = 0.82f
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
    const val composerInset: Float = 12f
    const val composerRadius: Float = 28f
    const val composerRadiusFocusedFooter: Float = 20f
    const val composerInnerPadding: Float = 6f
    const val composerLeadingInset: Float = 6f
    const val composerNoLeadingInset: Float = 18f
    const val composerInputMinHeight: Float = 48f
    const val composerKey: Float = 36f
    const val composerKeyGap: Float = 6f
    const val composerAddIcon: Float = 22f
    const val composerTextSize: Float = 15f
    const val composerTextLine: Float = 1.45f
    const val composerAttachmentHeight: Float = 56f
    const val composerMaxLinesMin: Int = 2
    const val composerMaxLinesMax: Int = 6
    const val composerMaxHeightFraction: Float = 0.4f
    /** RN-parity chat composer panel (only the chat input references RN). */
    const val composerPanelRadius: Float = 24f
    const val composerPanelPaddingH: Float = 8f
    const val composerPanelPaddingTop: Float = 8f
    const val composerPanelPaddingBottom: Float = 6f
    const val composerEditorPaddingH: Float = 10f
    const val composerEditorPaddingV: Float = 8f
    const val composerToolbarHeight: Float = 48f
    const val composerToolbarIcon: Float = 48f
    const val composerAttachmentChipRadius: Float = 12f
    const val composerAttachmentMaxWidth: Float = 220f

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

    /**
     * Composer input max lines derived from the keyboard-adjusted available
     * height (40% of it), clamped to 2..6.
     */
    fun composerMaxLines(availableHeightDp: Float, lineHeightDp: Float): Int {
        if (lineHeightDp <= 0f || availableHeightDp <= 0f) return composerMaxLinesMin
        val lines = (availableHeightDp * composerMaxHeightFraction / lineHeightDp).toInt()
        return lines.coerceIn(composerMaxLinesMin, composerMaxLinesMax)
    }

    /** Bubble horizontal padding 16 / vertical 8, radius 20 on all corners. */
    const val userBubblePaddingH: Float = 16f
    const val userBubblePaddingV: Float = 8f
    const val userBubbleRadius: Float = 20f
    const val userBubbleAttachmentGap: Float = 8f
}

/** Composer primary action resolved from chat state (pure, unit tested). */
enum class ComposerAction { Stop, Voice, Send }

fun composerAction(busy: Boolean, canSend: Boolean, speechAvailable: Boolean): ComposerAction = when {
    busy && !canSend -> ComposerAction.Stop
    !canSend && speechAvailable -> ComposerAction.Voice
    else -> ComposerAction.Send
}

fun composerSendEnabled(canSend: Boolean, submitting: Boolean): Boolean = canSend && !submitting

/** Row classes used for timeline vertical spacing. */
enum class TimelineRowKind { HistoryEdge, User, AssistantBody, AssistantProcess, AssistantCard, TurnActions, Reminder, Compact, TaskOrReport }

/**
 * Vertical gap before [current] given the previous row kind. Returns dp.
 * Gap rules: new turn 24; same-turn body/process 8; consecutive process 0;
 * card/card-like 12; turn actions 4 after body/card; first row / history edge 8.
 */
fun timelineGapBefore(previous: TimelineRowKind?, current: TimelineRowKind): Float {
    if (previous == null || previous == TimelineRowKind.HistoryEdge) return 8f
    return when (current) {
        TimelineRowKind.HistoryEdge -> 8f
        TimelineRowKind.TurnActions -> 4f
        TimelineRowKind.User -> 24f
        TimelineRowKind.Reminder, TimelineRowKind.Compact -> 16f
        TimelineRowKind.TaskOrReport -> if (previous == TimelineRowKind.TaskOrReport) 8f else 12f
        TimelineRowKind.AssistantProcess -> when (previous) {
            TimelineRowKind.AssistantProcess -> 0f
            else -> 8f
        }
        TimelineRowKind.AssistantBody -> 8f
        TimelineRowKind.AssistantCard -> if (previous == TimelineRowKind.AssistantCard) 8f else 12f
    }
}

/** Reference typography helpers (system sans, 400 regular / 600 semibold). */
object XType {
    private const val LINE_TRIM = 1f
    fun base(size: Float, lineHeightRatio: Float, weight: FontWeight = FontWeight.Normal) = TextStyle(
        fontSize = size.sp,
        lineHeight = (size * lineHeightRatio).sp,
        fontWeight = weight,
        lineHeightStyle = LineHeightStyle(
            alignment = LineHeightStyle.Alignment.Center,
            trim = LineHeightStyle.Trim.None,
        ),
    )

    fun chatBody(scale: Float = 1f) = base(16f * scale, 1.65f)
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

package com.xgrass.chat.ui

import com.xgrass.chat.ui.components.toolDisplayName
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class UiMetricsTest {
    @Test
    fun composerActionFollowsOriginalPriorityRules() {
        assertEquals(ComposerAction.Stop, composerAction(busy = true, canSend = false, speechAvailable = true))
        assertEquals(ComposerAction.Voice, composerAction(busy = false, canSend = false, speechAvailable = true))
        assertEquals(ComposerAction.Send, composerAction(busy = false, canSend = false, speechAvailable = false))
        assertEquals(ComposerAction.Send, composerAction(busy = true, canSend = true, speechAvailable = true))
        assertTrue(composerSendEnabled(canSend = true, submitting = false))
        assertFalse(composerSendEnabled(canSend = true, submitting = true))
        assertFalse(composerSendEnabled(canSend = false, submitting = false))
    }

    @Test
    fun composerMaxLinesUsesFortyPercentOfAvailableHeightAndClamps() {
        // 15 * 1.45 = 21.75dp per line.
        assertEquals(2, UiMetrics.composerMaxLines(availableHeightDp = 100f, lineHeightDp = 21.75f))
        assertEquals(3, UiMetrics.composerMaxLines(availableHeightDp = 200f, lineHeightDp = 21.75f))
        assertEquals(6, UiMetrics.composerMaxLines(availableHeightDp = 900f, lineHeightDp = 21.75f))
        assertEquals(2, UiMetrics.composerMaxLines(availableHeightDp = 0f, lineHeightDp = 21.75f))
    }

    @Test
    fun readingColumnIsCappedAt720AndKeeps16Gutter() {
        assertEquals(288f, UiMetrics.readingContentWidth(320f))
        assertEquals(328f, UiMetrics.readingContentWidth(360f))
        assertEquals(688f, UiMetrics.readingContentWidth(720f))
        assertEquals(720f, UiMetrics.readingContentWidth(800f))
        assertEquals(720f, UiMetrics.readingContentWidth(1200f))
        assertEquals(0f, UiMetrics.readingContentWidth(0f))
    }

    @Test
    fun drawerWidthLeavesAtLeast56DpAndAddsLeftSafeArea() {
        assertEquals(304f, UiMetrics.drawerWidth(360f, 0f))
        assertEquals(336f, UiMetrics.drawerWidth(412f, 16f))
        assertEquals(264f, UiMetrics.drawerWidth(320f, 0f))
        assertEquals(264f, UiMetrics.drawerWidth(320f, 20f))
        assertTrue(UiMetrics.drawerWidth(300f, 0f) <= 300f - 56f + 0.001f)
    }

    @Test
    fun timelineSpacingClassificationMatchesPlan() {
        assertEquals(24f, timelineGapBefore(TimelineRowKind.AssistantBody, TimelineRowKind.User))
        assertEquals(24f, timelineGapBefore(TimelineRowKind.TurnActions, TimelineRowKind.User))
        assertEquals(8f, timelineGapBefore(TimelineRowKind.User, TimelineRowKind.AssistantBody))
        assertEquals(8f, timelineGapBefore(TimelineRowKind.User, TimelineRowKind.AssistantProcess))
        assertEquals(8f, timelineGapBefore(TimelineRowKind.AssistantProcess, TimelineRowKind.AssistantBody))
        assertEquals(0f, timelineGapBefore(TimelineRowKind.AssistantProcess, TimelineRowKind.AssistantProcess))
        assertEquals(4f, timelineGapBefore(TimelineRowKind.AssistantBody, TimelineRowKind.TurnActions))
        assertEquals(12f, timelineGapBefore(TimelineRowKind.AssistantBody, TimelineRowKind.AssistantCard))
        assertEquals(12f, timelineGapBefore(TimelineRowKind.AssistantBody, TimelineRowKind.TaskOrReport))
        assertEquals(8f, timelineGapBefore(TimelineRowKind.TaskOrReport, TimelineRowKind.TaskOrReport))
        assertEquals(8f, timelineGapBefore(null, TimelineRowKind.User))
        assertEquals(8f, timelineGapBefore(TimelineRowKind.HistoryEdge, TimelineRowKind.User))
    }

    @Test
    fun composerRadiiAndSharedDimensionsAreFrozen() {
        assertEquals(28f, UiMetrics.composerRadius)
        assertEquals(20f, UiMetrics.composerRadiusFocusedFooter)
        assertEquals(24f, UiMetrics.composerPanelRadius)
        assertEquals(696f, UiMetrics.composerMaxWidth)
        assertEquals(48f, UiMetrics.composerInputMinHeight)
        assertEquals(48f, UiMetrics.composerToolbarHeight)
        assertEquals(720f, UiMetrics.readingMaxWidth)
        assertEquals(0.82f, UiMetrics.userBubbleMaxFraction)
        assertEquals(20f, UiMetrics.userBubbleRadius)
        assertEquals(24f, UiMetrics.processLead)
        assertEquals(8f, UiMetrics.processGap)
        assertEquals(32f, UiMetrics.processIndent)
    }

    @Test
    fun toolNamesRemainHumanReadable() {
        assertEquals("命令", toolDisplayName("bash"))
        assertEquals("任务", toolDisplayName("job"))
        assertEquals("工具", toolDisplayName(""))
    }

    @Test
    fun identityBarPaddingMatchesReferenceGeometry() {
        assertEquals(10f, UiMetrics.identityBarStart)
        assertEquals(9f, UiMetrics.identityBarTop)
        assertEquals(10f, UiMetrics.identityBarEnd)
        assertEquals(13f, UiMetrics.identityBarBottom)
        assertEquals(44f, UiMetrics.identityBarKey)
        assertEquals(48f, UiMetrics.touchTarget)
    }

    @Test
    fun allSpacingStepsAreStrictlyIncreasing() {
        val steps = listOf(2f, 4f, 6f, 8f, 12f, 16f, 20f, 24f, 32f)
        assertTrue(steps.zipWithNext().all { (a, b) -> a < b })
    }
}

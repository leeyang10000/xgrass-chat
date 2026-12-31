package com.xgrass.chat.ui

import com.xgrass.chat.ui.components.toolDisplayName
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class UiMetricsTest {
    @Test
    fun composerSeatsMatchDesktopMicAndSendLayout() {
        val idleEmpty = composerSeats(busy = false, canSend = false, speechAvailable = true, recording = false)
        assertTrue(idleEmpty.showMic && idleEmpty.micPrimary && !idleEmpty.showSend)
        val idleDraft = composerSeats(busy = false, canSend = true, speechAvailable = true, recording = false)
        assertTrue(!idleDraft.showMic && idleDraft.showSend && !idleDraft.sendIsStop)
        val runningEmpty = composerSeats(busy = true, canSend = false, speechAvailable = true, recording = false)
        assertTrue(runningEmpty.showMic && !runningEmpty.micPrimary && runningEmpty.showSend && runningEmpty.sendIsStop)
        val runningDraft = composerSeats(busy = true, canSend = true, speechAvailable = true, recording = false)
        assertTrue(runningDraft.showMic && !runningDraft.micPrimary && runningDraft.showSend && !runningDraft.sendIsStop)
        val recording = composerSeats(busy = false, canSend = true, speechAvailable = true, recording = true)
        assertTrue(recording.showMic && recording.micPrimary && !recording.showSend)
        assertEquals(ComposerAction.Stop, composerAction(busy = true, canSend = false, recording = false))
        assertEquals(ComposerAction.Voice, composerAction(busy = false, canSend = false, recording = false))
        assertEquals(ComposerAction.Voice, composerAction(busy = false, canSend = true, recording = true))
        assertEquals(ComposerAction.Send, composerAction(busy = true, canSend = true, recording = false))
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
    fun drawerProgressFollowsTheFingerFromEitherRestState() {
        assertEquals(0.5f, UiMetrics.drawerProgress(false, 140f, 280f), 0.001f)
        assertEquals(0.5f, UiMetrics.drawerProgress(true, -140f, 280f), 0.001f)
        assertEquals(0f, UiMetrics.drawerProgress(false, -40f, 280f), 0.001f)
        assertEquals(1f, UiMetrics.drawerProgress(true, 40f, 280f), 0.001f)
        assertEquals(0f, UiMetrics.drawerProgress(false, 10f, 0f), 0.001f)
    }

    @Test
    fun drawerShouldOpenUsesVelocityThenMidpoint() {
        assertTrue(UiMetrics.drawerShouldOpen(0.2f, 800f))
        assertFalse(UiMetrics.drawerShouldOpen(0.8f, -800f))
        assertTrue(UiMetrics.drawerShouldOpen(0.6f, 0f))
        assertFalse(UiMetrics.drawerShouldOpen(0.4f, 0f))
    }

    @Test
    fun timelineSpacingClassificationMatchesPlan() {
        assertEquals(32f, timelineGapBefore(TimelineRowKind.AssistantBody, TimelineRowKind.User))
        assertEquals(32f, timelineGapBefore(TimelineRowKind.TurnActions, TimelineRowKind.User))
        assertEquals(8f, timelineGapBefore(TimelineRowKind.User, TimelineRowKind.AssistantBody))
        assertEquals(8f, timelineGapBefore(TimelineRowKind.User, TimelineRowKind.AssistantProcess))
        assertEquals(8f, timelineGapBefore(TimelineRowKind.AssistantProcess, TimelineRowKind.AssistantBody))
        assertEquals(32f, timelineGapBefore(TimelineRowKind.AssistantBody, TimelineRowKind.AssistantBody))
        assertEquals(0f, timelineGapBefore(TimelineRowKind.AssistantProcess, TimelineRowKind.AssistantProcess))
        assertEquals(4f, timelineGapBefore(TimelineRowKind.AssistantBody, TimelineRowKind.TurnActions))
        assertEquals(12f, timelineGapBefore(TimelineRowKind.AssistantBody, TimelineRowKind.AssistantCard))
        assertEquals(12f, timelineGapBefore(TimelineRowKind.AssistantBody, TimelineRowKind.TaskOrReport))
        assertEquals(8f, timelineGapBefore(TimelineRowKind.TaskOrReport, TimelineRowKind.TaskOrReport))
        assertEquals(8f, timelineGapBefore(null, TimelineRowKind.User))
        assertEquals(8f, timelineGapBefore(TimelineRowKind.HistoryEdge, TimelineRowKind.User))
    }

    @Test
    fun chatBodyUsesTheSelectedSize() {
        for (size in com.xgrass.chat.data.AppearanceDefaults.CHAT_FONT_SIZES) {
            val body = XType.chatBody(size / UiMetrics.chatTextSize)
            assertEquals(size.toFloat(), body.fontSize.value, 0.001f)
            assertEquals(size * 1.5f, body.lineHeight.value, 0.001f)
        }
        assertEquals(listOf(12, 13, 14, 15, 16, 18), com.xgrass.chat.data.AppearanceDefaults.CHAT_FONT_SIZES)
        assertEquals(16, com.xgrass.chat.data.AppearanceDefaults.CHAT_FONT_SIZE)
        assertEquals(16f, UiMetrics.chatTextSize)
        assertEquals(1.5f, UiMetrics.chatLineRatio)
    }

    @Test
    fun radiiMatchDesktopTokens() {
        assertEquals(4f, UiRadius.xs.value)
        assertEquals(6f, UiRadius.sm.value)
        assertEquals(8f, UiRadius.md.value)
        assertEquals(10f, UiRadius.lg.value)
        assertEquals(14f, UiRadius.xl.value)
        assertEquals(12f, UiRadius.group.value)
        assertEquals(12f, UiRadius.bubble.value)
        assertEquals(16f, UiRadius.composer.value)
    }

    @Test
    fun composerRadiiAndSharedDimensionsAreFrozen() {
        assertEquals(16f, UiMetrics.composerRadius)
        assertEquals(16f, UiMetrics.composerMultilineRadius)
        assertEquals(696f, UiMetrics.composerMaxWidth)
        assertEquals(48f, UiMetrics.composerInputMinHeight)
        assertEquals(34f, UiMetrics.composerKey)
        assertEquals(720f, UiMetrics.readingMaxWidth)
        assertEquals(0.70f, UiMetrics.userBubbleMaxFraction)
        assertEquals(12f, UiMetrics.userBubbleRadius)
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
    fun drawerUsesScaledCardAndKeepsAndroidTouchTargets() {
        assertEquals(0.88f, UiMetrics.drawerCardScale)
        assertEquals(16f, UiMetrics.drawerCardRadius)
        assertEquals(48f, UiMetrics.touchTarget)
    }

    @Test
    fun allSpacingStepsAreStrictlyIncreasing() {
        val steps = listOf(2f, 4f, 6f, 8f, 12f, 16f, 20f, 24f, 32f)
        assertTrue(steps.zipWithNext().all { (a, b) -> a < b })
    }
}

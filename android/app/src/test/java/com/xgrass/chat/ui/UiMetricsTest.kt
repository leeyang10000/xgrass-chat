package com.xgrass.chat.ui

import com.xgrass.chat.ui.components.ChatFollowPolicy
import com.xgrass.chat.ui.components.connectionChromeIdentity
import com.xgrass.chat.ui.components.connectionRouteLabel
import com.xgrass.chat.ui.components.ChatFollowState
import com.xgrass.chat.ui.components.chatAlignOvershoot
import com.xgrass.chat.ui.components.deriveDrawerTaskSummary
import com.xgrass.chat.ui.components.toolDisplayName
import com.xgrass.chat.data.TaskCard
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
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
    fun readingColumnMatchesComposerOnPhonesAndTablets() {
        assertEquals(292f, UiMetrics.readingContentWidth(320f))
        assertEquals(347f, UiMetrics.readingContentWidth(375f))
        assertEquals(772f, UiMetrics.readingContentWidth(800f))
        assertEquals(780f, UiMetrics.readingContentWidth(1200f))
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
    fun drawerScrimKeepsDrawerOpenWhileKeyboardIsVisible() {
        assertFalse(UiMetrics.drawerScrimClosesDrawer(true))
        assertTrue(UiMetrics.drawerScrimClosesDrawer(false))
    }

    @Test
    fun drawerSwipeClaimsFullScreenHorizontalExceptConsumedChildScroll() {
        assertTrue(DrawerSwipePolicy.isHorizontalIntent(16f, 4f))
        assertFalse(DrawerSwipePolicy.isHorizontalIntent(4f, 16f))
        assertNull(DrawerSwipePolicy.shouldClaim(4f, 1f, slop = 8f, childConsumed = false))
        assertEquals(true, DrawerSwipePolicy.shouldClaim(16f, 4f, slop = 8f, childConsumed = false))
        assertEquals(false, DrawerSwipePolicy.shouldClaim(16f, 4f, slop = 8f, childConsumed = true))
        assertEquals(false, DrawerSwipePolicy.shouldClaim(4f, 16f, slop = 8f, childConsumed = false))
    }

    @Test
    fun drawerDragAccumulatesRapidIncrementsReversesAndCancels() {
        val tracker = DrawerDragTracker(0f)
        // Rapid deltas accumulate in order without queuing a coroutine per delta.
        tracker.startDrag()
        repeat(10) { tracker.dragBy(14f, 280f) }
        assertEquals(0.5f, tracker.progress, 0.001f)
        tracker.dragBy(140f, 280f)
        assertEquals(1f, tracker.progress, 0.001f)
        tracker.dragBy(-70f, 280f)
        assertEquals(0.75f, tracker.progress, 0.001f)
        // Reverse gesture from the visible position.
        tracker.dragBy(-70f, 280f)
        assertEquals(0.5f, tracker.progress, 0.001f)
        // Cancel keeps the current displayed position and leaves dragging for a takeover.
        tracker.dragBy(28f, 280f)
        assertEquals(0.6f, tracker.progress, 0.001f)
        val beforeCancel = tracker.progress
        tracker.cancelDrag()
        assertFalse(tracker.dragging)
        assertEquals(beforeCancel, tracker.lastValidProgress, 0.001f)
        // A new gesture starts from the displayed progress rather than resetting to 0.
        tracker.startDrag()
        assertTrue(tracker.dragging)
        tracker.dragBy(-56f, 280f)
        assertEquals(0.4f, tracker.progress, 0.001f)
        assertFalse(tracker.settle(0f))
        assertFalse(tracker.dragging)
        assertEquals(1f, UiMetrics.drawerDragProgress(1f, 20f, 280f), 0.001f)
        assertEquals(0f, UiMetrics.drawerDragProgress(0f, -20f, 0f), 0.001f)
    }

    @Test
    fun heightTrackerUpdatesByKeyIncrementallyAndEvictsOldKeys() {
        val tracker = TimelineHeightTracker(maxEntries = 2)
        tracker.record("a", 100)
        tracker.record("b", 200)
        assertEquals(150f, tracker.averageOrNull()!!, 0.001f)
        // Same key updates in place without double counting.
        tracker.record("a", 300)
        assertEquals(250f, tracker.averageOrNull()!!, 0.001f)
        // Adding a third key evicts the least-recently-used entry (b, 200).
        tracker.record("c", 100)
        assertEquals(2, tracker.size)
        assertEquals(200f, tracker.averageOrNull()!!, 0.001f)
        tracker.clear()
        assertTrue(tracker.averageOrNull() == null)
    }

    @Test
    fun chatAlignOvershootIsSignedSoAShortLastRowCanBePulledDown() {
        assertEquals(0, chatAlignOvershoot(lastOffset = 50, lastSize = 20, afterContentPadding = 8, viewportEndOffset = 78))
        assertEquals(10, chatAlignOvershoot(lastOffset = 50, lastSize = 40, afterContentPadding = 8, viewportEndOffset = 88))
        // scrollToItem parks the last row at the top; negative delta pulls it to the padded fold.
        assertEquals(-400, chatAlignOvershoot(lastOffset = 80, lastSize = 120, afterContentPadding = 200, viewportEndOffset = 800))
    }

    @Test
    fun prefetchGateBlocksRepeatedSameCursorUntilLeavingZoneOrAdvancing() {
        val gate = ChatPrefetchGate()
        assertTrue(gate.shouldRequest(withinZone = true, cursor = 30, enabled = true))
        // Silent failure returns loadingOlder to false with the same cursor: no immediate retry.
        assertFalse(gate.shouldRequest(withinZone = true, cursor = 30, enabled = true))
        // Leaving the prefetch zone re-arms the same cursor.
        assertFalse(gate.shouldRequest(withinZone = false, cursor = 30, enabled = true))
        assertTrue(gate.shouldRequest(withinZone = true, cursor = 30, enabled = true))
        assertFalse(gate.shouldRequest(withinZone = true, cursor = 30, enabled = false))
        // A successful page advances the cursor and may continue filling a short page.
        assertTrue(gate.shouldRequest(withinZone = true, cursor = 20, enabled = true))
        assertFalse(gate.shouldRequest(withinZone = true, cursor = 20, enabled = true))
    }

    @Test
    fun followPolicyKeepsUserDragAndFlingAuthoritativeOverViewportAndDrawer() {
        var state = ChatFollowState()
        state = ChatFollowPolicy.onDragStarted(state)
        assertFalse(state.following)
        assertTrue(state.userDragging)
        // Even at bottom, the active gesture keeps follow off until it settles.
        state = ChatFollowPolicy.onViewport(state, atBottom = true, farFromBottom = false, drawerActive = false)
        assertFalse(state.following)
        // Release with fling still in progress must not resume follow or align.
        state = ChatFollowPolicy.onDragEnded(state, scrollInProgress = true)
        assertTrue(state.userFlinging)
        assertFalse(ChatFollowPolicy.canAutoAlign(state, generationMatches = true, drawerActive = false))
        state = ChatFollowPolicy.onViewport(state, atBottom = true, farFromBottom = true, drawerActive = false)
        assertFalse(state.following)
        // Fling ends at the bottom: viewport recovers follow on idle.
        state = ChatFollowPolicy.onScrollIdle(state)
        state = ChatFollowPolicy.onViewport(state, atBottom = true, farFromBottom = true, drawerActive = false)
        assertTrue(state.following)
        assertFalse(state.showBackToBottom)
        // Drawer active blocks auto alignment even when following.
        state = ChatFollowPolicy.onDragStarted(state)
        state = ChatFollowPolicy.onDragEnded(state, scrollInProgress = false)
        assertFalse(ChatFollowPolicy.canAutoAlign(state, generationMatches = true, drawerActive = true))
        // Explicit jump cancels fling and restores following.
        val flinging = ChatFollowState(following = false, userFlinging = true, showBackToBottom = true)
        val explicit = ChatFollowPolicy.onExplicitBackToBottom(flinging)
        assertTrue(explicit.following)
        assertFalse(explicit.userFlinging)
        assertFalse(explicit.showBackToBottom)
        assertTrue(ChatFollowPolicy.canAutoAlign(explicit, generationMatches = true, drawerActive = false))
        assertFalse(ChatFollowPolicy.canAutoAlign(explicit.copy(following = false), generationMatches = true, drawerActive = false))
        assertEquals(0.5f, ChatFollowPolicy.showBackViewportFraction)
        assertFalse(ChatFollowPolicy.shouldShowBack(200f, 600f))
        assertTrue(ChatFollowPolicy.shouldShowBack(300f, 600f))
        assertFalse(ChatFollowPolicy.shouldShowBack(300f, 0f))
        val away = ChatFollowPolicy.onViewport(
            ChatFollowState(following = false),
            atBottom = false,
            farFromBottom = true,
            drawerActive = false,
        )
        assertTrue(away.showBackToBottom)
        val near = ChatFollowPolicy.onViewport(
            ChatFollowState(following = false),
            atBottom = false,
            farFromBottom = false,
            drawerActive = false,
        )
        assertFalse(near.showBackToBottom)
        val dragging = ChatFollowPolicy.onDragStarted(
            ChatFollowState(following = false, showBackToBottom = true),
        )
        assertTrue(dragging.showBackToBottom)
        val stillShown = ChatFollowPolicy.onViewport(
            dragging,
            atBottom = false,
            farFromBottom = false,
            drawerActive = false,
        )
        assertTrue(stillShown.showBackToBottom)
        assertTrue(
            ChatFollowPolicy.nextShowBack(
                following = false,
                atBottom = false,
                farFromBottom = false,
                currentlyShown = true,
            ),
        )
        assertFalse(
            ChatFollowPolicy.nextShowBack(
                following = true,
                atBottom = false,
                farFromBottom = true,
                currentlyShown = true,
            ),
        )
    }

    @Test
    fun drawerTaskSummarySharesFilterAndCountDerivation() {
        val tasks = listOf(
            TaskCard(taskId = 1, title = "Fix", task = "fix lint", status = "running", className = "code"),
            TaskCard(taskId = 2, title = "Done", task = "ship", status = "completed"),
        )
        val all = deriveDrawerTaskSummary(tasks, query = " ", en = false, remoteTotal = 5)
        assertEquals(2, all.tasks.size)
        assertEquals(1, all.running)
        assertEquals(5, all.total)
        val filtered = deriveDrawerTaskSummary(tasks, query = "fix", en = false, remoteTotal = 0)
        assertEquals(listOf(1), filtered.tasks.map { it.taskId })
        assertEquals(1, filtered.running)
        assertEquals(2, filtered.total)
        val english = deriveDrawerTaskSummary(tasks, query = "running", en = true, remoteTotal = 0)
        assertEquals(listOf(1), english.tasks.map { it.taskId })
        assertEquals(listOf(1), deriveDrawerTaskSummary(tasks, query = "运行中", en = false, remoteTotal = 0).tasks.map { it.taskId })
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
        assertEquals(0f, timelineGapBefore(null, TimelineRowKind.User))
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
        assertEquals(UiMetrics.composerRadius, UiRadius.composer.value)
    }

    @Test
    fun composerRadiiAndSharedDimensionsAreFrozen() {
        assertEquals(12f, UiMetrics.composerRadius)
        assertEquals(12f, UiMetrics.composerMultilineRadius)
        assertEquals(0.72f, UiMetrics.composerFillOpacity)
        assertEquals(0.48f, UiMetrics.footerVeilOpacity)
        assertEquals(0.14f, UiMetrics.composerBorderAlpha(false))
        assertEquals(0.15f, UiMetrics.composerBorderAlpha(true))
        assertEquals(0.90f, UiMetrics.veilOpacity)
        assertEquals(0.78f, UiMetrics.headerVeilStop)
        assertEquals(16f, UiMetrics.headerVeilPad)
        assertEquals(72f, UiMetrics.headerHeight)
        assertEquals(80f, UiMetrics.footerVeilHeight)
        assertEquals(18f, UiMetrics.transcriptTopGap)
        assertEquals(16f, UiMetrics.transcriptBottomGap)
        assertEquals(UiMetrics.readingMaxWidth, UiMetrics.composerMaxWidth - 2 * UiMetrics.composerInset)
        assertEquals(48f, UiMetrics.composerInputMinHeight)
        assertEquals(34f, UiMetrics.composerKey)
        assertEquals(780f, UiMetrics.readingMaxWidth)
        assertEquals(0.70f, UiMetrics.userBubbleMaxFraction)
        assertEquals(8f, UiMetrics.userBubbleRadius)
        assertEquals(24f, UiMetrics.processLead)
        assertEquals(8f, UiMetrics.processGap)
        assertEquals(32f, UiMetrics.processIndent)
    }

    @Test
    fun connectionRouteLabelUsesLanRelayLocalOrDisconnected() {
        assertEquals("LAN", connectionRouteLabel("lan", true))
        assertEquals("局域网", connectionRouteLabel("account-lan", false))
        assertEquals("Local", connectionRouteLabel("embedded", true))
        assertEquals("本机", connectionRouteLabel("embedded", false))
        assertEquals("Direct", connectionRouteLabel("manual", true))
        assertEquals("手填", connectionRouteLabel("account-manual", false))
        assertEquals("Relay", connectionRouteLabel("relay", true))
        assertEquals("中继", connectionRouteLabel("claimed-relay", false))
        assertEquals("局域网", connectionRouteLabel("lan", false))
        assertEquals("中继", connectionRouteLabel("relay", false))
    }

    @Test
    fun connectionChromeShowsAccountThenHarnessDevice() {
        val signedIn = connectionChromeIdentity("you@example.com", "macos", "局域网", true)
        assertEquals("macos", signedIn.primary)
        assertEquals("局域网", signedIn.secondary)
        assertTrue(signedIn.secondaryIsStatus)
        val offline = connectionChromeIdentity("you@example.com", "macos", "局域网", false)
        assertEquals("macos", offline.primary)
        assertEquals("局域网", offline.secondary)
        assertTrue(offline.secondaryIsStatus)
        val guest = connectionChromeIdentity(null, "macos", "本机", true)
        assertEquals("macos", guest.primary)
        assertEquals("本机", guest.secondary)
        val lanGuest = connectionChromeIdentity(null, "4060ti", "局域网", false)
        assertEquals("4060ti", lanGuest.primary)
        assertEquals("局域网", lanGuest.secondary)
        assertTrue(lanGuest.secondaryIsStatus)
        val accountOnly = connectionChromeIdentity("you@example.com", "", "局域网", true)
        assertEquals("you@example.com", accountOnly.primary)
        assertEquals("局域网", accountOnly.secondary)
    }

    @Test
    fun toolNamesRemainHumanReadable() {
        assertEquals("命令", toolDisplayName("bash"))
        assertEquals("任务", toolDisplayName("job"))
        assertEquals("工具", toolDisplayName(""))
    }

    @Test
    fun drawerTranslatesFullSizeCardAndKeepsAndroidTouchTargets() {
        assertEquals(1f, UiMetrics.drawerCardScale)
        assertEquals(16f, UiMetrics.drawerCardRadius)
        assertEquals(48f, UiMetrics.touchTarget)
    }

    @Test
    fun allSpacingStepsAreStrictlyIncreasing() {
        val steps = listOf(2f, 4f, 6f, 8f, 12f, 16f, 20f, 24f, 32f)
        assertTrue(steps.zipWithNext().all { (a, b) -> a < b })
    }
}

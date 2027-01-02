package com.xgrass.chat.live

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LiveSessionTest {
    private class RecordingSink : LiveControlSink {
        val events = mutableListOf<String>()
        override fun closeLocalCaptureAndWrites(liveEpoch: Long, reason: String) {
            events.add("close:$liveEpoch:$reason")
        }
        override fun cancelTools(liveEpoch: Long, reason: String) {
            events.add("cancel_tools:$liveEpoch:$reason")
        }
        override fun clearBuffers(liveEpoch: Long, reason: String) {
            events.add("clear:$liveEpoch:$reason")
        }
        override fun releaseResources(liveEpoch: Long, reason: String) {
            events.add("release:$liveEpoch:$reason")
        }
        override fun cancelTurn(liveEpoch: Long, previousTurnEpoch: Long, newTurnEpoch: Long, reason: String) {
            events.add("cancel_turn:$liveEpoch:$previousTurnEpoch->$newTurnEpoch:$reason")
        }
    }

    private fun draft(
        permissions: LivePermissions = LivePermissions.READ_ONLY,
        durationMs: Long = LiveGrant.DEFAULT_DURATION_MS,
        browserOrigin: String? = null,
        targetPackage: String = "com.android.chrome",
    ) = LiveGrantDraft(
        targetPackage = targetPackage,
        backend = "accessibility",
        destination = LiveGrant.DESTINATION_OPENAI_DIRECT,
        model = "gpt-realtime-test",
        durationMs = durationMs,
        browserOrigin = browserOrigin,
        permissions = permissions,
    )

    private fun liveController(
        now: () -> Long,
        sink: RecordingSink = RecordingSink(),
        draft: LiveGrantDraft = draft(),
    ): Pair<LiveSessionController, RecordingSink> {
        val controller = LiveSessionController(clock = now, sink = sink)
        controller.beginCheck()
        assertTrue(controller.prepareConsent(draft) is LiveTransitionResult.Ok)
        assertTrue(controller.approveConsent() is LiveTransitionResult.Ok)
        assertTrue(controller.markLive() is LiveTransitionResult.Ok)
        return controller to sink
    }

    @Test
    fun phasesRequireExplicitPhoneConsentAndRespectPermissions() {
        var now = 1_000L
        val sink = RecordingSink()
        val controller = LiveSessionController(clock = { now }, sink = sink)
        assertEquals(LiveSessionPhase.Idle, controller.state.value.phase)

        val checking = controller.beginCheck()
        assertEquals(LiveSessionPhase.Checking, checking.phase)
        assertEquals(1L, checking.liveEpoch)
        // Duplicate press while checking is idempotent and keeps one epoch.
        assertEquals(1L, controller.beginCheck().liveEpoch)

        assertTrue(controller.prepareConsent(draft(LivePermissions(microphone = true, continuousScreen = true, allowWrites = false))) is LiveTransitionResult.Ok)
        assertEquals(LiveSessionPhase.AwaitingConsent, controller.state.value.phase)
        assertNull(controller.state.value.grant)

        val approved = controller.approveConsent()
        assertTrue(approved is LiveTransitionResult.Ok)
        val connecting = controller.state.value
        assertEquals(LiveSessionPhase.Connecting, connecting.phase)
        assertNotNull(connecting.grant)
        assertEquals(now + LiveGrant.DEFAULT_DURATION_MS, connecting.grant!!.deadlineElapsed)
        assertFalse(connecting.grant!!.permissions.allowWrites)
        assertFalse(connecting.canOfferWrites)

        assertEquals(LiveSessionPhase.WaitingForTarget, controller.markWaitingForTarget().phase)
        assertTrue(controller.markLive() is LiveTransitionResult.Ok)
        val active = controller.state.value
        assertEquals(LiveSessionPhase.Live, active.phase)
        assertEquals(LiveMediaPhase.Active, active.activity.recording)
        assertEquals(LiveMediaPhase.Active, active.activity.uploadingFrames)
        assertEquals(LiveMediaPhase.Idle, active.activity.modelPlayback)
        assertEquals(LiveActionPhase.Accepting, active.activity.actionQueue)

        // Read-only grant rejects writes at dispatch even though queue accepts reads.
        assertTrue(controller.canDispatch(active.liveEpoch, active.turnEpoch, write = false))
        assertFalse(controller.canDispatch(active.liveEpoch, active.turnEpoch, write = true))

        // Expiry uses the monotonic deadline, not pause resets.
        now = connecting.grant!!.deadlineElapsed - 1
        assertEquals(LiveSessionPhase.Live, controller.tick().phase)
        now = connecting.grant!!.deadlineElapsed
        val expired = controller.tick()
        assertEquals(LiveSessionPhase.Ended, expired.phase)
        assertEquals("expired", expired.reason)
        assertEquals(
            listOf("close:1:expired", "cancel_tools:1:expired", "clear:1:expired", "release:1:expired"),
            sink.events,
        )
        // Duplicate stops after expiry are idempotent.
        controller.stop("again")
        assertEquals(4, sink.events.size)
    }

    @Test
    fun stopClosesLocalMediaBeforeCancellingToolsAndIsIdempotent() {
        var now = 100L
        val (controller, sink) = liveController({ now }, draft = draft(LivePermissions.READ_WRITE))
        val liveEpoch = controller.state.value.liveEpoch
        val turnEpoch = controller.state.value.turnEpoch
        assertTrue(controller.canDispatch(liveEpoch, turnEpoch, write = true))

        controller.stop("manual_stop")
        assertEquals(LiveSessionPhase.Ended, controller.state.value.phase)
        assertEquals(
            listOf("close:1:manual_stop", "cancel_tools:1:manual_stop", "clear:1:manual_stop", "release:1:manual_stop"),
            sink.events,
        )
        // Late callback for the old epoch is rejected and cannot dispatch.
        assertFalse(controller.isCurrentLive(liveEpoch))
        assertFalse(controller.isCurrentTurn(liveEpoch, turnEpoch))
        assertFalse(controller.canDispatch(liveEpoch, turnEpoch, write = true))

        // Duplicate stop/expire/fail callbacks never redo cleanup.
        controller.stop("manual_stop")
        controller.fail("late_failure")
        controller.tick()
        assertEquals(4, sink.events.size)
        assertEquals(LiveSessionPhase.Ended, controller.state.value.phase)

        // A new connection gets a new live epoch and a fresh turn.
        val next = controller.beginCheck()
        assertEquals(2L, next.liveEpoch)
        assertEquals(0L, next.turnEpoch)
        assertTrue(controller.prepareConsent(draft()) is LiveTransitionResult.Ok)
        assertTrue(controller.approveConsent() is LiveTransitionResult.Ok)
        assertTrue(controller.markLive() is LiveTransitionResult.Ok)
        assertEquals(2L, controller.state.value.liveEpoch)
    }

    @Test
    fun bargeInFreezesOldTurnStopsPlaybackAndKeepsListening() {
        var now = 100L
        val (controller, sink) = liveController({ now }, draft = draft(LivePermissions.READ_WRITE))
        val old = controller.state.value
        val newTurn = controller.bargeIn("user_barge_in")
        assertEquals(old.turnEpoch + 1, newTurn)
        val after = controller.state.value
        assertEquals(LiveSessionPhase.Live, after.phase)
        assertEquals(LiveMediaPhase.Closed, after.activity.modelPlayback)
        assertEquals(LiveActionPhase.Frozen, after.activity.actionQueue)
        // Listening and screen upload keep running for the new instruction.
        assertEquals(LiveMediaPhase.Active, after.activity.recording)
        assertEquals(LiveMediaPhase.Active, after.activity.uploadingFrames)
        // Old turn results can no longer dispatch.
        assertFalse(controller.canDispatch(old.liveEpoch, old.turnEpoch, write = true))
        assertTrue(controller.canDispatch(old.liveEpoch, newTurn, write = true) == false)
        assertTrue(sink.events.contains("cancel_turn:1:0->1:user_barge_in"))
        assertTrue(controller.resumeActionsAfterBargeIn())
        assertTrue(controller.canDispatch(old.liveEpoch, newTurn, write = true))
    }

    @Test
    fun pauseClosesUploadsWritesAndResumeOnlyExtendsNoDeadline() {
        var now = 1_000L
        val (controller, sink) = liveController({ now }, draft = draft(LivePermissions.READ_WRITE, durationMs = LiveGrant.ALLOWED_5_MIN_MS))
        val deadline = controller.state.value.grant!!.deadlineElapsed
        val paused = controller.pause("user_pause")
        assertEquals(LiveSessionPhase.Paused, paused.phase)
        assertEquals(LiveMediaPhase.Paused, paused.activity.recording)
        assertEquals(LiveMediaPhase.Paused, paused.activity.uploadingFrames)
        assertEquals(LiveActionPhase.Frozen, paused.activity.actionQueue)
        assertEquals(LiveMediaPhase.Closed, paused.activity.modelPlayback)
        assertFalse(controller.canDispatch(paused.liveEpoch, paused.turnEpoch, write = true))

        // Resume is explicit phone action and never extends the deadline.
        now = 2_000L
        val resumed = controller.resume()
        assertTrue(resumed is LiveTransitionResult.Ok)
        assertEquals(LiveSessionPhase.Live, controller.state.value.phase)
        assertEquals(deadline, controller.state.value.grant!!.deadlineElapsed)
        assertEquals(deadline - now, controller.state.value.remainingMs)
        assertEquals(LiveActionPhase.Accepting, controller.state.value.activity.actionQueue)

        // Pause crossing the deadline cannot resume.
        controller.pause("user_pause")
        now = deadline
        val rejected = controller.resume()
        assertTrue(rejected is LiveTransitionResult.Rejected)
        assertEquals("CONTROL_EXPIRED", (rejected as LiveTransitionResult.Rejected).code)
        assertEquals(LiveSessionPhase.Ended, controller.state.value.phase)
        val terminalCleanups = sink.events.count { it.startsWith("close:") || it.startsWith("release:") }
        assertEquals(2, terminalCleanups)
    }

    @Test
    fun processRecreationDoesNotRestoreGrant() {
        var now = 0L
        val first = LiveSessionController(clock = { now })
        first.beginCheck()
        first.prepareConsent(draft())
        first.approveConsent()
        first.markLive()
        assertEquals(LiveSessionPhase.Live, first.state.value.phase)

        val recreated = LiveSessionController(clock = { now })
        assertEquals(LiveSessionPhase.Idle, recreated.state.value.phase)
        assertNull(recreated.state.value.grant)
        assertFalse(recreated.state.value.isLive)
        assertEquals(0L, recreated.state.value.liveEpoch)
    }

    @Test
    fun handoffReleasesMediaAndControlWithoutTouchingThePage() {
        val (controller, sink) = liveController({ 100L }, draft = draft(LivePermissions.READ_WRITE))
        val handoff = controller.enterHandoff("user_handoff")
        assertEquals(LiveSessionPhase.Handoff, handoff.phase)
        assertNull(handoff.grant)
        assertEquals(LiveActionPhase.Closed, handoff.activity.actionQueue)
        assertEquals(
            listOf("close:1:user_handoff", "cancel_tools:1:user_handoff", "clear:1:user_handoff", "release:1:user_handoff"),
            sink.events,
        )
        // Handoff stays until summary is dismissed; new connection is blocked.
        assertEquals(1L, controller.beginCheck().liveEpoch)
        assertEquals(LiveSessionPhase.Ended, controller.finishHandoff().phase)
        assertEquals(2L, controller.beginCheck().liveEpoch)
    }

    @Test
    fun invalidDraftAndDurationAreRejectedAndReadModeCannotUpgrade() {
        val controller = LiveSessionController(clock = { 0L })
        controller.beginCheck()
        val badDuration = draft(durationMs = 60_000L)
        val rejected = controller.prepareConsent(badDuration)
        assertTrue(rejected is LiveTransitionResult.Rejected)
        assertEquals("INVALID_DURATION", (rejected as LiveTransitionResult.Rejected).code)

        val badOrigin = draft(browserOrigin = "https://example.com/path?x=1")
        assertEquals(
            "INVALID_BROWSER_ORIGIN",
            (controller.prepareConsent(badOrigin) as LiveTransitionResult.Rejected).code,
        )

        val nonBrowser = draft(browserOrigin = "https://example.com", targetPackage = "com.example.notes")
        assertEquals(
            "INVALID_BROWSER_ORIGIN",
            (controller.prepareConsent(nonBrowser) as LiveTransitionResult.Rejected).code,
        )

        assertTrue(controller.prepareConsent(draft(LivePermissions.READ_ONLY, browserOrigin = "https://example.com")) is LiveTransitionResult.Ok)
        assertTrue(controller.approveConsent() is LiveTransitionResult.Ok)
        assertTrue(controller.markLive() is LiveTransitionResult.Ok)
        val live = controller.state.value
        assertFalse(live.grant!!.permissions.allowWrites)
        assertFalse(controller.canDispatch(live.liveEpoch, live.turnEpoch, write = true))
        // No API can silently upgrade a read-only grant.
        assertEquals(LivePermissions.READ_ONLY, controller.state.value.grant!!.permissions)
    }

    @Test
    fun systemTargetIsAnAllowedLiveDraft() {
        val controller = LiveSessionController(clock = { 0L })
        controller.beginCheck()
        val prepared = controller.prepareConsent(draft(targetPackage = "*"))
        assertTrue(prepared is LiveTransitionResult.Ok)
    }

    @Test
    fun browserOriginValidationRequiresHttpsBareOriginAndMatchingSource() {
        assertTrue(LiveGrant.isValidBrowserOrigin("https://example.com", "com.android.chrome"))
        assertTrue(LiveGrant.isValidBrowserOrigin("https://example.com:8443", "com.android.chrome"))
        assertFalse(LiveGrant.isValidBrowserOrigin("http://example.com", "com.android.chrome"))
        assertFalse(LiveGrant.isValidBrowserOrigin("https://example.com/path", "com.android.chrome"))
        assertFalse(LiveGrant.isValidBrowserOrigin("https://user@example.com", "com.android.chrome"))
        assertFalse(LiveGrant.isValidBrowserOrigin("https://example.com", "com.example.notes"))
        assertTrue(LiveGrant.browserSourceMatches("https://example.com", "https://example.com"))
        assertFalse(LiveGrant.browserSourceMatches("https://example.com", "https://evil.example"))
        assertFalse(LiveGrant.browserSourceMatches(null, "https://example.com"))
    }
}

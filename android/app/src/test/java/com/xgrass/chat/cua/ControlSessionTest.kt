package com.xgrass.chat.cua

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ControlSessionTest {
    @Test
    fun accessibilityAndEmptySelectionGateGrant() {
        var now = 1_000L
        val session = ControlSession(clock = { now })
        assertEquals(ControlProjection.STATE_OFF, session.state.value.state)

        session.refreshAccessibility(false)
        assertEquals(ControlProjection.STATE_NEEDS_ACCESSIBILITY, session.state.value.state)
        val noAccessibility = session.grant(listOf("com.example.a"), 60_000, false, false, true)
        assertTrue(noAccessibility is GrantResult.Rejected)
        assertEquals("ACCESSIBILITY_UNAVAILABLE", (noAccessibility as GrantResult.Rejected).code)

        session.refreshAccessibility(true)
        assertEquals(ControlProjection.STATE_READY_TO_GRANT, session.state.value.state)
        val emptySelection = session.grant(emptyList(), 60_000, false, true, true)
        assertEquals("NO_APPS_SELECTED", (emptySelection as GrantResult.Rejected).code)
        assertFalse(session.state.value.isActive)
        val selfOnly = session.grant(listOf("com.xgrass.chat"), 60_000, false, true, true)
        assertEquals("NO_APPS_SELECTED", (selfOnly as GrantResult.Rejected).code)
        val systemUi = session.grant(listOf("com.android.systemui"), 60_000, false, true, true)
        assertTrue(systemUi is GrantResult.Granted)
        assertEquals(listOf("com.android.systemui"), session.state.value.packages)
        assertTrue(session.packageGranted("com.android.systemui"))
        assertFalse(session.packageGranted("com.example.a"))
        val systemWide = session.grant(
            emptyList(), 60_000, false, true, true,
            scope = ControlProjection.SCOPE_SYSTEM,
        )
        assertTrue(systemWide is GrantResult.Granted)
        assertEquals(ControlProjection.SCOPE_SYSTEM, session.state.value.scope)
        assertEquals(listOf(ControlPolicy.ALL_PACKAGES_TOKEN), session.state.value.packages)
        assertTrue(session.packageGranted("com.android.settings"))
        assertTrue(session.packageGranted("com.example.notes"))
        assertFalse(session.packageGranted("com.xgrass.chat"))
    }

    @Test
    fun notificationsUnavailableBlocksControlState() {
        val session = ControlSession(clock = { 0L })
        session.refreshAccessibility(true)
        val result = session.grant(listOf("com.example.a"), 60_000, false, true, false)
        assertEquals("NOTIFICATIONS_UNAVAILABLE", (result as GrantResult.Rejected).code)
        assertFalse(session.state.value.isActive)
        assertEquals(ControlProjection.STATE_READY_TO_GRANT, session.state.value.state)
    }

    @Test
    fun grantUsesMonotonicDeadlineAndExpires() {
        var now = 5_000L
        val session = ControlSession(clock = { now })
        session.setHostEpoch("host-1")
        session.refreshAccessibility(true)
        assertTrue(session.grant(listOf("com.example.a"), 10_000, false, true, true) is GrantResult.Granted)
        val active = session.state.value
        assertEquals(ControlProjection.STATE_ACTIVE, active.state)
        assertEquals(1L, active.grantEpoch)
        assertEquals("host-1", active.hostEpoch)
        assertEquals(listOf("com.example.a"), active.packages)

        now = 14_999L
        assertTrue(session.tick().isActive)
        now = 15_000L
        val expired = session.tick()
        assertEquals(ControlProjection.STATE_EXPIRED, expired.state)
        assertEquals("expired", expired.reason)
        assertFalse(expired.isActive)
    }

    @Test
    fun revokeInvalidatesImmediatelyAndNewGrantBumpsEpoch() {
        val session = ControlSession(clock = { 100L })
        session.refreshAccessibility(true)
        session.grant(listOf("com.example.a"), 600_000, true, true, true)
        val firstEpoch = session.state.value.grantEpoch
        val invalidations = mutableListOf<Pair<Long, String>>()
        session.setInvalidationListener { epoch, reason -> invalidations.add(epoch to reason) }
        session.revoke("manual_stop")
        assertEquals(ControlProjection.STATE_EXPIRED, session.state.value.state)
        assertTrue(session.state.value.packages.isEmpty())
        assertFalse(session.state.value.allowScreenshot)
        assertTrue(invalidations.contains(firstEpoch to "manual_stop"))
        assertFalse(session.isActiveNow())

        // Reauthorization increments grantEpoch; old epoch remains stale.
        session.grant(listOf("com.example.b"), 600_000, false, true, true)
        assertEquals(firstEpoch + 1, session.state.value.grantEpoch)
        assertTrue(session.state.value.isActive)
        assertEquals(listOf("com.example.b"), session.state.value.packages)
    }

    @Test
    fun processRecreationDoesNotRestoreGrant() {
        val original = ControlSession(clock = { 0L })
        original.refreshAccessibility(true)
        original.grant(listOf("com.example.a"), 600_000, true, true, true)
        assertTrue(original.state.value.isActive)
        val recreated = ControlSession(clock = { 0L })
        assertEquals(ControlProjection.STATE_OFF, recreated.state.value.state)
        assertFalse(recreated.state.value.isActive)
        assertTrue(recreated.state.value.packages.isEmpty())
    }

    @Test
    fun projectionJsonUsesContractFields() {
        val session = ControlSession(clock = { 0L })
        session.setHostEpoch("h")
        session.refreshAccessibility(true)
        session.grant(listOf("com.example.a"), 60_000, true, true, true)
        val json = session.state.value.toJson()
        assertEquals("Active", json.get("state").asString)
        assertEquals(1L, json.get("grantEpoch").asLong)
        assertEquals("h", json.get("hostEpoch").asString)
        assertEquals("com.example.a", json.getAsJsonArray("packages")[0].asString)
        assertEquals(ControlProjection.SCOPE_SELECTED, json.get("scope").asString)
        assertTrue(json.get("allowScreenshot").asBoolean)
        assertTrue(json.get("accessibilityBound").asBoolean)
        assertEquals("main", json.get("route").asString)
        assertEquals(0L, json.get("surfaceEpoch").asLong)
        assertFalse(json.get("allowLocalOcr").asBoolean)
    }

    @Test
    fun backgroundGrantProjectsRouteSurfaceEpochAndOcrPermission() {
        val session = ControlSession(clock = { 0L })
        session.setHostEpoch("h")
        session.refreshAccessibility(true)
        val bad = session.grant(
            listOf("com.example.a"), 60_000, false, true, true,
            route = "mirror", allowLocalOcr = false,
        )
        assertEquals("INVALID_ROUTE", (bad as GrantResult.Rejected).code)
        val blocked = session.grant(
            listOf("com.example.a"), 60_000, false, true, true,
            route = ControlProjection.ROUTE_BACKGROUND, allowLocalOcr = true,
        )
        assertEquals("ROUTE_UNAVAILABLE", (blocked as GrantResult.Rejected).code)
        val first = session.grant(
            listOf("com.example.a"), 60_000, false, true, true,
            route = ControlProjection.ROUTE_BACKGROUND, allowLocalOcr = true,
            backgroundReady = true,
        )
        assertTrue(first is GrantResult.Granted)
        val p1 = session.state.value
        assertEquals(ControlProjection.ROUTE_BACKGROUND, p1.route)
        assertEquals(1L, p1.surfaceEpoch)
        assertTrue(p1.allowLocalOcr)
        assertFalse(p1.allowScreenshot)
        val json = p1.toJson()
        assertEquals("background", json.get("route").asString)
        assertEquals(1L, json.get("surfaceEpoch").asLong)
        assertTrue(json.get("allowLocalOcr").asBoolean)
        // A new background authorization is a new surface epoch.
        session.grant(
            listOf("com.example.a"), 60_000, false, true, true,
            route = ControlProjection.ROUTE_BACKGROUND, allowLocalOcr = false,
            backgroundReady = true,
        )
        assertEquals(2L, session.state.value.surfaceEpoch)
        assertFalse(session.state.value.allowLocalOcr)
        val unsupported = session.grant(
            listOf("com.example.a"), 60_000, false, true, true,
            route = ControlProjection.ROUTE_BACKGROUND, backgroundReady = true, backgroundSupported = false,
        )
        assertEquals("API_UNSUPPORTED", (unsupported as GrantResult.Rejected).code)
    }

    @Test
    fun pauseRetainsOwnerAndResumeOnlyOriginalTaskWithoutExtendingDeadline() {
        var now = 1_000L
        val session = ControlSession(clock = { now })
        session.setHostEpoch("h")
        session.refreshAccessibility(true)
        session.grant(listOf("com.example.a"), 10_000, false, true, true)
        session.bindOwnerTask(42)
        var invalidations = 0
        var pauses = 0
        session.setInvalidationListener { _, _ -> invalidations++ }
        session.setPauseListener { _, _ -> pauses++ }
        val epochBefore = session.actionEpoch()
        session.pause("sensitive")
        assertEquals(ControlProjection.STATE_PAUSED, session.state.value.state)
        assertEquals(0, invalidations)
        assertEquals(1, pauses)
        assertTrue(session.actionEpoch() > epochBefore)
        assertEquals(42L, session.ownerTaskId())

        assertEquals("CONTROL_NOT_GRANTED", (session.resume(43) as GrantResult.Rejected).code)
        assertTrue(session.resume(42) is GrantResult.Granted)
        assertEquals(ControlProjection.STATE_ACTIVE, session.state.value.state)
        // Resume does not extend the original monotonic deadline.
        now = 10_999L
        assertTrue(session.tick().isActive)
        now = 11_000L
        assertEquals(ControlProjection.STATE_EXPIRED, session.tick().state)
        assertEquals(1, invalidations)
    }

    @Test
    fun taskProgressTracksPhasesStepsAndClearsOnReleaseWithoutEndingGrant() {
        var now = 2_000L
        val session = ControlSession(clock = { now })
        session.refreshAccessibility(true)
        assertTrue(session.grant(listOf("com.example.a"), 60_000, false, true, true) is GrantResult.Granted)
        // Starting a grant alone never shows task overlay/progress.
        assertEquals(null, session.taskProgress.value)
        session.updateTaskProgress("com.example.a", "App A", ControlTaskProgress.PHASE_READING)
        assertEquals("App A", session.taskProgress.value?.appLabel)
        assertEquals(0, session.taskProgress.value?.steps)
        session.recordTaskStep("com.example.a", "App A")
        assertEquals(1, session.taskProgress.value?.steps)
        assertEquals(ControlTaskProgress.PHASE_READING, session.taskProgress.value?.phase)
        session.bindOwnerTask(42)
        session.pause("manual_pause")
        assertEquals(ControlTaskProgress.PHASE_PAUSED, session.taskProgress.value?.phase)
        assertEquals(1, session.taskProgress.value?.steps)
        assertTrue(session.resume(42) is GrantResult.Granted)
        assertEquals(ControlTaskProgress.PHASE_READING, session.taskProgress.value?.phase)
        // Normal task completion clears overlay/progress but keeps the timed grant.
        session.releaseTask(42, session.state.value.grantEpoch)
        assertEquals(null, session.taskProgress.value)
        assertEquals(ControlProjection.STATE_ACTIVE, session.state.value.state)
        // Revocation clears any progress.
        session.updateTaskProgress("com.example.a", "App A", ControlTaskProgress.PHASE_ACTING)
        session.revoke("manual_stop")
        assertEquals(null, session.taskProgress.value)
    }

    @Test
    fun pauseCrossingDeadlineCannotResume() {
        var now = 1_000L
        val session = ControlSession(clock = { now })
        session.refreshAccessibility(true)
        session.grant(listOf("com.example.a"), 5_000, false, true, true)
        session.bindOwnerTask(7)
        session.pause("sensitive")
        now = 6_000L
        val expired = session.tick()
        assertEquals(ControlProjection.STATE_EXPIRED, expired.state)
        assertEquals("expired", expired.reason)
        val resumed = session.resume(7)
        assertEquals("CONTROL_EXPIRED", (resumed as GrantResult.Rejected).code)
        // Reauthorization bumps epoch; old task owner is gone.
        assertTrue(session.grant(listOf("com.example.a"), 5_000, false, true, true) is GrantResult.Granted)
        assertEquals(null, session.ownerTaskId())
    }

    @Test
    fun backendSelectionProjectsIndependentFieldsAndIgnoresOtherBackendEvents() {
        var now = 1_000L
        val session = ControlSession(clock = { now })
        session.setHostEpoch("host-1")
        session.refreshAccessibility(true)

        val invalidBackend = session.grant(
            listOf("com.example.a"), 60_000, false, true, true,
            backend = "magic",
        )
        assertEquals("INVALID_BACKEND", (invalidBackend as GrantResult.Rejected).code)
        val unavailable = session.grant(
            listOf("com.example.a"), 60_000, false, true, true,
            backend = ControlProjection.BACKEND_SHIZUKU,
            backendReady = false,
        )
        assertEquals("BACKEND_UNAVAILABLE", (unavailable as GrantResult.Rejected).code)
        assertEquals(ControlProjection.STATE_NEEDS_BACKEND, session.state.value.state)

        val granted = session.grant(
            listOf("com.example.a"), 60_000, false,
            accessibilityBound = false,
            notificationsAvailable = true,
            backend = ControlProjection.BACKEND_SHIZUKU,
            owner = ControlProjection.OWNER_LIVE,
            backendReady = true,
            backendEpoch = 4L,
            capabilities = ControlCapabilities(observe = true, click = true, typeText = true, scroll = true),
        )
        assertTrue(granted is GrantResult.Granted)
        val projected = session.state.value
        assertEquals(ControlProjection.BACKEND_SHIZUKU, projected.backend)
        assertEquals(4L, projected.backendEpoch)
        assertTrue(projected.ready)
        assertEquals(ControlProjection.OWNER_LIVE, projected.owner)
        assertTrue(projected.capabilities.typeText)
        assertFalse(projected.capabilities.launchApp)
        val json = projected.toJson()
        assertEquals("shizuku", json.get("backend").asString)
        assertEquals(4L, json.get("backendEpoch").asLong)
        assertTrue(json.get("ready").asBoolean)
        assertEquals("live", json.get("owner").asString)
        assertTrue(json.getAsJsonObject("capabilities").get("observe").asBoolean)

        // Accessibility binding changes must not disturb a shizuku grant.
        session.refreshAccessibility(false)
        assertEquals(ControlProjection.STATE_ACTIVE, session.state.value.state)
        assertTrue(session.state.value.ready)
        // Wrong backend/epoch readiness updates are ignored.
        assertFalse(session.refreshBackend("accessibility", 0L, false, "other_lost"))
        assertFalse(session.refreshBackend("shizuku", 3L, false, "stale_epoch"))
        assertEquals(ControlProjection.STATE_ACTIVE, session.state.value.state)
        // Matching backend loss invalidates immediately.
        val invalidations = mutableListOf<String>()
        session.setInvalidationListener { _, reason -> invalidations.add(reason) }
        assertTrue(session.refreshBackend("shizuku", 4L, false, "backend_lost"))
        assertEquals(ControlProjection.STATE_EXPIRED, session.state.value.state)
        assertFalse(session.state.value.ready)
        assertEquals(listOf("backend_lost"), invalidations)

        // New authorization has a new backend epoch by default.
        session.refreshAccessibility(true)
        assertTrue(
            session.grant(
                listOf("com.example.a"), 60_000, false, true, true,
                backend = ControlProjection.BACKEND_SHIZUKU,
                backendReady = true,
                backendEpoch = 7L,
            ) is GrantResult.Granted
        )
        assertEquals(7L, session.state.value.backendEpoch)
        session.pause("manual")
        assertTrue(session.resume() is GrantResult.Granted)
        assertEquals(ControlProjection.STATE_ACTIVE, session.state.value.state)
        now += 1_000L
        session.tick()
    }

    @Test
    fun tickPublishesRemainingMsAtSecondGranularity() {
        var now = 5_000L
        val session = ControlSession(clock = { now })
        session.refreshAccessibility(true)
        session.grant(listOf("com.example.a"), 10_000, false, true, true)
        assertEquals(10_000L, session.state.value.remainingMs)

        now = 5_400L
        session.tick()
        assertEquals(9_600L, session.state.value.remainingMs)

        now = 5_800L
        session.tick()
        assertEquals(9_600L, session.state.value.remainingMs)

        now = 6_001L
        session.tick()
        assertEquals(8_999L, session.state.value.remainingMs)

        now = 14_999L
        assertTrue(session.tick().isActive)
        now = 15_000L
        assertEquals(ControlProjection.STATE_EXPIRED, session.tick().state)
    }

    @Test
    fun unlimitedGrantNeverExpiresAndShowsNoCountdown() {
        var now = 5_000L
        val session = ControlSession(clock = { now })
        session.refreshAccessibility(true)
        val rejected = session.grant(listOf("com.example.a"), 0L, false, true, true)
        assertEquals("INVALID_DURATION", (rejected as GrantResult.Rejected).code)
        val granted = session.grant(
            emptyList(), 0L, false, true, true,
            scope = ControlProjection.SCOPE_SYSTEM,
            unlimited = true,
        )
        assertTrue(granted is GrantResult.Granted)
        val active = session.state.value
        assertTrue(active.unlimited)
        assertEquals(null, active.remainingMs)
        assertEquals("不限时", active.remainingLabel())
        assertEquals("no time limit", active.remainingLabel(en = true))
        now = 5_000L + 60L * 60_000L
        assertTrue(session.tick().isActive)
        assertTrue(session.state.value.unlimited)
        assertEquals(null, session.state.value.remainingMs)
        session.pause("manual")
        assertEquals(ControlProjection.STATE_PAUSED, session.state.value.state)
        now += 10_000L
        assertTrue(session.resume() is GrantResult.Granted)
        assertEquals(ControlProjection.STATE_ACTIVE, session.state.value.state)
        assertTrue(session.state.value.unlimited)
    }
}

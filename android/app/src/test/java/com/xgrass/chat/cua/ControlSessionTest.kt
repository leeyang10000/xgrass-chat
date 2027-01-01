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
        // System and Xgrass packages are never allowed.
        val blocked = session.grant(listOf("com.xgrass.chat", "com.android.systemui"), 60_000, false, true, true)
        assertEquals("NO_APPS_SELECTED", (blocked as GrantResult.Rejected).code)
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
        assertTrue(json.get("allowScreenshot").asBoolean)
        assertTrue(json.get("accessibilityBound").asBoolean)
    }
}

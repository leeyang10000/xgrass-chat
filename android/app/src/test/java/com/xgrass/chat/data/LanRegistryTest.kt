package com.xgrass.chat.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LanRegistryTest {
    @Test
    fun emulatorActiveHostProbeUsesThirtySecondInterval() {
        assertEquals(30_000L, LanDiscoveryManager.EMULATOR_PROBE_INTERVAL_MS)
    }

    @Test
    fun resolvedUpdatesInPlaceAndLostKeepsFiveSecondGraceThenRemoves() {
        val registry = LanRegistry()
        registry.onResolved("h_1", "书房电脑", "1.0", "192.168.1.8", 3443)
        registry.onResolved("h_2", "工作站", "1.0", "192.168.1.9", 3443)
        assertEquals(2, registry.snapshot().size)

        registry.onLost("h_1", now = 1000)
        val lost = registry.snapshot().first { it.harnessId == "h_1" }
        assertEquals(false, lost.present)
        assertEquals(1000L, lost.lostAt)

        // 4.9s later still retained.
        assertEquals(emptyList<String>(), registry.tick(now = 5999, graceMs = 5000))
        assertEquals(2, registry.snapshot().size)

        // Rediscovery cancels removal.
        registry.onResolved("h_1", "书房电脑", "1.0", "192.168.1.8", 3443)
        registry.tick(now = 7000, graceMs = 5000)
        assertEquals(2, registry.snapshot().size)
        assertEquals(true, registry.snapshot().first { it.harnessId == "h_1" }.present)

        registry.onLost("h_2", now = 8000)
        // Preserved ids (connected/dialog target) are not removed even after grace.
        registry.tick(now = 14000, graceMs = 5000, preserveIds = setOf("h_2"))
        assertEquals(2, registry.snapshot().size)
        // Without preservation, after 5s it is removed.
        assertEquals(listOf("h_2"), registry.tick(now = 14000, graceMs = 5000))
        assertEquals(1, registry.snapshot().size)
        assertNull(registry.snapshot().firstOrNull { it.harnessId == "h_2" })
    }

    @Test
    fun sameHarnessIdOnDifferentHostIsMarkedConflictAndRejected() {
        val registry = LanRegistry()
        assertEquals(true, registry.onResolved("h_1", "真实节点", "1.0", "192.168.1.8", 3443))
        // Spoofed device advertising the same id from another host.
        assertEquals(false, registry.onResolved("h_1", "伪造节点", "1.0", "192.168.1.99", 3443))
        val row = registry.snapshot().single()
        assertEquals(true, row.conflict)
        assertEquals("192.168.1.8", row.host) // never merged/switched to the conflicting host
        // Subsequent broadcasts from the conflicting host still rejected.
        assertEquals(false, registry.onResolved("h_1", "伪造节点", "1.0", "192.168.1.99", 3443))
        // The original host keeps working.
        registry.onLost("h_1", 100)
        assertEquals(true, registry.onResolved("h_1", "真实节点", "1.0", "192.168.1.8", 3443))
    }

    @Test
    fun invalidCandidatesAreIgnored() {
        val registry = LanRegistry()
        assertEquals(false, registry.onResolved("", "x", "", "1.2.3.4", 3443))
        assertEquals(false, registry.onResolved("h", "x", "", "", 3443))
        assertEquals(false, registry.onResolved("h", "x", "", "1.2.3.4", 0))
        assertEquals(0, registry.snapshot().size)
        registry.onResolved("h", "x", "", "1.2.3.4", 3443)
        registry.onLost("unknown", 1)
        assertEquals(true, registry.snapshot().single().present)
    }

    @Test
    fun clearDropsStaleNetworkCandidatesWithoutPreservingBindings() {
        val registry = LanRegistry()
        registry.onResolved("h_1", "书房电脑", "1.0", "192.168.1.8", 3443)
        registry.onResolved("h_2", "工作站", "1.0", "192.168.1.9", 3443)
        registry.clear()
        assertEquals(0, registry.snapshot().size)
        // A later discovery on a new network starts empty and does not revive old hosts.
        registry.onResolved("h_3", "新网络节点", "1.0", "10.0.0.4", 3443)
        assertEquals(listOf("h_3"), registry.snapshot().map { it.harnessId })
    }

    @Test
    fun sameHostNewPortIsPreferredAndOldPortLossDoesNotRemoveNewInstance() {
        val registry = LanRegistry()
        assertTrue(registry.onResolved("h_1", "书房电脑", "1.0", "192.168.1.8", 3443, seq = 1, now = 100))
        assertTrue(registry.onResolved("h_1", "书房电脑", "1.0", "192.168.1.8", 3444, seq = 2, now = 200))
        val moved = registry.snapshot().single()
        assertEquals(3444, moved.port)
        assertEquals(true, moved.present)
        assertEquals(1, registry.candidates("h_1").size)

        // Old port goes offline: the newer port stays the present preferred candidate.
        assertFalse(registry.onLost("h_1", now = 250, host = "192.168.1.8", port = 3443, expectedSeq = 1))
        val afterOldLost = registry.snapshot().single()
        assertEquals(3444, afterOldLost.port)
        assertEquals(true, afterOldLost.present)
        assertEquals(emptyList<String>(), registry.tick(now = 6000, graceMs = 5000))
        assertEquals(3444, registry.snapshot().single().port)
        assertEquals(1, registry.candidates("h_1").size)
    }

    @Test
    fun lateResolveOrLateLossFromOldPortCannotOverrideOrRemoveNewPort() {
        val registry = LanRegistry()
        registry.onResolved("h_1", "书房电脑", "1.0", "192.168.1.8", 3443, seq = 1, now = 100)
        registry.onResolved("h_1", "书房电脑", "1.0", "192.168.1.8", 3445, seq = 3, now = 300)
        // A late stale resolve for the old port must not become preferred or duplicate the primary row.
        registry.onResolved("h_1", "旧端口", "0.9", "192.168.1.8", 3443, seq = 1, now = 400)
        val row = registry.snapshot().single()
        assertEquals(3445, row.port)
        assertEquals("书房电脑", row.name)
        // Late loss event tied to an already superseded sequence is ignored.
        assertFalse(registry.onLost("h_1", now = 450, host = "192.168.1.8", port = 3445, expectedSeq = 1))
        assertEquals(true, registry.snapshot().single().present)
        assertEquals(3445, registry.snapshot().single().port)
    }

    @Test
    fun sameNameRebuildLossKeepsCandidateThroughGraceAndRevivesOnRediscovery() {
        val registry = LanRegistry()
        registry.onResolved(
            "h_1", "书房电脑", "1.0", "192.168.1.8", 3443,
            serviceName = "xgrass-h_1", seq = 1, now = 100,
        )
        registry.onResolved(
            "h_1", "书房电脑", "1.1", "192.168.1.8", 3444,
            serviceName = "xgrass-h_1", seq = 2, now = 200,
        )
        // Same-name lost event is ambiguous: mark the mapped endpoint lost without removing it.
        assertTrue(registry.onLost("h_1", now = 300, host = "192.168.1.8", port = 3444, expectedSeq = 2))
        val lost = registry.snapshot().single()
        assertEquals(false, lost.present)
        assertEquals(3444, lost.port)
        assertEquals(300L, lost.lostAt)
        assertEquals(emptyList<String>(), registry.tick(now = 5_299, graceMs = 5_000))
        // Rediscovery within the 5s grace revives the same instance.
        registry.onResolved(
            "h_1", "书房电脑", "1.1", "192.168.1.8", 3444,
            serviceName = "xgrass-h_1", seq = 3, now = 5_400,
        )
        val revived = registry.snapshot().single()
        assertEquals(true, revived.present)
        assertNull(revived.lostAt)
        assertEquals(emptyList<String>(), registry.tick(now = 20_000, graceMs = 5_000))
        // If it stays absent past grace, it is finally removed.
        assertTrue(registry.onLost("h_1", now = 21_000, host = "192.168.1.8", port = 3444, expectedSeq = 3))
        assertEquals(listOf("h_1"), registry.tick(now = 26_000, graceMs = 5_000))
        assertTrue(registry.snapshot().isEmpty())
    }

    @Test
    fun conflictClearsAfterConflictingHostDisappearsAndAllowsReverification() {
        val registry = LanRegistry()
        assertTrue(registry.onResolved("h_1", "真实节点", "1.0", "192.168.1.8", 3443, seq = 1, now = 100))
        assertFalse(registry.onResolved("h_1", "伪造节点", "1.0", "192.168.1.99", 3443, seq = 2, now = 200))
        val conflict = registry.snapshot().single()
        assertEquals(true, conflict.conflict)
        assertEquals("192.168.1.8", conflict.host)

        // Conflicting host's loss clears the conflict while the real host remains usable.
        assertTrue(registry.onLost("h_1", now = 300, host = "192.168.1.99", port = 3443))
        val resolved = registry.snapshot().single()
        assertEquals(false, resolved.conflict)
        assertEquals("192.168.1.8", resolved.host)
        assertEquals(true, resolved.present)
        assertTrue(registry.onResolved("h_1", "真实节点", "1.1", "192.168.1.8", 3443, seq = 3, now = 400))
        assertEquals(false, registry.snapshot().single().conflict)
    }

    @Test
    fun networkSwitchClearsOldCandidatesButDoesNotTouchBindings() {
        val store = MemorySecureStore()
        val binding = LanBinding("h_1", "书房电脑", "192.168.1.8", 3443, certPem = "PEM", token = "xg_key")
        assertTrue(store.saveLanBinding(binding))
        val registry = LanRegistry()
        registry.onResolved("h_1", "真实节点", "1.0", "192.168.1.8", 3443, seq = 1, now = 100)
        registry.onResolved("h_1", "伪造节点", "1.0", "192.168.1.99", 3443, seq = 2, now = 200)
        registry.clear()
        assertTrue(registry.snapshot().isEmpty())
        // A new network may resolve the same harness id on a new host without stale conflict state.
        assertTrue(registry.onResolved("h_1", "书房电脑", "1.0", "10.0.0.5", 3443, seq = 3, now = 300))
        val row = registry.snapshot().single()
        assertEquals(false, row.conflict)
        assertEquals("10.0.0.5", row.host)
        // Binding and saved key remain available (old route still remembered until verified).
        assertEquals("xg_key", store.lanBinding("h_1")?.token)
        assertEquals("192.168.1.8", store.lanBinding("h_1")?.host)
    }

    @Test
    fun sameTargetRefreshKeepsSingleRowAndRevivesLostRow() {
        val registry = LanRegistry()
        registry.onResolved("h_1", "书房电脑", "1.0", "192.168.1.8", 3443)
        registry.onResolved("h_1", "书房电脑-新名", "1.1", "192.168.1.8", 3443)
        assertEquals(1, registry.snapshot().size)
        val updated = registry.snapshot().single()
        assertEquals("书房电脑-新名", updated.name)
        assertEquals("1.1", updated.version)
        assertEquals(true, updated.present)

        registry.onLost("h_1", now = 1000)
        assertEquals(false, registry.snapshot().single().present)
        registry.onResolved("h_1", "书房电脑", "1.1", "192.168.1.8", 3443)
        val revived = registry.snapshot().single()
        assertEquals(true, revived.present)
        assertNull(revived.lostAt)
    }
}

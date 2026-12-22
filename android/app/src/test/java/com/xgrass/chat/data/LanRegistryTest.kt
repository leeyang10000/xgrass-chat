package com.xgrass.chat.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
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

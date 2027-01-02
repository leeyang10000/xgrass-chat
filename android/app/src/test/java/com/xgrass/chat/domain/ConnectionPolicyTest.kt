package com.xgrass.chat.domain

import com.xgrass.chat.data.ErrorSource
import com.xgrass.chat.data.HarnessError
import com.xgrass.chat.data.RequestPhase
import com.xgrass.chat.data.KEY_LAST_CONNECTION
import com.xgrass.chat.data.LanBinding
import com.xgrass.chat.data.LastConnection
import com.xgrass.chat.data.MemorySecureStore
import com.xgrass.chat.data.NodeRoute
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ConnectionPolicyTest {
    private val home = LanBinding("home", "Home", "node.local", 443, certPem = "pin", token = "xg_secret")
    private val work = home.copy(harnessId = "work", host = "work.local")

    @Test fun deviceDefaultDoesNotPointAtThePhone() {
        val loopback = "http://127.0.0.1:3100"
        assertEquals(PRODUCTION_SERVER, defaultServerUrl(loopback, debug = true, emulator = false))
        assertEquals(loopback, defaultServerUrl(loopback, debug = true, emulator = true))
        assertEquals(PRODUCTION_SERVER, defaultServerUrl(PRODUCTION_SERVER, debug = false, emulator = true))
    }

    @Test fun restoreUsesExactHistoryAndOnlyUnambiguousLegacyBindings() {
        val both = listOf(home, work)
        assertNull(selectLocalRestore(null, both, false, null))
        assertEquals(home, selectLocalRestore(null, listOf(home), false, null)?.binding)
        assertNull(selectLocalRestore(null, listOf(home), true, null))
        assertEquals(work, selectLocalRestore(null, both, true, "work")?.binding)
        assertNull(selectLocalRestore(LastConnection("claimed", "home"), both, true, "home"))
        assertNull(selectLocalRestore(LastConnection("embedded", "phone"), both, false, null))
        assertNull(selectLocalRestore(LastConnection("lan", "gone"), listOf(work), false, null))
        assertEquals(home, selectLocalRestore(LastConnection("lan", "home"), both, true, "work")?.binding)
    }

    @Test fun savedOriginFirstThenSameHostHttpsOnly() {
        val binding = home.copy(routes = listOf(
            NodeRoute("https", "NODE.LOCAL", 8443), NodeRoute("http", "node.local", 8888),
            NodeRoute("https", "other.local", 443), NodeRoute("https", "node.local", 443),
            NodeRoute("https", "node.local", 8889, manual = true),
        ))
        assertEquals(listOf(443, 8443), LocalRestoreTarget(binding, false).routes().map { it.port })
        assertEquals(listOf(443, 8443), LocalRestoreTarget(binding.copy(token = null), false).routes().map { it.port })
        assertTrue(LocalRestoreTarget(binding.copy(needsReentry = true), false).routes().isEmpty())
        assertTrue(LocalRestoreTarget(binding.copy(certHost = "elsewhere"), false).routes().isEmpty())
        assertTrue(LocalRestoreTarget(binding.copy(certPem = null), false).routes().isEmpty())
    }

    @Test fun manualBasePathAndIndependentAssociationsSurviveRoundTrip() {
        val merged = home.withVerifiedRoute("https", home.host, 443, "pin", "Home", asManualRoute = true, manualPath = "/office")
        val binding = LanBinding.fromJson(merged.toJson())
        val entry = binding.manualEntries().single()
        assertEquals("https://node.local:443/office", entry.origin)
        assertEquals("", entry.token)
        assertTrue(LocalRestoreTarget(binding, true, "missing").routes().isEmpty())
        assertEquals(entry.origin, LocalRestoreTarget(binding, true, entry.id).routes().single().manualOrigin)
        val lanOnly = binding.withoutAssociation(entry.id)!!
        assertTrue(lanOnly.manualEntries().isEmpty())
        assertEquals(home.token, lanOnly.token)
        assertNull(lanOnly.withoutAssociation(null))
        val manualOnly = binding.withoutAssociation(null)!!
        assertEquals(entry, manualOnly.manualEntries().single())
        assertTrue(LocalRestoreTarget(manualOnly, false).routes().isEmpty())
        assertNull(manualOnly.withoutAssociation(entry.id))
    }

    @Test fun lastConnectionNeverContainsACredentialAndIsIndependentOfServerHistory() {
        val store = MemorySecureStore()
        store.setLastDevice("https://a.example", "alice", "work")
        val last = LastConnection("manual", home.harnessId, home.primaryRoute().key())
        store.setLastConnection(last)
        assertEquals(last, store.lastConnection())
        assertFalse(store.getPref(KEY_LAST_CONNECTION).contains(home.token!!))
        store.setLastConnection(null)
        assertNull(store.lastConnection())
        assertEquals("work", store.lastDevice("https://a.example", "alice"))
        store.setLastConnection(LastConnection("embedded", "phone-h"))
        assertEquals(LastConnection("embedded", "phone-h"), store.lastConnection())
    }

    @Test fun relayFallbackRequiresTypedNetworkFailure() {
        assertTrue(HarnessError("连接超时", network = true, code = "network_error", source = ErrorSource.NETWORK).isUnreachable())
        assertFalse(HarnessError("bad pin", network = true, certificate = true, source = ErrorSource.TLS).isUnreachable())
        assertFalse(HarnessError("bad id", code = "identity_mismatch").isUnreachable())
        assertFalse(HarnessError("offline", network = true, status = 401, code = "network_error", source = ErrorSource.NETWORK).isUnreachable())
    }

    @Test fun relayFallbackAllowsTlsOrAuthPhaseNetworkWithoutHttpStatus() {
        assertTrue(
            HarnessError("timeout", network = true, code = "network_error", source = ErrorSource.NETWORK, phase = RequestPhase.TLS)
                .isFallbackEligible(),
        )
        assertTrue(
            HarnessError("auth timeout", network = true, code = "network_error", source = ErrorSource.NETWORK, phase = RequestPhase.AUTH)
                .isFallbackEligible(),
        )
        assertTrue(
            HarnessError("tls handshake", phase = RequestPhase.TLS).isFallbackEligible(),
        )
        assertTrue(
            HarnessError("bad pin", network = true, certificate = true, source = ErrorSource.TLS, phase = RequestPhase.TLS)
                .isFallbackEligible(),
        )
        assertTrue(
            HarnessError("节点 TLS 证书不受信任", code = "tls_certificate", certificate = true, source = ErrorSource.TLS)
                .isFallbackEligible(),
        )
        assertTrue(
            HarnessError("origin not allowed", status = 403, code = "forbidden_origin").isFallbackEligible(),
        )
        assertFalse(HarnessError("bad id", code = "identity_mismatch", phase = RequestPhase.AUTH).isFallbackEligible())
        assertFalse(
            HarnessError("offline", network = true, status = 401, code = "network_error", source = ErrorSource.NETWORK)
                .isFallbackEligible(),
        )
        assertFalse(
            HarnessError("credential type", status = 403, code = "forbidden").isFallbackEligible(),
        )
    }
}

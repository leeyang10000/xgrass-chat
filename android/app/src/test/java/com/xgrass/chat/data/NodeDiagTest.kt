package com.xgrass.chat.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NodeDiagTest {
    @Test
    fun pathTemplateKeepsApiRouteAndRedactsTrailingIds() {
        assertEquals("/api/meta", NodeDiag.pathTemplate("/api/meta"))
        assertEquals("/api/history", NodeDiag.pathTemplate("/api/history?beforeSeq=12"))
        assertEquals("/api/node/keys/*", NodeDiag.pathTemplate("/api/node/keys/abc"))
        assertEquals("/api/files/*", NodeDiag.pathTemplate("/api/files/secret/name"))
        assertEquals("/", NodeDiag.pathTemplate("/"))
        assertEquals("/apps/*", NodeDiag.pathTemplate("/apps/__launch/exchange"))
    }

    @Test
    fun redactedHarnessIdOnlyKeepsTail() {
        assertEquals("-", NodeDiag.redactedHarnessId(null))
        assertEquals("-", NodeDiag.redactedHarnessId("  "))
        assertEquals("…ABCDEF", NodeDiag.redactedHarnessId("h_01JTESTABCDEF"))
        assertEquals("…h_1", NodeDiag.redactedHarnessId("h_1"))
    }

    @Test
    fun sanitizeStripsBearerTokensAndNeverLeavesKeyMaterial() {
        val raw = NodeDiag.sanitize("Bearer xg_secret_node_key xs_session xra_ticket")
        assertFalse(raw.contains("xg_secret"))
        assertFalse(raw.contains("xs_session"))
        assertFalse(raw.contains("xra_ticket"))
        assertTrue(raw.contains("Bearer ***"))
        val captured = ArrayList<String>()
        NodeDiag.sink = { captured.add(it) }
        try {
            NodeDiag.logRequest(
                requestId = "11111111-2222-3333-4444-555555555555",
                method = "GET",
                path = "/api/chat",
                phase = RequestPhase.BUSINESS,
                attachedAuth = true,
                status = 401,
                source = ErrorSource.NODE,
                harnessId = "h_01JTESTABCDEF",
                entry = "lan",
            )
            val line = captured.single()
            assertTrue(line.contains("authed=true"))
            assertFalse(line.contains("phase=auth"))
            assertTrue(line.contains("phase=business"))
            assertTrue(line.contains("harness=…ABCDEF"))
            assertTrue(line.contains("path=/api/chat"))
            assertFalse(line.contains("xg_"))
            assertFalse(line.contains("Bearer "))
        } finally {
            NodeDiag.sink = null
        }
    }
}

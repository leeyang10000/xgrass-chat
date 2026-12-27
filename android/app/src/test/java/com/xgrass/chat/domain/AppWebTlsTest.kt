package com.xgrass.chat.domain

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AppWebTlsTest {
    @Test
    fun sessionPinIsOnlyEvaluatedForTheExpectedHost() {
        val origin = "https://192.168.1.8:3443"
        assertTrue(AppWebTls.hostMatches("192.168.1.8", 3443, origin))
        assertTrue(AppWebTls.hostMatches("192.168.1.8", 0, origin))
        assertFalse(AppWebTls.hostMatches("evil.example", 3443, origin))
        assertFalse(AppWebTls.hostMatches("192.168.1.8", 443, origin))
        assertEquals(
            AppWebTls.Decision.SystemDefault,
            AppWebTls.decision("192.168.1.8", 3443, origin, null),
        )
        assertEquals(
            AppWebTls.Decision.SystemDefault,
            AppWebTls.decision("192.168.1.8", 3443, origin, "   "),
        )
        assertEquals(
            AppWebTls.Decision.EvaluatePin,
            AppWebTls.decision(
                "192.168.1.8",
                3443,
                origin,
                "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----",
            ),
        )
        assertEquals(
            AppWebTls.Decision.Cancel,
            AppWebTls.decision(
                "evil.example",
                3443,
                origin,
                "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----",
            ),
        )
        assertEquals(
            AppWebTls.Decision.SystemDefault,
            AppWebTls.decision("node.example", 443, "https://node.example", null),
        )
    }
}

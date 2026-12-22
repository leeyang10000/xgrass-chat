package com.xgrass.chat.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LanDiscoveryTypeTest {
    @Test
    fun browseTypeOmitsLocalSuffixForAndroidNsd() {
        assertEquals("_xgrass-harness._tcp.", LanDiscoveryManager.SERVICE_TYPE)
        assertFalse(LanDiscoveryManager.SERVICE_TYPE.contains(".local", ignoreCase = true))
    }

    @Test
    fun matchesLocalSuffixReturnedByDiscoveryCallback() {
        assertTrue(matchesNsdServiceType("_xgrass-harness._tcp.local."))
        assertTrue(matchesNsdServiceType("_xgrass-harness._tcp.local"))
    }

    @Test
    fun matchesWithoutLocalSuffix() {
        assertTrue(matchesNsdServiceType("_xgrass-harness._tcp."))
        assertTrue(matchesNsdServiceType("_xgrass-harness._tcp"))
        assertTrue(matchesNsdServiceType(XGRASS_NSD_BROWSE_TYPE))
    }

    @Test
    fun matchesOneLeadingDotAndOptionalTrailingDots() {
        assertTrue(matchesNsdServiceType("._xgrass-harness._tcp."))
        assertTrue(matchesNsdServiceType("._xgrass-harness._tcp.local."))
        assertTrue(matchesNsdServiceType("_xgrass-harness._tcp.."))
        assertTrue(matchesNsdServiceType("_xgrass-harness._tcp.local", expected = "._xgrass-harness._tcp.local."))
        assertFalse(matchesNsdServiceType(".._xgrass-harness._tcp."))
    }

    @Test
    fun rejectsExtraDomainsAndOtherProtocols() {
        assertFalse(matchesNsdServiceType("_xgrass-harness._tcp.example.local."))
        assertFalse(matchesNsdServiceType("_xgrass-harness._tcp.local.local"))
        assertFalse(matchesNsdServiceType("_xgrass-harness._tcp.example."))
        assertFalse(matchesNsdServiceType("_xgrass-harness._tcp.local.evil"))
        assertFalse(matchesNsdServiceType("local"))
        assertFalse(matchesNsdServiceType("."))
    }

    @Test
    fun matchesCaseInsensitively() {
        assertTrue(matchesNsdServiceType("_XGRASS-HARNESS._TCP.LOCAL."))
        assertTrue(matchesNsdServiceType("_Xgrass-Harness._Tcp."))
        assertTrue(matchesNsdServiceType("_xgrass-harness._tcp.", expected = XGRASS_SERVICE_TYPE))
    }

    @Test
    fun rejectsOtherServiceTypesAndBlank() {
        assertFalse(matchesNsdServiceType("_http._tcp.local."))
        assertFalse(matchesNsdServiceType("_xgrass-harness._udp.local."))
        assertFalse(matchesNsdServiceType("_xgrass-harness._tcp.local.evil"))
        assertFalse(matchesNsdServiceType(""))
        assertFalse(matchesNsdServiceType(null))
    }
}

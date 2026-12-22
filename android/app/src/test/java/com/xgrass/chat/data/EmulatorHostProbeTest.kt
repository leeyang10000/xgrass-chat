package com.xgrass.chat.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class EmulatorHostProbeTest {
    @Test
    fun loopbackHostsIncludeEmulatorAlias() {
        assertTrue(isLoopbackHost("127.0.0.1"))
        assertTrue(isLoopbackHost("localhost"))
        assertTrue(isLoopbackHost("::1"))
        assertTrue(isLoopbackHost("[::1]"))
        assertTrue(isLoopbackHost("10.0.2.2"))
        assertTrue(isLoopbackOrigin("http://10.0.2.2:3000"))
        assertTrue(isLoopbackOrigin("http://127.0.0.1:3000"))
        assertFalse(isLoopbackHost("192.168.1.8"))
        assertFalse(isLoopbackOrigin("https://node.example.com"))
    }

    @Test
    fun emulatorFingerprintsMatchAvdAndGoldfish() {
        assertTrue(
            isEmulatorDevice(
                fingerprint = "generic/sdk_gphone64_x86_64/emulator:35/dev-keys",
                model = "sdk_gphone64_x86_64",
                manufacturer = "Google",
                hardware = "ranchu",
                product = "sdk_gphone64_x86_64",
            ),
        )
        assertTrue(
            isEmulatorDevice(
                fingerprint = "google/sdk_phone_x86_64/generic_x86_64:33",
                model = "Android SDK built for x86_64",
                manufacturer = "unknown",
                hardware = "goldfish",
                product = "sdk_phone_x86_64",
            ),
        )
        assertFalse(
            isEmulatorDevice(
                fingerprint = "google/tokay/tokay:16/BP2A.250605.031.A3/release-keys",
                model = "Pixel 9",
                manufacturer = "Google",
                hardware = "tokay",
                product = "tokay",
            ),
        )
    }

    @Test
    fun emulatorTreatsAnyNetworkAsDiscoveryAvailable() {
        assertTrue(lanDiscoveryNetworkAvailable(hasInternet = false, wifiOrEthernet = false, emulator = true))
        assertFalse(lanDiscoveryNetworkAvailable(hasInternet = true, wifiOrEthernet = false, emulator = false))
        assertTrue(lanDiscoveryNetworkAvailable(hasInternet = true, wifiOrEthernet = true, emulator = false))
    }

    @Test
    fun probeOriginsPreferAdbReverseThenHostAlias() {
        assertEquals(
            listOf("http://127.0.0.1:3000", "http://10.0.2.2:3000"),
            emulatorHostProbeOrigins(),
        )
        assertTrue(looksLikeHarnessProbeStatus(401))
        assertTrue(looksLikeHarnessProbeStatus(403))
        assertFalse(looksLikeHarnessProbeStatus(200))
        assertFalse(looksLikeHarnessProbeStatus(404))
    }

    @Test
    fun emulatorHostRowIsHttpLoopbackAndSkipsIdentity() {
        val row = emulatorHostLanRow("http://10.0.2.2:3000")!!
        assertEquals(EMULATOR_HOST_HARNESS_ID, row.harnessId)
        assertEquals("http", row.scheme)
        assertEquals("10.0.2.2", row.host)
        assertEquals(3000, row.port)
        assertTrue(row.skipIdentityCheck)
        assertEquals("http://10.0.2.2:3000", row.origin)
        assertNull(emulatorHostLanRow("https://10.0.2.2:3000"))
        assertNull(emulatorHostLanRow("http://192.168.1.8:3000"))
    }

    @Test
    fun probeResponseRequiresHarnessChallengeForUnauthorized() {
        assertTrue(looksLikeHarnessProbeResponse(401, "Bearer realm=\"xgrass-harness\""))
        assertTrue(looksLikeHarnessProbeResponse(401, "bearer realm=\"XGRASS-HARNESS\""))
        assertFalse(looksLikeHarnessProbeResponse(401, null))
        assertFalse(looksLikeHarnessProbeResponse(401, "Basic realm=\"other\""))
        assertFalse(looksLikeHarnessProbeResponse(200, null))
        assertFalse(looksLikeHarnessProbeResponse(404, null))
        assertTrue(looksLikeHarnessProbeResponse(403, null))
    }

    @Test
    fun probeClassificationDistinguishesMappingServiceAndResponse() {
        val adb = emulatorHostProbeOrigins()[0]
        val alias = emulatorHostProbeOrigins()[1]
        assertEquals("adb_reverse", emulatorProbeOriginKind(adb))
        assertEquals("host_alias", emulatorProbeOriginKind(alias))

        assertEquals(
            EmulatorProbeStatus.CONNECTED,
            classifyEmulatorProbe(listOf(EmulatorProbeAttempt(adb, EmulatorAttemptKind.SUCCESS, 401))).status,
        )
        val fallback = classifyEmulatorProbe(
            listOf(
                EmulatorProbeAttempt(adb, EmulatorAttemptKind.CONNECTION_REFUSED),
                EmulatorProbeAttempt(alias, EmulatorAttemptKind.SUCCESS, 401),
            ),
        )
        assertEquals(EmulatorProbeStatus.CONNECTED, fallback.status)
        assertEquals(alias, fallback.origin)

        assertEquals(
            EmulatorProbeStatus.MAPPING_MISSING,
            classifyEmulatorProbe(
                listOf(
                    EmulatorProbeAttempt(adb, EmulatorAttemptKind.CONNECTION_REFUSED),
                    EmulatorProbeAttempt(alias, EmulatorAttemptKind.CONNECTION_REFUSED),
                ),
            ).status,
        )
        assertEquals(
            EmulatorProbeStatus.SERVICE_UNAVAILABLE,
            classifyEmulatorProbe(
                listOf(
                    EmulatorProbeAttempt(adb, EmulatorAttemptKind.IO_ERROR),
                    EmulatorProbeAttempt(alias, EmulatorAttemptKind.CONNECTION_REFUSED),
                ),
            ).status,
        )
        assertEquals(
            EmulatorProbeStatus.RESPONSE_MISMATCH,
            classifyEmulatorProbe(
                listOf(EmulatorProbeAttempt(adb, EmulatorAttemptKind.RESPONSE_MISMATCH, 200)),
            ).status,
        )
        assertEquals(
            EmulatorProbeStatus.UNKNOWN,
            classifyEmulatorProbe(emptyList()).status,
        )
    }
}

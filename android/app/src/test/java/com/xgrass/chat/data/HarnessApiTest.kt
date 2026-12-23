package com.xgrass.chat.data

import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test

class HarnessApiTest {
    private lateinit var server: MockWebServer

    @Before
    fun setUp() {
        server = MockWebServer()
        server.start(java.net.InetAddress.getByName("127.0.0.1"), 0)
    }

    @After
    fun tearDown() {
        server.shutdown()
    }

    private fun resource(name: String): String =
        javaClass.classLoader!!.getResourceAsStream(name)!!.bufferedReader().use { it.readText() }

    private fun jsonResponse(body: String, code: Int = 200): MockResponse =
        MockResponse().setResponseCode(code).setHeader("Content-Type", "application/json").setBody(body)

    private fun origin(): String = "http://127.0.0.1:${server.port}"

    @Test
    fun probeNodeMetaVerifiesProtocolIdentityAndBearerHeader() {
        server.enqueue(jsonResponse(resource("meta.json")))
        val meta = runBlocking {
            HarnessApi.probeNodeMeta(origin(), "xg_test_key", expectedHarnessId = "h_01J00000000000000000000000", allowLoopbackHttp = true)
        }
        assertEquals(1, meta.protocolVersion)
        assertEquals("h_01J00000000000000000000000", meta.harnessId)
        assertEquals(true, meta.capabilities["xgrass_relay_v1"])
        assertEquals(false, meta.capabilities["relay"])
        assertNull(meta.capabilities["frp_http_v1"])
        val req = server.takeRequest()
        assertEquals("/api/meta", req.path)
        assertEquals("Bearer xg_test_key", req.getHeader("Authorization"))
        assertNull(req.getHeader("Cookie"))
    }

    @Test
    fun pathBasedRelayBasePrefixesApiPathsAndAuth() {
        server.enqueue(jsonResponse(resource("meta.json")))
        val base = "${origin()}/n/xgrass-abc"
        val meta = runBlocking {
            HarnessApi.probeNodeMeta(base, "xg_test_key", allowLoopbackHttp = true)
        }
        assertEquals("h_01J00000000000000000000000", meta.harnessId)
        val req = server.takeRequest()
        assertEquals("/n/xgrass-abc/api/meta", req.path)
        assertEquals("Bearer xg_test_key", req.getHeader("Authorization"))
    }

    @Test
    fun probeNodeMetaRejectsIdentityAndProtocolMismatch() {
        server.enqueue(jsonResponse(resource("meta.json")))
        try {
            runBlocking { HarnessApi.probeNodeMeta(origin(), "xg_key", expectedHarnessId = "h_other", allowLoopbackHttp = true) }
            fail("expected identity mismatch")
        } catch (e: HarnessError) {
            assertEquals("identity_mismatch", e.code)
        }
        server.enqueue(jsonResponse("""{"harness_id":"h_1","protocol_version":2,"capabilities":{}}"""))
        try {
            runBlocking { HarnessApi.probeNodeMeta(origin(), "xg_key", allowLoopbackHttp = true) }
            fail("expected protocol mismatch")
        } catch (e: HarnessError) {
            assertEquals("protocol_mismatch", e.code)
        }
        server.enqueue(jsonResponse("""{"protocol_version":1}"""))
        try {
            runBlocking { HarnessApi.probeNodeMeta(origin(), "xg_key", allowLoopbackHttp = true) }
            fail("expected invalid meta")
        } catch (e: HarnessError) {
            assertEquals("invalid_meta", e.code)
        }
    }

    @Test
    fun unauthorizedAndForbiddenKeepAuthStatusAndCode() {
        server.enqueue(jsonResponse(resource("error_unauthorized.json"), 401))
        try {
            runBlocking { HarnessApi(origin(), "xg_bad", allowLoopbackHttp = true).fetchMeta() }
            fail("expected 401")
        } catch (e: HarnessError) {
            assertEquals(401, e.status)
            assertEquals("unauthorized", e.code)
            assertFalse(e.network)
        }
        server.enqueue(jsonResponse(resource("error_forbidden.json"), 403))
        try {
            runBlocking { HarnessApi(origin(), "xg_key", allowLoopbackHttp = true).getJson("/api/settings") }
            fail("expected 403")
        } catch (e: HarnessError) {
            assertEquals(403, e.status)
            assertEquals("forbidden", e.code)
        }
        // Legacy {error: "..."} envelope stays supported.
        server.enqueue(jsonResponse("""{"error":"invalid_key: bad"}""", 401))
        try {
            runBlocking { HarnessApi(origin(), "xg_bad", allowLoopbackHttp = true).fetchMeta() }
            fail("expected 401")
        } catch (e: HarnessError) {
            assertEquals(401, e.status)
            assertEquals("invalid_key", e.code)
        }
    }

    @Test
    fun redirectsAreNeverFollowedSoCredentialsNeverCrossOrigins() {
        val target = MockWebServer()
        target.start(java.net.InetAddress.getByName("127.0.0.1"), 0)
        try {
            server.enqueue(MockResponse().setResponseCode(302).addHeader("Location", "http://127.0.0.1:${target.port}/steal"))
            try {
                runBlocking { HarnessApi(origin(), "xg_secret", allowLoopbackHttp = true).getJson("/api/meta") }
                fail("expected redirect rejection")
            } catch (e: HarnessError) {
                assertEquals(302, e.status)
            }
            assertEquals(0, target.requestCount)
            assertEquals("Bearer xg_secret", server.takeRequest().getHeader("Authorization"))
        } finally {
            target.shutdown()
        }
    }

    @Test
    fun attachmentUsesEncodedControlledPathAndAuthHeaderAndLimit() {
        server.enqueue(
            MockResponse().setResponseCode(200).setHeader("Content-Type", "text/plain").setBody("hello"),
        )
        val api = HarnessApi(origin(), "xg_key", allowLoopbackHttp = true)
        val result = runBlocking { api.fetchAttachment("/workspace/周报 一.md") }
        assertEquals("hello", String(result.bytes))
        assertEquals("text/plain", result.contentType)
        val req = server.takeRequest()
        assertTrue(req.path!!.startsWith("/api/attachment?path="))
        assertFalse(req.path!!.contains("xg_key"))
        assertEquals("Bearer xg_key", req.getHeader("Authorization"))
        assertTrue(api.mediaUrl("/a b.mp4").contains("%20"))

        // Oversized Content-Length is rejected before reading the body.
        server.enqueue(MockResponse().setResponseCode(200).setHeader("Content-Length", (HarnessApi.MAX_DOCUMENT_BYTES + 10).toString()))
        try {
            runBlocking { api.fetchAttachment("/big.bin") }
            fail("expected too_large")
        } catch (e: HarnessError) {
            assertEquals("too_large", e.code)
        }
    }

    @Test
    fun archiveListRequestsMetadataRouteEncodesWindowsPathAndMapsErrors() {
        server.enqueue(
            jsonResponse(
                """{"format":"zip","entries":[{"name":"src/main.rs","size":12,"compressedSize":8,"directory":false,"unsafe":false}],"truncated":false,"encrypted":false}"""
            )
        )
        val api = HarnessApi(origin(), "xg_key", allowLoopbackHttp = true)
        val listing = runBlocking { api.archiveList("C:\\Users\\Administrator\\uploads\\bundle.zip") }
        assertEquals("zip", listing.format)
        assertEquals(1, listing.entries.size)
        assertEquals("src/main.rs", listing.entries[0].name)
        assertEquals(12L, listing.entries[0].size)
        assertEquals(8L, listing.entries[0].compressedSize)
        assertFalse(listing.truncated)
        assertFalse(listing.encrypted)
        val req = server.takeRequest()
        assertEquals(
            "/api/attachment/archive?path=C%3A%2FUsers%2FAdministrator%2Fuploads%2Fbundle.zip",
            req.path,
        )
        assertFalse(req.path!!.contains("%5C"))
        assertEquals("Bearer xg_key", req.getHeader("Authorization"))

        server.enqueue(
            jsonResponse("""{"code":"unsupported_archive","message":"unsupported archive format"}""", 415)
        )
        try {
            runBlocking { api.archiveList("C:\\uploads\\bundle.rar") }
            fail("expected unsupported_archive")
        } catch (e: HarnessError) {
            assertEquals(415, e.status)
            assertEquals("unsupported_archive", e.code)
        }
        server.enqueue(
            jsonResponse("""{"code":"invalid_archive","message":"invalid archive"}""", 400)
        )
        try {
            runBlocking { api.archiveList("C:\\uploads\\broken.zip") }
            fail("expected invalid_archive")
        } catch (e: HarnessError) {
            assertEquals(400, e.status)
            assertEquals("invalid_archive", e.code)
        }
    }

    @Test
    fun invalidUrlsAndCleartextNonLoopbackAreRejected() {
        try {
            HarnessApi("http://192.168.1.2:3443", "xg", null, allowLoopbackHttp = false)
            fail("expected https requirement")
        } catch (e: HarnessError) {
            assertEquals("insecure_origin", e.code)
        }
        try {
            runBlocking { HarnessApi("https://example.com", "xg").getJson("http://evil.example/api/meta") }
            fail("expected relative path requirement")
        } catch (e: HarnessError) {
            assertEquals("invalid_node_url", e.code)
        }
        // Loopback HTTP is allowed only with explicit debug flag.
        assertNotNull(HarnessApi("http://127.0.0.1:3100", "xg", null, allowLoopbackHttp = true))
        assertNotNull(HarnessApi("http://10.0.2.2:3000", "xg", null, allowLoopbackHttp = true))
        try {
            HarnessApi("http://10.0.2.2:3000", "xg", null, allowLoopbackHttp = false)
            fail("expected https requirement")
        } catch (e: HarnessError) {
            assertEquals("insecure_origin", e.code)
        }
    }

    @Test
    fun sslFailureKeepsHandshakeAlertsAsReachabilityErrors() {
        val handshake = HarnessApi.sslFailure("tlsv1 alert internal error")
        assertEquals("network_error", handshake.code)
        assertTrue(handshake.network)
        assertFalse(handshake.certificate)
        assertTrue(handshake.message!!.contains("tlsv1 alert internal error"))
        assertFalse(handshake.message!!.contains("证书不受信任"))

        val trust = HarnessApi.sslFailure("java.security.cert.CertPathValidatorException: PKIX path building failed")
        assertEquals("tls_certificate", trust.code)
        assertTrue(trust.certificate)
        assertTrue(trust.message!!.contains("证书不受信任"))
    }
}



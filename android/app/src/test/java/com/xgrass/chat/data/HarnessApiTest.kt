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
        val requestId = req.getHeader("X-Xgrass-Request-Id")
        assertNotNull(requestId)
        assertTrue(requestId!!.isNotBlank())
        assertFalse(requestId.contains("xg_"))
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
        assertTrue(api.mediaUrl("/a b.mp4", hls = true).startsWith("/api/attachment/hls?path="))
        assertTrue(api.mediaUrl("/a b.mp4", hls = true).contains("%20"))
        assertTrue(api.cuesUrl("/a b.mp4").startsWith("/api/attachment/cues?path="))
        assertTrue(api.cuesUrl("/a b.mp4").contains("%20"))
        assertTrue(api.cueFileUrl("/a b.mp4", "sidecar:vtt").contains("/api/attachment/cues/file?"))
        assertTrue(api.cueFileUrl("/a b.mp4", "sidecar:vtt").contains("id=sidecar"))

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
    fun hlsPlaylistResponsesAreAbsolutizedToTheNodeOrigin() {
        val playlist = "#EXTM3U\n#EXTINF:2.0,\n/api/attachment/hls/seg?path=clip.mp4&name=seg_00000.ts\n"
        server.enqueue(
            MockResponse()
                .setResponseCode(200)
                .setHeader("Content-Type", "application/vnd.apple.mpegurl")
                .setBody(playlist),
        )
        val api = HarnessApi(origin(), "xg_key", allowLoopbackHttp = true)
        val response = api.client().newCall(
            okhttp3.Request.Builder().url(origin() + "/api/attachment/hls?path=clip.mp4").build(),
        ).execute()
        val body = response.body!!.string()
        assertTrue(body.contains(origin() + "/api/attachment/hls/seg?path=clip.mp4&name=seg_00000.ts"))
        assertFalse(body.lineSequence().any { it.startsWith("/api/") })
        val req = server.takeRequest()
        assertEquals("Bearer xg_key", req.getHeader("Authorization"))
    }

    @Test
    fun cueTracksListAndFileUseEncodedPathAndIgnoreUnsupportedNodes() {
        server.enqueue(
            jsonResponse(
                """{"tracks":[{"id":"sidecar:lrc","kind":"sidecar","label":"LRC","lang":"zh"},{"id":"embedded:0","kind":"embedded","label":"eng"}]}""",
            ),
        )
        val api = HarnessApi(origin(), "xg_key", allowLoopbackHttp = true)
        val tracks = runBlocking { api.listCueTracks("/山间 来信.mp3") }
        assertEquals(2, tracks.size)
        assertEquals("sidecar:lrc", tracks[0].id)
        assertEquals("sidecar", tracks[0].kind)
        val listReq = server.takeRequest()
        assertTrue(listReq.path!!.startsWith("/api/attachment/cues?path="))
        assertTrue(listReq.path!!.contains("%20") || listReq.path!!.contains("来信"))
        assertEquals("Bearer xg_key", listReq.getHeader("Authorization"))

        server.enqueue(MockResponse().setResponseCode(200).setHeader("Content-Type", "text/plain").setBody("[00:01.00]Hello"))
        val body = runBlocking { api.fetchCueFile("/山间 来信.mp3", "sidecar:lrc") }
        assertEquals("[00:01.00]Hello", body)
        val fileReq = server.takeRequest()
        assertTrue(fileReq.path!!.startsWith("/api/attachment/cues/file?"))
        assertTrue(fileReq.path!!.contains("id=sidecar"))

        server.enqueue(MockResponse().setResponseCode(404).setBody("""{"error":"not found"}"""))
        val missing = runBlocking { api.listCueTracks("/none.mp3") }
        assertTrue(missing.isEmpty())
    }

    @Test
    fun danmakuSearchEncodesPathAndDropsInvalidHits() {
        server.enqueue(
            jsonResponse(
                """{"query":"巨人","results":[{"name":"ok","repo":"repo001","file":"01/aabbccddeeff00112233445566778899","size":12,"score":900},{"name":"bad","repo":"repo001","file":"../x"}]}""",
            ),
        )
        val api = HarnessApi(origin(), "xg_key", allowLoopbackHttp = true)
        val body = runBlocking { api.searchDanmaku("/山间 来信.mp4", "巨人") }
        assertEquals("巨人", body.query)
        assertEquals(1, body.results.size)
        assertEquals("ok", body.results[0].name)
        val req = server.takeRequest()
        assertTrue(req.path!!.startsWith("/api/attachment/danmaku/search?path="))
        assertTrue(req.path!!.contains("q="))
        assertEquals("Bearer xg_key", req.getHeader("Authorization"))
    }

    @Test
    fun danmakuSyncRejectsPathEscapingTargetsWithoutNetwork() {
        val api = HarnessApi(origin(), "xg_key", allowLoopbackHttp = true)
        try {
            runBlocking { api.syncDanmaku("/clip.mp4", "repo001", "../secret") }
            fail("expected invalid_danmaku_target")
        } catch (e: HarnessError) {
            assertEquals("invalid_danmaku_target", e.code)
        }
        assertEquals(0, server.requestCount)
    }

    @Test
    fun danmakuSyncPostsJsonAndReadsTrack() {
        server.enqueue(jsonResponse("""{"track":{"id":"sidecar:xml","kind":"danmaku","label":"XML"}}"""))
        val api = HarnessApi(origin(), "xg_key", allowLoopbackHttp = true)
        val track = runBlocking {
            api.syncDanmaku("/clip.mp4", "repo001", "01/aabbccddeeff00112233445566778899")
        }
        assertEquals("sidecar:xml", track.id)
        assertEquals("danmaku", track.kind)
        val req = server.takeRequest()
        assertEquals("/api/attachment/danmaku/sync", req.path)
        assertEquals("POST", req.method)
        assertTrue(req.body.readUtf8().contains("\"repo\":\"repo001\""))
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
    fun createKeyPostsToApiKeysWithOptionalTokenAndParsesFields() {
        val response =
            """{"revision":5,"key":{"id":"key_phone","name":"Phone","default":false},"token":"xg_generated_token_000000000000","token_once":true}"""
        server.enqueue(jsonResponse(response))
        val api = HarnessApi(origin(), "xg_key", allowLoopbackHttp = true)
        val generated = runBlocking { api.createKey("Phone") }
        assertEquals("key_phone", generated.id)
        assertEquals("Phone", generated.name)
        assertEquals("xg_generated_token_000000000000", generated.token)
        val req = server.takeRequest()
        assertEquals("POST", req.method)
        assertEquals("/api/keys", req.path)
        assertEquals("Bearer xg_key", req.getHeader("Authorization"))
        val body = Json.parseObject(req.body.readUtf8())!!
        assertEquals("Phone", body.str("name"))
        assertFalse(body.has("token"))

        val custom = "Newline1"
        server.enqueue(jsonResponse(response.replace("xg_generated_token_000000000000", custom)))
        val created = runBlocking { api.createKey("Custom", custom) }
        assertEquals(custom, created.token)
        val customReq = server.takeRequest()
        assertEquals("/api/keys", customReq.path)
        val customBody = Json.parseObject(customReq.body.readUtf8())!!
        assertEquals("Custom", customBody.str("name"))
        assertEquals(custom, customBody.str("token"))

        // Blank token is treated as omitted.
        server.enqueue(jsonResponse(response))
        runBlocking { api.createKey("Blank", "   ") }
        val blankBody = Json.parseObject(server.takeRequest().body.readUtf8())!!
        assertFalse(blankBody.has("token"))

        // Missing response fields are invalid_response.
        server.enqueue(jsonResponse("""{"revision":1,"key":{"id":"key_only_id"}}"""))
        try {
            runBlocking { api.createKey("Broken") }
            fail("expected invalid_response")
        } catch (e: HarnessError) {
            assertEquals("invalid_response", e.code)
        }
    }

    @Test
    fun createNodeManagedKeyPostsOptionalCustomToken() {
        val response =
            """{"revision":5,"key":{"id":"key_phone","name":"Phone","default":false},"token":"xg_generated_token_000000000000","token_once":true}"""
        server.enqueue(jsonResponse(response))
        val api = HarnessApi(origin(), "xg_key", allowLoopbackHttp = true)
        runBlocking { api.createNodeManagedKey("Phone") }
        val generated = Json.parseObject(server.takeRequest().body.readUtf8())!!
        assertEquals("Phone", generated.str("name"))
        assertFalse(generated.has("token"))

        val custom = "Newline1"
        server.enqueue(jsonResponse(response.replace("xg_generated_token_000000000000", custom)))
        val created = runBlocking { api.createNodeManagedKey("Custom", custom) }
        assertEquals(custom, created.token)
        val customReq = server.takeRequest()
        assertEquals("POST", customReq.method)
        assertEquals("/api/node/keys", customReq.path)
        val customBody = Json.parseObject(customReq.body.readUtf8())!!
        assertEquals("Custom", customBody.str("name"))
        assertEquals(custom, customBody.str("token"))

        server.enqueue(jsonResponse(response))
        runBlocking { api.createNodeManagedKey("Blank", "   ") }
        val blankBody = Json.parseObject(server.takeRequest().body.readUtf8())!!
        assertFalse(blankBody.has("token"))
    }

    @Test
    fun errorMetadataPreservesSourcePhaseStatusAndServerCode() {
        server.enqueue(jsonResponse("""{"code":"unauthorized","message":"missing or invalid node API key"}""", 401))
        try {
            runBlocking { HarnessApi(origin(), "xg_bad", allowLoopbackHttp = true).getJson("/api/settings") }
            fail("expected 401")
        } catch (e: HarnessError) {
            assertEquals(ErrorSource.NODE, e.source)
            assertEquals(RequestPhase.BUSINESS, e.phase)
            assertEquals(401, e.status)
            assertEquals("unauthorized", e.code)
            assertTrue(e.isNodeAuthRejected)
            assertFalse(e.isNodeForbidden)
        }

        server.enqueue(jsonResponse("""{"code":"forbidden","message":"this credential cannot manage node keys"}""", 403))
        try {
            runBlocking { HarnessApi(origin(), "xg_key", allowLoopbackHttp = true).getJson("/api/node/keys") }
            fail("expected 403")
        } catch (e: HarnessError) {
            assertEquals(ErrorSource.NODE, e.source)
            assertEquals(403, e.status)
            assertTrue(e.isNodeForbidden)
            assertFalse(e.isNodeAuthRejected)
        }

        server.enqueue(jsonResponse("""{"code":"auth_unavailable","message":"node authentication is temporarily unavailable"}""", 503))
        try {
            runBlocking { HarnessApi(origin(), "xg_key", allowLoopbackHttp = true).fetchMeta() }
            fail("expected 503")
        } catch (e: HarnessError) {
            assertEquals(503, e.status)
            assertEquals("auth_unavailable", e.code)
            assertEquals(RequestPhase.AUTH, e.phase)
            assertFalse(e.isNodeAuthRejected)
        }

        // SSE stage and response body are preserved without reclassifying as a transport error.
        server.enqueue(jsonResponse("""{"code":"unauthorized","message":"revoked"}""", 401))
        val eventsApi = HarnessApi(origin(), "xg_key", allowLoopbackHttp = true)
        var sseStatus: String? = null
        val job = eventsApi.subscribeEvents(
            scope = kotlinx.coroutines.CoroutineScope(kotlinx.coroutines.SupervisorJob() + kotlinx.coroutines.Dispatchers.IO),
            onStatus = { sseStatus = it },
            onEvent = {},
        )
        val deadline = System.currentTimeMillis() + 3_000
        while (sseStatus == null && System.currentTimeMillis() < deadline) Thread.sleep(10)
        job.cancel()
        assertEquals("unauthorized", sseStatus)
        // Drain the earlier three requests from the shared queue.
        repeat(3) { server.takeRequest(1, java.util.concurrent.TimeUnit.SECONDS) }
        val sseReq = server.takeRequest(1, java.util.concurrent.TimeUnit.SECONDS)!!
        assertEquals("/api/events", sseReq.path)
        assertEquals("Bearer xg_key", sseReq.getHeader("Authorization"))

        // Network failure carries NETWORK source and never looks like a credential rejection.
        val deadPort = java.net.ServerSocket(0).use { it.localPort }
        try {
            runBlocking { HarnessApi("http://127.0.0.1:$deadPort", "xg_key", allowLoopbackHttp = true).getJson("/api/meta") }
            fail("expected network error")
        } catch (e: HarnessError) {
            assertTrue(e.network)
            assertEquals(ErrorSource.NETWORK, e.source)
            assertFalse(e.isNodeAuthRejected)
            assertNull(e.status)
        }
    }

    @Test
    fun verifyTlsOnLoopbackHttpCapturesNoCertificateAndSendsNoKey() = runBlocking {
        val result = HarnessApi.verifyTls(origin(), null, allowLoopbackHttp = true)
        assertTrue(result.isSuccess)
        assertNull(result.getOrNull())
        assertEquals(0, server.requestCount)
    }

    @Test
    fun permission403IsNotAnAuthFailureAndHttp401IsNotRevocation() {
        val from403 = HarnessError("forbidden", status = 403, code = "forbidden")
        assertFalse(from403.isNodeAuthRejected)
        assertTrue(from403.isNodeForbidden)
        val from503 = HarnessError("unavailable", status = 503, code = "auth_unavailable", phase = RequestPhase.AUTH)
        assertFalse(from503.isNodeAuthRejected)
        val relay = HarnessError(
            "relay ticket", status = null, code = "relay_ticket_failed",
            source = ErrorSource.RELAY_TICKET, phase = RequestPhase.AUTH,
            upstreamStatus = 401, upstreamCode = "session_expired",
        )
        assertFalse(relay.isNodeAuthRejected)
        assertEquals(401, relay.upstreamStatus)
        assertEquals("session_expired", relay.upstreamCode)
        val direct401 = HarnessError("unauthorized", status = 401, code = "unauthorized")
        assertTrue(direct401.isNodeAuthRejected)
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

        val hostnameAware = HarnessApi.sslFailure(
            "Domain specific configurations require that hostname aware checkServerTrusted(X509Certificate[], String, String) is used",
        )
        assertEquals("network_error", hostnameAware.code)
        assertTrue(hostnameAware.network)
        assertFalse(hostnameAware.certificate)
        assertFalse(hostnameAware.message!!.contains("证书不受信任"))
    }

    @Test
    fun describeNetworkFailureRewritesOkHttpConnectSlashHost() {
        val slash = java.net.ConnectException("Failed to connect to / 192.168.1.2:6178")
        assertEquals(
            "无法连接 192.168.1.2:6178（节点未在线或局域网端口已变化）",
            HarnessApi.describeNetworkFailure(slash),
        )
        val named = java.net.ConnectException("Failed to connect to 4060ti/192.168.1.2:6178")
        assertEquals(
            "无法连接 192.168.1.2:6178（节点未在线或局域网端口已变化）",
            HarnessApi.describeNetworkFailure(named),
        )
        assertEquals("连接超时", HarnessApi.describeNetworkFailure(java.net.SocketTimeoutException("timeout")))
    }
}



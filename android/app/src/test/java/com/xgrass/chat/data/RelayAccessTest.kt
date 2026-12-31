package com.xgrass.chat.data

import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.util.concurrent.TimeUnit

class RelayAccessTest {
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

    private fun jsonResponse(body: String, code: Int = 200): MockResponse =
        MockResponse().setResponseCode(code).setHeader("Content-Type", "application/json").setBody(body)

    @Test
    fun relayTicketIsRenewedAndOnlyAttachedToBusinessPaths() = runBlocking {
        server.enqueue(
            jsonResponse(
                """{"id":"rls_1","harness_id":"h_1","key_id":"key_1","access_token":"xra_one","expires_at":"2099-01-01T00:00:00Z","renew_after":"2000-01-01T00:00:00Z"}"""
            )
        )
        server.enqueue(jsonResponse("""{}"""))
        server.enqueue(
            jsonResponse(
                """{"id":"rls_1","access_token":"xra_two","expires_at":"2099-01-01T00:00:00Z","renew_after":"2099-01-01T00:00:00Z"}"""
            )
        )
        server.enqueue(jsonResponse("""{}"""))
        server.enqueue(jsonResponse("""{}"""))
        server.enqueue(jsonResponse("""{"ok":true}"""))

        val origin = "http://127.0.0.1:${server.port}"
        val serverApi = ServerApi(origin, bearer = "xs_session", allowHttp = true)
        val relayAccess = RelayAccess(serverApi, "h_1", "key_1")
        val harness = HarnessApi(origin, "xg_key", allowLoopbackHttp = true, relayAccess = relayAccess)

        assertNotNull(harness.getJson("/api/meta"))
        assertNotNull(harness.getJson("/api/meta"))
        // Device management path never receives the remote access ticket.
        assertNotNull(harness.getJson("/api/node/status"))

        val createReq = server.takeRequest()
        assertEquals("/v1/relay/sessions", createReq.path)
        assertEquals("Bearer xs_session", createReq.getHeader("Authorization"))
        val metaReq = server.takeRequest()
        assertEquals("/api/meta", metaReq.path)
        assertEquals("Bearer xg_key", metaReq.getHeader("Authorization"))
        assertEquals("xra_one", metaReq.getHeader("X-Xgrass-Relay-Access"))
        val renewReq = server.takeRequest()
        assertEquals("/v1/relay/sessions/rls_1/renew", renewReq.path)
        assertEquals("Bearer xs_session", renewReq.getHeader("Authorization"))
        val secondMetaReq = server.takeRequest()
        assertEquals("/api/meta", secondMetaReq.path)
        assertEquals("xra_two", secondMetaReq.getHeader("X-Xgrass-Relay-Access"))
        val nodeReq = server.takeRequest()
        assertEquals("/api/node/status", nodeReq.path)
        assertEquals("Bearer xg_key", nodeReq.getHeader("Authorization"))
        assertNull(nodeReq.getHeader("X-Xgrass-Relay-Access"))

        // Streaming media uses the OkHttp client directly (no requestJson),
        // so the interceptor must still attach the cached relay ticket.
        server.enqueue(jsonResponse("""{"ok":true}"""))
        harness.client().newCall(
            okhttp3.Request.Builder().url("$origin/api/attachment?path=clip.mp4").build(),
        ).execute().close()
        val mediaReq = server.takeRequest()
        assertEquals("/api/attachment?path=clip.mp4", mediaReq.path)
        assertEquals("Bearer xg_key", mediaReq.getHeader("Authorization"))
        assertEquals("xra_two", mediaReq.getHeader("X-Xgrass-Relay-Access"))

        server.enqueue(jsonResponse("""{"ok":true}"""))
        harness.client().newCall(
            okhttp3.Request.Builder().url("$origin/api/attachment/hls?path=clip.mp4").build(),
        ).execute().close()
        val hlsReq = server.takeRequest()
        assertEquals("/api/attachment/hls?path=clip.mp4", hlsReq.path)
        assertEquals("Bearer xg_key", hlsReq.getHeader("Authorization"))
        assertEquals("xra_two", hlsReq.getHeader("X-Xgrass-Relay-Access"))

        server.enqueue(jsonResponse("""{"tracks":[]}"""))
        harness.client().newCall(
            okhttp3.Request.Builder().url("$origin/api/attachment/cues?path=clip.mp4").build(),
        ).execute().close()
        val cuesReq = server.takeRequest()
        assertEquals("/api/attachment/cues?path=clip.mp4", cuesReq.path)
        assertEquals("Bearer xg_key", cuesReq.getHeader("Authorization"))
        assertEquals("xra_two", cuesReq.getHeader("X-Xgrass-Relay-Access"))

        server.enqueue(MockResponse().setResponseCode(200).setHeader("Content-Type", "text/plain").setBody("WEBVTT"))
        harness.client().newCall(
            okhttp3.Request.Builder().url("$origin/api/attachment/cues/file?path=clip.mp4&id=sidecar%3Avtt").build(),
        ).execute().close()
        val cueFileReq = server.takeRequest()
        assertEquals("/api/attachment/cues/file?path=clip.mp4&id=sidecar%3Avtt", cueFileReq.path)
        assertEquals("Bearer xg_key", cueFileReq.getHeader("Authorization"))
        assertEquals("xra_two", cueFileReq.getHeader("X-Xgrass-Relay-Access"))

        relayAccess.disconnect()
        val endReq = server.takeRequest(2, TimeUnit.SECONDS)
        assertNotNull(endReq)
        assertEquals("DELETE", endReq!!.method)
        assertEquals("/v1/relay/sessions/rls_1", endReq.path)
        assertEquals("Bearer xs_session", endReq.getHeader("Authorization"))
        assertTrue(server.requestCount >= 7)
    }

    @Test
    fun relayTicketFailureNeverBecomesNodeKeyRejectionAndNeverSendsNodeKey() = runBlocking {
        server.enqueue(jsonResponse("""{"code":"session_expired","message":"login expired"}""", 401))
        val origin = "http://127.0.0.1:${server.port}"
        val serverApi = ServerApi(origin, bearer = "xs_session", allowHttp = true)
        val relayAccess = RelayAccess(serverApi, "h_1", "key_1")
        val harness = HarnessApi(origin, "xg_secret_node_key", allowLoopbackHttp = true, relayAccess = relayAccess)
        try {
            harness.getJson("/api/meta")
            org.junit.Assert.fail("expected relay ticket failure")
        } catch (e: HarnessError) {
            assertEquals("relay_ticket_failed", e.code)
            assertEquals(ErrorSource.RELAY_TICKET, e.source)
            assertEquals(RequestPhase.AUTH, e.phase)
            // 401 here belongs to the Server relay ticket, not to the node key.
            assertEquals(401, e.upstreamStatus)
            assertEquals("session_expired", e.upstreamCode)
            // Deliberately not a node credential rejection: local saved key must stay untouched.
            org.junit.Assert.assertFalse(e.isNodeAuthRejected)
        }
        assertEquals(1, server.requestCount)
        val req = server.takeRequest()
        assertEquals("/v1/relay/sessions", req.path)
        org.junit.Assert.assertFalse(req.path!!.contains("xg_secret_node_key"))
    }
}

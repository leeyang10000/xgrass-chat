package com.xgrass.chat.data

import com.google.gson.JsonObject
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.util.concurrent.TimeUnit

class AppsRepositoryTest {
    private lateinit var server: MockWebServer
    private lateinit var nodeManager: NodeSessionManager

    @Before
    fun setUp() {
        server = MockWebServer()
        server.start(java.net.InetAddress.getByName("127.0.0.1"), 0)
        nodeManager = NodeSessionManager()
    }

    @After
    fun tearDown() {
        server.shutdown()
    }

    private fun origin(): String = "http://127.0.0.1:${server.port}"

    private fun meta() = NodeMeta(harnessId = "h_test", protocolVersion = 1, capabilities = emptyMap())

    private fun directSession(): NodeSession = nodeManager.switchTo(
        harnessId = "h_test",
        label = "test",
        origin = origin(),
        token = "xg_secret_key",
        source = "manual",
        meta = meta(),
    )

    private fun relaySession(relayWebOrigin: String = AppsRepository.DEFAULT_RELAY_WEB_ORIGIN): NodeSession {
        val serverApi = ServerApi(origin(), bearer = "xs_session", allowHttp = true)
        val relayAccess = RelayAccess(serverApi, "h_test", "key_1")
        return nodeManager.switchTo(
            harnessId = "h_test",
            label = "test",
            origin = origin(),
            token = "xg_secret_key",
            source = "relay",
            meta = meta(),
            relayAccess = relayAccess,
        )
    }

    private fun jsonResponse(body: String, code: Int = 200): MockResponse =
        MockResponse().setResponseCode(code).setHeader("Content-Type", "application/json").setBody(body)

    private fun openBody(
        key: String = "release:terminal",
        url: String = "/apps/release/terminal/ui/index.html?ptyAccess=t#tasksAccess=x",
        ticket: String = "lt_fake_ticket_value",
        expires: String = "2099-01-01T00:00:00Z",
    ): String = Json.obj(
        "app" to Json.obj(
            "key" to key,
            "id" to key.substringAfterLast(':'),
            "name" to "Terminal",
            "description" to "desc",
            "version" to "1.0.0",
            "channel" to if (key.startsWith("dev:")) "dev" else "release",
            "status" to "running",
            "uiType" to "static",
            "builtin" to true,
        ),
        "url" to url,
        "launch_url" to "/apps/__launch",
        "launch_ticket" to ticket,
        "ticket_expires_at" to expires,
    ).toString()

    private fun exchangeBody(url: String = "/apps/release/terminal/ui/index.html?ptyAccess=t#tasksAccess=x"): String =
        """{"redirect_url":${com.google.gson.Gson().toJson(url)}}"""

    @Test
    fun directOpenAndExchangeUseExpectedHeadersAndBody() = runBlocking {
        server.enqueue(jsonResponse(openBody()))
        server.enqueue(
            jsonResponse(exchangeBody())
                .addHeader("Set-Cookie", "xg_app_abc123=as_secret; Path=/apps/release/terminal; HttpOnly; SameSite=Lax; Max-Age=7200")
                .addHeader("Set-Cookie", "xg_app_def456=as_second; Path=/apps/release/terminal; HttpOnly; SameSite=Lax; Max-Age=7200"),
        )
        val session = directSession()
        val repo = AppsRepository(nowMs = { 1_000L })

        val record = repo.openApp(session, "release:terminal")
        val openReq = server.takeRequest()
        assertEquals("/api/apps/open", openReq.path)
        assertEquals("Bearer xg_secret_key", openReq.getHeader("Authorization"))
        assertNull(openReq.getHeader("Origin"))
        assertNull(openReq.getHeader("X-Xgrass-Relay-Access"))
        assertEquals("""{"key":"release:terminal"}""", openReq.body.readUtf8())

        val launch = repo.launchFromRecord(session, record)
        val exchangeReq = server.takeRequest()
        assertEquals("/apps/__launch/exchange", exchangeReq.path)
        assertEquals("POST", exchangeReq.method)
        assertTrue(exchangeReq.getHeader("Content-Type")!!.startsWith("application/json"))
        assertNull(exchangeReq.getHeader("Authorization"))
        assertNull(exchangeReq.getHeader("X-Xgrass-Relay-Access"))
        assertNull(exchangeReq.getHeader("Cookie"))
        assertNull(exchangeReq.getHeader("Origin"))
        val body = Json.parseObject(exchangeReq.body.readUtf8())!!
        assertEquals("lt_fake_ticket_value", body.str("ticket"))
        assertEquals(origin(), body.str("parent_origin"))
        assertEquals(2, launch.cookies.size)
        assertEquals("release:terminal", launch.appKey)
        assertEquals(record.url, launch.redirectUrl)
        assertEquals(record.url, launch.entry.relativeUrl)
        assertTrue(!launch.toString().contains("as_secret"))
        assertTrue(!launch.toString().contains("lt_fake"))
    }

    @Test
    fun relayOpenAcquiresAndRenewsTicketAndExchangeUsesWebOriginOnly() = runBlocking {
        // Server relay session create (renew_after in the past forces renewal).
        server.enqueue(
            jsonResponse(
                """{"id":"rls_1","access_token":"xra_one","expires_at":"2099-01-01T00:00:00Z","renew_after":"2000-01-01T00:00:00Z"}""",
            ),
        )
        server.enqueue(jsonResponse(openBody(ticket = "lt_relay_one")))
        server.enqueue(
            jsonResponse(
                """{"id":"rls_1","access_token":"xra_two","expires_at":"2099-01-01T00:00:00Z","renew_after":"2099-01-01T00:00:00Z"}""",
            ),
        )
        server.enqueue(jsonResponse(openBody(ticket = "lt_relay_two")))
        server.enqueue(
            jsonResponse(exchangeBody())
                .addHeader("Set-Cookie", "xg_app_abc123=as_secret; Path=/apps/release/terminal; HttpOnly; SameSite=Lax; Max-Age=7200"),
        )
        val session = relaySession()
        val repo = AppsRepository(relayWebOrigin = "https://chat.example.com", nowMs = { 1_000L })

        val first = repo.openApp(session, "release:terminal")
        val second = repo.openApp(session, "release:terminal")
        assertEquals("lt_relay_one", first.launchTicket)
        assertEquals("lt_relay_two", second.launchTicket)

        val createReq = server.takeRequest()
        assertEquals("/v1/relay/sessions", createReq.path)
        assertEquals("Bearer xs_session", createReq.getHeader("Authorization"))
        val open1 = server.takeRequest()
        assertEquals("/api/apps/open", open1.path)
        assertEquals("Bearer xg_secret_key", open1.getHeader("Authorization"))
        assertEquals("xra_one", open1.getHeader("X-Xgrass-Relay-Access"))
        assertEquals("https://chat.example.com", open1.getHeader("Origin"))
        val renewReq = server.takeRequest()
        assertEquals("/v1/relay/sessions/rls_1/renew", renewReq.path)
        val open2 = server.takeRequest()
        assertEquals("xra_two", open2.getHeader("X-Xgrass-Relay-Access"))
        assertEquals("https://chat.example.com", open2.getHeader("Origin"))

        val launch = repo.launchFromRecord(session, second)
        val exchangeReq = server.takeRequest()
        assertEquals("/apps/__launch/exchange", exchangeReq.path)
        assertNull(exchangeReq.getHeader("Authorization"))
        assertNull(exchangeReq.getHeader("X-Xgrass-Relay-Access"))
        assertNull(exchangeReq.getHeader("Cookie"))
        assertEquals("https://chat.example.com", exchangeReq.getHeader("Origin"))
        val body = Json.parseObject(exchangeReq.body.readUtf8())!!
        assertEquals("lt_relay_two", body.str("ticket"))
        assertEquals("https://chat.example.com", body.str("parent_origin"))
        assertEquals(1, launch.cookies.size)
    }

    @Test
    fun relayTicketFailureDoesNotSilentlyDowngradeToTicketlessRequest() = runBlocking {
        server.enqueue(jsonResponse("""{"code":"server_error","message":"no"}""", 500))
        val session = relaySession()
        val repo = AppsRepository()
        val failure = runCatching { repo.openApp(session, "release:terminal") }.exceptionOrNull() as HarnessError
        assertEquals("relay_ticket_failed", failure.code)
        assertNull(failure.status)
        assertEquals(1, server.requestCount)
        assertNull(server.takeRequest().getHeader("Origin"))
    }

    @Test
    fun relayOpenCancellationCancelsTicketAcquisitionWithoutFallback() = runBlocking {
        server.enqueue(
            jsonResponse("""{"id":"rls_1","access_token":"xra_late","expires_at":"2099-01-01T00:00:00Z"}""")
                .setBodyDelay(600, TimeUnit.MILLISECONDS),
        )
        val session = relaySession()
        val repo = AppsRepository()
        val job = async(Dispatchers.IO) { repo.openApp(session, "release:terminal") }
        delay(120)
        job.cancelAndJoin()
        server.takeRequest()
        assertNull(server.takeRequest(300, TimeUnit.MILLISECONDS))
        assertEquals(1, server.requestCount)
    }

    @Test
    fun exchangeNeverFollowsRedirectsOrRetries() = runBlocking {
        val target = MockWebServer()
        target.start(java.net.InetAddress.getByName("127.0.0.1"), 0)
        try {
            server.enqueue(jsonResponse(openBody()))
            server.enqueue(
                MockResponse().setResponseCode(302).addHeader("Location", "http://127.0.0.1:${target.port}/steal"),
            )
            val session = directSession()
            val repo = AppsRepository()
            val record = repo.openApp(session, "release:terminal")
            val failure = runCatching { repo.launchFromRecord(session, record) }.exceptionOrNull() as AppFailure
            assertEquals(302, failure.status)
            assertEquals("exchange_http_302", failure.code)
            assertTrue(!failure.message!!.contains("lt_fake_ticket_value"))
            assertEquals(0, target.requestCount)
            server.takeRequest() // open
            val exchangeReq = server.takeRequest()
            assertEquals("/apps/__launch/exchange", exchangeReq.path)
            assertNull(server.takeRequest(200, TimeUnit.MILLISECONDS))
        } finally {
            target.shutdown()
        }
    }

    @Test
    fun exchangeMissingCookieInvalidRedirectAndProxyAuthAreAppErrors() = runBlocking {
        val session = directSession()
        val repo = AppsRepository()
        // Missing Set-Cookie.
        server.enqueue(jsonResponse(openBody()))
        server.enqueue(jsonResponse(exchangeBody()))
        val record1 = repo.openApp(session, "release:terminal")
        val missing = runCatching { repo.launchFromRecord(session, record1) }.exceptionOrNull() as AppFailure
        assertEquals("missing_app_cookie", missing.code)

        // Redirect into another app path.
        server.enqueue(jsonResponse(openBody()))
        server.enqueue(
            jsonResponse(exchangeBody("/apps/release/library/ui/index.html"))
                .addHeader("Set-Cookie", "xg_app_abc=as_1; Path=/apps/release/library; HttpOnly"),
        )
        val record2 = repo.openApp(session, "release:terminal")
        val invalid = runCatching { repo.launchFromRecord(session, record2) }.exceptionOrNull() as AppFailure
        assertEquals("invalid_app_url", invalid.code)

        // Proxy 401/403 is an app exchange error, not a node key logout.
        server.enqueue(jsonResponse(openBody()))
        server.enqueue(jsonResponse("""{"code":"app_session_required","message":"open again"}""", 401))
        val record3 = repo.openApp(session, "release:terminal")
        val unauthorized = runCatching { repo.launchFromRecord(session, record3) }.exceptionOrNull() as AppFailure
        assertEquals(401, unauthorized.status)
        assertEquals("app_session_required", unauthorized.code)
        assertTrue(!unauthorized.message!!.contains("lt_fake_ticket_value"))
    }

    @Test
    fun exchangeCancellationCancelsCallWithoutSecondSubmit() = runBlocking {
        server.enqueue(jsonResponse(openBody()))
        server.enqueue(
            jsonResponse(exchangeBody())
                .addHeader("Set-Cookie", "xg_app_abc=as_1; Path=/apps/release/terminal; HttpOnly")
                .setHeadersDelay(500, TimeUnit.MILLISECONDS),
        )
        val session = directSession()
        val repo = AppsRepository()
        val record = repo.openApp(session, "release:terminal")
        val job = async(Dispatchers.IO) { repo.launchFromRecord(session, record) }
        delay(150)
        job.cancelAndJoin()
        server.takeRequest() // open
        server.takeRequest() // exchange (possibly in-flight)
        assertNull(server.takeRequest(300, TimeUnit.MILLISECONDS))
        assertTrue(server.requestCount <= 2)
    }

    @Test
    fun listStartStopCloseUseKeyShapeAndDoNotTouchAuthOnUnknown() = runBlocking {
        server.enqueue(
            jsonResponse(
                """{"apps":[{"key":"release:terminal","id":"terminal","name":"Terminal","status":"running","uiType":"static"}],"diagnostics":[]}""",
            ),
        )
        server.enqueue(jsonResponse("""{"key":"release:terminal","id":"terminal","name":"Terminal","status":"stopped","uiType":"static"}"""))
        server.enqueue(jsonResponse("""{"key":"release:terminal","id":"terminal","name":"Terminal","status":"running","uiType":"static"}"""))
        server.enqueue(jsonResponse("""{"ok":true}"""))
        val session = directSession()
        val repo = AppsRepository()
        val list = repo.listApps(session)
        assertEquals("release:terminal", list.apps.single().key)
        assertEquals(true, list.apps.single().multiInstance)
        val stopped = repo.stopApp(session, "release:terminal")
        assertEquals("stopped", stopped.status)
        val started = repo.startApp(session, "release:terminal")
        assertEquals("running", started.status)
        repo.closeApp(session, "release:terminal")
        val reqs = listOf(server.takeRequest(), server.takeRequest(), server.takeRequest(), server.takeRequest())
        assertEquals("/api/apps", reqs[0].path)
        assertEquals("/api/apps/stop", reqs[1].path)
        assertEquals("""{"key":"release:terminal"}""", reqs[1].body.readUtf8())
        assertEquals("/api/apps/start", reqs[2].path)
        assertEquals("""{"key":"release:terminal"}""", reqs[2].body.readUtf8())
        assertEquals("/api/apps/close", reqs[3].path)
        assertEquals("""{"key":"release:terminal"}""", reqs[3].body.readUtf8())
        // Every /api/ request got the node bearer.
        assertTrue(reqs.all { it.getHeader("Authorization") == "Bearer xg_secret_key" })
    }

    @Test
    fun bearerIsOnlyAttachedToSameOriginApiPaths() = runBlocking {
        val session = directSession()
        server.enqueue(MockResponse().setResponseCode(200).setBody("ok"))
        server.enqueue(MockResponse().setResponseCode(200).setBody("ok"))
        val client = session.api.client()
        val appReq = okhttp3.Request.Builder().url(origin() + "/apps/release/terminal/ui/index.html").build()
        val metaReq = okhttp3.Request.Builder().url(origin() + "/api/meta").build()
        client.newCall(appReq).execute().use { assertTrue(it.isSuccessful) }
        client.newCall(metaReq).execute().use { assertTrue(it.isSuccessful) }
        val appRec = server.takeRequest()
        assertNull(appRec.getHeader("Authorization"))
        val metaRec = server.takeRequest()
        assertEquals("Bearer xg_secret_key", metaRec.getHeader("Authorization"))
    }
}

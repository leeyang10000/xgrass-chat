package com.xgrass.chat.data

import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class SettingsRepositoryTest {
    private lateinit var server: MockWebServer
    private lateinit var nodeManager: NodeSessionManager

    @Before
    fun setUp() {
        server = MockWebServer()
        server.start(java.net.InetAddress.getByName("127.0.0.1"), 0)
    }

    @After
    fun tearDown() {
        nodeManager.disconnect(notifyReset = false)
        server.shutdown()
    }

    private fun json(body: String): MockResponse =
        MockResponse().setResponseCode(200).setHeader("Content-Type", "application/json").setBody(body)

    private fun connect(): SettingsRepository {
        nodeManager = NodeSessionManager()
        val origin = "http://127.0.0.1:${server.port}"
        nodeManager.switchTo(
            harnessId = "h_test",
            label = "测试节点",
            origin = origin,
            token = "xg_test",
            source = "manual",
            meta = NodeMeta("h_test", 1, emptyMap()),
        )
        return SettingsRepository(nodeManager)
    }

    private fun waitUntil(timeoutMs: Long, message: String, predicate: () -> Boolean) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (predicate()) return
            Thread.sleep(10)
        }
        org.junit.Assert.fail(message)
    }

    @Test
    fun sendsOnlyChangedFieldsAndAuthToNode() {
        server.enqueue(json("""{"workdir":"/workspace","httpProxy":""}"""))
        server.enqueue(json("""{"theme":"dark","palette":"forest"}"""))
        server.enqueue(json("""{"providers":[],"activeProvider":"p","activeModel":"m","workerModels":[],"thinking":""}"""))
        server.enqueue(json(javaClass.classLoader!!.getResourceAsStream("meta.json")!!.bufferedReader().use { it.readText() }))
        val repo = connect()
        runBlocking {
            val saved = repo.applySettings(Json.obj("httpProxy" to ""))
            assertEquals("", saved.str("httpProxy"))
            repo.applyAppearance(Json.obj("theme" to "dark"))
            val providers = repo.selectModel("p", "m")
            assertEquals("m", providers.activeModel)
            repo.deleteMcp("my server")
        }
        val settingsReq = server.takeRequest()
        assertEquals("POST", settingsReq.method)
        assertEquals("/api/settings", settingsReq.path)
        assertTrue(settingsReq.getHeader("Authorization") == "Bearer xg_test")
        val settingsBody = Json.parseObject(settingsReq.body.readUtf8())!!
        // Only the changed field is submitted.
        assertEquals(setOf("httpProxy"), settingsBody.keySet())
        val appearanceReq = server.takeRequest()
        assertEquals("/api/appearance", appearanceReq.path)
        assertEquals(setOf("theme"), Json.parseObject(appearanceReq.body.readUtf8())!!.keySet())
        val selectReq = server.takeRequest()
        assertEquals("/api/providers/select", selectReq.path)
        val selectBody = Json.parseObject(selectReq.body.readUtf8())!!
        assertEquals("p", selectBody.str("provider"))
        assertEquals("m", selectBody.str("model"))
        val deleteReq = server.takeRequest()
        assertEquals("DELETE", deleteReq.method)
        assertTrue(deleteReq.path!!.startsWith("/api/mcp/"))
        assertTrue(!deleteReq.path!!.contains(" /") && !deleteReq.path!!.contains(" "))
    }

    @Test
    fun writeRequestsAreNotAutomaticallyRetriedAndSurfaceServerErrors() {
        server.enqueue(json("""{"code":"invalid_input","message":"proxy url is invalid"}""").apply { setResponseCode(400) })
        server.enqueue(json("""{"httpProxy":""}"""))
        val repo = connect()
        val error = runCatching { runBlocking { repo.applySettings(Json.obj("httpProxy" to "bad")) } }.exceptionOrNull()
        assertTrue(error is HarnessError)
        assertEquals(400, (error as HarnessError).status)
        assertEquals("proxy url is invalid", error.message)
        // Exactly one HTTP request was made for the failing write (no automatic retry).
        assertEquals(1, server.requestCount)
    }

    @Test
    fun transcriptPresentationTracksNodeSettingsAndAppearancePatches() = runBlocking {
        server.enqueue(json("""{"transcriptView":"compact","collapseTiming":"next-input","foldedReplies":"final"}"""))
        server.enqueue(json("""{"busySend":"now"}"""))
        server.enqueue(json("""{"transcriptView":"verbose"}"""))
        val repo = connect()
        assertEquals("detailed", repo.presentationPolicy.value.mode)
        repo.getSettings()
        assertEquals("compact", repo.presentationPolicy.value.mode)
        assertEquals("next-input", repo.presentationPolicy.value.collapseTiming)
        assertEquals("final", repo.presentationPolicy.value.foldedReplies)
        repo.applyAppearance(Json.obj("busySend" to "now"))
        assertEquals("compact", repo.presentationPolicy.value.mode)
        repo.applyAppearance(Json.obj("transcriptView" to "verbose"))
        assertEquals("verbose", repo.presentationPolicy.value.mode)
        assertFalse(repo.presentationPolicy.value.foldCompletedTurns)
        repo.onSessionReset()
        assertEquals("detailed", repo.presentationPolicy.value.mode)
    }

    @Test
    fun codeBlockCollapsedDefaultsTrueAndTracksNodeSettings() {
        server.enqueue(json("""{}"""))
        server.enqueue(json("""{"codeBlockCollapsed":false}"""))
        server.enqueue(json("""{"codeBlockCollapsed":true}"""))
        val repo = connect()
        assertTrue(repo.codeBlockCollapsed.value)
        runBlocking {
            repo.getSettings()
            assertTrue(repo.codeBlockCollapsed.value)
            repo.applyAppearance(Json.obj("codeBlockCollapsed" to false))
            assertFalse(repo.codeBlockCollapsed.value)
            repo.getSettings()
            assertTrue(repo.codeBlockCollapsed.value)
        }
        repo.onSessionReset()
        assertTrue(repo.codeBlockCollapsed.value)
    }

    @Test
    fun partialAppearanceResponsePreservesCodeBlockPreferenceUntilFullReload() = runBlocking {
        server.enqueue(json("""{"codeBlockCollapsed":false}"""))
        server.enqueue(json("""{"busySend":"now"}"""))
        server.enqueue(json("""{}"""))
        val repo = connect()
        repo.getSettings()
        repo.applyAppearance(Json.obj("busySend" to "now"))
        assertFalse(repo.codeBlockCollapsed.value)
        repo.getSettings()
        assertTrue(repo.codeBlockCollapsed.value)
    }

    @Test
    fun rejectedCredentialReportsConfirmedNodeAuthFailureOnlyAfterMetaVerification() {
        server.enqueue(
            MockResponse().setResponseCode(401).setHeader("Content-Type", "application/json")
                .setBody("""{"code":"unauthorized","message":"revoked"}"""),
        )
        // Single read-only /api/meta check confirms the node still rejects the key.
        server.enqueue(
            MockResponse().setResponseCode(401).setHeader("Content-Type", "application/json")
                .setBody("""{"code":"unauthorized","message":"revoked"}"""),
        )
        val repo = connect()
        var reported: NodeAuthFailure? = null
        nodeManager.onNodeAuthFailure = { _, failure -> reported = failure }
        val error = runCatching { runBlocking { repo.getSettings() } }.exceptionOrNull()
        assertTrue(error is HarnessError)
        assertEquals(401, (error as HarnessError).status)
        waitUntil(3_000, "expected confirmed auth failure") { reported != null }
        assertEquals(401, reported!!.status)
        assertTrue(reported!!.confirmed)
        assertTrue(nodeManager.current() == null)
        val settingsReq = server.takeRequest()
        assertEquals("/api/settings", settingsReq.path)
        val verifyReq = server.takeRequest()
        assertEquals("/api/meta", verifyReq.path)
        assertEquals("Bearer xg_test", verifyReq.getHeader("Authorization"))
    }

    @Test
    fun permission403DoesNotDisconnectSessionOrClearCredential() {
        server.enqueue(
            MockResponse().setResponseCode(403).setHeader("Content-Type", "application/json")
                .setBody("""{"code":"forbidden","message":"this credential cannot manage node keys"}"""),
        )
        val repo = connect()
        var reported: NodeAuthFailure? = null
        nodeManager.onNodeAuthFailure = { _, failure -> reported = failure }
        val error = runCatching { runBlocking { repo.getSettings() } }.exceptionOrNull()
        assertTrue(error is HarnessError)
        assertEquals(403, (error as HarnessError).status)
        assertTrue((error as HarnessError).isNodeForbidden)
        Thread.sleep(200)
        assertFalse((error as HarnessError).isNodeAuthRejected)
        assertTrue(nodeManager.current() != null)
        assertTrue(nodeManager.isCurrent(nodeManager.currentGeneration()))
        org.junit.Assert.assertNull(reported)
        // Only the business request was sent; no /api/meta verification for 403.
        assertEquals(1, server.requestCount)
    }

    @Test
    fun ambiguous401WithVerification503KeepsSessionAndSavedKey() {
        server.enqueue(
            MockResponse().setResponseCode(401).setHeader("Content-Type", "application/json")
                .setBody("""{"code":"unauthorized","message":"unauthorized"}"""),
        )
        server.enqueue(
            MockResponse().setResponseCode(503).setHeader("Content-Type", "application/json")
                .setBody("""{"code":"auth_unavailable","message":"node authentication is temporarily unavailable"}"""),
        )
        val repo = connect()
        var reported: NodeAuthFailure? = null
        nodeManager.onNodeAuthFailure = { _, failure -> reported = failure }
        val error = runCatching { runBlocking { repo.getSettings() } }.exceptionOrNull()
        assertEquals(401, (error as HarnessError).status)
        waitUntil(3_000, "expected unconfirmed auth failure") { reported != null }
        assertFalse(reported!!.confirmed)
        assertEquals("auth_unavailable", reported!!.upstreamCode ?: reported!!.code)
        // Session stays alive so the connection layer keeps the saved key/device.
        assertTrue(nodeManager.current() != null)
        val verifyReq = server.takeRequest()
        assertEquals("/api/settings", verifyReq.path)
        val metaReq = server.takeRequest()
        assertEquals("/api/meta", metaReq.path)
    }

    @Test
    fun concurrent401sShareSingleMetaVerificationAndDoNotDisconnectOnSuccess() {
        val metaCalls = java.util.concurrent.atomic.AtomicInteger(0)
        server.dispatcher = object : okhttp3.mockwebserver.Dispatcher() {
            override fun dispatch(request: okhttp3.mockwebserver.RecordedRequest): MockResponse {
                return when (request.path) {
                    "/api/meta" -> {
                        metaCalls.incrementAndGet()
                        Thread.sleep(400)
                        json("""{"harness_id":"h_test","protocol_version":1,"capabilities":{}}""")
                    }
                    "/api/settings" -> MockResponse().setResponseCode(401)
                        .setHeader("Content-Type", "application/json")
                        .setBody("""{"code":"unauthorized","message":"unauthorized"}""")
                    else -> MockResponse().setResponseCode(404)
                }
            }
        }
        val repo = connect()
        var reported: NodeAuthFailure? = null
        nodeManager.onNodeAuthFailure = { _, failure -> reported = failure }
        val gen = nodeManager.current()!!.generation
        val errors = (1..5).map {
            runCatching { runBlocking { repo.getSettings() } }.exceptionOrNull()
        }
        assertTrue(errors.all { it is HarnessError && (it as HarnessError).status == 401 })
        // Report all concurrent failures (as separate callers would).
        repeat(5) {
            nodeManager.reportAuthFailure(gen, 401, phase = RequestPhase.BUSINESS)
        }
        Thread.sleep(1_200)
        // Concurrent 401s share exactly one /api/meta verification; success preserves session and key.
        assertEquals(1, metaCalls.get())
        assertTrue(nodeManager.current() != null)
        assertTrue(nodeManager.current()!!.generation == gen)
        assertEquals(null, reported)
    }
}



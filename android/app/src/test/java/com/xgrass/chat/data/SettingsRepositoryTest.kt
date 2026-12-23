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
    fun rejectedCredentialReportsNodeAuthFailureForCurrentGeneration() {
        server.enqueue(MockResponse().setResponseCode(401).setHeader("Content-Type", "application/json").setBody("""{"code":"unauthorized","message":"revoked"}"""))
        val repo = connect()
        var reportedStatus: Int? = null
        nodeManager.onNodeAuthFailure = { _, status -> reportedStatus = status }
        val error = runCatching { runBlocking { repo.getSettings() } }.exceptionOrNull()
        assertTrue(error is HarnessError)
        assertEquals(401, (error as HarnessError).status)
        assertEquals(401, reportedStatus)
        assertTrue(nodeManager.current() == null)
    }
}



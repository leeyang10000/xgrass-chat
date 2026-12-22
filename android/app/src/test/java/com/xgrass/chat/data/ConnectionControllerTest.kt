package com.xgrass.chat.data

import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import java.io.File
import java.nio.file.Files
import java.util.concurrent.CopyOnWriteArrayList

class ConnectionControllerTest {
    private lateinit var server: MockWebServer
    private lateinit var tempDir: File
    private val paths = CopyOnWriteArrayList<String>()
    private val healthAuth = CopyOnWriteArrayList<String?>()

    @Before
    fun setUp() {
        server = MockWebServer()
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val path = request.path ?: ""
                paths.add(path)
                if (path == "/health") {
                    healthAuth.add(request.getHeader("Authorization"))
                }
                return when {
                    path == "/health" -> json("""{"ok":true}""")
                    path == "/v1/auth/login" -> json(
                        """{"user":{"id":"usr_1","email":"a@example.com","created_at":"2026-01-01T00:00:00Z","role":"user"},"token":"xs_test_bearer","session_id":"ses_1","expires_at":"2026-02-01T00:00:00Z","token_kind":"session"}""",
                    )
                    path == "/v1/auth/logout" -> json("""{"ok":true}""")
                    path == "/v1/keys" -> json("""{"keys":[]}""")
                    path.startsWith("/v1/devices") -> json("""{"devices":[]}""")
                    else -> MockResponse().setResponseCode(404)
                        .setHeader("Content-Type", "application/json")
                        .setBody("""{"code":"not_found"}""")
                }
            }
        }
        server.start(java.net.InetAddress.getByName("127.0.0.1"), 0)
        tempDir = Files.createTempDirectory("xgrass-connection-test").toFile()
    }

    @After
    fun tearDown() {
        server.shutdown()
        tempDir.deleteRecursively()
    }

    private fun json(body: String): MockResponse =
        MockResponse().setResponseCode(200).setHeader("Content-Type", "application/json").setBody(body)

    private fun controller(): ConnectionController {
        val store = MemorySecureStore()
        store.setPref("server_url_debug", "http://127.0.0.1:${server.port}")
        val manager = NodeSessionManager()
        val preview = PreviewRepository(File(tempDir, "preview"), store, manager)
        val controller = ConnectionController(store, manager, preview)
        controller.pollIntervalMs = 80L
        return controller
    }

    private fun waitUntil(timeoutMs: Long, message: String, predicate: () -> Boolean) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (predicate()) return
            Thread.sleep(10)
        }
        fail(message)
    }

    private fun count(path: String): Int = paths.count { it == path }

    @Test
    fun loginPollsHealthWithoutBearerAndIssuesSecondKeysListThenStopsAfterLogout() {
        val controller = controller()
        try {
            val error = runBlocking { controller.login("a@example.com", "password123") }
            assertNull(error)
            waitUntil(3_000, "expected login keys + health") {
                count("/v1/keys") >= 1 && count("/health") >= 1
            }
            waitUntil(3_000, "expected second listKeys after poll interval") {
                count("/v1/keys") >= 2
            }
            waitUntil(3_000, "expected second health after poll interval") {
                count("/health") >= 2
            }
            assertTrue(healthAuth.isNotEmpty())
            assertTrue(healthAuth.all { it == null })
            assertEquals(true, controller.account.value.serverReachable)

            val keysAfter = count("/v1/keys")
            val healthAfter = count("/health")
            runBlocking { controller.logout() }
            Thread.sleep(300)
            assertEquals(keysAfter, count("/v1/keys"))
            assertEquals(healthAfter, count("/health"))
            assertNull(controller.account.value.serverReachable)
        } finally {
            controller.shutdownForTest()
        }
    }

    @Test
    fun backgroundPausesPollingAndForegroundCatchesUp() {
        val controller = controller()
        try {
            val error = runBlocking { controller.login("a@example.com", "password123") }
            assertNull(error)
            waitUntil(3_000, "expected first keys and health") {
                count("/v1/keys") >= 1 && count("/health") >= 1
            }
            controller.onAppBackground()
            val keysAtPause = count("/v1/keys")
            val healthAtPause = count("/health")
            Thread.sleep(400)
            assertEquals(keysAtPause, count("/v1/keys"))
            assertEquals(healthAtPause, count("/health"))

            controller.onAppForeground()
            waitUntil(3_000, "expected catch-up keys and health after foreground") {
                count("/v1/keys") > keysAtPause && count("/health") > healthAtPause
            }
        } finally {
            controller.shutdownForTest()
        }
    }
}

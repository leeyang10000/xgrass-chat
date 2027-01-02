package com.xgrass.chat.data

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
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

    private fun controllerWithStore(store: MemorySecureStore): ConnectionController {
        store.setPref("server_url_debug", "http://127.0.0.1:${server.port}")
        val manager = NodeSessionManager()
        val preview = PreviewRepository(File(tempDir, "preview"), store, manager)
        val controller = ConnectionController(store, manager, preview)
        controller.pollIntervalMs = 80L
        return controller
    }

    private fun controller(): ConnectionController = controllerWithStore(MemorySecureStore())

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

    private fun useDispatcher(handler: (RecordedRequest) -> MockResponse) {
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val path = request.path ?: ""
                paths.add(path)
                if (path == "/health") healthAuth.add(request.getHeader("Authorization"))
                return handler(request)
            }
        }
    }

    @Test
    fun startupDoesNotSendAnOldSessionToADifferentServer() {
        val store = MemorySecureStore()
        store.setAccount("xs_old", "https://previous.example", """{"id":"usr_1","email":"old@example.com"}""")
        val controller = controllerWithStore(store)
        try {
            assertFalse(controller.account.value.hasSession)
            assertFalse(controller.account.value.restoring)
            assertNull(store.getAccountToken())
            assertEquals(0, server.requestCount)
        } finally {
            controller.shutdownForTest()
        }
    }

    @Test
    fun restoredAccountDisplaysCachedUserAndKeepsAnExplicitLocalChoice() {
        val store = MemorySecureStore()
        val url = "http://127.0.0.1:${server.port}"
        val user = """{"id":"usr_1","email":"cached@example.com"}"""
        store.setAccount("xs_session", url, user)
        val pending = java.util.concurrent.CountDownLatch(1)
        useDispatcher { req ->
            when (req.path) {
                "/v1/auth/me" -> {
                    pending.await(3, java.util.concurrent.TimeUnit.SECONDS)
                    json("""{"user":$user}""")
                }
                "/v1/keys" -> json("""{"keys":[{"id":"k_1","harness_id":"other","name":"Office","token":"xg_account"}]}""")
                "/api/meta" -> json(resourceMeta("home"))
                else -> json("""{"devices":[],"ok":true}""")
            }
        }
        val controller = controllerWithStore(store)
        try {
            assertEquals("cached@example.com", controller.account.value.user?.email)
            assertTrue(controller.account.value.restoring)
            val outcome = runBlocking { controller.connectManual("Home", url, "xg_local") }
            assertTrue(outcome is ConnectOutcome.Success)
            pending.countDown()
            waitUntil(3000, "expected account refresh") { !controller.account.value.restoring }
            assertEquals("home", controller.nodeManager.current()?.harnessId)
            assertEquals("home", store.lastDevice(url, "usr_1"))
            assertEquals(LastConnection("manual", "home", routeKeyForOrigin(url)), store.lastConnection())
            assertNull(controller.connection.value.connectingKey)
            assertNull(controller.account.value.error)
        } finally {
            pending.countDown()
            controller.shutdownForTest()
            controller.nodeManager.disconnect()
        }
    }

    @Test
    fun sameHostPortChangeReusesSavedKeyAndUpdatesVerifiedRoute() {
        val store = MemorySecureStore()
        val oldPort = server.port + 1000
        val binding = LanBinding(
            "h_1", "书房电脑", "127.0.0.1", oldPort,
            certPem = "PEM-A", token = "xg_reuse", scheme = "http",
        )
        store.saveLanBinding(binding)
        useDispatcher { req ->
            if (req.path == "/api/meta") json(resourceMeta("h_1"))
            else MockResponse().setResponseCode(404)
        }
        val controller = controllerWithStore(store)
        try {
            val outcome = runBlocking {
                controller.connectLanRow(
                    LanRow("h_1", "书房电脑", "1.0", "127.0.0.1", server.port, scheme = "http"),
                )
            }
            assertTrue(outcome is ConnectOutcome.Success)
            val req = server.takeRequest()
            assertEquals("/api/meta", req.path)
            assertEquals("Bearer xg_reuse", req.getHeader("Authorization"))
            val moved = store.lanBinding("h_1")!!
            assertEquals(server.port, moved.port)
            assertEquals("xg_reuse", moved.token)
            assertEquals(1, moved.allRoutes().count { it.port == server.port })
            assertEquals(1L, moved.credentialVersion)
            assertNull(controller.lanReauth.value)
            assertNotNull(controller.nodeManager.current())
        } finally {
            controller.shutdownForTest()
        }
    }

    @Test
    fun savedKeyExplicit401SuspendsCredentialKeepsDeviceAndOldKeyAfterChangeFailure() {
        val store = MemorySecureStore()
        val binding = LanBinding(
            "h_1", "书房电脑", "127.0.0.1", server.port,
            certPem = "PEM-A", token = "xg_valid", scheme = "http",
        )
        store.saveLanBinding(binding)
        useDispatcher { req ->
            when (req.path) {
                "/api/meta" -> json("""{"code":"unauthorized","message":"missing or invalid node API key"}""", 401)
                else -> MockResponse().setResponseCode(404)
            }
        }
        val controller = controllerWithStore(store)
        try {
            // Reusing saved credential: 401 from probe suspends only that credential; record/device/routes stay.
            val reuse = runBlocking {
                controller.connectLanRow(
                    LanRow("h_1", "书房电脑", "1.0", "127.0.0.1", server.port, scheme = "http"),
                )
            }
            assertTrue("reuse=$reuse serverReqs=${server.requestCount}", reuse is ConnectOutcome.NeedKey)
            val suspended = store.lanBinding("h_1")!!
            assertTrue(suspended.needsReentry)
            assertEquals("xg_valid", suspended.token)
            assertEquals(server.port, suspended.port)
            assertEquals("PEM-A", suspended.certPem)
            assertEquals(2L, suspended.credentialVersion)
            val reauth = controller.lanReauth.value
            assertNotNull(reauth)
            assertEquals("h_1", reauth!!.harnessId)
            assertTrue(reauth.message.contains("拒绝"))
            controller.clearLanReauth()
            server.takeRequest()

            // A different input key (key change) rejected with 401 must not modify the saved binding.
            val beforeChange = store.lanBinding("h_1")!!
            store.saveLanBinding(beforeChange.copy(needsReentry = false))
            val stable = store.lanBinding("h_1")!!
            val change = runBlocking {
                controller.connectLanWithKey(
                    LanConnectTarget("h_1", "书房电脑", "127.0.0.1", server.port, isChange = true, scheme = "http"),
                    "xg_wrong_new",
                    remember = true,
                )
            }
            assertTrue(change is ConnectOutcome.NeedKey)
            val afterChange = store.lanBinding("h_1")!!
            assertEquals("xg_valid", afterChange.token)
            assertFalse(afterChange.needsReentry)
            assertEquals(stable.credentialVersion, afterChange.credentialVersion)
            assertNull(controller.lanReauth.value)
        } finally {
            controller.shutdownForTest()
        }
    }

    @Test
    fun emptyLanKeyAfterDeletedNodeKeysClearsStaleBinding() {
        val store = MemorySecureStore()
        val binding = LanBinding(
            "h_1", "4060ti", "127.0.0.1", server.port,
            certPem = "PEM-A", token = "xg_stale", scheme = "http",
            needsReentry = true, credentialVersion = 2,
        )
        store.saveLanBinding(binding)
        useDispatcher { req ->
            when (req.path) {
                "/api/meta" -> {
                    if (req.getHeader("Authorization") == null) json(resourceMeta("h_1"))
                    else json("""{"code":"unauthorized","message":"missing or invalid node API key"}""", 401)
                }
                else -> MockResponse().setResponseCode(404)
            }
        }
        val controller = controllerWithStore(store)
        try {
            val outcome = runBlocking {
                controller.connectLanWithKey(
                    LanConnectTarget("h_1", "4060ti", "127.0.0.1", server.port, scheme = "http"),
                    "",
                    remember = true,
                )
            }
            assertTrue("outcome=$outcome", outcome is ConnectOutcome.Success)
            val req = server.takeRequest()
            assertEquals("/api/meta", req.path)
            assertNull(req.getHeader("Authorization"))
            val saved = store.lanBinding("h_1")!!
            assertNull(saved.token)
            assertFalse(saved.needsReentry)
            assertTrue(saved.isUsableCredential)
            assertNotNull(controller.nodeManager.current())
        } finally {
            controller.shutdownForTest()
        }
    }

    @Test
    fun hostOrTrustChangeNeverSendsKeyAndLeavesBindingUntouched() {
        val store = MemorySecureStore()
        val binding = LanBinding(
            "h_1", "书房电脑", "192.168.1.8", 3443,
            certPem = "PEM-A", token = "xg_saved",
        )
        store.saveLanBinding(binding)
        val controller = controllerWithStore(store)
        try {
            val outcome = runBlocking {
                controller.connectLanWithKey(
                    LanConnectTarget("h_1", "书房电脑", "127.0.0.1", server.port, isChange = false, scheme = "http"),
                    "xg_saved",
                    remember = true,
                )
            }
            assertTrue(outcome is ConnectOutcome.Error)
            assertEquals(0, server.requestCount)
            val unchanged = store.lanBinding("h_1")!!
            assertEquals("192.168.1.8", unchanged.host)
            assertEquals("xg_saved", unchanged.token)
            assertEquals("PEM-A", unchanged.certPem)
            assertNull(controller.nodeManager.current())
        } finally {
            controller.shutdownForTest()
        }
    }

    @Test
    fun forgettingDuringVerificationAbortsWithoutRevivingDevice() {
        val store = MemorySecureStore()
        val binding = LanBinding(
            "h_1", "书房电脑", "127.0.0.1", server.port,
            certPem = "PEM-A", token = "xg_valid", scheme = "http",
        )
        store.saveLanBinding(binding)
        val arrived = java.util.concurrent.CountDownLatch(1)
        val release = java.util.concurrent.CountDownLatch(1)
        useDispatcher { req ->
            if (req.path == "/api/meta") {
                arrived.countDown()
                release.await(3, java.util.concurrent.TimeUnit.SECONDS)
                json(resourceMeta("h_1"))
            } else MockResponse().setResponseCode(404)
        }
        val controller = controllerWithStore(store)
        try {
            var outcome: ConnectOutcome? = null
            val job = CoroutineScope(SupervisorJob() + Dispatchers.IO).launch {
                outcome = controller.connectLanRow(
                    LanRow("h_1", "书房电脑", "1.0", "127.0.0.1", server.port, scheme = "http"),
                )
            }
            assertTrue("transport not reached paths=$paths", arrived.await(3, java.util.concurrent.TimeUnit.SECONDS))
            controller.forgetLanDevice("h_1")
            release.countDown()
            runBlocking { job.join() }
            assertTrue(outcome is ConnectOutcome.Error)
            assertTrue((outcome as ConnectOutcome.Error).message.contains("忘记"))
            assertNull(store.lanBinding("h_1"))
            assertNull(controller.nodeManager.current())
            assertTrue(controller.lanBindings.value.isEmpty())
        } finally {
            controller.shutdownForTest()
        }
    }

    @Test
    fun accountRejectedPreservesLocalBindingAndStaleFailureDoesNotOverwriteNewKey() {
        val store = MemorySecureStore()
        val binding = LanBinding(
            "h_1", "书房电脑", "192.168.1.8", 3443,
            certPem = "PEM-A", token = "xg_old", credentialVersion = 1,
        )
        store.saveLanBinding(binding)
        val controller = controllerWithStore(store)
        try {
            val manager = controller.nodeManager
            val session = manager.switchTo(
                harnessId = "h_1", label = "书房电脑", origin = "http://127.0.0.1:${server.port}",
                token = "xg_old", source = "lan", meta = NodeMeta("h_1", 1, emptyMap()),
                trustedCertPem = "PEM-A", bindingHarnessId = "h_1", credentialVersion = 1L,
            )
            // Key was replaced concurrently (version 2). Old session's confirmed 401 must not touch it.
            val newKey = binding.withVerifiedRoute(
                scheme = "https", host = "192.168.1.8", port = 3443,
                verifiedCertPem = "PEM-A", displayName = "书房电脑", newToken = "xg_new",
            )
            assertTrue(newKey.credentialVersion == 2L)
            assertTrue(store.saveLanBindingIfCurrent(newKey, expectedToken = "xg_old", expectedVersion = 1, mustExist = true))

            controller.handleNodeAuthFailure(
                session,
                NodeAuthFailure(401, confirmed = true, source = ErrorSource.NODE, phase = RequestPhase.SSE),
            )
            Thread.sleep(250)
            val preserved = store.lanBinding("h_1")!!
            assertEquals("xg_new", preserved.token)
            assertFalse(preserved.needsReentry)
            assertEquals(2L, preserved.credentialVersion)
            assertNull(controller.lanReauth.value)

            // Forgetting during old session failure also prevents resurrecting/invalidating anything.
            val session2 = manager.switchTo(
                harnessId = "h_1", label = "书房电脑", origin = "http://127.0.0.1:${server.port}",
                token = "xg_new", source = "lan", meta = NodeMeta("h_1", 1, emptyMap()),
                trustedCertPem = "PEM-A", bindingHarnessId = "h_1", credentialVersion = 2L,
            )
            controller.forgetLanDevice("h_1")
            controller.handleNodeAuthFailure(
                session2,
                NodeAuthFailure(401, confirmed = true, source = ErrorSource.NODE, phase = RequestPhase.SSE),
            )
            Thread.sleep(250)
            assertNull(store.lanBinding("h_1"))
            assertNull(controller.lanReauth.value)
        } finally {
            controller.shutdownForTest()
        }
    }

    @Test
    fun unconfirmedAuthNotificationKeepsSessionAndSavedKey() {
        val store = MemorySecureStore()
        val binding = LanBinding(
            "h_1", "书房电脑", "192.168.1.8", 3443, certPem = "PEM-A", token = "xg_key",
        )
        store.saveLanBinding(binding)
        val controller = controllerWithStore(store)
        try {
            val session = controller.nodeManager.switchTo(
                harnessId = "h_1", label = "书房电脑", origin = "http://127.0.0.1:${server.port}",
                token = "xg_key", source = "lan", meta = NodeMeta("h_1", 1, emptyMap()),
                trustedCertPem = "PEM-A", bindingHarnessId = "h_1", credentialVersion = 1L,
            )
            controller.handleNodeAuthFailure(
                session,
                NodeAuthFailure(
                    401, confirmed = false, source = ErrorSource.NODE, phase = RequestPhase.BUSINESS,
                    upstreamStatus = 503, upstreamCode = "auth_unavailable",
                ),
            )
            waitUntil(2_000, "expected non-destructive error") {
                controller.connection.value.error?.isNotBlank() == true
            }
            val preserved = store.lanBinding("h_1")!!
            assertEquals("xg_key", preserved.token)
            assertFalse(preserved.needsReentry)
            assertEquals(1L, preserved.credentialVersion)
            assertNotNull(controller.nodeManager.current())
            assertTrue(controller.nodeManager.isCurrent(session.generation))
            assertNotNull(controller.connection.value.error)
            assertNull(controller.lanReauth.value)
        } finally {
            controller.shutdownForTest()
        }
    }

    private fun json(body: String, code: Int = 200): MockResponse =
        MockResponse().setResponseCode(code).setHeader("Content-Type", "application/json").setBody(body)

    private fun resourceMeta(harnessId: String): String =
        """{"harness_id":"$harnessId","protocol_version":1,"capabilities":{}}"""

    @Test
    fun rememberFalseConnectsWithoutSavingOrOverwritingKey() {
        val store = MemorySecureStore()
        useDispatcher { req ->
            if (req.path == "/api/meta") json(resourceMeta("h_1"))
            else MockResponse().setResponseCode(404)
        }
        val controller = controllerWithStore(store)
        try {
            val first = runBlocking {
                controller.connectLanWithKey(
                    LanConnectTarget("h_1", "书房电脑", "127.0.0.1", server.port, scheme = "http"),
                    "xg_once",
                    remember = false,
                )
            }
            assertTrue("first=$first", first is ConnectOutcome.Success)
            assertNull(store.lanBinding("h_1"))
            assertNotNull(controller.nodeManager.current())

            val saved = LanBinding(
                "h_1", "书房电脑", "127.0.0.1", server.port,
                certPem = "PEM-A", token = "xg_saved", scheme = "http",
            )
            assertTrue(store.saveLanBinding(saved))
            val reuse = runBlocking {
                controller.connectLanWithKey(
                    LanConnectTarget("h_1", "书房电脑", "127.0.0.1", server.port, scheme = "http"),
                    "xg_saved",
                    remember = false,
                )
            }
            assertTrue("reuse=$reuse", reuse is ConnectOutcome.Success)
            val still = store.lanBinding("h_1")!!
            assertEquals("xg_saved", still.token)
            assertEquals(1L, still.credentialVersion)
            assertFalse(still.needsReentry)
        } finally {
            controller.shutdownForTest()
        }
    }

    @Test
    fun successfulManualConnectMigratesLegacyRecordOntoHarnessId() {
        val store = MemorySecureStore()
        val origin = "http://127.0.0.1:${server.port}"
        assertTrue(store.saveManualNodes(listOf(ManualNode("m1", "旧手填", origin, "xg_manual"))))
        useDispatcher { req ->
            if (req.path == "/api/meta") json(resourceMeta("h_manual"))
            else MockResponse().setResponseCode(404)
        }
        val controller = controllerWithStore(store)
        try {
            val outcome = runBlocking {
                controller.connectManual("旧手填", origin, "xg_manual", existingId = "m1")
            }
            assertTrue("outcome=$outcome", outcome is ConnectOutcome.Success)
            val binding = store.lanBinding("h_manual")!!
            assertEquals("xg_manual", binding.token)
            assertEquals("旧手填", binding.name)
            assertTrue(binding.allRoutes().any { it.manual && it.port == server.port })
            assertTrue(store.manualNodes().isEmpty())
            assertEquals("h_manual", controller.nodeManager.current()?.harnessId)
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

    @Test
    fun startupRestoresEmbeddedNodeWhenThatWasTheLastConnection() {
        val store = MemorySecureStore()
        store.setLastConnection(LastConnection("embedded", "phone-h"))
        val started = java.util.concurrent.atomic.AtomicInteger(0)
        val manager = NodeSessionManager()
        val preview = PreviewRepository(File(tempDir, "preview"), store, manager)
        val controller = ConnectionController(
            store, manager, preview,
            startEmbeddedNode = { started.incrementAndGet() },
        )
        try {
            waitUntil(2_000, "expected restore to start the local node") { started.get() >= 1 }
            assertEquals(1, started.get())
            assertNull(manager.current())
        } finally {
            controller.shutdownForTest()
        }
    }

    @Test
    fun failedEmbeddedRestoreReturnsToDevicePickerWithoutAccountError() {
        val store = MemorySecureStore()
        store.setLastConnection(LastConnection("embedded", "phone-h"))
        val manager = NodeSessionManager()
        val preview = PreviewRepository(File(tempDir, "preview"), store, manager)
        val controller = ConnectionController(
            store, manager, preview,
            startEmbeddedNode = { error("boom") },
        )
        try {
            waitUntil(2_000, "expected restore failure to surface") {
                controller.connection.value.error != null && !controller.account.value.restoring
            }
            assertNull(controller.account.value.error)
            assertNull(controller.connection.value.connectingKey)
            assertEquals("无法连接上次的节点，请选择设备", controller.connection.value.error)
            assertNull(manager.current())
        } finally {
            controller.shutdownForTest()
        }
    }

    @Test
    fun startupDoesNotStartEmbeddedNodeForALanLastConnection() {
        val store = MemorySecureStore()
        store.setLastConnection(LastConnection("lan", "home"))
        val started = java.util.concurrent.atomic.AtomicInteger(0)
        val manager = NodeSessionManager()
        val preview = PreviewRepository(File(tempDir, "preview"), store, manager)
        val controller = ConnectionController(
            store, manager, preview,
            startEmbeddedNode = { started.incrementAndGet() },
        )
        try {
            Thread.sleep(200)
            assertEquals(0, started.get())
        } finally {
            controller.shutdownForTest()
        }
    }
}

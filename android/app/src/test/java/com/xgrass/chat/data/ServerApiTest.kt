package com.xgrass.chat.data

import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test

class ServerApiTest {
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

    @Test
    fun loginSendsAndroidClientAndStoresBearerSession() {
        server.enqueue(jsonResponse("""{"user":{"id":"usr_1","email":"a@example.com","created_at":"2026-01-01T00:00:00Z","role":"user"},"token":"xs_test_bearer","session_id":"ses_1","expires_at":"2026-02-01T00:00:00Z","token_kind":"session"}"""))
        val api = ServerApi("http://127.0.0.1:${server.port}", allowHttp = true)
        val auth = kotlinx.coroutines.runBlocking { api.login("a@example.com", "password123") }
        assertEquals("xs_test_bearer", auth.token)
        assertEquals("usr_1", auth.user.id)
        val request = server.takeRequest()
        assertEquals("POST", request.method)
        assertEquals("/v1/auth/login", request.path)
        assertEquals("android", request.getHeader("X-Xgrass-Client"))
        assertNull(request.getHeader("Cookie"))
        val body = Json.parseObject(request.body.readUtf8())!!
        assertEquals("desktop", body.str("client"))
        assertEquals("a@example.com", body.str("email"))
    }

    @Test
    fun registerIncludesInviteCodeAndRejectsNonBearerResponse() {
        server.enqueue(jsonResponse(resource("error_invalid_input.json"), 400))
        val api = ServerApi("http://127.0.0.1:${server.port}", allowHttp = true)
        try {
            kotlinx.coroutines.runBlocking { api.register("a@example.com", "password123", "BAD") }
            fail("expected ServerError")
        } catch (e: ServerError) {
            assertEquals(400, e.status)
            assertEquals("invalid_input", e.code)
        }
        val request = server.takeRequest()
        val body = Json.parseObject(request.body.readUtf8())!!
        assertEquals("BAD", body.str("invite_code"))
        assertEquals("desktop", body.str("client"))
        assertEquals("android", request.getHeader("X-Xgrass-Client"))

        server.enqueue(jsonResponse("""{"user":{"id":"usr_1","email":"a@example.com"}}"""))
        try {
            kotlinx.coroutines.runBlocking { api.login("a@example.com", "password123") }
            fail("expected missing token error")
        } catch (e: ServerError) {
            assertEquals("web_session_not_supported", e.code)
        }
    }

    @Test
    fun webSessionResponseWithoutBearerReportsClearError() {
        server.enqueue(
            jsonResponse(
                """{"user":{"id":"usr_1","email":"a@example.com","created_at":"2026-01-01T00:00:00Z","role":"user"},"session_id":"ses_1","csrf_token":"csrf_123"}"""
            )
        )
        val api = ServerApi("http://127.0.0.1:${server.port}", allowHttp = true)
        try {
            kotlinx.coroutines.runBlocking { api.login("a@example.com", "password123") }
            fail("expected web session error")
        } catch (e: ServerError) {
            assertEquals("web_session_not_supported", e.code)
            assertTrue(e.message!!.contains("网页会话"))
            assertTrue(e.message!!.contains("原生客户端"))
        }
        val request = server.takeRequest()
        assertEquals("desktop", Json.parseObject(request.body.readUtf8())!!.str("client"))
        assertEquals("android", request.getHeader("X-Xgrass-Client"))
    }

    @Test
    fun webSessionSessionIdOnlyReportsClearError() {
        server.enqueue(jsonResponse("""{"session_id":"ses_1"}"""))
        val api = ServerApi("http://127.0.0.1:${server.port}", allowHttp = true)
        try {
            kotlinx.coroutines.runBlocking { api.login("a@example.com", "password123") }
            fail("expected web session error")
        } catch (e: ServerError) {
            assertEquals("web_session_not_supported", e.code)
            assertTrue(e.message!!.contains("原生客户端"))
        }
    }

    @Test
    fun nestedSessionTokenIsAcceptedAsBearer() {
        server.enqueue(
            jsonResponse(
                """{"user":{"id":"usr_1","email":"a@example.com","created_at":"2026-01-01T00:00:00Z","role":"user"},"session":{"id":"ses_1","token":"xs_nested_bearer"}}"""
            )
        )
        val api = ServerApi("http://127.0.0.1:${server.port}", allowHttp = true)
        val auth = kotlinx.coroutines.runBlocking { api.login("a@example.com", "password123") }
        assertEquals("xs_nested_bearer", auth.token)
        assertEquals("usr_1", auth.user.id)
    }

    @Test
    fun errorEnvelopeMapsStatusAndCodeAndDoesNotFollowRedirects() {
        val redirectTarget = MockWebServer()
        redirectTarget.start(java.net.InetAddress.getByName("127.0.0.1"), 0)
        try {
            server.enqueue(MockResponse().setResponseCode(302).addHeader("Location", "http://127.0.0.1:${redirectTarget.port}/steal"))
            val api = ServerApi("http://127.0.0.1:${server.port}", bearer = "xs_secret", allowHttp = true)
            try {
                kotlinx.coroutines.runBlocking { api.me() }
                fail("expected error")
            } catch (e: ServerError) {
                assertEquals(302, e.status)
            }
            assertEquals(0, redirectTarget.requestCount)
            val sent = server.takeRequest()
            assertTrue(sent.getHeader("Authorization")!!.startsWith("Bearer xs_secret"))

            server.enqueue(jsonResponse(resource("error_forbidden.json"), 403))
            try {
                kotlinx.coroutines.runBlocking { api.listKeys() }
                fail("expected forbidden")
            } catch (e: ServerError) {
                assertEquals(403, e.status)
                assertEquals("forbidden", e.code)
            }
        } finally {
            redirectTarget.shutdown()
        }
    }

    @Test
    fun deviceNotificationPrefsLoadThenSaveAndRollbackFailedChanges() {
        val store = MemorySecureStore()
        val prefs = DeviceNotifications(store)
        val api = ServerApi("http://127.0.0.1:${server.port}", bearer = "xs_token", allowHttp = true)
        server.enqueue(jsonResponse(resource("devices_register_response.json")))
        server.enqueue(jsonResponse("""{"preferences":{"chat_done":false,"schedule_reminder":true,"approval_ask":true}}"""))
        server.enqueue(jsonResponse("""{"preferences":{"chat_done":false,"schedule_reminder":true,"approval_ask":false}}"""))
        server.enqueue(jsonResponse("""{"error":"unavailable"}""", 503))
        kotlinx.coroutines.runBlocking {
            prefs.register(api, authorized = false) { true }
            assertEquals(false, prefs.state.value.preferences["chat_done"])
            assertEquals("0", store.getPref("notify_done"))
            prefs.setEnabled("approval_ask", false, api) { true }
            assertEquals("0", store.getPref("notify_approval"))
            prefs.setEnabled("chat_done", true, api) { true }
            assertEquals("0", store.getPref("notify_done"))
            assertEquals(false, prefs.state.value.preferences["chat_done"])
            assertFalse(prefs.state.value.busy)
            assertTrue(prefs.state.value.error != null)
        }
        val registration = Json.parseObject(server.takeRequest().body.readUtf8())!!
        assertEquals("none", registration.str("push_provider"))
        assertFalse(registration.has("push_token"))
        val path = "/v1/devices/${prefs.state.value.rowId}/notifications"
        val get = server.takeRequest()
        assertEquals("GET", get.method)
        assertEquals(path, get.path)
        val put = server.takeRequest()
        assertEquals("PUT", put.method)
        assertEquals(path, put.path)
        assertEquals(Json.obj("chat_done" to false, "schedule_reminder" to true, "approval_ask" to false),
            Json.parseObject(put.body.readUtf8()))
    }

    @Test
    fun offlinePreferencesAreSentOnlyForTheRegisteredDevice() {
        val prefs = DeviceNotifications(MemorySecureStore())
        val api = ServerApi("http://127.0.0.1:${server.port}", bearer = "xs_token", allowHttp = true)
        server.enqueue(jsonResponse("""{"device":{"id":"device-1","push_provider":"none"}}"""))
        server.enqueue(jsonResponse("""{"preferences":{"schedule_reminder":false}}"""))
        kotlinx.coroutines.runBlocking {
            prefs.setEnabled("schedule_reminder", false, null) { true }
            prefs.register(api, authorized = false) { true }
            prefs.reset()
            prefs.setEnabled("chat_done", false, api) { false }
        }
        assertNull(prefs.state.value.rowId)
        assertEquals(false, prefs.state.value.preferences["schedule_reminder"])
        assertEquals(true, prefs.state.value.preferences["chat_done"])
        assertEquals(2, server.requestCount)
        assertEquals("/v1/devices", server.takeRequest().path)
        val write = server.takeRequest()
        assertEquals("PUT", write.method)
        assertEquals("/v1/devices/device-1/notifications", write.path)
        assertFalse(Json.parseObject(write.body.readUtf8())!!.bool("schedule_reminder", true))
    }

    @Test
    fun keysClaimAndDevicesMatchContractShapes() {
        server.enqueue(jsonResponse(resource("claim_response.json")))
        server.enqueue(jsonResponse("""{"keys":[]}"""))
        server.enqueue(jsonResponse(resource("devices_register_response.json")))
        server.enqueue(jsonResponse(resource("devices_list_response.json")))
        server.enqueue(jsonResponse(resource("devices_delete_response.json")))
        val api = ServerApi("http://127.0.0.1:${server.port}", bearer = "xs_token", allowHttp = true)
        kotlinx.coroutines.runBlocking {
            val key = api.claimKey(" xg_example_only_not_a_real_key_000000000000 ")
            assertEquals("h_01J00000000000000000000000", key.harnessId)
            assertEquals("Office PC", key.displayName)
            assertNull(key.relayEndpoint)
            assertEquals("disabled", key.relayStatus)
            assertTrue(api.listKeys().isEmpty())
            val device = api.registerDevice("android-device-123", "none")
            assertEquals("android-device-123", device?.str("device_id"))
            val devices = api.listDevices()
            assertTrue(devices.isNotEmpty())
            assertEquals("android", devices.first().platform)
            assertEquals("dev_0123456789abcdef01234567", devices.first().id)
            api.deleteDevice("dev_0123456789abcdef01234567")
        }
        val claimReq = server.takeRequest()
        assertEquals("/v1/keys/claim", claimReq.path)
        assertEquals("xg_example_only_not_a_real_key_000000000000", Json.parseObject(claimReq.body.readUtf8())!!.str("api_key"))
        val listReq = server.takeRequest()
        assertEquals("/v1/keys", listReq.path)
        assertEquals("Bearer xs_token", listReq.getHeader("Authorization"))
        val deviceReq = server.takeRequest()
        assertEquals("/v1/devices", deviceReq.path)
        val deviceBody = Json.parseObject(deviceReq.body.readUtf8())!!
        assertEquals("android", deviceBody.str("platform"))
        assertEquals("none", deviceBody.str("push_provider"))
        assertFalse(deviceBody.has("push_token"))
        val listDevicesReq = server.takeRequest()
        assertEquals("/v1/devices", listDevicesReq.path)
        assertEquals("GET", listDevicesReq.method)
        val deleteReq = server.takeRequest()
        assertEquals("DELETE", deleteReq.method)
        assertEquals("/v1/devices/dev_0123456789abcdef01234567", deleteReq.path)
    }

    @Test
    fun relaySessionCreateRenewAndEndUseBearerSession() {
        server.enqueue(
            jsonResponse(
                """{"id":"rls_1","harness_id":"h_1","key_id":"key_1","access_token":"xra_first","expires_at":"2099-01-01T00:00:00Z","renew_after":"2099-01-01T00:00:00Z"}"""
            )
        )
        server.enqueue(
            jsonResponse(
                """{"id":"rls_1","access_token":"xra_second","expires_at":"2099-01-01T00:00:00Z","renew_after":"2099-01-01T00:00:00Z"}"""
            )
        )
        server.enqueue(jsonResponse("""{"ok":true}"""))
        val api = ServerApi("http://127.0.0.1:${server.port}", bearer = "xs_session", allowHttp = true)
        kotlinx.coroutines.runBlocking {
            val created = api.createRelaySession("h_1", "key_1")
            assertEquals("rls_1", created.id)
            assertEquals("xra_first", created.accessToken)
            val renewed = api.renewRelaySession(created.id)
            assertEquals("xra_second", renewed.accessToken)
            api.endRelaySession(created.id)
        }
        val createReq = server.takeRequest()
        assertEquals("POST", createReq.method)
        assertEquals("/v1/relay/sessions", createReq.path)
        assertEquals("Bearer xs_session", createReq.getHeader("Authorization"))
        val createBody = Json.parseObject(createReq.body.readUtf8())!!
        assertEquals("h_1", createBody.str("harness_id"))
        assertEquals("key_1", createBody.str("key_id"))
        val renewReq = server.takeRequest()
        assertEquals("POST", renewReq.method)
        assertEquals("/v1/relay/sessions/rls_1/renew", renewReq.path)
        assertEquals("Bearer xs_session", renewReq.getHeader("Authorization"))
        val endReq = server.takeRequest()
        assertEquals("DELETE", endReq.method)
        assertEquals("/v1/relay/sessions/rls_1", endReq.path)
        assertEquals("Bearer xs_session", endReq.getHeader("Authorization"))
    }

    @Test
    fun healthProbesGetHealthWithoutAuthorizationAndReportsErrors() {
        server.enqueue(jsonResponse("""{"ok":true}"""))
        val api = ServerApi("http://127.0.0.1:${server.port}", bearer = "xs_secret", allowHttp = true)
        val healthy = kotlinx.coroutines.runBlocking { api.health() }
        assertTrue(healthy.ok)
        assertNull(healthy.error)
        assertTrue(healthy.latencyMs >= 0)
        val request = server.takeRequest()
        assertEquals("GET", request.method)
        assertEquals("/health", request.path)
        assertNull(request.getHeader("Authorization"))
        assertNull(request.getHeader("Cookie"))

        server.enqueue(jsonResponse("""{"ok":false}""", 503))
        val unavailable = kotlinx.coroutines.runBlocking { api.health() }
        assertFalse(unavailable.ok)
        assertTrue(unavailable.error!!.contains("503"))
        assertFalse(unavailable.error!!.contains("登录"))

        server.enqueue(jsonResponse("""{"ok":false}"""))
        val invalid = kotlinx.coroutines.runBlocking { api.health() }
        assertFalse(invalid.ok)
        assertTrue(invalid.error!!.contains("无效"))
    }

    @Test
    fun serverUrlNormalizationRequiresHttpsExceptDebugLoopback() {
        assertEquals("https://chat-server.example.com", ServerApi.normalizeBaseUrl("https://chat-server.example.com/"))
        try {
            ServerApi.normalizeBaseUrl("http://chat-server.example.com")
            fail("expected https requirement")
        } catch (_: IllegalArgumentException) {
        }
        assertEquals("http://127.0.0.1:3100", ServerApi.normalizeBaseUrl("http://127.0.0.1:3100/", allowHttp = true))
        assertEquals("http://10.0.2.2:3100", ServerApi.normalizeBaseUrl("http://10.0.2.2:3100/", allowHttp = true))
        try {
            ServerApi.normalizeBaseUrl("http://192.168.1.2:3100", allowHttp = true)
            fail("cleartext only allowed for loopback")
        } catch (_: IllegalArgumentException) {
        }
        try {
            ServerApi.normalizeBaseUrl("https://example.com/path")
            fail("only origin accepted")
        } catch (_: IllegalArgumentException) {
        }
    }
}



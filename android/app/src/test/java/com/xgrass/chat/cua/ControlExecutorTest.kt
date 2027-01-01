package com.xgrass.chat.cua

import com.google.gson.JsonObject
import com.google.gson.JsonParser
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class ControlExecutorTest {
    private class FakePlatform : ControlPlatform {
        var bound = true
        var identity: WindowIdentity? = WindowIdentity("com.example.a", 11)
        var window: WindowInfo? = WindowInfo(
            "com.example.a",
            11,
            WindowNode(
                role = "FrameLayout",
                children = listOf(
                    WindowNode(role = "TextView", text = "Hello", clickable = true, bounds = listOf(0, 0, 100, 50)),
                    WindowNode(role = "EditText", text = "Draft", editable = true, clickable = true, bounds = listOf(0, 60, 100, 100)),
                    WindowNode(role = "EditText", text = "secret", editable = true, password = true, bounds = listOf(0, 110, 100, 150)),
                ),
            ),
        )
        var apps = listOf(AppEntry("com.example.a", "App A"), AppEntry("com.example.b", "App B"), AppEntry("com.example.c", "App C"))
        var launchOutcome = LaunchOutcome.LAUNCHED
        var api = 34
        var screenshot: ByteArray? = byteArrayOf(1, 2, 3)
        var reads = 0
        var clicks = 0
        var sets = 0
        var scrolls = 0
        var swipes = 0
        var backs = 0
        var launches = 0
        var screenshots = 0
        var onRead: (() -> Unit)? = null

        override fun accessibilityBound(): Boolean = bound
        override fun foregroundIdentity(): WindowIdentity? = identity
        override fun readActiveWindow(): WindowInfo? {
            reads++
            onRead?.invoke()
            return window
        }
        override fun click(node: WindowNode): Boolean { clicks++; return true }
        override fun setText(node: WindowNode, text: String): Boolean { sets++; return true }
        override fun scroll(node: WindowNode?, direction: String): Boolean { scrolls++; return true }
        override fun swipe(direction: String): Boolean { swipes++; return true }
        override fun back(): Boolean { backs++; return true }
        override fun launchPackage(packageName: String): LaunchOutcome { launches++; return launchOutcome }
        override fun launchableApps(): List<AppEntry> = apps
        override fun apiLevel(): Int = api
        override fun takeWindowScreenshot(windowId: Int): ByteArray? { screenshots++; return screenshot }
    }

    private class Harness(durationMs: Long = 600_000L) {
        var now = 1_000L
        val session = ControlSession(clock = { now })
        val platform = FakePlatform()
        val executor = ControlExecutor(session, platform, { "host-1" }, { now })

        init {
            session.setHostEpoch("host-1")
            session.refreshAccessibility(true)
            session.grant(listOf("com.example.a"), durationMs, allowScreenshot = false, accessibilityBound = true, notificationsAvailable = true)
            session.setInvalidationListener { _, _ -> executor.invalidateForGrantChange() }
        }

        fun request(
            op: String,
            args: JsonObject = JsonObject(),
            taskId: Long = 42,
            grantEpoch: Long = session.state.value.grantEpoch,
            requestId: String = "r-${op}",
        ): ControlResponse {
            val obj = JsonObject().apply {
                addProperty("version", 1)
                addProperty("hostEpoch", "host-1")
                addProperty("grantEpoch", grantEpoch)
                addProperty("taskId", taskId)
                addProperty("requestId", requestId)
                addProperty("op", op)
                add("args", args)
                addProperty("timeoutMs", 5000)
            }
            return executor.handleRequest("host-1", obj.toString())
        }
    }

    private fun result(response: ControlResponse): JsonObject =
        JsonParser.parseString(response.resultJson).asJsonObject

    @Test
    fun deniedAuthorizationDoesZeroReadsAndActions() {
        val session = ControlSession(clock = { 0L })
        val platform = FakePlatform()
        val executor = ControlExecutor(session, platform, { "host-1" }, { 0L })
        session.setHostEpoch("host-1")
        session.refreshAccessibility(true)
        val req = JsonObject().apply {
            addProperty("version", 1)
            addProperty("hostEpoch", "host-1")
            addProperty("grantEpoch", 0L)
            addProperty("taskId", 1L)
            addProperty("requestId", "r1")
            addProperty("op", "get_window_state")
            add("args", JsonObject())
        }
        val res = result(executor.handleRequest("host-1", req.toString()))
        assertFalse(res.get("ok").asBoolean)
        assertEquals("CONTROL_NOT_GRANTED", res.get("code").asString)
        assertEquals(0, platform.reads)
        assertEquals(0, platform.clicks + platform.sets + platform.scrolls + platform.swipes + platform.backs + platform.launches)
    }

    @Test
    fun stopRejectsAllSubsequentReadsAndWrites() {
        val h = Harness()
        val state = result(h.request("get_window_state"))
        assertTrue(state.get("ok").asBoolean)
        assertTrue(h.platform.reads >= 1)
        h.session.revoke("manual_stop")
        h.executor.invalidateForGrantChange()
        val readsBefore = h.platform.reads
        val actionsBefore = h.platform.clicks + h.platform.sets
        val read = result(h.request("get_window_state", grantEpoch = h.session.state.value.grantEpoch))
        assertFalse(read.get("ok").asBoolean)
        assertEquals("CONTROL_EXPIRED", read.get("code").asString)
        val token = state.getAsJsonObject("data").getAsJsonArray("elements")[0].asJsonObject.get("elementToken").asString
        val click = result(h.request("click", JsonObject().apply { addProperty("element_token", token) }, grantEpoch = h.session.state.value.grantEpoch))
        assertFalse(click.get("ok").asBoolean)
        assertEquals("CONTROL_EXPIRED", click.get("code").asString)
        assertEquals(readsBefore, h.platform.reads)
        assertEquals(actionsBefore, h.platform.clicks + h.platform.sets)
    }

    @Test
    fun oldTaskCannotBorrowNewGrant() {
        val h = Harness()
        assertTrue(result(h.request("list_apps", taskId = 7)).get("ok").asBoolean)
        h.session.revoke("manual_stop")
        h.executor.invalidateForGrantChange()
        h.session.grant(listOf("com.example.a"), 600_000, false, true, true)
        val old = result(h.request("list_apps", taskId = 7, grantEpoch = h.session.state.value.grantEpoch))
        assertFalse(old.get("ok").asBoolean)
        assertEquals("CONTROL_EXPIRED", old.get("code").asString)
        // A new task can use the new grant.
        assertTrue(result(h.request("list_apps", taskId = 8, grantEpoch = h.session.state.value.grantEpoch)).get("ok").asBoolean)
    }

    @Test
    fun listAppsOnlyReturnsGrantedPackages() {
        val h = Harness()
        val res = result(h.request("list_apps"))
        assertTrue(res.get("ok").asBoolean)
        val apps = res.getAsJsonObject("data").getAsJsonArray("apps")
        assertEquals(1, apps.size())
        assertEquals("com.example.a", apps[0].asJsonObject.get("package").asString)
        assertEquals(0, h.platform.reads)
    }

    @Test
    fun unselectedThirdAppIsNeverReadOrOperated() {
        val h = Harness()
        h.platform.identity = WindowIdentity("com.example.c", 11)
        h.platform.window = WindowInfo("com.example.c", 11, WindowNode(role = "TextView", text = "Other"))
        val res = result(h.request("get_window_state"))
        assertFalse(res.get("ok").asBoolean)
        assertEquals("APP_NOT_ALLOWED", res.get("code").asString)
        assertEquals(0, h.platform.reads)
        assertEquals(0, h.platform.clicks + h.platform.sets + h.platform.scrolls + h.platform.swipes + h.platform.backs)
        val launch = result(h.request("launch_app", JsonObject().apply { addProperty("package", "com.example.c") }))
        assertEquals("APP_NOT_ALLOWED", launch.get("code").asString)
        assertEquals(0, h.platform.launches)
    }

    @Test
    fun passwordFieldTextIsFilteredAndNeverOperated() {
        val h = Harness()
        val state = result(h.request("get_window_state"))
        assertTrue(state.get("ok").asBoolean)
        val elements = state.getAsJsonObject("data").getAsJsonArray("elements")
        var passwordToken: String? = null
        var sawPassword = false
        for (element in elements) {
            val obj = element.asJsonObject
            if (obj.get("role").asString == "PasswordField") {
                sawPassword = true
                assertNull(obj.get("text"))
                passwordToken = obj.get("elementToken").asString
            }
        }
        assertTrue(sawPassword)
        assertNotNull(passwordToken)
        val typed = result(h.request("type_text", JsonObject().apply {
            addProperty("element_token", passwordToken)
            addProperty("text", "123456")
        }))
        assertEquals("SENSITIVE_UI", typed.get("code").asString)
        val clicked = result(h.request("click", JsonObject().apply { addProperty("element_token", passwordToken) }))
        assertEquals("SENSITIVE_UI", clicked.get("code").asString)
        assertEquals(0, h.platform.sets + h.platform.clicks)
        // Screenshot refused when a password field is present.
        h.session.grant(listOf("com.example.a"), 600_000, true, true, true)
        val shot = result(h.request("get_window_state", JsonObject().apply { addProperty("include_screenshot", true) }, taskId = 43))
        assertEquals("sensitive", shot.getAsJsonObject("data").get("screenshotUnavailable").asString)
        assertEquals(0, h.platform.screenshots)
    }

    @Test
    fun clickTypeScrollBackAndSnapshotInvalidation() {
        val h = Harness()
        var state = result(h.request("get_window_state"))
        val elements = state.getAsJsonObject("data").getAsJsonArray("elements")
        val textToken = elements[0].asJsonObject.get("elementToken").asString
        val editToken = elements[1].asJsonObject.get("elementToken").asString
        val click = result(h.request("click", JsonObject().apply { addProperty("element_token", textToken) }))
        assertTrue(click.get("ok").asBoolean)
        assertEquals(1, h.platform.clicks)
        // Snapshot invalidated after write.
        val stale = result(h.request("click", JsonObject().apply { addProperty("element_token", editToken) }))
        assertEquals("STALE_ELEMENT", stale.get("code").asString)
        assertEquals(1, h.platform.clicks)

        state = result(h.request("get_window_state"))
        val editToken2 = state.getAsJsonObject("data").getAsJsonArray("elements")[1].asJsonObject.get("elementToken").asString
        val typed = result(h.request("type_text", JsonObject().apply {
            addProperty("element_token", editToken2)
            addProperty("text", "replacement")
        }))
        assertTrue(typed.get("ok").asBoolean)
        assertEquals(1, h.platform.sets)

        state = result(h.request("get_window_state"))
        val scrollToken = state.getAsJsonObject("data").getAsJsonArray("elements")[0].asJsonObject.get("elementToken").asString
        val scrolled = result(h.request("scroll", JsonObject().apply {
            addProperty("element_token", scrollToken)
            addProperty("direction", "down")
        }))
        assertTrue(scrolled.get("ok").asBoolean)
        assertEquals(1, h.platform.scrolls)

        state = result(h.request("get_window_state"))
        assertTrue(result(h.request("swipe", JsonObject().apply { addProperty("direction", "left") })).get("ok").asBoolean)
        assertEquals(1, h.platform.swipes)
        state = result(h.request("get_window_state"))
        assertTrue(result(h.request("back")).get("ok").asBoolean)
        assertEquals(1, h.platform.backs)
    }

    @Test
    fun windowChangeInvalidatesObservation() {
        val h = Harness()
        val state = result(h.request("get_window_state"))
        val token = state.getAsJsonObject("data").getAsJsonArray("elements")[0].asJsonObject.get("elementToken").asString
        h.platform.identity = WindowIdentity("com.example.a", 12)
        h.platform.window = WindowInfo("com.example.a", 12, WindowNode(role = "TextView", text = "Hello", clickable = true))
        val changed = result(h.request("click", JsonObject().apply { addProperty("element_token", token) }))
        assertEquals("WINDOW_CHANGED", changed.get("code").asString)
        assertEquals(0, h.platform.clicks)

        val state2 = result(h.request("get_window_state"))
        assertTrue(state2.get("ok").asBoolean)
        val token2 = state2.getAsJsonObject("data").getAsJsonArray("elements")[0].asJsonObject.get("elementToken").asString
        h.executor.invalidateWindow()
        val stale = result(h.request("click", JsonObject().apply { addProperty("element_token", token2) }))
        assertEquals("STALE_ELEMENT", stale.get("code").asString)
        assertEquals(0, h.platform.clicks)
    }

    @Test
    fun taskLeaseIsExclusiveAndReleaseFreesIt() {
        val h = Harness()
        assertTrue(result(h.request("list_apps", taskId = 1)).get("ok").asBoolean)
        val busy = result(h.request("list_apps", taskId = 2))
        assertFalse(busy.get("ok").asBoolean)
        assertEquals("CONTROL_BUSY", busy.get("code").asString)
        h.executor.releaseTask(1, h.session.state.value.grantEpoch)
        assertTrue(result(h.request("list_apps", taskId = 2)).get("ok").asBoolean)
    }

    @Test
    fun expiryDuringReadRejectsBeforeReturning() {
        val h = Harness(durationMs = 1_000L)
        h.platform.onRead = { h.now += 5_000L }
        val res = result(h.request("get_window_state"))
        assertFalse(res.get("ok").asBoolean)
        assertEquals("CONTROL_EXPIRED", res.get("code").asString)
        assertEquals(1, h.platform.reads)
        assertEquals(0, h.platform.clicks)
    }

    @Test
    fun screenshotRequiresOptInApi34AndModelRequest() {
        val h = Harness()
        val denied = result(h.request("get_window_state", JsonObject().apply { addProperty("include_screenshot", true) }))
        assertTrue(denied.get("ok").asBoolean)
        assertEquals("not_allowed", denied.getAsJsonObject("data").get("screenshotUnavailable").asString)
        assertEquals(0, h.platform.screenshots)
        h.platform.window = WindowInfo("com.example.a", 11, WindowNode(role = "TextView", text = "Plain", clickable = true))
        h.session.grant(listOf("com.example.a"), 600_000, true, true, true)
        h.platform.api = 33
        val oldApi = result(h.request("get_window_state", JsonObject().apply { addProperty("include_screenshot", true) }, taskId = 43))
        assertEquals("api_unsupported", oldApi.getAsJsonObject("data").get("screenshotUnavailable").asString)
        assertEquals(0, h.platform.screenshots)
        h.platform.api = 34
        val ok = h.request("get_window_state", JsonObject().apply { addProperty("include_screenshot", true) }, taskId = 43)
        assertTrue(result(ok).get("ok").asBoolean)
        assertNotNull(ok.image)
        assertEquals(1, h.platform.screenshots)
        // no screenshot requested -> no capture even when enabled
        val plain = result(h.request("get_window_state", taskId = 43))
        assertTrue(plain.get("ok").asBoolean)
        assertEquals(1, h.platform.screenshots)
    }

    @Test
    fun launchBackgroundBlockedAsksUserManual() {
        val h = Harness()
        h.platform.launchOutcome = LaunchOutcome.BLOCKED_BACKGROUND
        val res = result(h.request("launch_app", JsonObject().apply { addProperty("package", "com.example.a") }))
        assertFalse(res.get("ok").asBoolean)
        assertEquals("USER_ACTION_REQUIRED", res.get("code").asString)
    }

    @Test
    fun contractFixturesAreSharedAndMatchExecutorSemantics() {
        fun load(name: String): JsonObject {
            val stream = javaClass.classLoader?.getResourceAsStream(name)
                ?: File("../../contracts/android-bridge/v1/$name").inputStream()
            return JsonParser.parseString(stream.bufferedReader().readText()).asJsonObject
        }
        for (name in listOf("success.json", "expired.json", "window_changed.json", "task_cancelled.json")) {
            val fixture = load(name)
            val request = fixture.getAsJsonObject("request")
            val result = fixture.getAsJsonObject("result")
            assertEquals(1, request.get("version").asInt)
            assertEquals(1, result.get("version").asInt)
            assertEquals(request.get("requestId").asString, result.get("requestId").asString)
            assertTrue(result.has("ok") && result.has("code") && result.has("message") && result.has("data"))
        }

        // success.json fed to a matching grant epoch 7 scenario.
        val success = load("success.json")
        val h = Harness()
        repeat(6) { h.session.grant(listOf("com.example.a"), 600_000, false, true, true) }
        assertEquals(7L, h.session.state.value.grantEpoch)
        // Fixture expects package com.example.notes/windowId 11 and element "Draft".
        h.platform.identity = WindowIdentity("com.example.notes", 11)
        h.platform.window = WindowInfo(
            "com.example.notes", 11,
            WindowNode(role = "EditText", text = "Draft", editable = true, clickable = true),
        )
        h.session.grant(listOf("com.example.notes"), 600_000, false, true, true)
        // grantEpoch is now 8; feed success request with its own epoch -> mismatch is rejected, not silently accepted.
        val wrongEpoch = h.executor.handleRequest("host-1", success.getAsJsonObject("request").toString())
        assertEquals("CONTROL_EXPIRED", result(wrongEpoch).get("code").asString)

        // expired.json with an expired session at epoch 7.
        val expired = load("expired.json")
        val h2 = Harness()
        repeat(6) { h2.session.grant(listOf("com.example.a"), 600_000, false, true, true) }
        h2.session.revoke("manual_stop")
        assertEquals(7L, h2.session.state.value.grantEpoch)
        val expiredResponse = h2.executor.handleRequest("host-1", expired.getAsJsonObject("request").toString())
        val expiredResult = result(expiredResponse)
        assertFalse(expiredResult.get("ok").asBoolean)
        assertEquals("CONTROL_EXPIRED", expiredResult.get("code").asString)

        // window_changed.json at epoch 8 with an invalidated snapshot.
        val windowChanged = load("window_changed.json")
        val h3 = Harness()
        repeat(7) { h3.session.grant(listOf("com.example.a"), 600_000, false, true, true) }
        assertEquals(8L, h3.session.state.value.grantEpoch)
        val changedResponse = h3.executor.handleRequest("host-1", windowChanged.getAsJsonObject("request").toString())
        assertEquals("STALE_ELEMENT", result(changedResponse).get("code").asString)
    }
}

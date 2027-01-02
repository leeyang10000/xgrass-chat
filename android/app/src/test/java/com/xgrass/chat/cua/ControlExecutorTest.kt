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
        var readyOverride: Boolean? = null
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
        var frame: WindowFrame? = WindowFrame(
            bytes = byteArrayOf(1, 2, 3),
            width = 100,
            height = 100,
            windowBounds = listOf(0, 0, 100, 100),
        )
        var reads = 0
        var clicks = 0
        var sets = 0
        var scrolls = 0
        var swipes = 0
        var backs = 0
        var homes = 0
        var launches = 0
        var screenshots = 0
        var swipeOk = true
        var backOk = true
        var homeOk = true
        var onRead: (() -> Unit)? = null
        var onHome: (() -> Unit)? = null

        override fun accessibilityBound(): Boolean = bound
        override fun ready(): Boolean = readyOverride ?: bound
        override fun foregroundIdentity(): WindowIdentity? = identity
        override fun readActiveWindow(): WindowInfo? {
            reads++
            onRead?.invoke()
            return window
        }
        override fun click(node: WindowNode): Boolean { clicks++; return true }
        override fun setText(node: WindowNode, text: String): Boolean { sets++; return true }
        override fun scroll(node: WindowNode?, direction: String): Boolean { scrolls++; return true }
        override fun swipe(direction: String): Boolean { swipes++; return swipeOk }
        override fun back(): Boolean { backs++; return backOk }
        override fun home(): Boolean {
            homes++
            onHome?.invoke()
            return homeOk
        }
        override fun launchPackage(packageName: String): LaunchOutcome { launches++; return launchOutcome }
        override fun launchableApps(): List<AppEntry> = apps
        override fun apiLevel(): Int = api
        override fun takeWindowFrame(windowId: Int, isCancelled: () -> Boolean): WindowFrame? {
            screenshots++
            if (isCancelled()) return null
            return frame ?: screenshot?.let { WindowFrame(it, 100, 100) }
        }
    }

    private class Harness(
        durationMs: Long = 600_000L,
        recognizer: WindowTextRecognizer = UnavailableWindowTextRecognizer,
    ) {
        var now = 1_000L
        val session = ControlSession(clock = { now })
        val platform = FakePlatform()
        val background = FakePlatform()
        var backgroundReady = false
        val executor = ControlExecutor(
            session, platform, { "host-1" }, { now }, recognizer,
            backgroundPlatform = { if (backgroundReady) background else null },
        )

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
            route: String? = null,
            surfaceEpoch: Long? = null,
            backend: String? = null,
            owner: String? = null,
            backendEpoch: Long? = null,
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
                if (route != null) addProperty("route", route)
                if (surfaceEpoch != null) addProperty("surfaceEpoch", surfaceEpoch)
                if (backend != null) addProperty("backend", backend)
                if (owner != null) addProperty("owner", owner)
                if (backendEpoch != null) addProperty("backendEpoch", backendEpoch)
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
    fun legacyMainRequestsStayAcceptedWhileBackgroundGrantIsExplicitAndNeverFallsBack() {
        val h = Harness()
        // Legacy main request (no route/surface fields) is still accepted.
        val main = result(h.request("get_window_state"))
        assertTrue(main.get("ok").asBoolean)
        assertEquals(1, h.platform.reads)

        // Re-grant on the background route; it gets its own surface epoch.
        val grant = h.session.grant(
            listOf("com.example.a"), 600_000, false, true, true,
            route = ControlProjection.ROUTE_BACKGROUND, allowLocalOcr = true,
            backgroundReady = true,
        )
        assertTrue(grant is GrantResult.Granted)
        val backgroundEpoch = h.session.state.value.surfaceEpoch
        assertEquals(1L, backgroundEpoch)
        val task = 55L
        val readsBefore = h.platform.reads

        // A legacy request without route must not be interpreted as main.
        val legacy = result(h.request("get_window_state", taskId = task))
        assertEquals("ROUTE_MISMATCH", legacy.get("code").asString)
        // Explicit main cannot use a background grant.
        val wrong = result(h.request("get_window_state", taskId = task, route = "main", surfaceEpoch = 0L))
        assertEquals("ROUTE_MISMATCH", wrong.get("code").asString)
        // Background route without the surface epoch is rejected too.
        val missingSurface = result(h.request("get_window_state", taskId = task, route = "background"))
        assertEquals("SURFACE_CHANGED", missingSurface.get("code").asString)
        // Without a ready background platform: never execute against main.
        val unavailable = result(
            h.request("get_window_state", taskId = task, route = "background", surfaceEpoch = backgroundEpoch),
        )
        assertEquals("ROUTE_UNAVAILABLE", unavailable.get("code").asString)
        assertEquals(readsBefore, h.platform.reads)

        h.backgroundReady = true
        val ready = result(
            h.request("get_window_state", taskId = task, route = "background", surfaceEpoch = backgroundEpoch),
        )
        assertTrue(ready.get("ok").asBoolean)
        assertEquals(readsBefore, h.platform.reads)
        assertTrue(h.background.reads >= 1)
    }

    @Test
    fun backgroundSwipeAndBackNeverFallBackToMain() {
        val h = Harness()
        h.backgroundReady = true
        h.background.swipeOk = false
        h.background.backOk = false
        val grant = h.session.grant(
            listOf("com.example.a"), 600_000, false, true, true,
            route = ControlProjection.ROUTE_BACKGROUND, allowLocalOcr = false,
            backgroundReady = true,
        )
        assertTrue(grant is GrantResult.Granted)
        val epoch = h.session.state.value.surfaceEpoch
        val observed = result(h.request("get_window_state", taskId = 77, route = "background", surfaceEpoch = epoch))
        assertTrue(observed.get("ok").asBoolean)
        assertEquals(0, h.platform.reads)
        val swipe = result(
            h.request(
                "swipe",
                JsonObject().apply { addProperty("direction", "down") },
                taskId = 77,
                route = "background",
                surfaceEpoch = epoch,
            ),
        )
        assertEquals("ROUTE_UNAVAILABLE", swipe.get("code").asString)
        assertEquals(0, h.platform.swipes)
        assertTrue(h.background.swipes >= 1)
        val back = result(h.request("back", taskId = 77, route = "background", surfaceEpoch = epoch))
        assertEquals("ROUTE_UNAVAILABLE", back.get("code").asString)
        assertEquals(0, h.platform.backs)
        assertTrue(h.background.backs >= 1)
    }

    @Test
    fun pauseDropsSnapshotAndResumeRequiresFreshObservationForOriginalTask() {
        val h = Harness()
        val state = result(h.request("get_window_state", taskId = 42))
        assertTrue(state.get("ok").asBoolean)
        val oldToken = state.getAsJsonObject("data").getAsJsonArray("elements")[0].asJsonObject.get("elementToken").asString
        assertEquals(42L, h.executor.ownerTaskId())

        h.session.pause("sensitive")
        h.executor.pauseForGrant()
        val paused = result(h.request("click", JsonObject().apply { addProperty("element_token", oldToken) }))
        assertEquals("CONTROL_PAUSED", paused.get("code").asString)
        assertEquals(0, h.platform.clicks)

        // Another task cannot resume; the original task resumes without a time extension.
        assertEquals("CONTROL_NOT_GRANTED", (h.session.resume(43) as GrantResult.Rejected).code)
        assertTrue(h.session.resume(42) is GrantResult.Granted)
        val stale = result(h.request("click", JsonObject().apply { addProperty("element_token", oldToken) }))
        assertEquals("STALE_ELEMENT", stale.get("code").asString)
        assertEquals(0, h.platform.clicks)
        val fresh = result(h.request("get_window_state"))
        assertTrue(fresh.get("ok").asBoolean)
        val freshToken = fresh.getAsJsonObject("data").getAsJsonArray("elements")[0].asJsonObject.get("elementToken").asString
        assertTrue(result(h.request("click", JsonObject().apply { addProperty("element_token", freshToken) })).get("ok").asBoolean)
        assertEquals(1, h.platform.clicks)
    }

    @Test
    fun cancelRequestSettlesInFlightReadAsCancelledWithoutAction() {
        val h = Harness()
        h.platform.onRead = { h.executor.cancelRequest("r-get_window_state") }
        val res = result(h.request("get_window_state", requestId = "r-get_window_state"))
        assertFalse(res.get("ok").asBoolean)
        assertEquals("CANCELLED", res.get("code").asString)
        assertEquals(1, h.platform.reads)
        assertEquals(0, h.platform.clicks + h.platform.sets + h.platform.scrolls + h.platform.swipes + h.platform.backs)
    }

    @Test
    fun snapshotTokensAreBoundToHostEpoch() {
        val h = Harness()
        val state = result(h.request("get_window_state"))
        val token = state.getAsJsonObject("data").getAsJsonArray("elements")[0].asJsonObject.get("elementToken").asString
        h.session.setHostEpoch("host-2")
        val stale = result(h.request("click", JsonObject().apply { addProperty("element_token", token) }))
        assertEquals("STALE_ELEMENT", stale.get("code").asString)
        assertEquals(0, h.platform.clicks)
    }

    @Test
    fun ocrSupplementsMissingTextWithoutCreatingClickableTokens() {
        val h = Harness(recognizer = WindowTextRecognizer { _, _, _ ->
            WindowRecognition.Text(
                listOf(
                    OcrText("购物清单", listOf(10, 10, 60, 25), 0.9f),
                    OcrText("购物清单", listOf(10, 10, 60, 25), 0.8f),
                    OcrText("牛奶 13800138000", listOf(10, 30, 90, 45), 0.9f),
                ),
            )
        })
        h.platform.window = WindowInfo(
            "com.example.a", 11,
            WindowNode(role = "ImageView", clickable = true, bounds = listOf(0, 0, 100, 100)),
            bounds = listOf(0, 0, 100, 100),
        )
        h.session.grant(listOf("com.example.a"), 600_000, false, true, true, allowLocalOcr = true)
        val res = result(h.request("get_window_state", taskId = 43))
        assertTrue(res.get("ok").asBoolean)
        val data = res.getAsJsonObject("data")
        assertTrue(data.getAsJsonObject("ocr").get("used").asBoolean)
        assertEquals("on_device", data.getAsJsonObject("ocr").get("source").asString)
        val elements = data.getAsJsonArray("elements")
        val ocrElements = elements.map { it.asJsonObject }.filter { it.get("source")?.asString == "ocr" }
        assertEquals(2, ocrElements.size)
        for (el in ocrElements) {
            assertFalse(el.has("elementToken"))
            assertEquals(0, el.getAsJsonArray("actions").size())
        }
        assertTrue(ocrElements.any { it.get("text").asString == "牛奶 [已脱敏手机号]" })
        // Capture happened locally once even though screenshot upload was not allowed.
        assertEquals(1, h.platform.screenshots)
        // OCR text cannot be used as a click token.
        val click = result(h.request("click", JsonObject().apply {
            addProperty("element_token", ocrElements[0].get("text").asString)
        }, taskId = 43))
        assertEquals("STALE_ELEMENT", click.get("code").asString)
        assertEquals(0, h.platform.clicks)
    }

    @Test
    fun ocrIsNotRunWithoutSeparateConsentOrWhenAccessibilityTextExists() {
        var calls = 0
        val h = Harness(recognizer = WindowTextRecognizer { _, _, _ ->
            calls++
            WindowRecognition.Text(listOf(OcrText("Hidden", listOf(0, 0, 50, 20))))
        })
        h.platform.window = WindowInfo("com.example.a", 11, WindowNode(role = "ImageView"))
        // Default grant has allowLocalOcr = false.
        val denied = result(h.request("get_window_state"))
        assertTrue(denied.get("ok").asBoolean)
        assertEquals("not_allowed", denied.getAsJsonObject("data").getAsJsonObject("ocr").get("reason").asString)
        assertEquals(0, calls)
        assertEquals(0, h.platform.screenshots)

        // With OCR allowed but accessible text present, the tree remains primary.
        h.platform.window = WindowInfo("com.example.a", 11, WindowNode(role = "TextView", text = "Hello"))
        h.session.grant(listOf("com.example.a"), 600_000, false, true, true, allowLocalOcr = true)
        val tree = result(h.request("get_window_state", taskId = 43))
        assertEquals("accessibility_text_present", tree.getAsJsonObject("data").getAsJsonObject("ocr").get("reason").asString)
        assertEquals(0, calls)
        assertEquals(0, h.platform.screenshots)
    }

    @Test
    fun ocrAndExplicitScreenshotShareOneFrame() {
        val h = Harness(recognizer = WindowTextRecognizer { _, _, _ ->
            WindowRecognition.Text(listOf(OcrText("Label", listOf(10, 10, 50, 20))))
        })
        h.platform.window = WindowInfo("com.example.a", 11, WindowNode(role = "ImageView"))
        h.session.grant(listOf("com.example.a"), 600_000, true, true, true, allowLocalOcr = true)
        val response = h.request(
            "get_window_state",
            JsonObject().apply { addProperty("include_screenshot", true) },
            taskId = 43,
        )
        val res = result(response)
        assertTrue(res.get("ok").asBoolean)
        assertEquals(1, h.platform.screenshots)
        assertNotNull(response.image)
        assertTrue(res.getAsJsonObject("data").get("screenshot").asBoolean)
        assertTrue(res.getAsJsonObject("data").getAsJsonObject("ocr").get("used").asBoolean)
    }

    @Test
    fun ocrTimeoutDiscardsLateResultAndKeepsTreeUsable() {
        var now = 1_000L
        val session = ControlSession(clock = { now })
        val platform = FakePlatform().apply {
            window = WindowInfo("com.example.a", 11, WindowNode(role = "ImageView"))
        }
        val executor = ControlExecutor(session, platform, { "host-1" }, { now }, WindowTextRecognizer { _, _, _ ->
            now += ControlExecutor.OCR_TIMEOUT_MS + 1
            WindowRecognition.Text(listOf(OcrText("Late", listOf(0, 0, 50, 20))))
        })
        session.setHostEpoch("host-1")
        session.refreshAccessibility(true)
        session.grant(listOf("com.example.a"), 600_000, false, true, true, allowLocalOcr = true)
        val req = JsonObject().apply {
            addProperty("version", 1)
            addProperty("hostEpoch", "host-1")
            addProperty("grantEpoch", session.state.value.grantEpoch)
            addProperty("taskId", 42L)
            addProperty("requestId", "r-ocr")
            addProperty("op", "get_window_state")
            add("args", JsonObject())
        }
        val res = result(executor.handleRequest("host-1", req.toString()))
        assertTrue(res.get("ok").asBoolean)
        val data = res.getAsJsonObject("data")
        assertEquals("timeout", data.getAsJsonObject("ocr").get("reason").asString)
        assertFalse(data.getAsJsonArray("elements").any { it.asJsonObject.get("source")?.asString == "ocr" })
    }

    @Test
    fun ocrCancellationAndWindowChangeDiscardResults() {
        lateinit var h: Harness
        h = Harness(recognizer = WindowTextRecognizer { _, _, isCancelled ->
            h.executor.cancelRequest("r-get_window_state")
            if (isCancelled()) WindowRecognition.Unavailable("cancelled")
            else WindowRecognition.Text(listOf(OcrText("Late", listOf(0, 0, 50, 20))))
        })
        h.platform.window = WindowInfo("com.example.a", 11, WindowNode(role = "ImageView"))
        h.session.grant(listOf("com.example.a"), 600_000, false, true, true, allowLocalOcr = true)
        val cancelled = result(h.request("get_window_state", requestId = "r-get_window_state", taskId = 43))
        assertEquals("CANCELLED", cancelled.get("code").asString)

        lateinit var h2: Harness
        h2 = Harness(recognizer = WindowTextRecognizer { _, _, _ ->
            h2.platform.identity = WindowIdentity("com.example.a", 12)
            WindowRecognition.Text(listOf(OcrText("Late", listOf(0, 0, 50, 20))))
        })
        h2.platform.window = WindowInfo("com.example.a", 11, WindowNode(role = "ImageView"))
        h2.session.grant(listOf("com.example.a"), 600_000, false, true, true, allowLocalOcr = true)
        val changed = result(h2.request("get_window_state", taskId = 43))
        assertEquals("WINDOW_CHANGED", changed.get("code").asString)
    }

    @Test
    fun sensitivePagePausesAndDropsOcrResults() {
        val h = Harness(recognizer = WindowTextRecognizer { _, _, _ ->
            WindowRecognition.Text(listOf(OcrText("验证码 123456", listOf(0, 0, 80, 20))))
        })
        h.platform.window = WindowInfo("com.example.a", 11, WindowNode(role = "ImageView"))
        h.session.grant(listOf("com.example.a"), 600_000, true, true, true, allowLocalOcr = true)
        val res = result(h.request("get_window_state", JsonObject().apply { addProperty("include_screenshot", true) }))
        assertEquals("SENSITIVE_UI", res.get("code").asString)
        assertEquals(ControlProjection.STATE_PAUSED, h.session.state.value.state)
        assertEquals(1, h.platform.screenshots) // one local frame was needed for OCR
        // Accessible sensitive page is stopped before any capture.
        val h2 = Harness()
        h2.platform.window = WindowInfo(
            "com.example.a", 11,
            WindowNode(role = "TextView", text = "请输入短信验证码"),
        )
        h2.session.grant(listOf("com.example.a"), 600_000, true, true, true, allowLocalOcr = true)
        val blocked = result(h2.request("get_window_state", JsonObject().apply { addProperty("include_screenshot", true) }))
        assertEquals("SENSITIVE_UI", blocked.get("code").asString)
        assertEquals(ControlProjection.STATE_PAUSED, h2.session.state.value.state)
        assertEquals(0, h2.platform.screenshots)
    }

    @Test
    fun executorReportsCoarseTaskProgressWithoutInputOrWindowContent() {
        val h = Harness()
        assertTrue(result(h.request("list_apps")).get("ok").asBoolean)
        // Listing apps does not start the task overlay/progress.
        assertEquals(null, h.session.taskProgress.value)
        val state = result(h.request("get_window_state"))
        assertTrue(state.get("ok").asBoolean)
        val progress = h.session.taskProgress.value!!
        assertEquals("com.example.a", progress.packageName)
        assertEquals("App A", progress.appLabel)
        assertEquals(ControlTaskProgress.PHASE_READING, progress.phase)
        assertEquals(0, progress.steps)
        val token = state.getAsJsonObject("data").getAsJsonArray("elements")[0].asJsonObject.get("elementToken").asString
        assertTrue(result(h.request("click", JsonObject().apply { addProperty("element_token", token) })).get("ok").asBoolean)
        assertEquals(1, h.session.taskProgress.value?.steps)
        // Only package/label/phase/step/time are stored; no input/window content exists.
        val fields = ControlTaskProgress::class.java.declaredFields
            .filterNot { java.lang.reflect.Modifier.isStatic(it.modifiers) }
            .map { it.name }
            .toSet()
        assertEquals(setOf("packageName", "appLabel", "phase", "steps", "startedAtElapsed"), fields)
        h.executor.releaseTask(42, h.session.state.value.grantEpoch)
        assertEquals(null, h.session.taskProgress.value)
        assertEquals(ControlProjection.STATE_ACTIVE, h.session.state.value.state)
    }

    @Test
    fun contractFixturesAreSharedAndMatchExecutorSemantics() {
        fun load(name: String): JsonObject {
            val stream = javaClass.classLoader?.getResourceAsStream(name)
                ?: File("../../contracts/android-bridge/v1/$name").inputStream()
            return JsonParser.parseString(stream.bufferedReader().readText()).asJsonObject
        }
        for (name in listOf(
            "success.json", "expired.json", "window_changed.json", "task_cancelled.json",
            "live_write.json", "backend_unavailable.json",
        )) {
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

        // Live projection fixture carries explicit backend/owner/epoch/capabilities.
        val liveProjection = load("live_projection.json").getAsJsonObject("projection")
        assertEquals("shizuku", liveProjection.get("backend").asString)
        assertEquals("live", liveProjection.get("owner").asString)
        assertEquals(4L, liveProjection.get("backendEpoch").asLong)
        assertTrue(liveProjection.get("ready").asBoolean)
        assertFalse(liveProjection.get("accessibilityBound").asBoolean)
        assertTrue(liveProjection.getAsJsonObject("capabilities").get("typeText").asBoolean)
    }

    @Test
    fun shizukuAndLiveGrantValidateExplicitBindingAndNeverProbeOtherBackends() {
        val session = ControlSession(clock = { 1_000L })
        val accessibilityMain = FakePlatform().apply { bound = false }
        val shizuku = FakePlatform().apply {
            bound = false
            readyOverride = true
            identity = WindowIdentity("com.example.a", 11)
        }
        val registry = ControlBackendRegistry().apply {
            register(
                ControlProjection.BACKEND_ACCESSIBILITY,
                ControlProjection.ROUTE_MAIN,
                ready = { accessibilityMain.ready() },
                platform = { accessibilityMain },
            )
            register(
                ControlProjection.BACKEND_SHIZUKU,
                ControlProjection.ROUTE_MAIN,
                epoch = { 5L },
                ready = { shizuku.ready() },
                platform = { shizuku },
            )
        }
        val executor = ControlExecutor(
            session, accessibilityMain, { "host-1" }, { 1_000L },
            backendRegistry = registry,
        )
        session.setHostEpoch("host-1")
        // Shizuku grant must not require (or claim) accessibility binding.
        val granted = session.grant(
            listOf("com.example.a"), 600_000, false,
            accessibilityBound = false,
            notificationsAvailable = true,
            backend = ControlProjection.BACKEND_SHIZUKU,
            owner = ControlProjection.OWNER_LIVE,
            backendReady = true,
            backendEpoch = 5L,
            capabilities = ControlCapabilities(observe = true, click = true, typeText = true, scroll = true),
        )
        assertTrue(granted is GrantResult.Granted)
        val projection = session.state.value
        assertEquals(ControlProjection.BACKEND_SHIZUKU, projection.backend)
        assertEquals(ControlProjection.OWNER_LIVE, projection.owner)
        assertEquals(5L, projection.backendEpoch)
        assertTrue(projection.ready)
        assertFalse(projection.accessibilityBound)

        fun request(
            op: String,
            args: JsonObject = JsonObject(),
            backend: String? = "shizuku",
            owner: String? = "live",
            backendEpoch: Long? = 5L,
            taskId: Long = 99L,
        ): JsonObject {
            val obj = JsonObject().apply {
                addProperty("version", 1)
                addProperty("hostEpoch", "host-1")
                addProperty("grantEpoch", projection.grantEpoch)
                addProperty("taskId", taskId)
                addProperty("requestId", "r-$op")
                addProperty("op", op)
                add("args", args)
                addProperty("timeoutMs", 5000)
                addProperty("route", "main")
                addProperty("surfaceEpoch", 0L)
                if (backend != null) addProperty("backend", backend)
                if (owner != null) addProperty("owner", owner)
                if (backendEpoch != null) addProperty("backendEpoch", backendEpoch)
            }
            return result(executor.handleRequest("host-1", obj.toString()))
        }

        // Legacy request without backend fields cannot borrow shizuku/Live.
        val legacy = request("get_window_state", backend = null, owner = null, backendEpoch = null)
        assertEquals("BACKEND_MISMATCH", legacy.get("code").asString)
        // Partial binding fields are rejected too.
        val partial = request("get_window_state", owner = null)
        assertEquals("BACKEND_MISMATCH", partial.get("code").asString)
        // Wrong backend/owner/epoch are rejected before reading anything.
        assertEquals("BACKEND_MISMATCH", request("get_window_state", backend = "accessibility").get("code").asString)
        assertEquals("OWNER_MISMATCH", request("get_window_state", owner = "worker").get("code").asString)
        assertEquals("BACKEND_MISMATCH", request("get_window_state", backendEpoch = 4L).get("code").asString)
        assertEquals(0, shizuku.reads)
        assertEquals(0, accessibilityMain.reads)

        // Matching explicit binding executes only on the authorized backend.
        val observed = request("get_window_state")
        assertTrue(observed.get("ok").asBoolean)
        assertTrue(shizuku.reads >= 1)
        assertEquals(0, accessibilityMain.reads)

        // Accessibility unbinding must not disturb the active shizuku grant.
        session.refreshAccessibility(false)
        assertEquals(ControlProjection.STATE_ACTIVE, session.state.value.state)
        assertTrue(session.state.value.ready)
        // Losing the selected backend invalidates immediately.
        val invalidations = mutableListOf<String>()
        session.setInvalidationListener { _, reason -> invalidations.add(reason) }
        assertTrue(session.refreshBackend("accessibility", 0L, false, "other_backend_lost") == false)
        assertEquals(ControlProjection.STATE_ACTIVE, session.state.value.state)
        // Wrong backend epoch is ignored.
        assertFalse(session.refreshBackend("shizuku", 4L, false, "stale_epoch"))
        assertEquals(ControlProjection.STATE_ACTIVE, session.state.value.state)
        // Matching backend loss invalidates.
        assertTrue(session.refreshBackend("shizuku", 5L, false, "shizuku_dead"))
        assertEquals(ControlProjection.STATE_EXPIRED, session.state.value.state)
        assertEquals("shizuku_dead", session.state.value.reason)
        assertEquals(listOf("shizuku_dead"), invalidations)
        val afterLoss = request("get_window_state")
        assertEquals("CONTROL_EXPIRED", afterLoss.get("code").asString)
    }

    @Test
    fun missingOrUnreadyBackendReturnsBackendUnavailableWithoutAccessibilityFallback() {
        val session = ControlSession(clock = { 1_000L })
        val accessibilityMain = FakePlatform()
        val shizuku = FakePlatform().apply {
            bound = false
            readyOverride = true
        }
        val registry = ControlBackendRegistry().apply {
            register(
                ControlProjection.BACKEND_ACCESSIBILITY,
                ControlProjection.ROUTE_MAIN,
                ready = { accessibilityMain.ready() },
                platform = { accessibilityMain },
            )
        }
        val executor = ControlExecutor(
            session, accessibilityMain, { "host-1" }, { 1_000L },
            backendRegistry = registry,
        )
        session.setHostEpoch("host-1")
        val grant = session.grant(
            listOf("com.example.a"), 600_000, false, false, true,
            backend = ControlProjection.BACKEND_SHIZUKU,
            backendReady = true,
            backendEpoch = 3L,
        )
        assertTrue(grant is GrantResult.Granted)
        val request = JsonObject().apply {
            addProperty("version", 1)
            addProperty("hostEpoch", "host-1")
            addProperty("grantEpoch", session.state.value.grantEpoch)
            addProperty("taskId", 5L)
            addProperty("requestId", "r1")
            addProperty("op", "get_window_state")
            add("args", JsonObject())
            addProperty("timeoutMs", 5000)
            addProperty("route", "main")
            addProperty("surfaceEpoch", 0L)
            addProperty("backend", "shizuku")
            addProperty("owner", "worker")
            addProperty("backendEpoch", 3L)
        }
        val res = result(executor.handleRequest("host-1", request.toString()))
        assertEquals("BACKEND_UNAVAILABLE", res.get("code").asString)
        assertEquals(0, accessibilityMain.reads)
        assertEquals(0, shizuku.reads)
        // Grant is still active; next backend disconnect/expiry still applies.
        assertEquals(ControlProjection.STATE_ACTIVE, session.state.value.state)

        // Also test a registered but not-ready privileged platform yields BACKEND_UNAVAILABLE.
        val unavailable = ShizukuControlPlatform(
            UnavailablePrivilegedTransport(ControlProjection.BACKEND_SHIZUKU),
            clock = { 1_000L },
        )
        assertFalse(unavailable.accessibilityBound())
        assertFalse(unavailable.ready())
        val registry2 = ControlBackendRegistry().apply {
            register(
                ControlProjection.BACKEND_SHIZUKU,
                ControlProjection.ROUTE_MAIN,
                ready = { unavailable.ready() },
                platform = { unavailable },
            )
        }
        val res2 = registry2.resolve(session.state.value.copy(ready = true))
        assertTrue(res2 is BackendResolution.Unavailable)
        assertEquals("BACKEND_UNAVAILABLE", (res2 as BackendResolution.Unavailable).code)
    }

    @Test
    fun liveOwnerStripsSubmitControlsAndIgnoresScreenshot() {
        val h = Harness()
        h.session.revoke("replace")
        h.session.refreshAccessibility(true)
        val granted = h.session.grant(
            listOf("com.example.a"), 600_000, allowScreenshot = true,
            accessibilityBound = true, notificationsAvailable = true,
            owner = ControlProjection.OWNER_LIVE,
        )
        assertTrue(granted is GrantResult.Granted)
        h.platform.window = WindowInfo(
            "com.example.a", 11,
            WindowNode(
                role = "FrameLayout",
                children = listOf(
                    WindowNode(
                        role = "EditText", text = "项目名", editable = true, clickable = true,
                        actions = listOf("setText"), bounds = listOf(0, 0, 100, 40),
                    ),
                    WindowNode(
                        role = "Button", text = "提交", clickable = true,
                        actions = listOf("click"), bounds = listOf(0, 50, 100, 80),
                    ),
                ),
            ),
        )
        val args = JsonObject().apply { addProperty("include_screenshot", true) }
        val res = result(
            h.request(
                "get_window_state",
                args,
                owner = ControlProjection.OWNER_LIVE,
                backend = ControlProjection.BACKEND_ACCESSIBILITY,
                backendEpoch = h.session.state.value.backendEpoch,
            ),
        )
        assertTrue(res.get("ok").asBoolean)
        val data = res.getAsJsonObject("data")
        val elements = data.getAsJsonArray("elements")
        assertEquals(1, elements.size())
        assertEquals("项目名", elements[0].asJsonObject.get("text")?.asString)
        assertNull(data.get("screenshot"))
        assertEquals(0, h.platform.screenshots)
    }

    @Test
    fun systemScopeOperatesAnyEligibleAppAndStillBlocksSelf() {
        val h = Harness()
        h.session.grant(
            emptyList(), 600_000, false, true, true,
            scope = ControlProjection.SCOPE_SYSTEM,
        )
        h.platform.identity = WindowIdentity("com.android.settings", 21)
        h.platform.window = WindowInfo(
            "com.android.settings",
            21,
            WindowNode(role = "TextView", text = "WLAN", clickable = true, bounds = listOf(0, 0, 100, 40)),
        )
        val state = result(h.request("get_window_state", taskId = 90))
        assertTrue(state.get("ok").asBoolean)
        val listed = result(h.request("list_apps", taskId = 90))
        assertTrue(listed.get("ok").asBoolean)
        assertEquals(3, listed.getAsJsonObject("data").getAsJsonArray("apps").size())
        h.platform.identity = WindowIdentity("com.xgrass.chat", 22)
        h.platform.window = WindowInfo("com.xgrass.chat", 22, WindowNode(role = "TextView", text = "Xgrass"))
        val blocked = result(h.request("get_window_state", taskId = 90))
        assertEquals("WINDOW_CHANGED", blocked.get("code").asString)
        assertEquals(1, h.platform.reads)
        assertEquals(1, h.platform.homes)
        assertEquals(0, h.platform.clicks)
    }

    @Test
    fun observingSelfLeavesHostInsteadOfOperatingIt() {
        val h = Harness()
        h.platform.identity = WindowIdentity("com.xgrass.chat", 22)
        h.platform.window = WindowInfo("com.xgrass.chat", 22, WindowNode(role = "TextView", text = "Xgrass"))
        val res = result(h.request("get_window_state"))
        assertFalse(res.get("ok").asBoolean)
        assertEquals("WINDOW_CHANGED", res.get("code").asString)
        assertEquals(1, h.platform.homes)
        assertEquals(0, h.platform.reads)
        assertEquals(0, h.platform.clicks + h.platform.sets + h.platform.scrolls)
    }

    @Test
    fun homeWorksWhileXgrassIsInFront() {
        val h = Harness()
        h.platform.identity = WindowIdentity("com.xgrass.chat", 22)
        val res = result(h.request("home"))
        assertTrue(res.get("ok").asBoolean)
        assertEquals(1, h.platform.homes)
        assertTrue(res.getAsJsonObject("data").get("home").asBoolean)
    }
}

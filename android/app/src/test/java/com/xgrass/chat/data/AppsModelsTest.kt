package com.xgrass.chat.data

import com.google.gson.JsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AppsModelsTest {
    private fun openJson(
        key: String = "release:terminal",
        url: String = "/apps/release/terminal/ui/index.html?ptyAccess=abc#tasksAccess=xyz",
        ticket: String? = "lt_test",
        expires: String? = "2099-01-01T00:00:00Z",
        launchUrl: String? = "/apps/__launch",
    ): JsonObject {
        val app = Json.obj(
            "key" to key,
            "id" to key.substringAfterLast(':'),
            "name" to "Demo",
            "description" to "desc",
            "version" to "1.0.0",
            "channel" to if (key.startsWith("dev:")) "dev" else "release",
            "status" to "running",
            "uiType" to "static",
            "builtin" to true,
        )
        return Json.obj(
            "app" to app,
            "url" to url,
            "launch_url" to launchUrl,
            "launch_ticket" to ticket,
            "ticket_expires_at" to expires,
        )
    }

    @Test
    fun parsesSummaryDefaultsAndUnknownStatus() {
        val list = AppsParser.parseList(
            Json.obj(
                "apps" to listOf(
                    Json.obj(
                        "key" to "release:terminal",
                        "id" to "terminal",
                        "name" to "Terminal",
                        "i18n" to Json.obj("zh" to Json.obj("name" to "终端", "description" to "描述")),
                        "description" to "Term",
                        "version" to "1.0.0",
                        "category" to "system",
                        "channel" to "release",
                        "status" to "weird-new-status",
                        "diagnostics" to listOf("warn", 123, "ok"),
                        "uiType" to "static",
                    ),
                    Json.obj(
                        "key" to "dev:7:demo",
                        "id" to "demo",
                        "name" to "Demo",
                        "channel" to "dev",
                        "taskId" to 7,
                        "status" to "stopped",
                        "builtin" to true,
                        "multiInstance" to false,
                    ),
                ),
                "diagnostics" to listOf(Json.obj("path" to "apps/x", "key" to "release:x", "message" to "broken")),
            ),
        )
        assertEquals(2, list.apps.size)
        val terminal = list.apps[0]
        assertEquals("weird-new-status", terminal.status)
        assertEquals(true, terminal.multiInstance)
        assertEquals(false, terminal.builtin)
        assertEquals(listOf("warn", "ok"), terminal.diagnostics)
        assertEquals("终端", terminal.localizedName("zh"))
        assertEquals("Terminal", terminal.localizedName("en"))
        val dev = list.apps[1]
        assertEquals(7L, dev.taskId)
        assertEquals(false, dev.multiInstance)
        assertEquals(true, dev.builtin)
        assertEquals("broken", list.diagnostics.single().message)
    }

    @Test
    fun parsesOpenRecordAndRejectsMissingTicketOnlyAtLaunch() {
        val record = AppsParser.parseOpenRecord(openJson(ticket = null, expires = null))
        assertEquals("release:terminal", record.app.key)
        assertNull(record.launchTicket)
        assertTrue(record.url.endsWith("#tasksAccess=xyz"))
        val failure = runCatching { AppLaunchPolicy.prepare(record, null, 1000L) }.exceptionOrNull() as AppFailure
        assertEquals("missing_launch_ticket", failure.code)
        // toString must never leak the URL fragment or ticket.
        val withTicket = AppsParser.parseOpenRecord(openJson())
        assertTrue(!withTicket.toString().contains("lt_test"))
        assertTrue(!withTicket.toString().contains("tasksAccess"))
        assertTrue(!record.toString().contains("ptyAccess"))
    }

    @Test
    fun expiredTicketIsRejected() {
        val record = AppsParser.parseOpenRecord(openJson(expires = "2000-01-01T00:00:00Z"))
        val failure = runCatching { AppLaunchPolicy.prepare(record, null, System.currentTimeMillis()) }.exceptionOrNull() as AppFailure
        assertEquals("expired_launch_ticket", failure.code)
    }

    @Test
    fun workerEventRequiresWorkerSourceAndNestedAppRecord() {
        val nested = Json.obj(
            "type" to "app-open",
            "source" to "worker",
            "app" to openJson(key = "dev:7:demo", url = "/apps/dev/7/demo/ui/index.html"),
        )
        val record = AppsParser.parseWorkerOpenEvent(nested)
        assertNotNull(record)
        assertEquals("dev:7:demo", record!!.app.key)
        assertNull(AppsParser.parseWorkerOpenEvent(Json.obj("type" to "app-open", "app" to openJson())))
        assertNull(
            AppsParser.parseWorkerOpenEvent(
                Json.obj("type" to "app-open", "source" to "rpc", "app" to openJson()),
            ),
        )
        // Missing url must be rejected rather than producing a partial record.
        val bad = Json.obj(
            "type" to "app-open",
            "source" to "worker",
            "app" to Json.obj("app" to Json.obj("key" to "release:terminal")),
        )
        assertNull(AppsParser.parseWorkerOpenEvent(bad))
    }

    @Test
    fun urlPolicyAcceptsOwnedRelativePathsAndPreservesQueryFragment() {
        val cases = listOf(
            Triple("release:terminal", "/apps/release/terminal/ui/index.html?ptyAccess=t#tasksAccess=x", "/apps/release/terminal"),
            Triple("dev:7:demo", "/apps/dev/7/demo/ui/index.html", "/apps/dev/7/demo"),
            Triple("release:library", "/apps/release/library/", "/apps/release/library"),
        )
        for ((key, url, prefix) in cases) {
            // Trailing slash is intentionally rejected by strict segment rules.
            if (url.endsWith("/")) {
                val failure = runCatching { AppUrlPolicy.validateEntryUrl(url, key) }.exceptionOrNull()
                assertTrue(failure is AppFailure)
                continue
            }
            val entry = AppUrlPolicy.validateEntryUrl(url, key)
            assertEquals(url, entry.relativeUrl)
            assertEquals(prefix, entry.pathPrefix)
            assertTrue(!entry.toString().contains("ptyAccess"))
        }
        assertEquals("/apps/__launch", AppUrlPolicy.validateLaunchUrl("/apps/__launch"))
        assertNull(AppUrlPolicy.validateLaunchUrl(null))
        assertTrue(runCatching { AppUrlPolicy.validateLaunchUrl("/apps/__launch?x=1") }.isFailure)
    }

    @Test
    fun urlPolicyRejectsEscapesEncodingsAndForeignApps() {
        val bad = listOf(
            "https://evil.example/apps/release/terminal/ui/index.html",
            "//evil.example/apps/release/terminal/ui/index.html",
            "/apps/release/terminal/../other/ui/index.html",
            "/apps/release/terminal/./ui/index.html",
            "/apps/release/terminal/%2e%2e/other/ui/index.html",
            "/apps/release/terminal/%2Fother/ui/index.html",
            "/apps/release/terminal/%5cother/ui/index.html",
            "/apps/release/terminal\\ui\\index.html",
            "/apps/release/terminal//ui/index.html",
            "/apps/release/terminal/ui/index.html\r\nX: y",
            "/apps/release/terminal%2fother/ui/index.html",
            "/apps/release/terminal2/ui/index.html",
            "/apps/release/library/ui/index.html",
            "/apps/dev/8/demo/ui/index.html",
            "/apps/dev/7/demo2/ui/index.html",
            "/api/apps",
            "/apps/__launch",
            "/apps/release/terminal",
            "/apps/release/terminal/%zz/ui",
            "apps/release/terminal/ui/index.html",
        )
        for (url in bad) {
            val failure = runCatching { AppUrlPolicy.validateEntryUrl(url, "release:terminal") }
            assertTrue("expected reject: $url", failure.isFailure)
        }
        for (key in listOf("", "release:", "dev:0:demo", "dev:-1:demo", "dev:x:demo", "other:demo", "release:../x", "release:Upper")) {
            assertNull("expected invalid key: $key", AppKeys.parse(key))
        }
        assertEquals(7L, AppKeys.parse("dev:7:demo")!!.taskId)
    }

    @Test
    fun launchPolicyRequiresExpectedKey() {
        val record = AppsParser.parseOpenRecord(openJson())
        val failure = runCatching { AppLaunchPolicy.prepare(record, "release:library", System.currentTimeMillis()) }.exceptionOrNull() as AppFailure
        assertEquals("app_mismatch", failure.code)
    }

    @Test
    fun absoluteNavigationPolicyMatchesNodeOriginAndAppBoundary() {
        val origin = "https://192.168.1.50:8443"
        val prefix = "/apps/release/terminal"
        assertTrue(AppUrlPolicy.isAllowedAbsoluteUrl("$origin/apps/release/terminal/ui/index.html?x=1#y", origin, prefix))
        assertTrue(AppUrlPolicy.isAllowedAbsoluteUrl("$origin/apps/release/terminal/host/settings", origin, prefix))
        assertTrue(!AppUrlPolicy.isAllowedAbsoluteUrl("https://192.168.1.50:9443/apps/release/terminal/ui/index.html", origin, prefix))
        assertTrue(!AppUrlPolicy.isAllowedAbsoluteUrl("http://192.168.1.50:8443/apps/release/terminal/ui/index.html", origin, prefix))
        assertTrue(!AppUrlPolicy.isAllowedAbsoluteUrl("https://evil.example/apps/release/terminal/ui/index.html", origin, prefix))
        assertTrue(!AppUrlPolicy.isAllowedAbsoluteUrl("$origin/apps/release/library/ui/index.html", origin, prefix))
        assertTrue(!AppUrlPolicy.isAllowedAbsoluteUrl("$origin/apps/release/terminal/%2e%2e/library/ui/index.html", origin, prefix))
        assertTrue(!AppUrlPolicy.isAllowedAbsoluteUrl("$origin/api/meta", origin, prefix))
        assertTrue(!AppUrlPolicy.isAllowedAbsoluteUrl("javascript:alert(1)", origin, prefix))
        assertTrue(!AppUrlPolicy.isAllowedAbsoluteUrl("https://user@192.168.1.50:8443/apps/release/terminal/ui/index.html", origin, prefix))
        val ipv6 = "https://[2001:db8::1]:8443"
        assertTrue(AppUrlPolicy.isAllowedAbsoluteUrl("$ipv6/apps/release/terminal/ui/index.html", ipv6, prefix))
        assertTrue(!AppUrlPolicy.isAllowedAbsoluteUrl("https://[2001:db8::2]:8443/apps/release/terminal/ui/index.html", ipv6, prefix))
        // Default ports normalize to the same effective origin.
        assertTrue(AppUrlPolicy.isAllowedAbsoluteUrl("https://node.example:443/apps/release/terminal/ui/index.html", "https://node.example", prefix))
        assertTrue(!AppUrlPolicy.isAllowedAbsoluteUrl("http://node.example:80/apps/release/terminal/ui/index.html", "https://node.example", prefix))
    }

    @Test
    fun relayBasePathScopesAppUrlsAndCookies() {
        val origin = "https://chat-nodes.example.com/n/xgrass-abc"
        val prefix = "/apps/release/terminal"
        assertTrue(AppUrlPolicy.isAllowedAbsoluteUrl("$origin/apps/release/terminal/ui/index.html?x=1", origin, prefix))
        assertTrue(!AppUrlPolicy.isAllowedAbsoluteUrl("https://chat-nodes.example.com/apps/release/terminal/ui/index.html", origin, prefix))
        assertTrue(!AppUrlPolicy.isAllowedAbsoluteUrl("https://chat-nodes.example.com/n/xgrass-other/apps/release/terminal/ui/index.html", origin, prefix))
        assertTrue(!AppUrlPolicy.isAllowedAbsoluteUrl("$origin/api/meta", origin, prefix))

        val entry = AppEntry("/apps/release/terminal/ui/index.html?ptyAccess=abc#tasksAccess=xyz", prefix)
        assertEquals("$origin/apps/release/terminal/ui/index.html", AppLaunchPolicy.cookieContextUrl(origin, entry))
        assertEquals(
            "https://192.168.1.50:8443/apps/release/terminal/ui/index.html",
            AppLaunchPolicy.cookieContextUrl("https://192.168.1.50:8443", entry),
        )

        val relayCookie = "xg_app_s=as_abc; Path=/n/xgrass-abc/apps/release/terminal; HttpOnly; Secure"
        assertEquals(listOf(relayCookie), AppLaunchPolicy.validateCookies(listOf(relayCookie), prefix, origin))
        val lanCookie = "xg_app_s=as_abc; Path=/apps/release/terminal; HttpOnly; Secure"
        assertEquals(
            listOf(lanCookie),
            AppLaunchPolicy.validateCookies(listOf(lanCookie), prefix, "https://192.168.1.50:8443"),
        )
        val unprefixed = "xg_app_s=as_abc; Path=/apps/release/terminal; HttpOnly; Secure"
        val noBasePath = runCatching { AppLaunchPolicy.validateCookies(listOf(unprefixed), prefix, origin) }.exceptionOrNull() as AppFailure
        assertEquals("invalid_app_cookie", noBasePath.code)
        val foreign = "xg_app_s=as_abc; Path=/n/other/apps/release/terminal; HttpOnly; Secure"
        val wrongNode = runCatching { AppLaunchPolicy.validateCookies(listOf(foreign), prefix, origin) }.exceptionOrNull() as AppFailure
        assertEquals("invalid_app_cookie", wrongNode.code)
        val withDomain = "xg_app_s=as_abc; Path=/n/xgrass-abc/apps/release/terminal; Domain=chat-nodes.example.com"
        val domainFailure = runCatching { AppLaunchPolicy.validateCookies(listOf(withDomain), prefix, origin) }.exceptionOrNull() as AppFailure
        assertEquals("invalid_app_cookie", domainFailure.code)
    }
}

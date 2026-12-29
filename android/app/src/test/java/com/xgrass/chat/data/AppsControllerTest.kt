package com.xgrass.chat.data

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

private class FakeAppsDataSource : AppsDataSource {
    val openCalls = mutableListOf<Pair<Long, String>>()
    val launchCalls = mutableListOf<Pair<Long, AppOpenRecord>>()
    val closeCalls = mutableListOf<Pair<Long, String>>()
    val stopCalls = mutableListOf<Pair<Long, String>>()
    var openHandler: suspend (NodeSession, String) -> AppOpenRecord = { _, key -> testRecord(key) }
    var launchHandler: suspend (NodeSession, AppOpenRecord, String?) -> AppLaunchExchange = { _, record, _ ->
        val entry = AppUrlPolicy.validateEntryUrl(record.url, record.app.key)
        AppLaunchExchange(
            appKey = record.app.key,
            entry = entry,
            redirectUrl = record.url,
            cookies = listOf("xg_app_test=as_fake; Path=${entry.pathPrefix}; HttpOnly; SameSite=Lax"),
        )
    }
    var closeHandler: suspend (NodeSession, String) -> Unit = { _, _ -> }
    var listHandler: suspend (NodeSession) -> AppListPayload = { AppListPayload() }

    override suspend fun listApps(session: NodeSession): AppListPayload = listHandler(session)
    override suspend fun startApp(session: NodeSession, key: String): AppSummary = testSummary(key)
    override suspend fun stopApp(session: NodeSession, key: String): AppSummary {
        stopCalls.add(session.generation to key)
        return testSummary(key, status = "stopped")
    }
    override suspend fun closeApp(session: NodeSession, key: String) {
        closeCalls.add(session.generation to key)
        closeHandler(session, key)
    }
    override suspend fun openApp(session: NodeSession, key: String): AppOpenRecord {
        openCalls.add(session.generation to key)
        return openHandler(session, key)
    }
    override suspend fun launchFromRecord(
        session: NodeSession,
        record: AppOpenRecord,
        expectedKey: String?,
    ): AppLaunchExchange {
        launchCalls.add(session.generation to record)
        return launchHandler(session, record, expectedKey)
    }
    override suspend fun installZip(session: NodeSession, bytes: ByteArray, taskId: Long?): AppSummary =
        throw AppFailure("not used", "test")
    override suspend fun exportZip(session: NodeSession, key: String): AppExportZip =
        AppExportZip("test.zip", ByteArray(0))
    override suspend fun uninstallApp(session: NodeSession, key: String, purgeData: Boolean): AppSummary =
        testSummary(key, status = "uninstalled")
}

private class FakeAppViewHost : AppViewHost {
    val events = mutableListOf<String>()
    var writeResult = true
    var onDestroy: suspend () -> Unit = {}
    var onClear: suspend (String?) -> Unit = { _ -> }
    var onWrite: suspend (String, List<String>) -> Unit = { _, _ -> }

    override suspend fun destroyCurrentView() {
        events.add("destroy")
        onDestroy()
    }

    override suspend fun clearWebStorage(origin: String?) {
        events.add("clear")
        onClear(origin)
    }

    override suspend fun writeCookies(contextUrl: String, setCookies: List<String>): Boolean {
        events.add("write:${contextUrl.substringAfter("/apps/")}")
        onWrite(contextUrl, setCookies)
        return writeResult
    }
}

private fun testSummary(
    key: String,
    status: String = "running",
    builtin: Boolean = false,
    multiInstance: Boolean = true,
): AppSummary {
    val parsed = AppKeys.parse(key)!!
    return AppSummary(
        key = key,
        id = parsed.id,
        name = parsed.id,
        description = "desc",
        version = "1.0.0",
        channel = parsed.channel,
        taskId = parsed.taskId,
        status = status,
        uiType = "static",
        builtin = builtin,
        multiInstance = multiInstance,
    )
}

private fun testRecord(
    key: String,
    ticket: String? = "lt_$key",
    expires: String? = "2099-01-01T00:00:00Z",
    builtin: Boolean = false,
    multiInstance: Boolean = true,
): AppOpenRecord {
    val parsed = AppKeys.parse(key)!!
    return AppOpenRecord(
        app = testSummary(key, builtin = builtin, multiInstance = multiInstance),
        url = "${parsed.pathPrefix}/ui/index.html?ptyAccess=t#tasksAccess=x",
        launchUrl = "/apps/__launch",
        launchTicket = ticket,
        ticketExpiresAt = expires,
    )
}

class AppsControllerTest {
    private class Harness(
        val scope: TestScope,
        val host: FakeAppViewHost = FakeAppViewHost(),
        val repo: FakeAppsDataSource = FakeAppsDataSource(),
        closeTimeoutMs: Long = 2500L,
    ) {
        var controllerRef: AppsController? = null
        val manager = NodeSessionManager { gen -> controllerRef?.onSessionReset(gen) }
        val controller = AppsController(
            nodeManager = manager,
            repository = repo,
            host = host,
            scopeDispatcher = StandardTestDispatcher(scope.testScheduler),
            closeTimeoutMs = closeTimeoutMs,
            nowMs = { 1_800_000_000_000L },
        ).also { controllerRef = it }

        fun connect(
            origin: String = "https://node.example:8443",
            token: String = "xg_key",
            relay: Boolean = false,
        ): NodeSession {
            host.events.clear()
            val relayAccess = if (relay) {
                RelayAccess(ServerApi("https://server.example", bearer = "xs_session"), "h_test", "key_1")
            } else {
                null
            }
            val session = manager.switchTo(
                harnessId = "h_test",
                label = "test",
                origin = origin,
                token = token,
                source = if (relay) "relay" else "manual",
                meta = NodeMeta(harnessId = "h_test", protocolVersion = 1, capabilities = emptyMap()),
                relayAccess = relayAccess,
            )
            scope.advanceUntilIdle()
            controller.setUiVisible(true)
            return session
        }
    }

    @Test
    fun fastSwitchFromAToBOnlyLoadsB() = runTest {
        val h = Harness(this)
        h.connect()
        val gateA = CompletableDeferred<Unit>()
        h.repo.openHandler = { _, key ->
            if (key == "release:a") gateA.await()
            testRecord(key)
        }
        val states = mutableListOf<AppViewerState>()
        val job = backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) {
            h.controller.viewerState.collect { states.add(it) }
        }
        h.controller.openApp("release:a")
        runCurrent()
        h.controller.openApp("release:b")
        advanceUntilIdle()
        val final = h.controller.viewerState.value as AppViewerState.Showing
        assertEquals("release:b", final.appKey)
        assertEquals(1, h.repo.launchCalls.size)
        assertEquals("release:b", h.repo.launchCalls.single().second.app.key)
        assertFalse(states.any { it is AppViewerState.Showing && it.appKey == "release:a" })
        assertTrue(h.host.events.any { it.startsWith("write:release/b/") })
        assertFalse(h.host.events.any { it.startsWith("write:release/a/") })
        job.cancel()
    }

    @Test
    fun sameKeyDoubleClickMergesIntoOneOpen() = runTest {
        val h = Harness(this)
        h.connect()
        val gate = CompletableDeferred<Unit>()
        h.repo.openHandler = { _, key -> gate.await(); testRecord(key) }
        h.controller.openApp("release:a")
        h.controller.openApp("release:a")
        h.controller.openApp("release:a")
        runCurrent()
        gate.complete(Unit)
        advanceUntilIdle()
        assertEquals(1, h.repo.openCalls.size)
        assertEquals(1, h.repo.launchCalls.size)
        assertTrue(h.controller.viewerState.value is AppViewerState.Showing)
    }

    @Test
    fun refreshDestroysClosesOldSessionAndReopens() = runTest {
        val h = Harness(this)
        h.connect()
        h.controller.openApp("release:a")
        advanceUntilIdle()
        val first = h.controller.viewerState.value as AppViewerState.Showing
        val eventsAfterFirst = h.host.events.toList()
        assertEquals(1, h.repo.openCalls.size)
        h.controller.refreshActiveApp()
        advanceUntilIdle()
        val second = h.controller.viewerState.value as AppViewerState.Showing
        assertTrue(second.openId > first.openId)
        assertEquals("release:a", second.appKey)
        assertEquals(2, h.repo.openCalls.size)
        assertEquals(2, h.repo.launchCalls.size)
        assertEquals(listOf(h.manager.currentGeneration() to "release:a"), h.repo.closeCalls)
        val added = h.host.events.drop(eventsAfterFirst.size)
        assertEquals(listOf("destroy", "clear", "write:release/a/ui/index.html"), added)
    }

    @Test
    fun backDuringExchangeCancelsAndCleansUpWithoutShowing() = runTest {
        val h = Harness(this)
        h.connect()
        val gate = CompletableDeferred<Unit>()
        h.repo.launchHandler = { _, record, _ ->
            gate.await()
            val entry = AppUrlPolicy.validateEntryUrl(record.url, record.app.key)
            AppLaunchExchange(record.app.key, entry, record.url, listOf("xg_app_test=as_fake; Path=${entry.pathPrefix}; HttpOnly"))
        }
        val states = mutableListOf<AppViewerState>()
        val job = backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) {
            h.controller.viewerState.collect { states.add(it) }
        }
        h.controller.openApp("release:a")
        runCurrent()
        assertEquals(1, h.repo.launchCalls.size)
        h.controller.closeView()
        advanceUntilIdle()
        assertTrue(h.controller.viewerState.value is AppViewerState.Closed)
        assertFalse(states.any { it is AppViewerState.Showing })
        assertFalse(h.host.events.any { it.startsWith("write:") })
        assertEquals(1, h.repo.closeCalls.size)
        job.cancel()
    }

    @Test
    fun lateOldCookieWriteFinishesBeforeNewCleanupAndWrite() = runTest {
        val h = Harness(this)
        h.connect()
        val writeGate = CompletableDeferred<Unit>()
        h.host.onWrite = { url, _ ->
            if (url.contains("/release/a/")) writeGate.await()
        }
        val states = mutableListOf<AppViewerState>()
        val job = backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) {
            h.controller.viewerState.collect { states.add(it) }
        }
        h.controller.openApp("release:a")
        runCurrent()
        assertTrue(h.host.events.last().startsWith("write:release/a/"))
        h.controller.openApp("release:b")
        runCurrent()
        // B must wait for A's in-flight cookie write, then clear before writing B.
        assertFalse(h.host.events.any { it.startsWith("write:release/b/") })
        writeGate.complete(Unit)
        advanceUntilIdle()
        val showing = h.controller.viewerState.value as AppViewerState.Showing
        assertEquals("release:b", showing.appKey)
        assertFalse(states.any { it is AppViewerState.Showing && it.appKey == "release:a" })
        val aWrite = h.host.events.indexOfFirst { it.startsWith("write:release/a/") }
        val bWrite = h.host.events.indexOfFirst { it.startsWith("write:release/b/") }
        val clearAfterA = h.host.events.subList(aWrite + 1, bWrite).contains("clear")
        assertTrue("expected clear between A write and B write: ${h.host.events}", clearAfterA)
        job.cancel()
    }

    @Test
    fun newOpenDuringCleanupCancelsPendingOneAndLoadsOnlyLatest() = runTest {
        val h = Harness(this)
        h.connect()
        h.controller.openApp("release:a")
        advanceUntilIdle()
        val clearGate = CompletableDeferred<Unit>()
        h.host.onClear = { clearGate.await() }
        val states = mutableListOf<AppViewerState>()
        val job = backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) {
            h.controller.viewerState.collect { states.add(it) }
        }
        h.controller.openApp("release:b")
        runCurrent()
        // B is suspended in cleanup holding the operation lock.
        h.controller.openApp("release:c")
        runCurrent()
        clearGate.complete(Unit)
        advanceUntilIdle()
        val showing = h.controller.viewerState.value as AppViewerState.Showing
        assertEquals("release:c", showing.appKey)
        assertFalse(states.any { it is AppViewerState.Showing && it.appKey == "release:b" })
        assertEquals(listOf("release:a", "release:c"), h.repo.openCalls.map { it.second })
        assertEquals(listOf("release:a", "release:c"), h.repo.launchCalls.map { it.second.app.key })
        assertEquals(listOf(h.manager.currentGeneration() to "release:a"), h.repo.closeCalls)
        job.cancel()
    }

    @Test
    fun oldCloseTimeoutReportsLocalClosedRemoteUnconfirmedAndDoesNotRetry() = runTest {
        val h = Harness(this, closeTimeoutMs = 100L)
        h.connect()
        h.controller.openApp("release:a")
        advanceUntilIdle()
        h.repo.closeHandler = { _, _ -> delay(10_000) }
        h.controller.openApp("release:b")
        advanceTimeBy(150)
        runCurrent()
        advanceUntilIdle()
        val showing = h.controller.viewerState.value as AppViewerState.Showing
        assertEquals("release:b", showing.appKey)
        assertEquals(1, h.repo.closeCalls.size)
        assertTrue(h.controller.listState.value.notice!!.contains("远端"))
        advanceTimeBy(20_000)
        advanceUntilIdle()
        assertEquals(1, h.repo.closeCalls.size)
    }

    @Test
    fun nodeSwitchResetsLocallyWithoutCrossSessionClose() = runTest {
        val h = Harness(this)
        val first = h.connect(token = "xg_key_one")
        h.controller.openApp("release:a")
        advanceUntilIdle()
        assertTrue(h.controller.viewerState.value is AppViewerState.Showing)
        val lateList = CompletableDeferred<Unit>()
        h.repo.listHandler = {
            lateList.await()
            AppListPayload(listOf(testSummary("release:stale")))
        }
        h.controller.refreshList()
        runCurrent()
        h.repo.closeHandler = { _, _ -> delay(10_000) }
        val second = h.connect(token = "xg_key_two")
        advanceUntilIdle()
        assertTrue(h.controller.viewerState.value is AppViewerState.Closed)
        assertTrue(h.repo.closeCalls.isEmpty())
        assertTrue(h.host.events.contains("destroy"))
        assertTrue(h.host.events.contains("clear"))
        assertTrue(second.generation > first.generation)
        // A late list response from the old generation is ignored.
        lateList.complete(Unit)
        advanceUntilIdle()
        assertEquals(AppsListState(), h.controller.listState.value)
    }

    @Test
    fun lateListResponseAndStaleRefreshAreIgnored() = runTest {
        val h = Harness(this)
        h.connect()
        val gate1 = CompletableDeferred<Unit>()
        val gate2 = CompletableDeferred<Unit>()
        var call = 0
        h.repo.listHandler = {
            call += 1
            if (call == 1) {
                gate1.await()
                AppListPayload(listOf(testSummary("release:old")))
            } else {
                gate2.await()
                AppListPayload(listOf(testSummary("release:new")))
            }
        }
        h.controller.refreshList()
        runCurrent()
        h.controller.refreshList()
        runCurrent()
        gate2.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf("release:new"), h.controller.listState.value.apps.map { it.key })
        gate1.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf("release:new"), h.controller.listState.value.apps.map { it.key })
    }

    @Test
    fun workerDirectValidRecordUsesRecordWithoutExtraOpen() = runTest {
        val h = Harness(this)
        h.connect()
        h.controller.setUiVisible(true)
        val record = testRecord("release:tasks", builtin = true)
        val raw = workerEventRaw(record)
        h.controller.onChatEvent(h.manager.currentGeneration(), raw)
        advanceUntilIdle()
        assertEquals(0, h.repo.openCalls.size)
        assertEquals(1, h.repo.launchCalls.size)
        assertEquals("lt_release:tasks", h.repo.launchCalls.single().second.launchTicket)
        assertTrue(h.controller.viewerState.value is AppViewerState.Showing)
        // Duplicate event is ignored, and same key showing focuses only.
        h.controller.onChatEvent(h.manager.currentGeneration(), raw)
        h.controller.onChatEvent(h.manager.currentGeneration(), workerEventRaw(testRecord("release:tasks", ticket = "lt_other")))
        advanceUntilIdle()
        assertEquals(1, h.repo.launchCalls.size)
    }

    @Test
    fun workerDirectMissingOrExpiredTicketFallsBackToSingleOpen() = runTest {
        val h = Harness(this)
        h.connect()
        h.controller.setUiVisible(true)
        // Missing ticket.
        h.repo.openHandler = { _, key -> testRecord(key, ticket = "lt_fallback") }
        val missing = testRecord("release:library", ticket = null, expires = null)
        h.controller.onChatEvent(h.manager.currentGeneration(), workerEventRaw(missing))
        advanceUntilIdle()
        assertEquals(listOf("release:library"), h.repo.openCalls.map { it.second })
        assertEquals("lt_fallback", h.repo.launchCalls.single().second.launchTicket)
        // Expired ticket on a different key also falls back exactly once.
        h.repo.openCalls.clear()
        h.repo.launchCalls.clear()
        val expired = testRecord("release:browser", expires = "2000-01-01T00:00:00Z")
        h.controller.onChatEvent(h.manager.currentGeneration(), workerEventRaw(expired))
        advanceUntilIdle()
        assertEquals(listOf("release:browser"), h.repo.openCalls.map { it.second })
        assertEquals("lt_fallback", h.repo.launchCalls.single().second.launchTicket)
    }

    @Test
    fun workerRelayIgnoresEmbeddedTicketAndOpensOnce() = runTest {
        val h = Harness(this)
        h.connect(relay = true)
        h.controller.setUiVisible(true)
        h.repo.openHandler = { _, key -> testRecord(key, ticket = "lt_rpc_bound") }
        val embedded = testRecord("release:terminal", ticket = "lt_sse_embedded")
        h.controller.onChatEvent(h.manager.currentGeneration(), workerEventRaw(embedded))
        advanceUntilIdle()
        assertEquals(listOf("release:terminal"), h.repo.openCalls.map { it.second })
        assertEquals(1, h.repo.launchCalls.size)
        assertEquals("lt_rpc_bound", h.repo.launchCalls.single().second.launchTicket)
    }

    @Test
    fun workerIgnoresRpcBroadcastInvalidAndOldGenerationEvents() = runTest {
        val h = Harness(this)
        val first = h.connect()
        h.controller.setUiVisible(true)
        val record = testRecord("release:library")
        // Missing source / non-worker source.
        h.controller.onChatEvent(first.generation, ChatEvent.parse(Json.obj("type" to "app-open", "app" to workerRecordJson(record)))!!)
        val rpc = Json.obj("type" to "app-open", "source" to "rpc", "app" to workerRecordJson(record))
        h.controller.onChatEvent(first.generation, ChatEvent.parse(rpc)!!)
        // Invalid key.
        val bad = Json.obj(
            "type" to "app-open",
            "source" to "worker",
            "app" to Json.obj(
                "app" to Json.obj("key" to "release:../evil", "id" to "evil", "name" to "bad", "channel" to "release", "status" to "running", "uiType" to "static"),
                "url" to "/apps/release/evil/ui/index.html",
            ),
        )
        h.controller.onChatEvent(first.generation, ChatEvent.parse(bad)!!)
        advanceUntilIdle()
        assertTrue(h.repo.openCalls.isEmpty())
        assertTrue(h.repo.launchCalls.isEmpty())
        // Old generation event after switch.
        h.connect(token = "xg_key_two")
        h.controller.setUiVisible(true)
        h.controller.onChatEvent(first.generation, workerEventRaw(record))
        advanceUntilIdle()
        assertTrue(h.repo.launchCalls.isEmpty())
    }

    @Test
    fun backgroundWorkerKeepsOnlyLatestPendingKeyAndOpensWhenVisible() = runTest {
        val h = Harness(this)
        h.connect()
        h.controller.setUiVisible(false)
        h.controller.onChatEvent(h.manager.currentGeneration(), workerEventRaw(testRecord("release:library")))
        h.controller.onChatEvent(h.manager.currentGeneration(), workerEventRaw(testRecord("release:browser")))
        advanceUntilIdle()
        assertTrue(h.repo.openCalls.isEmpty())
        assertTrue(h.repo.launchCalls.isEmpty())
        h.repo.openHandler = { _, key -> testRecord(key, ticket = "lt_pending") }
        h.controller.setUiVisible(true)
        advanceUntilIdle()
        assertEquals(listOf("release:browser"), h.repo.openCalls.map { it.second })
        assertEquals("lt_pending", h.repo.launchCalls.single().second.launchTicket)
        assertTrue(h.controller.viewerState.value is AppViewerState.Showing)
    }

    @Test
    fun userCloseClearsPendingWorkerOpen() = runTest {
        val h = Harness(this)
        h.connect()
        h.controller.openApp("release:library")
        advanceUntilIdle()
        h.controller.setUiVisible(false)
        h.controller.onChatEvent(h.manager.currentGeneration(), workerEventRaw(testRecord("release:browser")))
        advanceUntilIdle()
        h.controller.closeView()
        advanceUntilIdle()
        h.controller.setUiVisible(true)
        advanceUntilIdle()
        assertTrue(h.controller.viewerState.value is AppViewerState.Closed)
        assertEquals(1, h.repo.openCalls.size)
    }

    @Test
    fun singletonManualOpenFocusesExistingViewWhileMultiInstanceReopens() = runTest {
        val h = Harness(this)
        h.connect()
        h.repo.listHandler = { AppListPayload(listOf(testSummary("release:single", multiInstance = false))) }
        h.controller.refreshList()
        advanceUntilIdle()
        h.controller.openApp("release:single")
        advanceUntilIdle()
        assertEquals(1, h.repo.openCalls.size)
        h.controller.openApp("release:single")
        advanceUntilIdle()
        assertEquals(1, h.repo.openCalls.size)
        // Multi-instance app manual reopen replaces the phone view.
        h.controller.openApp("release:multi")
        advanceUntilIdle()
        h.controller.openApp("release:multi")
        advanceUntilIdle()
        assertEquals(2, h.repo.openCalls.count { it.second == "release:multi" })
        assertEquals("release:multi", (h.controller.viewerState.value as AppViewerState.Showing).appKey)
    }

    @Test
    fun navigationTargetsAreOneShotAndCannotSurviveReplacementOrNodeSwitch() = runTest {
        val h = Harness(this)
        h.connect()
        h.controller.openLibraryForTask(17)
        advanceUntilIdle()
        assertEquals(17, h.controller.consumePendingLibraryTask())
        assertNull(h.controller.consumePendingLibraryTask())
        h.controller.openKnowledgeForArtifact("  file:1  ")
        advanceUntilIdle()
        h.controller.refreshActiveApp()
        advanceUntilIdle()
        assertEquals("file:1", h.controller.consumePendingKnowledgeArtifact())
        assertNull(h.controller.consumePendingKnowledgeArtifact())
        h.controller.openLibraryForTask(18)
        h.controller.openApp("release:a")
        advanceUntilIdle()
        assertNull(h.controller.consumePendingLibraryTask())
        h.controller.openKnowledgeForArtifact("file:2")
        h.connect(origin = "https://other.example:8443")
        assertNull(h.controller.consumePendingKnowledgeArtifact())
        h.controller.openKnowledgeForArtifact("bad/path")
        advanceUntilIdle()
        assertEquals(AppViewerState.Closed, h.controller.viewerState.value)
    }

    @Test
    fun toggleUpdatesStatusBeforeBackgroundRefreshFinishes() = runTest {
        val h = Harness(this)
        h.connect()
        h.repo.listHandler = { AppListPayload(listOf(testSummary("release:a"))) }
        h.controller.refreshList()
        advanceUntilIdle()
        val refresh = CompletableDeferred<AppListPayload>()
        h.repo.listHandler = { refresh.await() }
        h.controller.toggleApp("release:a")
        runCurrent()
        val result = h.controller.listState.value
        assertNull(result.busyKey)
        assertEquals("已停止应用", result.notice)
        assertFalse(result.apps.single().isRunning)
        refresh.complete(AppListPayload(result.apps))
        advanceUntilIdle()
    }

    @Test
    fun stopCurrentAppExitsViewBeforeStopping() = runTest {
        val h = Harness(this)
        h.connect()
        h.repo.listHandler = { AppListPayload(listOf(testSummary("release:a", status = "running"))) }
        h.controller.refreshList()
        advanceUntilIdle()
        h.controller.openApp("release:a")
        advanceUntilIdle()
        h.controller.toggleApp("release:a")
        advanceUntilIdle()
        assertEquals(listOf(h.manager.currentGeneration() to "release:a"), h.repo.stopCalls)
        assertTrue(h.controller.viewerState.value is AppViewerState.Closed)
        assertTrue(h.host.events.contains("destroy"))
        assertTrue(h.host.events.contains("clear"))
    }

    private fun workerRecordJson(record: AppOpenRecord): com.google.gson.JsonObject = Json.obj(
        "app" to Json.obj(
            "key" to record.app.key,
            "id" to record.app.id,
            "name" to record.app.name,
            "channel" to record.app.channel,
            "status" to record.app.status,
            "uiType" to record.app.uiType,
            "builtin" to record.app.builtin,
            "multiInstance" to record.app.multiInstance,
        ),
        "url" to record.url,
        "launch_url" to record.launchUrl,
        "launch_ticket" to record.launchTicket,
        "ticket_expires_at" to record.ticketExpiresAt,
    )

    private fun workerEventRaw(record: AppOpenRecord): ChatEvent {
        val raw = Json.obj(
            "type" to "app-open",
            "source" to "worker",
            "app" to workerRecordJson(record),
        )
        return ChatEvent.parse(raw)!!
    }
}

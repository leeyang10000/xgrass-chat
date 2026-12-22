package com.xgrass.chat.data

import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MemorySecureStore : SecureStore {
    private val prefs = HashMap<String, String>()
    private val bindings = LinkedHashMap<String, LanBinding>()
    private var manuals = emptyList<ManualNode>()
    private val certs = HashMap<String, String>()
    var saveLanFails = false

    override fun getPref(key: String, default: String): String = prefs[key] ?: default
    override fun setPref(key: String, value: String) { prefs[key] = value }
    override fun getAccountToken(): String? = prefs["account_token"]
    override fun getAccountServerUrl(): String = prefs["account_server"] ?: ""
    override fun getAccountUserJson(): String = prefs["account_user"] ?: ""
    override fun setAccount(token: String, serverUrl: String, userJson: String) {
        prefs["account_token"] = token
        prefs["account_server"] = serverUrl
        prefs["account_user"] = userJson
    }
    override fun clearAccount() {
        prefs.remove("account_token")
        prefs.remove("account_server")
        prefs.remove("account_user")
    }
    override fun deviceId(): String = "android-test-device"
    override fun lanBinding(harnessId: String): LanBinding? = bindings[harnessId]
    override fun listLanBindings(): List<LanBinding> = bindings.values.toList()
    override fun saveLanBinding(binding: LanBinding): Boolean {
        if (saveLanFails) return false
        bindings[binding.harnessId] = binding
        return true
    }
    override fun markLanBindingInvalid(harnessId: String) {
        val existing = bindings[harnessId] ?: return
        bindings[harnessId] = existing.copy(token = null, needsReentry = true)
    }
    override fun forgetLanBinding(harnessId: String) { bindings.remove(harnessId) }
    override fun manualNodes(): List<ManualNode> = manuals
    override fun saveManualNodes(nodes: List<ManualNode>) { manuals = nodes }
    override fun trustedCert(origin: String): String? = certs[origin]
    override fun setTrustedCert(origin: String, pem: String?) {
        if (pem.isNullOrBlank()) certs.remove(origin) else certs[origin] = pem
    }
}

class ConnectionStoreTest {
    @Test
    fun lastDeviceIsScopedByServerAndAccountAndStoresOnlyHarnessId() {
        val store = MemorySecureStore()
        store.setLastDevice("https://a.example", "user-a", "h_1")
        store.setLastDevice("https://a.example", "user-b", "h_2")
        store.setLastDevice("https://b.example", "user-a", "h_3")
        assertEquals("h_1", store.lastDevice("https://a.example", "user-a"))
        assertEquals("h_2", store.lastDevice("https://a.example", "user-b"))
        assertEquals("h_3", store.lastDevice("https://b.example", "user-a"))
        assertNull(store.lastDevice("https://c.example", "user-a"))
        // Cross-account switching never reuses another account's history.
        store.setLastDevice("https://a.example", "user-b", "h_9")
        assertEquals("h_1", store.lastDevice("https://a.example", "user-a"))
        assertEquals("h_9", store.lastDevice("https://a.example", "user-b"))
        val raw = store.getPref(KEY_LAST_DEVICES_PREF)
        // Only harness ids are persisted (no tokens/passwords/keys).
        assertFalse(raw.contains("xg_"))
        val map = parseLastDeviceMap(raw)
        // Update for the same Server/account replaces only that account's entry.
        assertEquals(setOf("h_1", "h_9", "h_3"), map.values.toSet())
    }

    @Test
    fun accountDeviceSelectionCoversZeroOneMultipleAndHistoryBranches() {
        fun key(id: String, harness: String, endpoint: String? = "https://chat-nodes.example.com/n/x") =
            ClaimedKey(id = id, name = "Default", harnessId = harness, token = "xg_secret", relayEndpoint = endpoint)

        assertTrue(AccountDeviceSelector.decide(emptyList(), null) is AccountDeviceDecision.ZeroDevices)

        val one = key("k1", "h_1")
        val single = AccountDeviceSelector.decide(listOf(one), null)
        assertTrue(single is AccountDeviceDecision.Connect && single.key.harnessId == "h_1")

        // Same machine with multiple claimed keys dedupes to one auto-connect target.
        val sameMachineMultiKey = listOf(key("k2", "h_1", null), key("k1", "h_1"))
        val deduped = AccountDeviceSelector.decide(sameMachineMultiKey, null)
        assertTrue(deduped is AccountDeviceDecision.Connect && deduped.key.id == "k1")

        val multiple = AccountDeviceSelector.decide(listOf(key("k1", "h_1"), key("k2", "h_2")), null)
        assertTrue(multiple is AccountDeviceDecision.MultipleDevices && multiple.keys.size == 2)

        val history = AccountDeviceSelector.decide(listOf(key("k1", "h_1"), key("k2", "h_2")), "h_2")
        assertTrue(history is AccountDeviceDecision.Connect && history.key.harnessId == "h_2")

        // Stale history never auto-switches, even when only one other device remains.
        val stale = AccountDeviceSelector.decide(listOf(key("k1", "h_1")), "h_gone")
        assertTrue(stale is AccountDeviceDecision.HistoryMissing && stale.harnessId == "h_gone")

        // A failed keys load must not be treated as "zero devices": empty list without
        // a successful load is HistoryMissing when history exists, ZeroDevices only
        // when the empty list is a confirmed result with no history.
        val failedLoadWithHistory = AccountDeviceSelector.decide(emptyList(), "h_1")
        assertTrue(failedLoadWithHistory is AccountDeviceDecision.HistoryMissing)
    }

    @Test
    fun refreshAndClaimMustNotReuseAStaleAutoConnectSelection() {
        val gate = ConnectionAttemptGate()
        val restoreAttempt = gate.begin()
        // Opening Other ways / a manual connect invalidates the restore attempt.
        gate.invalidate()
        assertFalse(gate.isCurrent(restoreAttempt))
        val direct = gate.begin()
        assertTrue(gate.isCurrent(direct))
        // A later keys refresh uses a new attempt only when the controller
        // explicitly begins one; the previous restore id stays dead.
        assertFalse(gate.isCurrent(restoreAttempt))
    }

    @Test
    fun lateConnectionAttemptsCannotCommitAfterInvalidation() {
        val gate = ConnectionAttemptGate()
        val first = gate.begin()
        val second = gate.begin()
        assertFalse(gate.isCurrent(first))
        assertTrue(gate.isCurrent(second))
        gate.invalidate()
        assertFalse(gate.isCurrent(second))
        // Zero is never a valid attempt id.
        assertFalse(gate.isCurrent(0L))
    }

    @Test
    fun lanBindingPersistsAcrossReloadAndForgetRemovesOnlyThatDevice() {
        val store = MemorySecureStore()
        val office = LanBinding("h_office", "书房电脑", "192.168.1.8", 3443, certPem = "PEM-A", token = "xg_office")
        val lab = LanBinding("h_lab", "工作站", "192.168.1.9", 3443, token = "xg_lab")
        assertTrue(store.saveLanBinding(office))
        assertTrue(store.saveLanBinding(lab))
        val reloaded = store.listLanBindings()
        assertEquals(2, reloaded.size)
        assertEquals("xg_office", store.lanBinding("h_office")?.token)
        store.forgetLanBinding("h_office")
        assertNull(store.lanBinding("h_office"))
        assertEquals("xg_lab", store.lanBinding("h_lab")?.token)
        assertEquals(1, store.listLanBindings().size)
        store.saveManualNodes(listOf(ManualNode("m1", "直连", "https://node.example.com", "xg_manual")))
        assertEquals(1, store.manualNodes().size)
        store.forgetLanBinding("h_lab")
        assertEquals("xg_manual", store.manualNodes().single().token)
    }

    @Test
    fun firstWrongKeyIsNotSavedAnd401ClearsOnlyTheInvalidKey() {
        val store = MemorySecureStore()
        assertNull(store.lanBinding("h_1"))
        store.markLanBindingInvalid("h_1")
        assertNull(store.lanBinding("h_1"))

        val saved = LanBinding("h_1", "书房电脑", "192.168.1.8", 3443, certPem = "PEM", token = "xg_good")
        assertTrue(store.saveLanBinding(saved))
        store.markLanBindingInvalid("h_1")
        val after401 = store.lanBinding("h_1")!!
        assertTrue(after401.needsReentry)
        assertNull(after401.token)
        assertEquals("192.168.1.8", after401.host)
        assertEquals("PEM", after401.certPem)

        val next = after401.copy(token = "xg_new", needsReentry = false)
        assertTrue(store.saveLanBinding(next))
        assertEquals("xg_new", store.lanBinding("h_1")?.token)
        assertFalse(store.lanBinding("h_1")!!.needsReentry)
    }

    @Test
    fun hostPortOrTrustChangeDoesNotReuseTheSavedKey() {
        val binding = LanBinding("h_1", "书房电脑", "192.168.1.8", 3443, certPem = "PEM-A", token = "xg_secret")
        assertTrue(binding.matchesTarget("192.168.1.8", 3443, "PEM-A"))
        assertFalse(binding.matchesTarget("192.168.1.99", 3443, "PEM-A"))
        assertFalse(binding.matchesTarget("192.168.1.8", 3444, "PEM-A"))
        assertFalse(binding.matchesTarget("192.168.1.8", 3443, "PEM-B"))
        assertFalse(binding.matchesTarget("192.168.1.8", 3443, null))
        val json = LanBinding.fromJson(binding.toJson())
        assertEquals("xg_secret", json.token)
        assertEquals("h_1", json.harnessId)
    }

    @Test
    fun saveFailureIsReportedWithoutClearingTheLiveBindingAttempt() {
        val store = MemorySecureStore()
        store.saveLanFails = true
        val binding = LanBinding("h_1", "书房电脑", "192.168.1.8", 3443, token = "xg_key")
        assertFalse(store.saveLanBinding(binding))
        assertNull(store.lanBinding("h_1"))
    }

    @Test
    fun trustedRelayOriginAcceptsOnlyPathBasedNodeBase() {
        assertEquals(
            "https://chat-nodes.example.com/n/xgrass-abc",
            ConnectionController.trustedRelayOrigin("https://chat-nodes.example.com/n/xgrass-abc/"),
        )
        assertEquals(
            "https://chat-nodes.example.com/n/xgrass-abc",
            ConnectionController.trustedRelayOrigin("https://chat-nodes.example.com/n/xgrass-abc"),
        )
        assertNull(ConnectionController.trustedRelayOrigin("https://xgrass-abc.chat-nodes.example.com"))
        assertNull(ConnectionController.trustedRelayOrigin("https://nodes.example.com/n/xgrass-abc"))
        assertNull(ConnectionController.trustedRelayOrigin("https://a.b.chat-nodes.example.com"))
        assertNull(ConnectionController.trustedRelayOrigin("https://chat-nodes.example.com"))
        assertNull(ConnectionController.trustedRelayOrigin("https://chat-nodes.example.com/"))
        assertNull(ConnectionController.trustedRelayOrigin("http://chat-nodes.example.com/n/xgrass-abc"))
        assertNull(ConnectionController.trustedRelayOrigin("https://evil.example.com"))
        assertNull(ConnectionController.trustedRelayOrigin("https://chat-nodes.example.com:8443/n/xgrass-abc"))
        assertNull(ConnectionController.trustedRelayOrigin("https://user:pass@chat-nodes.example.com/n/xgrass-abc"))
        assertNull(ConnectionController.trustedRelayOrigin("https://chat-nodes.example.com/n/xgrass-abc/api"))
        assertNull(ConnectionController.trustedRelayOrigin("https://chat-nodes.example.com/n/xgrass-abc?q=1"))
        assertNull(ConnectionController.trustedRelayOrigin("https://chat-nodes.example.com/n/../x"))
        assertNull(ConnectionController.trustedRelayOrigin("https://chat-nodes.example.com/n/x/../y"))
        assertNull(ConnectionController.trustedRelayOrigin("https://chat-nodes.example.com/n/xgrass-abc#f"))
        assertNull(ConnectionController.trustedRelayOrigin("https://chat-nodes.example.com/n/"))
        assertNull(ConnectionController.trustedRelayOrigin("https://chat-nodes.example.com/n/a.b"))
        assertNull(ConnectionController.trustedRelayOrigin("https://chat-nodes.example.com/n/Bad"))
    }
}

class SettingsIsolationTest {
    @Test
    fun switchingNodesDropsInFlightSettingsResponses() {
        val server = MockWebServer()
        server.start(java.net.InetAddress.getByName("127.0.0.1"), 0)
        try {
            val manager = NodeSessionManager()
            manager.switchTo(
                harnessId = "h_a",
                label = "A",
                origin = "http://127.0.0.1:${server.port}",
                token = "xg_a",
                source = "manual",
                meta = NodeMeta("h_a", 1, emptyMap()),
            )
            val genA = manager.currentGeneration()
            manager.switchTo(
                harnessId = "h_b",
                label = "B",
                origin = "http://127.0.0.1:${server.port}",
                token = "xg_b",
                source = "manual",
                meta = NodeMeta("h_b", 1, emptyMap()),
            )
            assertTrue(manager.currentGeneration() > genA)
            assertFalse(manager.isCurrent(genA))
            server.enqueue(MockResponse().setResponseCode(200).setHeader("Content-Type", "application/json").setBody("""{"theme":"dark"}"""))
            val repo = SettingsRepository(manager)
            val saved = runBlocking { repo.applyAppearance(Json.obj("theme" to "dark")) }
            assertEquals("dark", saved.str("theme"))
            val req = server.takeRequest()
            assertEquals("Bearer xg_b", req.getHeader("Authorization"))
        } finally {
            server.shutdown()
        }
    }
}

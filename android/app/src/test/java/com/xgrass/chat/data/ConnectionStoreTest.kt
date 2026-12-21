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
    fun trustedRelayOriginAcceptsOnlyHttpsSingleLabelNodes() {
        assertEquals("https://xgrass-abc.nodes.example.com", ConnectionController.trustedRelayOrigin("https://xgrass-abc.nodes.example.com/"))
        assertNull(ConnectionController.trustedRelayOrigin("http://xgrass-abc.nodes.example.com"))
        assertNull(ConnectionController.trustedRelayOrigin("https://evil.example.com"))
        assertNull(ConnectionController.trustedRelayOrigin("https://a.b.nodes.example.com"))
        assertNull(ConnectionController.trustedRelayOrigin("https://nodes.example.com"))
        assertNull(ConnectionController.trustedRelayOrigin("https://xgrass-abc.nodes.example.com:8443"))
        assertNull(ConnectionController.trustedRelayOrigin("https://user:pass@xgrass-abc.nodes.example.com"))
        assertNull(ConnectionController.trustedRelayOrigin("https://xgrass-abc.nodes.example.com/api"))
        assertNull(ConnectionController.trustedRelayOrigin("https://xgrass-abc.nodes.example.com/?q=1"))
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

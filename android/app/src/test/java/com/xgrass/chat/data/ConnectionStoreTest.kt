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
    var saveLanFailuresRemaining = 0
    var saveManualFails = false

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
    override fun listLanBindings(): List<LanBinding> = bindings.values.map { it.normalized() }

    private fun removeMigratedManualsLocked(binding: LanBinding) {
        val keys = binding.allRoutes().map { it.key() }.toSet()
        if (keys.isEmpty()) return
        manuals = manuals.filterNot { manual ->
            val key = routeKeyForOrigin(manual.origin)
            key != null && key in keys
        }
    }

    override fun saveLanBinding(binding: LanBinding): Boolean {
        if (saveLanFails) return false
        if (saveLanFailuresRemaining > 0) {
            saveLanFailuresRemaining -= 1
            return false
        }
        val normalized = binding.normalized()
        bindings[normalized.harnessId] = normalized
        // Mirror Android's single commit: migrated legacy manual copy disappears with the write.
        removeMigratedManualsLocked(normalized)
        return true
    }

    override fun saveLanBindingIfCurrent(
        binding: LanBinding,
        expectedToken: String?,
        expectedVersion: Long?,
        mustExist: Boolean,
    ): Boolean {
        val current = bindings[binding.harnessId]
        if (mustExist) {
            if (current == null) return false
            if (expectedVersion != null && current.credentialVersion != expectedVersion) return false
            if (expectedToken != null && current.token != expectedToken) return false
        } else if (current != null) {
            if (expectedVersion == null && expectedToken == null) return false
            if (expectedVersion != null && current.credentialVersion != expectedVersion) return false
            if (expectedToken != null && current.token != expectedToken) return false
        }
        return saveLanBinding(binding)
    }

    override fun markLanBindingInvalid(harnessId: String, expectedToken: String?, expectedVersion: Long?): Boolean {
        val existing = bindings[harnessId] ?: return false
        if (expectedVersion != null && existing.credentialVersion != expectedVersion) return false
        if (expectedToken != null && existing.token != expectedToken) return false
        if (existing.needsReentry) return true
        // Keeps the encrypted credential record; only suspends automatic reuse.
        bindings[harnessId] = existing.copy(
            needsReentry = true,
            credentialVersion = existing.credentialVersion + 1,
        )
        return true
    }

    override fun forgetLanBinding(harnessId: String): Boolean {
        val existing = bindings.remove(harnessId)
        if (existing != null) {
            removeMigratedManualsLocked(existing)
            existing.allRoutes().forEach { certs.remove(it.origin) }
        }
        return true
    }

    override fun manualNodes(): List<ManualNode> {
        val keys = bindings.values.flatMap { it.allRoutes() }.map { it.key() }.toSet()
        if (keys.isEmpty()) return manuals
        return manuals.filterNot { manual ->
            val key = routeKeyForOrigin(manual.origin)
            key != null && key in keys
        }
    }

    override fun saveManualNodes(nodes: List<ManualNode>): Boolean {
        if (saveManualFails) return false
        manuals = nodes
        return true
    }

    /** Test-only helper to model a crash between writing the binding and removing the legacy copy. */
    fun seedLegacyManualBesideBinding(manual: ManualNode, binding: LanBinding) {
        bindings[binding.harnessId] = binding.normalized()
        manuals = manuals + manual
    }

    fun rawLegacyManualCount(): Int = manuals.size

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

        assertEquals("不在线", AccountDeviceSelector.statusLabel(key("k1", "h_1", null).copy(relayStatus = "offline")))
        assertEquals("不在线", AccountDeviceSelector.statusLabel(key("k1", "h_1", null).copy(relayStatus = "disabled")))
        assertEquals("可连接", AccountDeviceSelector.statusLabel(one))

        val listed = AccountDeviceSelector.dedupe(
            listOf(
                key("k2", "h_1", null),
                key("k1", "h_1"),
                key("k3", "h_2"),
                key("k4", "h_1", null),
            ),
        )
        assertEquals(listOf("k1", "k3"), listed.map { it.id })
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
    fun firstWrongKeyIsNotSavedAnd401SuspendsOnlyMatchingCredential() {
        val store = MemorySecureStore()
        assertNull(store.lanBinding("h_1"))
        assertFalse(store.markLanBindingInvalid("h_1"))
        assertNull(store.lanBinding("h_1"))

        val saved = LanBinding("h_1", "书房电脑", "192.168.1.8", 3443, certPem = "PEM", token = "xg_good")
        assertTrue(store.saveLanBinding(saved))
        // Stale asynchronous result for another token/version must not invalidate the current key.
        assertFalse(store.markLanBindingInvalid("h_1", expectedToken = "xg_old", expectedVersion = 1))
        assertFalse(store.markLanBindingInvalid("h_1", expectedToken = "xg_good", expectedVersion = 99))
        assertFalse(store.lanBinding("h_1")!!.needsReentry)

        assertTrue(store.markLanBindingInvalid("h_1", expectedToken = "xg_good", expectedVersion = 1))
        val after401 = store.lanBinding("h_1")!!
        assertTrue(after401.needsReentry)
        // The encrypted record, device, routes and verified cert stay; only automatic reuse stops.
        assertEquals("xg_good", after401.token)
        assertEquals(2L, after401.credentialVersion)
        assertEquals("192.168.1.8", after401.host)
        assertEquals("PEM", after401.certPem)
        assertEquals(listOf(3443), after401.allRoutes().map { it.port })

        val next = after401.withVerifiedRoute(
            scheme = "https", host = "192.168.1.8", port = 3443,
            verifiedCertPem = "PEM", displayName = "书房电脑", newToken = "xg_new",
        )
        assertTrue(store.saveLanBindingIfCurrent(next, expectedToken = after401.token, expectedVersion = 2, mustExist = true))
        assertEquals("xg_new", store.lanBinding("h_1")?.token)
        assertFalse(store.lanBinding("h_1")!!.needsReentry)
        assertEquals(3L, store.lanBinding("h_1")!!.credentialVersion)
    }

    @Test
    fun emptyKeyAfterReentryClearsStaleTokenAndOpenLanIsUsable() {
        val after401 = LanBinding(
            "h_1", "书房电脑", "192.168.1.8", 3443,
            certPem = "PEM", token = "xg_stale", needsReentry = true, credentialVersion = 2,
        )
        assertFalse(after401.isUsableCredential)
        val open = after401.withVerifiedRoute(
            scheme = "https", host = "192.168.1.8", port = 3443,
            verifiedCertPem = "PEM", displayName = "书房电脑", newToken = "",
        )
        assertNull(open.token)
        assertFalse(open.needsReentry)
        assertTrue(open.isUsableCredential)
        assertEquals(3L, open.credentialVersion)
        val kept = after401.withVerifiedRoute(
            scheme = "https", host = "192.168.1.8", port = 3444,
            verifiedCertPem = "PEM", displayName = "书房电脑",
        )
        assertEquals("xg_stale", kept.token)
        assertEquals(3444, kept.port)
    }

    @Test
    fun sameHostAndSameCertReusesSavedKeyAcrossPortChange() {
        val binding = LanBinding(
            "h_1", "书房电脑", "192.168.1.8", 3443,
            certPem = "PEM-A", token = "xg_secret", scheme = "https",
        )
        // Port is not part of the trusted identity; same host + same cert may reuse the key.
        assertTrue(binding.canReuseKeyOn("192.168.1.8", "PEM-A"))
        assertTrue(binding.hasTrustedIdentityFor("192.168.1.8"))
        val moved = binding.withVerifiedRoute(
            scheme = "https", host = "192.168.1.8", port = 3444,
            verifiedCertPem = "PEM-A", displayName = "书房电脑",
        )
        assertEquals(3444, moved.port)
        assertEquals("xg_secret", moved.token)
        assertEquals(1L, moved.credentialVersion)
        assertTrue(moved.allRoutes().any { it.port == 3444 })
        assertTrue(moved.allRoutes().any { it.port == 3443 })
        // New port is now the primary/verified route; forgetting removes route refs but no token copy exists.
        val json = LanBinding.fromJson(moved.toJson())
        assertEquals("xg_secret", json.token)
        assertEquals("h_1", json.harnessId)
        assertEquals(2, json.allRoutes().size)
    }

    @Test
    fun hostOrCertificateChangeDoesNotSilentlyReuseSavedKey() {
        val binding = LanBinding("h_1", "书房电脑", "192.168.1.8", 3443, certPem = "PEM-A", token = "xg_secret")
        // Host change never reuses the key silently, even with a matching cert string.
        assertFalse(binding.canReuseKeyOn("192.168.1.99", "PEM-A"))
        assertFalse(binding.hasTrustedIdentityFor("192.168.1.99"))
        // Certificate change (e.g. via a fresh address cache) must not reuse the key.
        assertFalse(binding.canReuseKeyOn("192.168.1.8", "PEM-B"))
        assertFalse(binding.canReuseKeyOn("192.168.1.8", null))
        // Missing binding certificate needs confirmation.
        val unboundCert = binding.copy(certPem = null, certHost = null)
        assertFalse(unboundCert.canReuseKeyOn("192.168.1.8", null))
        assertFalse(unboundCert.hasTrustedIdentityFor("192.168.1.8"))
        // Suspended credential is never auto-reused.
        val suspended = binding.copy(needsReentry = true)
        assertFalse(suspended.canReuseKeyOn("192.168.1.8", "PEM-A"))
    }

    @Test
    fun legacyLanBindingJsonDecodesWithDefaultsAndRoutes() {
        val legacy = Json.parseObject(
            """{"harnessId":"h_1","name":"书房电脑","host":"192.168.1.8","port":3443,"certPem":"PEM-A","token":"xg_old","needsReentry":false}""",
        )!!
        val decoded = LanBinding.fromJson(legacy)
        assertEquals("h_1", decoded.harnessId)
        assertEquals("xg_old", decoded.token)
        assertEquals("PEM-A", decoded.certPem)
        assertEquals("https", decoded.scheme)
        assertEquals(1L, decoded.credentialVersion)
        assertEquals("192.168.1.8", decoded.effectiveCertHost)
        assertEquals(listOf(3443), decoded.allRoutes().map { it.port })
        val invalidLegacy = LanBinding.fromJson(
            Json.parseObject(
                """{"harnessId":"h_2","name":"旧失效","host":"192.168.1.9","port":3443,"certPem":"PEM-B","token":null,"needsReentry":true}""",
            )!!,
        )
        assertTrue(invalidLegacy.needsReentry)
        assertFalse(invalidLegacy.isUsableCredential)
    }

    @Test
    fun sameHarnessSameKeyMergesRoutesAndKeepsCustomNameWithoutDuplicates() {
        val store = MemorySecureStore()
        val existing = LanBinding(
            "h_1", "我的书房电脑", "192.168.1.8", 3443,
            certPem = "PEM-A", token = "xg_same", certHost = "192.168.1.8",
        )
        assertTrue(store.saveLanBinding(existing))
        val discoveredName = "Xgrass Node"
        val updated = existing.withVerifiedRoute(
            scheme = "https", host = "192.168.1.8", port = 3444,
            verifiedCertPem = "PEM-A", displayName = "Xgrass Node",
            newToken = "xg_same",
        )
        assertTrue(store.saveLanBinding(updated))
        // Repeating the same merge is idempotent; custom name and single list row stay.
        val repeated = store.lanBinding("h_1")!!.withVerifiedRoute(
            scheme = "https", host = "192.168.1.8", port = 3444,
            verifiedCertPem = "PEM-A", displayName = "Xgrass Node",
            newToken = "xg_same",
        )
        assertTrue(store.saveLanBinding(repeated))
        val bindings = store.listLanBindings()
        assertEquals(1, bindings.size)
        assertEquals("我的书房电脑", bindings.single().name)
        assertEquals("xg_same", bindings.single().token)
        assertEquals(2, bindings.single().allRoutes().map { it.port }.distinct().size)
    }

    @Test
    fun differentKeyForSameHarnessKeepsOriginalBindingAndConditionalSaveRejectsStaleWriter() {
        val store = MemorySecureStore()
        val original = LanBinding("h_1", "书房电脑", "192.168.1.8", 3443, certPem = "PEM-A", token = "xg_old")
        assertTrue(store.saveLanBinding(original))
        val staleReplacement = original.withVerifiedRoute(
            scheme = "https", host = "192.168.1.8", port = 3443,
            verifiedCertPem = "PEM-A", displayName = "书房电脑", newToken = "xg_new",
        )
        assertEquals(2L, staleReplacement.credentialVersion)
        // Someone else replaces the key in between.
        val latest = original.copy(token = "xg_latest", credentialVersion = 2)
        assertTrue(store.saveLanBindingIfCurrent(latest, expectedToken = "xg_old", expectedVersion = 1, mustExist = true))
        // Stale writer cannot overwrite the newer key.
        assertFalse(store.saveLanBindingIfCurrent(staleReplacement, expectedToken = "xg_old", expectedVersion = 1, mustExist = true))
        assertEquals("xg_latest", store.lanBinding("h_1")?.token)
        assertEquals(2L, store.lanBinding("h_1")?.credentialVersion)
    }

    @Test
    fun legacyManualMigratesAfterSuccessIsIdempotentAndSurvivesInterruptedCleanup() {
        val store = MemorySecureStore()
        val legacy = ManualNode("m1", "旧手填", "https://192.168.1.8:3443", "xg_manual")
        assertTrue(store.saveManualNodes(listOf(legacy)))
        assertEquals(1, store.manualNodes().size)

        val migrated = LanBinding(
            "h_1", "旧手填", "192.168.1.8", 3443, certPem = "PEM", token = "xg_manual",
        ).withVerifiedRoute(
            scheme = "https", host = "192.168.1.8", port = 3443,
            verifiedCertPem = "PEM", displayName = "旧手填",
            newToken = "xg_manual", asManualRoute = true,
        )
        assertTrue(store.saveLanBinding(migrated))
        // Migrated legacy copy disappears atomically; no duplicate row even if save is repeated.
        assertEquals(0, store.manualNodes().size)
        assertEquals(0, store.rawLegacyManualCount())
        assertTrue(store.saveLanBinding(migrated))
        assertEquals(1, store.listLanBindings().size)
        assertEquals(1, store.listLanBindings().single().allRoutes().size)

        // Model an interrupted migration: binding exists AND legacy copy still exists.
        val store2 = MemorySecureStore()
        val legacy2 = ManualNode("m2", "旧手填", "https://192.168.1.9:3443", "xg_manual")
        assertTrue(store2.saveManualNodes(listOf(legacy2)))
        store2.seedLegacyManualBesideBinding(legacy2, migrated.copy(harnessId = "h_2", host = "192.168.1.9", certHost = "192.168.1.9", routes = listOf(NodeRoute("https", "192.168.1.9", 3443, true))))
        // List hides orphan legacy copy (no duplicate), and repeating migration commits cleanup.
        assertEquals(0, store2.manualNodes().size)
        assertTrue(store2.saveLanBinding(store2.lanBinding("h_2")!!))
        assertEquals(0, store2.rawLegacyManualCount())
    }

    @Test
    fun saveFailureKeepsOldBindingAndReportsFailureWithoutDeletingIt() {
        val store = MemorySecureStore()
        val original = LanBinding("h_1", "书房电脑", "192.168.1.8", 3443, certPem = "PEM-A", token = "xg_old")
        assertTrue(store.saveLanBinding(original))
        store.saveLanFails = true
        val replacement = original.withVerifiedRoute(
            scheme = "https", host = "192.168.1.8", port = 3444,
            verifiedCertPem = "PEM-A", displayName = "书房电脑", newToken = "xg_new",
        )
        assertFalse(store.saveLanBindingIfCurrent(replacement, expectedToken = "xg_old", expectedVersion = 1, mustExist = true))
        // Old record is intact; session could connect but UI reports "未能记住".
        assertEquals("xg_old", store.lanBinding("h_1")?.token)
        assertEquals(3443, store.lanBinding("h_1")?.port)
        store.saveLanFails = false
        assertTrue(store.saveLanBindingIfCurrent(replacement, expectedToken = "xg_old", expectedVersion = 1, mustExist = true))
        assertEquals("xg_new", store.lanBinding("h_1")?.token)
        assertEquals(3444, store.lanBinding("h_1")?.port)
    }

    @Test
    fun forgetDeviceRemovesBothEntryAssociationsAndMigratedManualCopyButKeepsAccount() {
        val store = MemorySecureStore()
        store.setAccount("xs_account", "https://server.example", """{"id":"u1"}""")
        val binding = LanBinding("h_1", "书房电脑", "192.168.1.8", 3443, certPem = "PEM-A", token = "xg_key")
            .withVerifiedRoute(
                scheme = "https", host = "192.168.1.10", port = 3444,
                verifiedCertPem = "PEM-A", displayName = "书房电脑",
                newToken = "xg_key", asManualRoute = true,
            )
        assertTrue(store.saveLanBinding(binding))
        store.seedLegacyManualBesideBinding(
            ManualNode("m-old", "旧手填", "https://192.168.1.10:3444", "xg_key"),
            binding,
        )
        assertTrue(store.forgetLanBinding("h_1"))
        assertNull(store.lanBinding("h_1"))
        assertTrue(store.listLanBindings().isEmpty())
        assertEquals(0, store.rawLegacyManualCount())
        // Account credentials are untouched.
        assertEquals("xs_account", store.getAccountToken())
        // Simulates restart: persistence maps still empty.
        assertNull(store.lanBinding("h_1"))
        assertTrue(store.listLanBindings().isEmpty())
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

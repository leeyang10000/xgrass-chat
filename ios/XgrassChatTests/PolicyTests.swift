import XCTest
@testable import XgrassChat

final class PolicyTests: XCTestCase {
    func testRelayOriginStrictAllowList() {
        XCTAssertEqual(ConnectionController.trustedRelayOrigin("https://chat-nodes.example.com/n/abc-123"),
                       "https://chat-nodes.example.com/n/abc-123")
        for bad in [
            "http://chat-nodes.example.com/n/abc",
            "https://evil.example/n/abc",
            "https://chat-nodes.example.com.evil.example/n/abc",
            "https://chat-nodes.example.com:8443/n/abc",
            "https://chat-nodes.example.com/n/abc?x=1",
            "https://chat-nodes.example.com/n/abc#frag",
            "https://user:pass@chat-nodes.example.com/n/abc",
            "https://chat-nodes.example.com/n/abc/extra",
            "https://chat-nodes.example.com/n/",
            "https://chat-nodes.example.com/x/abc",
        ] {
            XCTAssertNil(ConnectionController.trustedRelayOrigin(bad), bad)
        }
    }

    func testServerAndNodeBaseValidation() {
        XCTAssertEqual(try ServerAPI.normalizeBaseURL("https://chat-server.example.com/"), "https://chat-server.example.com")
        XCTAssertEqual(try ServerAPI.normalizeBaseURL("http://127.0.0.1:3100", allowsHTTP: true), "http://127.0.0.1:3100")
        XCTAssertThrowsError(try ServerAPI.normalizeBaseURL("http://127.0.0.1:3100", allowsHTTP: false))
        XCTAssertThrowsError(try ServerAPI.normalizeBaseURL("https://chat-server.example.com/v1"))
        XCTAssertThrowsError(try ServerAPI.normalizeBaseURL("https://chat-server.example.com?x=1"))
        XCTAssertThrowsError(try HarnessAPI.normalizeOrigin("http://192.168.1.5:3000", allowLoopbackHTTP: true))
        XCTAssertEqual(try HarnessAPI.normalizeOrigin("https://chat-nodes.example.com/n/label/").full,
                       "https://chat-nodes.example.com/n/label")
        XCTAssertThrowsError(try HarnessAPI.normalizeOrigin("https://node.example/prefix?x=1"))
    }

    func testHarnessMetaValidation() throws {
        let file = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("contracts/v1/meta.json")
        let raw = try Data(contentsOf: file)
        let meta = try HarnessAPI.validateMeta(try XCTUnwrap(JSONValue.parse(raw)))
        XCTAssertEqual(meta.protocolVersion, 1)
        XCTAssertEqual(meta.harnessId, "h_01J00000000000000000000000")
        XCTAssertEqual(meta.capabilities["xgrass_relay_v1"], true)
        let wrong = JSONValue.object(["protocol_version": .number(2), "harness_id": .string("h")])
        XCTAssertThrowsError(try HarnessAPI.validateMeta(wrong))
        let missing = JSONValue.object(["protocol_version": .number(1)])
        XCTAssertThrowsError(try HarnessAPI.validateMeta(missing))
    }

    func testLanBindingReuseRules() {
        var binding = LanBinding(harnessId: "h1", name: "Office", host: "192.168.1.20", port: 3443,
                                 certPEM: "PEM-A", token: "xg_secret")
        XCTAssertTrue(binding.canReuseKeyOn(host: "192.168.1.20", certPEM: "PEM-A"))
        // Ephemeral LAN ports change on every harness restart; the key still applies.
        XCTAssertTrue(binding.shouldReuseKey(on: "192.168.1.20", certPEM: "PEM-A", trustedThisSession: false))
        binding.port = 41234
        XCTAssertTrue(binding.shouldReuseKey(on: "192.168.1.20", certPEM: "PEM-A", trustedThisSession: false))
        // Different host, changed cert, missing cert or reentry flag never reuses the key.
        XCTAssertFalse(binding.canReuseKeyOn(host: "192.168.1.21", certPEM: "PEM-A"))
        XCTAssertFalse(binding.canReuseKeyOn(host: "192.168.1.20", certPEM: "PEM-B"))
        XCTAssertFalse(binding.canReuseKeyOn(host: "192.168.1.20", certPEM: nil))
        XCTAssertFalse(binding.shouldReuseKey(on: "192.168.1.20", certPEM: "PEM-B", trustedThisSession: false))
        XCTAssertTrue(binding.shouldReuseKey(on: "192.168.1.20", certPEM: "PEM-B", trustedThisSession: true))
        binding.needsReentry = true
        XCTAssertFalse(binding.isUsableCredential)
        XCTAssertFalse(binding.canReuseKeyOn(host: "192.168.1.20", certPEM: "PEM-A"))
        XCTAssertFalse(binding.shouldReuseKey(on: "192.168.1.20", certPEM: "PEM-A", trustedThisSession: true))
        binding.needsReentry = false
        binding.token = nil
        XCTAssertTrue(binding.isUsableCredential)
        XCTAssertTrue(binding.canReuseKeyOn(host: "192.168.1.20", certPEM: "PEM-A"))
        XCTAssertTrue(binding.shouldReuseKey(on: "192.168.1.20", certPEM: "PEM-A", trustedThisSession: false))
        binding.needsReentry = true
        XCTAssertFalse(binding.isUsableCredential)
        XCTAssertFalse(binding.canReuseKeyOn(host: "192.168.1.20", certPEM: "PEM-A"))
    }

    func testMemoryStoreIsolatesAccountsAndManualNodes() {
        let store = MemorySecureStore()
        XCTAssertNil(store.accountState)
        store.setAccount(token: "tok", serverURL: "https://chat-server.example.com", userJSON: "{\"id\":\"u1\"}")
        XCTAssertEqual(store.accountState?.token, "tok")
        store.setPref("busy_send", "now")
        XCTAssertEqual(store.getPref("busy_send", default: "queue"), "now")
        store.manualNodes = [ManualNode(id: "m1", name: "Home", origin: "https://10.0.0.2:3000", token: "xg_manual")]
        store.saveLanBinding(LanBinding(harnessId: "h1", name: "LAN", host: "10.0.0.3", port: 3443, certPEM: "pem", token: "xg_lan"))
        store.clearAccount()
        XCTAssertNil(store.accountState)
        XCTAssertEqual(store.manualNodes.count, 1)
        XCTAssertEqual(store.lanBinding("h1")?.token, "xg_lan")
        store.forgetLanBinding("h1")
        XCTAssertNil(store.lanBinding("h1"))
        XCTAssertEqual(store.manualNodes.first?.token, "xg_manual")

        store.setLastDevice(serverURL: "https://a.example", userId: "user-a", harnessId: "h_1")
        store.setLastDevice(serverURL: "https://a.example", userId: "user-b", harnessId: "h_2")
        store.setLastDevice(serverURL: "https://b.example", userId: "user-a", harnessId: "h_3")
        XCTAssertEqual(store.lastDevice(serverURL: "https://a.example", userId: "user-a"), "h_1")
        XCTAssertEqual(store.lastDevice(serverURL: "https://a.example", userId: "user-b"), "h_2")
        XCTAssertEqual(store.lastDevice(serverURL: "https://b.example", userId: "user-a"), "h_3")
        XCTAssertNil(store.lastDevice(serverURL: "https://c.example", userId: "user-a"))
        XCTAssertEqual(
            MemorySecureStore.lastDeviceKey(serverURL: "https://a.example", userId: "user-a"),
            "https%3A%2F%2Fa.example|user-a"
        )
    }

    func testLastConnectionPersistsWithoutAccountAndForgetClearsLan() {
        let store = MemorySecureStore()
        store.lastConnection = LastConnection(source: "lan", harnessId: "h1")
        store.saveLanBinding(LanBinding(harnessId: "h1", name: "LAN", host: "10.0.0.3", port: 3443,
                                        certPEM: "pem", token: "xg_lan"))
        XCTAssertEqual(store.lastConnection?.source, "lan")
        XCTAssertEqual(store.lastConnection?.harnessId, "h1")
        XCTAssertEqual(store.allLanBindings().count, 1)
        store.forgetLanBinding("h1")
        XCTAssertNil(store.lanBinding("h1"))
        XCTAssertNil(store.lastConnection)
        store.lastConnection = LastConnection(source: "lan", harnessId: "h2")
        store.forgetLanBinding("h1")
        XCTAssertEqual(store.lastConnection?.harnessId, "h2")
    }

    func testLanBindingReconnectOriginsPrefersSavedThenRoutes() {
        var binding = LanBinding(harnessId: "h1", name: "Office", host: "192.168.1.20", port: 3443,
                                 certPEM: "PEM-A", token: "xg_secret")
        binding.addRoute(NodeRoute(host: "192.168.1.20", port: 41234))
        binding.addRoute(NodeRoute(host: "192.168.1.20", port: 3443))
        XCTAssertEqual(binding.reconnectOrigins, [
            "https://192.168.1.20:3443",
            "https://192.168.1.20:41234",
        ])
        XCTAssertEqual(ConnectionController.lanOriginParts("https://192.168.1.20:41234")?.port, 41234)
        XCTAssertEqual(ConnectionController.lanOriginParts("https://192.168.1.20:41234")?.host, "192.168.1.20")
    }

    func testStoredStateDecodesWithoutLastConnection() throws {
        let json = """
        {"deviceId":"d1","accountServerURL":"","accountUserJSON":"","manualNodes":[],"lanBindings":{},"trustedCerts":{},"prefs":{},"lastDevices":{}}
        """
        let state = try JSONDecoder().decode(StoredState.self, from: Data(json.utf8))
        XCTAssertNil(state.lastConnection)
        XCTAssertEqual(state.deviceId, "d1")
    }

    func testAccountDeviceSelectionCoversZeroOneMultipleAndHistoryBranches() {
        func key(_ id: String, _ harness: String, endpoint: String? = "https://chat-nodes.example.com/n/x") -> ClaimedKey {
            ClaimedKey(id: id, name: "Default", harnessId: harness, token: "xg_secret", relayEndpoint: endpoint)
        }
        XCTAssertEqual(AccountDeviceSelector.decide(keys: [], lastDeviceId: nil), .zeroDevices)

        let one = key("k1", "h_1")
        if case .connect(let match) = AccountDeviceSelector.decide(keys: [one], lastDeviceId: nil) {
            XCTAssertEqual(match.harnessId, "h_1")
        } else {
            XCTFail("single device must auto-connect")
        }

        let sameMachine = [key("k2", "h_1", endpoint: nil), key("k1", "h_1")]
        if case .connect(let match) = AccountDeviceSelector.decide(keys: sameMachine, lastDeviceId: nil) {
            XCTAssertEqual(match.id, "k1")
        } else {
            XCTFail("same harness keys must dedupe to the relay-ready key")
        }

        let multiple = AccountDeviceSelector.decide(keys: [key("k1", "h_1"), key("k2", "h_2")], lastDeviceId: nil)
        if case .multipleDevices(let keys) = multiple {
            XCTAssertEqual(keys.count, 2)
        } else {
            XCTFail("two harnesses require a choice when there is no history")
        }

        if case .connect(let match) = AccountDeviceSelector.decide(keys: [key("k1", "h_1"), key("k2", "h_2")], lastDeviceId: "h_2") {
            XCTAssertEqual(match.harnessId, "h_2")
        } else {
            XCTFail("history must reconnect that harness even when several remain")
        }

        if case .historyMissing(let id) = AccountDeviceSelector.decide(keys: [key("k1", "h_1")], lastDeviceId: "h_gone") {
            XCTAssertEqual(id, "h_gone")
        } else {
            XCTFail("stale history must not silently switch")
        }

        if case .historyMissing(let id) = AccountDeviceSelector.decide(keys: [], lastDeviceId: "h_1") {
            XCTAssertEqual(id, "h_1")
        } else {
            XCTFail("empty keys with history is missing history, not zero devices")
        }

        var offline = key("k1", "h_1", endpoint: nil)
        offline.relayStatus = "offline"
        XCTAssertEqual(AccountDeviceSelector.statusLabel(offline), "不在线")
        var disabled = key("k1", "h_1", endpoint: nil)
        disabled.relayStatus = "disabled"
        XCTAssertEqual(AccountDeviceSelector.statusLabel(disabled), "不在线")
        XCTAssertEqual(AccountDeviceSelector.statusLabel(one), "可连接")

        let listed = AccountDeviceSelector.dedupe([
            key("k2", "h_1", endpoint: nil),
            key("k1", "h_1"),
            key("k3", "h_2"),
            key("k4", "h_1", endpoint: nil),
        ])
        XCTAssertEqual(listed.map(\.id), ["k1", "k3"])
    }

    func testNotificationPrefsWireShapeAndDefaults() throws {
        let prefs = NotificationPrefs(chatDone: false, scheduleReminder: true, approvalAsk: false)
        let data = try JSONEncoder().encode(prefs)
        let json = try XCTUnwrap(JSONValue.parse(data))
        XCTAssertEqual(json.bool("chat_done"), false)
        XCTAssertEqual(json.bool("schedule_reminder"), true)
        XCTAssertEqual(json.bool("approval_ask"), false)
        let decoded = try JSONDecoder().decode(NotificationPrefs.self, from: data)
        XCTAssertEqual(decoded, prefs)
        // Contract fixture shape.
        let fixture = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("contracts/v1/devices_notifications_response.json")
        let fixtureValue = try XCTUnwrap(JSONValue.parse(try Data(contentsOf: fixture)))
        let fixturePrefs = try JSONDecoder().decode(NotificationPrefs.self,
                                                    from: try XCTUnwrap(fixtureValue.obj("preferences")).data())
        XCTAssertEqual(fixturePrefs, NotificationPrefs(chatDone: true, scheduleReminder: false, approvalAsk: true))
    }
}

final class AppsPolicyTests: XCTestCase {
    func testAppKeyParsing() {
        XCTAssertEqual(AppKeys.parse("release:tasks")?.pathPrefix, "/apps/release/tasks")
        XCTAssertEqual(AppKeys.parse("dev:42:notes")?.pathPrefix, "/apps/dev/42/notes")
        for bad in ["", "tasks", "release:", "release:../x", "release:UPPER", "dev:0:notes", "dev:abc:notes", "dev:5:"] {
            XCTAssertNil(AppKeys.parse(bad), bad)
        }
    }

    func testEntryUrlPolicyRejectsTraversalAndEncodedSeparators() throws {
        let entry = try AppUrlPolicy.validateEntryURL("/apps/release/tasks/ui/index.html?cap=abc#frag", appKey: "release:tasks")
        XCTAssertEqual(entry.pathPrefix, "/apps/release/tasks")
        XCTAssertEqual(entry.relativeURL, "/apps/release/tasks/ui/index.html?cap=abc#frag")
        for bad in [
            "https://evil.example/apps/release/tasks/ui/index.html",
            "//evil.example/apps/release/tasks/ui/index.html",
            "/apps/release/tasks/../other/ui/index.html",
            "/apps/release/tasks/ui//index.html",
            "/apps/release/tasks/ui/%2e%2e/x",
            "/apps/release/tasks/ui/%2f/x",
            "/apps/release/tasks/ui/%5c/x",
            "/apps/release/tasks/ui\\index.html",
            "/apps/release/tasks/ui/index.html\n",
            "/apps/release/tasksx/ui/index.html",
            "/apps/release/library/ui/index.html",
            "/api/settings",
        ] {
            XCTAssertThrowsError(try AppUrlPolicy.validateEntryURL(bad, appKey: "release:tasks"), bad)
        }
    }

    func testCookieValidationRequiresAppPrefixPathAndNoDomain() {
        let cookies = ["xg_app_sess=abc; Path=/apps/release/tasks; HttpOnly; Secure; SameSite=None"]
        XCTAssertEqual(try AppLaunchPolicy.validateCookies(cookies, pathPrefix: "/apps/release/tasks", origin: "https://node.example:3443"), cookies)
        for bad in [
            [],
            ["session=abc; Path=/apps/release/tasks"],
            ["xg_app_sess=abc; Path=/apps/release/library"],
            ["xg_app_sess=abc; Path=/apps/release/tasks; Domain=evil.example"],
            ["xg_app_=abc; Path=/apps/release/tasks"],
        ] {
            XCTAssertThrowsError(try AppLaunchPolicy.validateCookies(bad, pathPrefix: "/apps/release/tasks", origin: "https://node.example:3443"))
        }
    }

    func testAppWebTLSUsesSessionPinOnlyForExpectedHost() {
        let origin = "https://192.168.1.8:3443"
        XCTAssertTrue(AppWebTLS.hostMatches(challengeHost: "192.168.1.8", challengePort: 3443, expectedOrigin: origin))
        XCTAssertTrue(AppWebTLS.hostMatches(challengeHost: "192.168.1.8", challengePort: 0, expectedOrigin: origin))
        XCTAssertFalse(AppWebTLS.hostMatches(challengeHost: "evil.example", challengePort: 3443, expectedOrigin: origin))
        XCTAssertFalse(AppWebTLS.hostMatches(challengeHost: "192.168.1.8", challengePort: 443, expectedOrigin: origin))
        XCTAssertEqual(AppWebTLS.decision(challengeHost: "192.168.1.8", challengePort: 3443, expectedOrigin: origin, pinnedPEM: nil), .systemDefault)
        XCTAssertEqual(AppWebTLS.decision(challengeHost: "192.168.1.8", challengePort: 3443, expectedOrigin: origin, pinnedPEM: "   "), .systemDefault)
        XCTAssertEqual(AppWebTLS.decision(challengeHost: "192.168.1.8", challengePort: 3443, expectedOrigin: origin, pinnedPEM: "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----"), .evaluatePin)
        XCTAssertEqual(AppWebTLS.decision(challengeHost: "evil.example", challengePort: 3443, expectedOrigin: origin, pinnedPEM: "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----"), .cancel)
        XCTAssertEqual(AppWebTLS.decision(challengeHost: "node.example", challengePort: 443, expectedOrigin: "https://node.example", pinnedPEM: nil), .systemDefault)
    }

    func testAppOpenOmitsOriginOnDirectAndSendsWebOriginOnRelay() {
        XCTAssertEqual(AppLaunchPolicy.openOriginHeaders(relay: false, relayWebOrigin: "https://chat.example.com"), [:])
        XCTAssertEqual(AppLaunchPolicy.openOriginHeaders(relay: true, relayWebOrigin: "https://chat.example.com"),
                       ["Origin": "https://chat.example.com"])
        XCTAssertNil(AppLaunchPolicy.launchHttpOrigin(relay: false, relayWebOrigin: "https://chat.example.com"))
        XCTAssertEqual(AppLaunchPolicy.launchHttpOrigin(relay: true, relayWebOrigin: "https://chat.example.com"),
                       "https://chat.example.com")
    }

    func testLaunchPreparationRejectsExpiredAndMismatchedTickets() throws {
        let app = AppSummary(key: "release:tasks", appId: "tasks", name: "Tasks")
        let record = AppOpenRecord(app: app, url: "/apps/release/tasks/ui/index.html", launchURL: "/apps/__launch",
                                   launchTicket: "ticket-1", ticketExpiresAt: "2026-01-01T00:00:00Z")
        XCTAssertThrowsError(try AppLaunchPolicy.prepare(record, expectedKey: "release:tasks",
                                                         now: Date(timeIntervalSince1970: 1_790_000_000)))
        let future = AppOpenRecord(app: app, url: "/apps/release/tasks/ui/index.html", launchURL: "/apps/__launch",
                                   launchTicket: "ticket-1", ticketExpiresAt: "2030-01-01T00:00:00Z")
        XCTAssertEqual(try AppLaunchPolicy.prepare(future, expectedKey: "release:tasks",
                                                   now: Date(timeIntervalSince1970: 1_790_000_000)).ticket, "ticket-1")
        XCTAssertThrowsError(try AppLaunchPolicy.prepare(future, expectedKey: "release:library",
                                                         now: Date(timeIntervalSince1970: 1_790_000_000)))
        let missing = AppOpenRecord(app: app, url: future.url, launchURL: future.launchURL, launchTicket: nil, ticketExpiresAt: nil)
        XCTAssertThrowsError(try AppLaunchPolicy.prepare(missing, expectedKey: "release:tasks"))
    }

    func testNativeBridgePolicyValidatesOriginDocumentAndIntegers() {
        let origin = "https://node.example/n/label"
        XCTAssertTrue(AppBridgePolicy.isAllowedDocumentURL("https://node.example/n/label/apps/release/tasks/ui/index.html",
                                                           expectedOrigin: origin, pathPrefix: "/apps/release/tasks"))
        XCTAssertFalse(AppBridgePolicy.isAllowedDocumentURL("https://node.example/n/label/apps/release/tasks/evil.html",
                                                            expectedOrigin: origin, pathPrefix: "/apps/release/tasks"))
        XCTAssertFalse(AppBridgePolicy.isAllowedDocumentURL("https://evil.example/apps/release/tasks/ui/index.html",
                                                            expectedOrigin: origin, pathPrefix: "/apps/release/tasks"))
        XCTAssertTrue(AppBridgePolicy.sameOrigin("https://node.example", expectedOrigin: "https://node.example:443"))
        XCTAssertFalse(AppBridgePolicy.sameOrigin("http://node.example", expectedOrigin: "https://node.example"))
        XCTAssertEqual(AppBridgePolicy.positiveInteger(.number(42)), 42)
        XCTAssertEqual(AppBridgePolicy.positiveInteger(.number(42), max: 9_007_199_254_740_991), 42)
        for bad: JSONValue in [.string("42"), .number(0), .number(-1), .number(1.5), .bool(true), .null] {
            XCTAssertNil(AppBridgePolicy.positiveInteger(bad))
        }
        XCTAssertTrue(AppBridgePolicy.validArtifactId("art_01:abc-2"))
        XCTAssertFalse(AppBridgePolicy.validArtifactId("../secret"))
        XCTAssertFalse(AppBridgePolicy.validArtifactId(""))
        XCTAssertEqual(AppBridgePolicy.pathPrefix(for: "release:library"), "/apps/release/library")
        XCTAssertEqual(AppBridgePolicy.pathPrefix(for: "release:knowledge"), "/apps/release/knowledge")
    }

    func testNavigationStaysInsideTheOpenedApp() throws {
        let origin = "https://node.example/n/label"
        for key in ["release:tasks", "release:library", "release:knowledge", "release:share",
                    "release:terminal", "release:schedule", "dev:7:notes"] {
            let prefix = try XCTUnwrap(AppKeys.parse(key)).pathPrefix
            let entry = try AppUrlPolicy.validateEntryURL(prefix + "/ui/index.html#access=abc", appKey: key)
            let bridge = AppBridgePolicy.bridgePrefix(appKey: key, entry: entry, builtin: true)
            func allows(_ url: String, subframe: Bool = false) -> Bool {
                AppBridgePolicy.allowsNavigation(url, expectedOrigin: origin, entry: entry,
                                                 bridgePrefix: bridge, isSubframe: subframe)
            }
            XCTAssertTrue(allows(origin + entry.relativeURL), key)
            XCTAssertTrue(allows(origin + prefix + "/service/page"), key)
            XCTAssertTrue(allows(origin + prefix + "/ui/frame.html", subframe: true), key)
            XCTAssertTrue(allows("about:blank"), key)
            for blocked in [origin + "/apps/release/other/ui/index.html", origin + prefix + "x/ui/index.html",
                            origin + "/api/settings", "https://evil.example" + prefix + "/ui/index.html"] {
                XCTAssertFalse(allows(blocked), blocked)
                XCTAssertFalse(allows(blocked, subframe: true), blocked)
            }
            if key != "release:tasks" {
                XCTAssertFalse(allows(origin + "/apps/release/tasks/ui/index.html"), key)
            }
        }
    }

    func testNativeBridgeIsLimitedToTrustedApps() throws {
        func prefix(_ key: String, builtin: Bool = true) throws -> String? {
            let path = try XCTUnwrap(AppKeys.parse(key)).pathPrefix
            let entry = try AppUrlPolicy.validateEntryURL(path + "/ui/index.html", appKey: key)
            return AppBridgePolicy.bridgePrefix(appKey: key, entry: entry, builtin: builtin)
        }
        XCTAssertEqual(try prefix("release:tasks"), "/apps/release/tasks")
        XCTAssertEqual(try prefix("release:library"), "/apps/release/library")
        XCTAssertEqual(try prefix("release:knowledge"), "/apps/release/knowledge")
        XCTAssertNil(try prefix("release:tasks", builtin: false))
        XCTAssertNil(try prefix("release:share"))
        XCTAssertNil(try prefix("dev:7:tasks"))

        let entry = try AppUrlPolicy.validateEntryURL("/apps/release/tasks/ui/index.html", appKey: "release:tasks")
        XCTAssertFalse(AppBridgePolicy.allowsNavigation(
            "https://node.example/apps/release/tasks/evil.html", expectedOrigin: "https://node.example",
            entry: entry, bridgePrefix: AppBridgePolicy.tasksPrefix, isSubframe: true))
    }

    func testUsableLanIpv4MatchesAndroid() {
        XCTAssertEqual(LanAddress.parseUsableIpv4("192.168.1.8"), "192.168.1.8")
        XCTAssertEqual(LanAddress.parseUsableIpv4(" 10.0.2.15 "), "10.0.2.15")
        XCTAssertNil(LanAddress.parseUsableIpv4("127.0.0.1"))
        XCTAssertNil(LanAddress.parseUsableIpv4("0.0.0.0"))
        XCTAssertNil(LanAddress.parseUsableIpv4("255.255.255.255"))
        XCTAssertNil(LanAddress.parseUsableIpv4("192.168.1.255"))
        XCTAssertNil(LanAddress.parseUsableIpv4("169.254.10.2"))
        XCTAssertNil(LanAddress.parseUsableIpv4("224.0.0.251"))
        XCTAssertNil(LanAddress.parseUsableIpv4("xgrass.local"))
        XCTAssertNil(LanAddress.parseUsableIpv4("MacBook-Pro.local"))
        XCTAssertNil(LanAddress.parseUsableIpv4("192.168.1"))
        XCTAssertNil(LanAddress.parseUsableIpv4("192.168.01.8"))
        XCTAssertNil(LanAddress.parseUsableIpv4("192.168.1.256"))
        XCTAssertNil(LanAddress.parseUsableIpv4("::1"))
        XCTAssertEqual(LanAddress.parseUsableIpv4("/192.168.1.2"), "192.168.1.2")
        XCTAssertEqual(LanAddress.parseUsableIpv4("::ffff:192.168.1.2"), "192.168.1.2")
        XCTAssertEqual(LanAddress.parseUsableIpv4("::FFFF:10.0.0.5%en0"), "10.0.0.5")
    }

    func testCancelledTlsChallengeMapsToCertificateError() {
        let cancelled = URLError(.cancelled)
        let mapped = HttpClient.mapError(cancelled)
        XCTAssertEqual(mapped.code, "aborted")
        XCTAssertTrue(mapped.aborted)
        let untrusted = HttpClient.untrustedCertificateError(pem: "-----BEGIN CERTIFICATE-----\nA\n-----END CERTIFICATE-----\n")
        XCTAssertEqual(untrusted.code, "tls_certificate")
        XCTAssertTrue(untrusted.certificate)
        XCTAssertEqual(untrusted.phase, .tls)
        XCTAssertNotNil(untrusted.certificatePEM)
        XCTAssertEqual(untrusted.message, "节点 TLS 证书不受信任")
        var info: [String: Any] = [:]
        info[NSURLErrorFailingURLErrorKey] = URL(string: "https://192.168.1.2:6178/")!
        let connect = URLError(.cannotConnectToHost, userInfo: info)
        let mappedConnect = HttpClient.mapError(connect)
        XCTAssertEqual(mappedConnect.code, "connect_failed")
        XCTAssertTrue(mappedConnect.message.contains("192.168.1.2:6178"))
        XCTAssertTrue(mappedConnect.message.contains("端口已变化"))
    }

    func testTlsMaterialParsesPemAndFingerprint() {
        // Minimal self-signed-looking PEM is not required; empty / junk must not crash.
        XCTAssertTrue(TLSMaterial.certificates(fromPEM: "").isEmpty)
        XCTAssertTrue(TLSMaterial.certificates(fromPEM: "not-a-cert").isEmpty)
        XCTAssertNil(TLSMaterial.info(fromPEM: "not-a-cert", host: "192.168.1.8"))
    }

    func testAuthClientBodyUsesDesktopLikeAndroid() {
        let body = ServerAPI.authClientBody(email: "  a@example.com ", password: "secret")
        XCTAssertEqual(body.str("email"), "a@example.com")
        XCTAssertEqual(body.str("password"), "secret")
        XCTAssertEqual(body.str("client"), "desktop")
    }

    func testParseAuthAcceptsBearerAndRejectsWebSession() throws {
        let bearer = JSONValue.object([
            "user": .object(["id": .string("usr_1"), "email": .string("a@example.com"),
                             "created_at": .string("2026-01-01T00:00:00Z"), "role": .string("user")]),
            "token": .string("xs_test_bearer"),
            "session_id": .string("ses_1"),
            "expires_at": .string("2026-02-01T00:00:00Z"),
        ])
        let api = try ServerAPI(baseURL: "https://chat-server.example.com")
        let auth = try api.parseAuth(bearer)
        XCTAssertEqual(auth.token, "xs_test_bearer")
        XCTAssertEqual(auth.user.id, "usr_1")

        let web = JSONValue.object([
            "user": .object(["id": .string("usr_1"), "email": .string("a@example.com")]),
            "session_id": .string("ses_1"),
            "csrf_token": .string("csrf_123"),
        ])
        XCTAssertThrowsError(try api.parseAuth(web)) { error in
            let server = error as? ServerError
            XCTAssertEqual(server?.code, "web_session_not_supported")
            XCTAssertTrue(server?.message.contains("网页会话") == true)
        }
    }

    func testBrandMarkPathsParse() {
        let squircle = BrandPathParser.path(from: BrandPaths.squircle)
        XCTAssertFalse(squircle.isEmpty)
        XCTAssertEqual(BrandPaths.green, "#07C160")
        XCTAssertEqual(BrandPaths.sprouts.count, 3)
        for d in BrandPaths.sprouts {
            XCTAssertFalse(BrandPathParser.path(from: d).isEmpty)
        }
        let leaf = BrandPathParser.path(from: BrandPaths.sprouts[1])
        XCTAssertEqual(leaf.boundingRect.minX, 16, accuracy: 0.1)
        XCTAssertGreaterThan(leaf.boundingRect.maxX, 24)
    }

    func testLoginGridMatchesWebCellSize() {
        XCTAssertEqual(LoginGridBackground.cell, 28)
        XCTAssertEqual(ConnectionPanelMetrics.maxWidth, 420)
        XCTAssertEqual(ConnectionPanelMetrics.radius, 16)
    }
}

final class AppIconTests: XCTestCase {
    func testGlyphAcceptsHarnessEmojiOnly() {
        XCTAssertEqual(AppIconView.glyph("🌐"), "🌐")
        XCTAssertEqual(AppIconView.glyph(" ✅ "), "✅")
        for bad in [nil, "", "ui/icon.png", "https://x", "abc"] {
            XCTAssertNil(AppIconView.glyph(bad), bad ?? "nil")
        }
    }

    func testSummaryParsesHarnessIcon() {
        let withIcon = JSONValue.parse(#"{"key":"release:browser","id":"browser","name":"Browser","icon":"🌐"}"#)!
        XCTAssertEqual(AppsParser.parseSummary(withIcon).icon, "🌐")
        let blank = JSONValue.parse(#"{"key":"release:x","id":"x","name":"X","icon":"  "}"#)!
        XCTAssertNil(AppsParser.parseSummary(blank).icon)
    }
}

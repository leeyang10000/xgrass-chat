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
        // Different host, changed cert, missing cert or reentry flag never reuses the key.
        XCTAssertFalse(binding.canReuseKeyOn(host: "192.168.1.21", certPEM: "PEM-A"))
        XCTAssertFalse(binding.canReuseKeyOn(host: "192.168.1.20", certPEM: "PEM-B"))
        XCTAssertFalse(binding.canReuseKeyOn(host: "192.168.1.20", certPEM: nil))
        binding.needsReentry = true
        XCTAssertFalse(binding.canReuseKeyOn(host: "192.168.1.20", certPEM: "PEM-A"))
        binding.needsReentry = false
        binding.token = nil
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
}

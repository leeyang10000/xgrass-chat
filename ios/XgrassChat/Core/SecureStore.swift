import Foundation
import Security

struct ManualNode: Codable, Equatable, Identifiable {
    let id: String
    var name: String
    var origin: String
    var token: String
    var harnessId: String? = nil
}

struct NodeRoute: Codable, Equatable, Hashable {
    var scheme: String = "https"
    var host: String
    var port: Int
    var manual: Bool = false
    var origin: String { "\(scheme)://\(host):\(port)" }
}

struct LanBinding: Codable, Equatable {
    var harnessId: String
    var name: String
    var host: String
    var port: Int
    var scheme: String = "https"
    var certPEM: String? = nil
    var certHost: String? = nil
    var token: String? = nil
    var needsReentry: Bool = false
    var credentialVersion: Int64 = 1
    var routes: [NodeRoute] = []

    var origin: String { "\(scheme)://\(host):\(port)" }
    var effectiveCertHost: String { (certHost?.isEmpty == false ? certHost : host) ?? host }
    /// Automatic reuse is allowed until 401 sets `needsReentry`. Empty token means remembered open LAN.
    var isUsableCredential: Bool { !needsReentry }

    /// Saved origin first, then extra routes (LAN port changes on harness restart).
    var reconnectOrigins: [String] {
        var seen = Set<String>()
        var origins: [String] = []
        func add(_ raw: String) {
            let origin = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !origin.isEmpty, seen.insert(origin).inserted else { return }
            origins.append(origin)
        }
        add(origin)
        for route in routes { add(route.origin) }
        return origins
    }

    func matchesTarget(host: String, port: Int, certPEM: String?) -> Bool {
        self.host.caseInsensitiveCompare(host) == .orderedSame && self.port == port && self.certPEM == certPEM
    }
    /// Same host + pinned certificate may reuse the key across ports. The LAN
    /// listener prefers 3443 but may fall back to an ephemeral port, so a
    /// restart must not force a new API Key.
    func canReuseKeyOn(host: String, certPEM: String?) -> Bool {
        guard isUsableCredential, !(certPEM ?? "").isEmpty else { return false }
        return self.host.caseInsensitiveCompare(host) == .orderedSame
            && effectiveCertHost.caseInsensitiveCompare(host) == .orderedSame
            && self.certPEM == certPEM
    }

    /// After the user confirms a rotated cert on the remembered host, the saved
    /// key is still valid; only host / identity changes require re-entry.
    func shouldReuseKey(on host: String, certPEM: String, trustedThisSession: Bool) -> Bool {
        guard isUsableCredential else { return false }
        guard self.host.caseInsensitiveCompare(host) == .orderedSame else { return false }
        guard effectiveCertHost.caseInsensitiveCompare(host) == .orderedSame else { return false }
        if trustedThisSession { return true }
        return canReuseKeyOn(host: host, certPEM: certPEM)
    }
    func hasTrustedIdentity(for host: String) -> Bool {
        !(certPEM ?? "").isEmpty && effectiveCertHost.caseInsensitiveCompare(host) == .orderedSame
    }
    mutating func addRoute(_ route: NodeRoute) {
        if let index = routes.firstIndex(where: { $0.scheme == route.scheme && $0.host.caseInsensitiveCompare(route.host) == .orderedSame && $0.port == route.port }) {
            routes[index].manual = routes[index].manual || route.manual
        } else {
            routes.append(route)
        }
    }
}

struct LastConnection: Codable, Equatable {
    var source: String
    var harnessId: String
    var manualId: String? = nil
}

struct StoredState: Codable {
    var accountToken: String?
    var accountServerURL: String = ""
    var accountUserJSON: String = ""
    var deviceId: String = UUID().uuidString
    var clientInstallCredential: String?
    var manualNodes: [ManualNode] = []
    var lanBindings: [String: LanBinding] = [:]
    var trustedCerts: [String: String] = [:]
    var prefs: [String: String] = [:]
    var lastDevices: [String: String] = [:]
    var lastConnection: LastConnection? = nil
    var notificationKinds: [String: Bool]? = nil
}

protocol SecureStore: AnyObject {
    func snapshot() -> StoredState
    func mutate(_ body: (inout StoredState) -> Void)
    // Convenience mirrors used by controllers.
    func getPref(_ key: String, default fallback: String) -> String
    func setPref(_ key: String, _ value: String)
    var accountState: (token: String, serverURL: String, userJSON: String)? { get }
    func setAccount(token: String, serverURL: String, userJSON: String)
    func clearAccount()
    var deviceId: String { get }
    var clientInstallCredential: String? { get set }
    var manualNodes: [ManualNode] { get set }
    func lanBinding(_ harnessId: String) -> LanBinding?
    func saveLanBinding(_ binding: LanBinding)
    func forgetLanBinding(_ harnessId: String)
    func trustedCert(origin: String) -> String?
    func setTrustedCert(origin: String, pem: String?)
    func lastDevice(serverURL: String, userId: String) -> String?
    func setLastDevice(serverURL: String, userId: String, harnessId: String)
    var lastConnection: LastConnection? { get set }
    func allLanBindings() -> [LanBinding]
}

extension SecureStore {
    func getPref(_ key: String, default fallback: String) -> String { snapshot().prefs[key] ?? fallback }
    func setPref(_ key: String, _ value: String) { mutate { $0.prefs[key] = value } }
    var accountState: (token: String, serverURL: String, userJSON: String)? {
        let state = snapshot()
        guard let token = state.accountToken, !token.isEmpty else { return nil }
        return (token, state.accountServerURL, state.accountUserJSON)
    }
    func setAccount(token: String, serverURL: String, userJSON: String) {
        mutate {
            $0.accountToken = token
            $0.accountServerURL = serverURL
            $0.accountUserJSON = userJSON
        }
    }
    func clearAccount() {
        mutate {
            $0.accountToken = nil
            $0.accountServerURL = ""
            $0.accountUserJSON = ""
        }
    }
    var deviceId: String { snapshot().deviceId }
    var clientInstallCredential: String? {
        get { snapshot().clientInstallCredential }
        set { mutate { $0.clientInstallCredential = newValue } }
    }
    var manualNodes: [ManualNode] {
        get { snapshot().manualNodes }
        set { mutate { $0.manualNodes = newValue } }
    }
    func lanBinding(_ harnessId: String) -> LanBinding? { snapshot().lanBindings[harnessId] }
    func saveLanBinding(_ binding: LanBinding) { mutate { $0.lanBindings[binding.harnessId] = binding } }
    func forgetLanBinding(_ harnessId: String) {
        mutate {
            $0.lanBindings.removeValue(forKey: harnessId)
            if $0.lastConnection?.harnessId == harnessId, $0.lastConnection?.source == "lan" {
                $0.lastConnection = nil
            }
        }
    }
    func allLanBindings() -> [LanBinding] { Array(snapshot().lanBindings.values) }
    var lastConnection: LastConnection? {
        get { snapshot().lastConnection }
        set { mutate { $0.lastConnection = newValue } }
    }
    func trustedCert(origin: String) -> String? { snapshot().trustedCerts[origin] }
    func setTrustedCert(origin: String, pem: String?) {
        mutate {
            if let pem, !pem.isEmpty { $0.trustedCerts[origin] = pem } else { $0.trustedCerts.removeValue(forKey: origin) }
        }
    }
    func lastDevice(serverURL: String, userId: String) -> String? {
        let url = serverURL.trimmingCharacters(in: .whitespacesAndNewlines)
        let user = userId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !url.isEmpty, !user.isEmpty else { return nil }
        return snapshot().lastDevices[Self.lastDeviceKey(serverURL: url, userId: user)]
    }
    func setLastDevice(serverURL: String, userId: String, harnessId: String) {
        let url = serverURL.trimmingCharacters(in: .whitespacesAndNewlines)
        let user = userId.trimmingCharacters(in: .whitespacesAndNewlines)
        let id = harnessId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !url.isEmpty, !user.isEmpty, !id.isEmpty else { return }
        mutate { $0.lastDevices[Self.lastDeviceKey(serverURL: url, userId: user)] = id }
    }

    /// Same scoping as Android `lastDeviceKey`: URL-encoded server + user.
    static func lastDeviceKey(serverURL: String, userId: String) -> String {
        encodedLastDevicePart(serverURL) + "|" + encodedLastDevicePart(userId)
    }

    private static func encodedLastDevicePart(_ raw: String) -> String {
        let allowed = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_.")
        return raw.addingPercentEncoding(withAllowedCharacters: allowed) ?? raw
    }
}

/// Keychain-backed store. All credentials, API keys, trusted certificate PEMs
/// and local preferences live in a single `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`
/// keychain item (never UserDefaults, never logs).
final class KeychainSecureStore: SecureStore {
    private let service: String
    private let account = "state-v1"
    private let lock = NSLock()
    private var cache: StoredState?

    init(service: String = "com.xgrass.chat.ios.secure") {
        self.service = service
    }

    func snapshot() -> StoredState {
        lock.lock(); defer { lock.unlock() }
        return loadLocked()
    }

    func mutate(_ body: (inout StoredState) -> Void) {
        lock.lock(); defer { lock.unlock() }
        var state = loadLocked()
        body(&state)
        cache = state
        saveLocked(state)
    }

    private func loadLocked() -> StoredState {
        if let cache { return cache }
        var query = baseQuery()
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecSuccess, let data = result as? Data,
           let state = try? JSONDecoder().decode(StoredState.self, from: data) {
            cache = state
            return state
        }
        let fresh = StoredState()
        cache = fresh
        saveLocked(fresh)
        return fresh
    }

    private func saveLocked(_ state: StoredState) {
        guard let data = try? JSONEncoder().encode(state) else { return }
        let query = baseQuery()
        let attributes: [String: Any] = [kSecValueData as String: data]
        let status = SecItemUpdate(query as CFDictionary, attributes as CFDictionary)
        if status == errSecItemNotFound {
            var insert = query
            insert[kSecValueData as String] = data
            insert[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            SecItemAdd(insert as CFDictionary, nil)
        }
    }

    private func baseQuery() -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: service,
         kSecAttrAccount as String: account]
    }
}

final class MemorySecureStore: SecureStore {
    private var state = StoredState()
    init(state: StoredState = StoredState()) { self.state = state }
    func snapshot() -> StoredState { state }
    func mutate(_ body: (inout StoredState) -> Void) { body(&state) }
}

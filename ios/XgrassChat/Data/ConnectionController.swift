import Foundation
import Combine
import SwiftUI

struct AccountState: Equatable {
    let user: ServerUser
    let serverURL: String
}

struct CertTrustPrompt: Identifiable, Equatable {
    let id = UUID()
    let origin: String
    let info: TlsProbeInfo
}

struct LanKeyPrompt: Identifiable, Equatable {
    let id = UUID()
    let candidate: LanCandidate
    let certPEM: String
    var systemTrusted: Bool = false
    var existing: Bool = false
    var error: String? = nil
    var busy: Bool = false
}

@MainActor
final class ConnectionController: ObservableObject {
    let nodeManager: NodeSessionManager
    let store: SecureStore
    let previewRepository: PreviewRepository
    private let bonjour = BonjourDiscovery()
    private var cancellables = Set<AnyCancellable>()
    private var certContinuation: CheckedContinuation<Bool, Never>?

    @Published var account: AccountState?
    @Published var claimedKeys: [ClaimedKey] = []
    @Published var devices: [DeviceInfo] = []
    @Published var keysLoading = false
    @Published var keysError: String? = nil
    @Published var serverHealth: HealthResult? = nil
    @Published var serverTesting = false
    @Published var debugServerOverride: String = ""
    @Published var manualNodes: [ManualNode] = []
    @Published var lanCandidates: [LanCandidate] = []
    @Published var lanConflicts: Set<String> = []
    @Published var lanNotice: String? = nil
    @Published var lanScanning = false
    @Published var lanEverResolved = false
    @Published var lanPrompt: LanKeyPrompt? = nil
    @Published var certPrompt: CertTrustPrompt? = nil
    @Published var notice: String? = nil
    @Published var lastError: String? = nil
    @Published var connectingText: String? = nil
    @Published var connectingKeyId: String? = nil
    @Published var accountBusy = false
    @Published var claiming = false
    @Published var restoring = false

    var onLogout: (() async -> Void)?
    private var restoreGeneration: UInt64 = 0
    private var connectionAttempt: UInt64 = 0
    private var keysPollTask: Task<Void, Never>?
    private var keysRefreshing = false
    private var appInBackground = false
    private let keysPollIntervalNs: UInt64 = 30_000_000_000

    init(store: SecureStore, nodeManager: NodeSessionManager, previewRepository: PreviewRepository) {
        self.store = store
        self.nodeManager = nodeManager
        self.previewRepository = previewRepository
        self.debugServerOverride = AppConfig.isDebug ? (store.getPref("debug_server_override", default: "") ) : ""
        self.manualNodes = store.manualNodes
        loadAccount()
        if account != nil { startKeysPoller() }
        bonjour.$candidates.sink { [weak self] list in
            Task { @MainActor in self?.lanCandidates = list }
        }.store(in: &cancellables)
        bonjour.$conflictIds.sink { [weak self] ids in
            Task { @MainActor in self?.lanConflicts = ids }
        }.store(in: &cancellables)
        bonjour.$scanning.sink { [weak self] value in
            Task { @MainActor in self?.lanScanning = value }
        }.store(in: &cancellables)
        bonjour.$notice.sink { [weak self] value in
            Task { @MainActor in self?.lanNotice = value }
        }.store(in: &cancellables)
        bonjour.$everResolved.sink { [weak self] value in
            Task { @MainActor in self?.lanEverResolved = value }
        }.store(in: &cancellables)
    }

    private func loadAccount() {
        guard let token = store.accountState?.token, !token.isEmpty else { account = nil; return }
        let state = store.accountState!
        guard let data = state.userJSON.data(using: .utf8),
              let user = try? JSONDecoder().decode(ServerUser.self, from: data) else { return }
        account = AccountState(user: user, serverURL: state.serverURL)
    }

    var effectiveServerURL: String {
        if AppConfig.isDebug {
            let override = debugServerOverride.trimmingCharacters(in: .whitespacesAndNewlines)
            if !override.isEmpty { return override }
            // Debug plist defaults to loopback, which is the phone itself on device.
            if !AppConfig.isSimulator, Loopback.isLoopbackHost(URL(string: AppConfig.serverURL)?.host ?? "") {
                return AppConfig.productionServerURL
            }
        }
        return AppConfig.serverURL
    }

    func clearAccountError() { lastError = nil }
    func clearNotice() { notice = nil; lastError = nil }

    func serverAllowHTTP(_ url: String) -> Bool {
        guard AppConfig.isDebug, let components = URLComponents(string: url), components.scheme == "http" else { return false }
        return Loopback.isLoopbackHost(components.host ?? "")
    }

    func setDebugServerOverride(_ raw: String) throws {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            debugServerOverride = ""
            store.setPref("debug_server_override", "")
            return
        }
        let normalized = try ServerAPI.normalizeBaseURL(trimmed, allowsHTTP: AppConfig.isDebug)
        debugServerOverride = normalized
        store.setPref("debug_server_override", normalized)
    }

    func makeServerAPI() throws -> ServerAPI {
        let url = account?.serverURL ?? effectiveServerURL
        let api = try ServerAPI(baseURL: url, bearer: store.accountState?.token,
                                allowsHTTP: serverAllowHTTP(url),
                                clientInstallCredential: store.clientInstallCredential)
        return api
    }

    func testServer(_ raw: String? = nil) async {
        serverTesting = true
        serverHealth = nil
        defer { serverTesting = false }
        let url = (raw?.isEmpty == false ? raw! : effectiveServerURL)
        let allowHTTP = serverAllowHTTP(url)
        guard let api = try? ServerAPI(baseURL: url, allowsHTTP: allowHTTP) else {
            serverHealth = HealthResult(ok: false, latencyMs: 0, error: "Server 地址无效")
            return
        }
        serverHealth = await api.health()
    }

    // MARK: account

    func login(email: String, password: String) async -> String? {
        accountBusy = true
        lastError = nil
        defer { accountBusy = false }
        do {
            let api = try makeServerAPI()
            let auth = try await api.login(email: email, password: password)
            persistAccount(auth, serverURL: apiBase(api))
            return nil
        } catch let error as ServerError {
            lastError = error.message
            return error.message
        } catch {
            lastError = error.localizedDescription
            return error.localizedDescription
        }
    }

    func register(email: String, password: String, inviteCode: String) async -> String? {
        accountBusy = true
        lastError = nil
        defer { accountBusy = false }
        do {
            let api = try makeServerAPI()
            let auth = try await api.register(email: email, password: password, inviteCode: inviteCode)
            persistAccount(auth, serverURL: apiBase(api))
            return nil
        } catch let error as ServerError {
            lastError = error.message
            return error.message
        } catch {
            lastError = error.localizedDescription
            return error.localizedDescription
        }
    }

    private func apiBase(_ api: ServerAPI) -> String {
        let url = account?.serverURL ?? effectiveServerURL
        return (try? ServerAPI.normalizeBaseURL(url, allowsHTTP: serverAllowHTTP(url))) ?? url
    }

    private func persistAccount(_ auth: ServerAuth, serverURL: String) {
        if let credential = auth.clientCredential, !credential.isEmpty {
            store.clientInstallCredential = credential
        }
        let encoder = JSONEncoder()
        if let data = try? encoder.encode(auth.user), let text = String(data: data, encoding: .utf8) {
            store.setAccount(token: auth.token, serverURL: serverURL, userJSON: text)
        }
        account = AccountState(user: auth.user, serverURL: serverURL)
        lastError = nil
        startKeysPoller()
        Task { await restoreSession() }
    }

    func setAppActive(_ active: Bool) {
        appInBackground = !active
        if active, account != nil {
            startKeysPoller()
            Task { await refreshKeys() }
        }
    }

    func logout() async {
        restoreGeneration += 1
        connectionAttempt += 1
        stopKeysPoller()
        accountBusy = true
        defer { accountBusy = false }
        await onLogout?()
        if let api = try? makeServerAPI() {
            try? await api.logout()
        }
        if let current = nodeManager.current, current.source.hasPrefix("claimed") {
            nodeManager.disconnect()
        }
        store.clearAccount()
        account = nil
        claimedKeys = []
        devices = []
        keysError = nil
        notice = "已退出 Server 账号；独立局域网与手填直连不受影响"
    }

    func refreshKeys(userInitiated: Bool = false) async {
        guard account != nil, !keysRefreshing, !restoring else { return }
        keysRefreshing = true
        if userInitiated || claimedKeys.isEmpty { keysLoading = true }
        defer {
            keysRefreshing = false
            keysLoading = false
        }
        do {
            let api = try makeServerAPI()
            let keys = try await api.listKeys()
            guard account != nil, !Task.isCancelled else { return }
            claimedKeys = keys
            keysError = nil
        } catch let error as ServerError {
            keysError = error.message
            if error.status == 401 {
                stopKeysPoller()
                store.clearAccount()
                account = nil
                claimedKeys = []
            }
        } catch {
            keysError = error.localizedDescription
        }
    }

    private func startKeysPoller() {
        guard account != nil, keysPollTask == nil else { return }
        keysPollTask = Task { [weak self] in
            while !Task.isCancelled {
                do {
                    try await Task.sleep(nanoseconds: self?.keysPollIntervalNs ?? 30_000_000_000)
                } catch {
                    return
                }
                guard let self, !Task.isCancelled else { return }
                if self.appInBackground { continue }
                guard self.account != nil else { return }
                await self.refreshKeys()
            }
        }
    }

    private func stopKeysPoller() {
        keysPollTask?.cancel()
        keysPollTask = nil
    }

    /// Cold start / login: reconnect the last LAN or claimed harness.
    func restoreSession() async {
        if restoring || connectingKeyId != nil { return }
        if nodeManager.current != nil {
            if account != nil { await refreshKeys(); await refreshDevices() }
            return
        }
        restoreGeneration += 1
        let gen = restoreGeneration
        restoring = true
        connectingText = lastError == nil ? "正在连接上次的节点…" : connectingText
        startLanScan()
        defer {
            if gen == restoreGeneration {
                restoring = false
                keysLoading = false
                if connectingKeyId == nil, lanPrompt == nil { connectingText = nil }
            }
        }
        let keysTask: Task<[ClaimedKey], Error>? = account == nil ? nil : Task {
            let api = try makeServerAPI()
            return try await api.listKeys()
        }
        if let keysTask {
            if claimedKeys.isEmpty { keysLoading = true }
            Task {
                do {
                    let keys = try await keysTask.value
                    guard gen == restoreGeneration else { return }
                    claimedKeys = keys
                    keysLoading = false
                    keysError = nil
                } catch {
                    // The awaited restore path below reports the same failure.
                }
            }
        }
        let localConnected = await restoreLastLocalConnection(generation: gen)
        guard gen == restoreGeneration else { return }
        guard account != nil else { return }
        if store.lastConnection?.source == "lan", localConnected { return }
        do {
            let keys = try await keysTask?.value ?? []
            guard gen == restoreGeneration else { return }
            claimedKeys = keys
            keysLoading = false
            keysError = nil
            await refreshDevices()
            guard gen == restoreGeneration else { return }
            if nodeManager.current == nil {
                await decideAndAutoConnect(generation: gen)
            }
        } catch let error as ServerError {
            guard gen == restoreGeneration else { return }
            keysLoading = false
            keysError = error.message
            lastError = error.status == 401 ? "登录已过期，请重新登录" : error.message
            if error.status == 401 {
                store.clearAccount()
                account = nil
                claimedKeys = []
            }
        } catch {
            guard gen == restoreGeneration else { return }
            keysLoading = false
            keysError = error.localizedDescription
            lastError = error.localizedDescription
        }
    }

    private func restoreLastLocalConnection(generation: UInt64) async -> Bool {
        guard generation == restoreGeneration, nodeManager.current == nil else { return false }
        let last = store.lastConnection
        if last?.source == "manual" {
            let node = store.manualNodes.first { node in
                if let id = last?.manualId, node.id == id { return true }
                return node.harnessId == last?.harnessId
            }
            if let node {
                connectingText = "正在连接 \(node.name)"
                _ = await connectSavedManual(node)
                return nodeManager.current != nil
            }
            return false
        }
        if last?.source == "claimed" { return false }
        if let binding = lastLanBindingToRestore() {
            if binding.isUsableCredential {
                return await reconnectLanBinding(binding, generation: generation)
            }
            connectingText = "需要重新输入局域网 API Key"
            if let candidate = await waitForLanCandidate(harnessId: binding.harnessId, timeoutMs: 4000,
                                                         generation: generation) {
                await selectLanCandidate(candidate, fromRestore: true)
                return nodeManager.current != nil || lanPrompt != nil
            }
        }
        return false
    }

    private func lastLanBindingToRestore() -> LanBinding? {
        let last = store.lastConnection
        if last?.source == "lan", let id = last?.harnessId, let binding = store.lanBinding(id) {
            return binding
        }
        if last != nil { return nil }
        if let account,
           let lastDev = store.lastDevice(serverURL: account.serverURL, userId: account.user.id),
           let binding = store.lanBinding(lastDev) {
            return binding
        }
        guard account == nil else { return nil }
        let usable = store.allLanBindings().filter(\.isUsableCredential)
        return usable.count == 1 ? usable[0] : nil
    }

    private func decideAndAutoConnect(generation: UInt64) async {
        guard generation == restoreGeneration else { return }
        guard nodeManager.current == nil else { return }
        guard let account else { return }
        let last = store.lastDevice(serverURL: account.serverURL, userId: account.user.id)
        switch AccountDeviceSelector.decide(keys: claimedKeys, lastDeviceId: last) {
        case .connect(let key):
            connectingText = "正在连接 \(key.displayName)"
            await connectClaimedNode(key, waitForLan: true)
        case .historyMissing(let harnessId):
            if await reconnectRememberedHarness(harnessId, generation: generation) { return }
            let tail = harnessId.count > 6 ? String(harnessId.suffix(6)) : harnessId
            lastError = "上次连接的设备已不在当前账号的授权设备中，请重新选择设备或前往鉴权。"
            connectingText = nil
            notice = "上次设备 · \(tail)"
        case .zeroDevices:
            connectingText = nil
        case .multipleDevices:
            connectingText = nil
        }
    }

    /// Last harness may have been LAN / 手填 rather than a claimed key.
    private func reconnectRememberedHarness(_ harnessId: String, generation: UInt64) async -> Bool {
        if let binding = store.lanBinding(harnessId), binding.isUsableCredential {
            return await reconnectLanBinding(binding, generation: generation)
        }
        if let node = store.manualNodes.first(where: { $0.harnessId == harnessId }) {
            connectingText = "正在连接 \(node.name)"
            _ = await connectSavedManual(node)
            return nodeManager.current?.harnessId == harnessId
        }
        return false
    }

    /// Prefer the saved LAN origin (and extra routes) so reconnect does not wait on Bonjour.
    private func reconnectLanBinding(_ binding: LanBinding, generation: UInt64) async -> Bool {
        guard generation == restoreGeneration else { return false }
        guard binding.isUsableCredential else { return false }
        let token = binding.token ?? ""
        let label = binding.name.isEmpty ? "局域网节点" : binding.name
        connectingText = "正在连接 \(label)"
        for origin in binding.reconnectOrigins {
            guard generation == restoreGeneration else { return false }
            if await trySilentLanOrigin(origin, binding: binding, token: token, generation: generation) {
                return true
            }
        }
        if let candidate = await waitForLanCandidate(harnessId: binding.harnessId, timeoutMs: 4000,
                                                     generation: generation) {
            await selectLanCandidate(candidate, fromRestore: true)
            return nodeManager.current?.harnessId == binding.harnessId
        }
        if generation == restoreGeneration {
            lastError = "无法连上上次的局域网节点，请确认与电脑在同一 Wi-Fi"
        }
        return false
    }

    private func trySilentLanOrigin(_ origin: String, binding: LanBinding, token: String,
                                    generation: UInt64) async -> Bool {
        do {
            let pin: String?
            if origin.hasPrefix("http://") {
                pin = nil
            } else {
                let result = await TlsProbe.probeResult(origin: origin, timeout: 3)
                guard let info = result.info else { return false }
                if info.systemTrusted {
                    pin = nil
                } else if let saved = binding.certPEM, saved == info.pem {
                    pin = info.pem
                } else if let stored = store.trustedCert(origin: origin), stored == info.pem {
                    pin = info.pem
                } else {
                    return false
                }
            }
            let meta = try await verifyNode(origin: origin, token: token, pinnedPEM: pin,
                                            expectedHarnessId: binding.harnessId)
            guard generation == restoreGeneration else { return false }
            var updated = binding
            if let parts = Self.lanOriginParts(origin) {
                updated.host = parts.host
                updated.port = parts.port
                updated.scheme = parts.scheme
                updated.addRoute(NodeRoute(scheme: parts.scheme, host: parts.host, port: parts.port))
            }
            store.saveLanBinding(updated)
            nodeManager.switchTo(harnessId: meta.harnessId,
                                 label: updated.name.isEmpty ? "局域网节点" : updated.name,
                                 origin: origin, token: token, source: "lan", meta: meta,
                                 trustedCertPEM: pin, bindingHarnessId: binding.harnessId)
            rememberLastDevice(meta.harnessId, source: "lan")
            lastError = nil
            return true
        } catch let error as XgrassError where error.status == 401 {
            if var current = store.lanBinding(binding.harnessId), current.token == token || (token.isEmpty && (current.token ?? "").isEmpty) {
                current.needsReentry = true
                current.credentialVersion += 1
                store.saveLanBinding(current)
            }
            return false
        } catch {
            return false
        }
    }

    nonisolated static func lanOriginParts(_ origin: String) -> (scheme: String, host: String, port: Int)? {
        guard let components = URLComponents(string: origin),
              let scheme = components.scheme?.lowercased(),
              let host = components.host, !host.isEmpty else { return nil }
        let port = components.port ?? (scheme == "https" ? 443 : 80)
        return (scheme, host, port)
    }

    func claimKey(_ apiKey: String) async -> String? {
        guard !claiming else { return nil }
        claiming = true
        defer { claiming = false }
        do {
            let api = try makeServerAPI()
            _ = try await api.claimKey(apiKey)
            await restoreSession()
            return nil
        } catch let error as ServerError {
            keysError = error.message
            return error.message
        } catch {
            keysError = error.localizedDescription
            return error.localizedDescription
        }
    }

    func lanBinding(_ harnessId: String) -> LanBinding? { store.lanBinding(harnessId) }

    func removeDevice(_ device: DeviceInfo) async {
        guard account != nil, let api = try? makeServerAPI() else { return }
        do {
            try await api.deleteDevice(id: device.id)
            devices.removeAll { $0.id == device.id }
        } catch let error as ServerError {
            lastError = error.message
        } catch {
            lastError = error.localizedDescription
        }
    }

    func refreshDevices() async {
        guard account != nil else { return }
        do {
            let api = try makeServerAPI()
            devices = try await api.listDevices()
        } catch {
            // Device list is auxiliary; keep existing rows on transient failure.
        }
    }

    // MARK: manual direct

    func connectManual(name: String, origin rawOrigin: String, token rawToken: String,
                       remember: Bool, editingId: String? = nil) async -> String? {
        restoreGeneration += 1
        connectionAttempt += 1
        restoring = false
        let token = rawToken.trimmingCharacters(in: .whitespacesAndNewlines)
        connectingText = "正在校验节点地址…"
        lastError = nil
        defer { connectingText = nil }
        do {
            let normalized = try HarnessAPI.normalizeOrigin(rawOrigin, allowLoopbackHTTP: AppConfig.isDebug)
            let pin = try await trustedPinnedCert(origin: normalized.full)
            connectingText = "正在验证节点身份…"
            let api = try HarnessAPI(origin: normalized.full, token: token, pinnedCertPEM: pin,
                                     allowsLoopbackHTTP: AppConfig.isDebug && normalized.baseOrigin.hasPrefix("http://"))
            let meta = try await api.fetchMeta(phase: .auth)
            let label = name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                ? (URL(string: normalized.baseOrigin)?.host ?? "手填节点") : name.trimmingCharacters(in: .whitespacesAndNewlines)
            guard let session = nodeManager.switchTo(harnessId: meta.harnessId, label: label,
                                                     origin: normalized.full, token: token, source: "manual",
                                                     meta: meta, trustedCertPEM: pin) else {
                return "无法建立节点连接"
            }
            _ = session
            if remember {
                var nodes = store.manualNodes
                let savedId: String
                if let editingId, let index = nodes.firstIndex(where: { $0.id == editingId }) {
                    savedId = editingId
                    nodes[index] = ManualNode(id: editingId, name: label, origin: normalized.full, token: token, harnessId: meta.harnessId)
                } else {
                    savedId = UUID().uuidString
                    nodes.append(ManualNode(id: savedId, name: label, origin: normalized.full, token: token, harnessId: meta.harnessId))
                }
                store.manualNodes = nodes
                manualNodes = nodes
                rememberLastDevice(meta.harnessId, source: "manual", manualId: savedId)
            }
            lastError = nil
            return nil
        } catch let error as XgrassError {
            let message = error.message.isEmpty ? "连接失败" : error.message
            lastError = message
            return message
        } catch {
            lastError = error.localizedDescription
            return error.localizedDescription
        }
    }

    func connectSavedManual(_ node: ManualNode) async -> String? {
        connectingText = "正在校验节点证书…"
        defer { connectingText = nil }
        do {
            let normalized = try HarnessAPI.normalizeOrigin(node.origin, allowLoopbackHTTP: AppConfig.isDebug)
            if normalized.full.hasPrefix("https://") {
                guard let info = await TlsProbe.probe(origin: normalized.full) else {
                    throw XgrassError.node("无法获取节点 TLS 证书", code: "tls_certificate", certificate: true)
                }
                if let stored = store.trustedCert(origin: normalized.full), !stored.isEmpty, stored != info.pem {
                    let message = "节点证书已变化。请编辑该节点并重新输入 API Key 后再连接。"
                    lastError = message
                    return message
                }
            }
            return await connectManual(name: node.name, origin: node.origin, token: node.token,
                                       remember: true, editingId: node.id)
        } catch let error as XgrassError {
            lastError = error.message
            return error.message
        } catch {
            lastError = error.localizedDescription
            return error.localizedDescription
        }
    }

    func forgetManualNode(_ node: ManualNode) {
        let nodes = store.manualNodes.filter { $0.id != node.id }
        store.manualNodes = nodes
        manualNodes = nodes
        if store.lastConnection?.source == "manual",
           store.lastConnection?.manualId == node.id || store.lastConnection?.harnessId == node.harnessId {
            store.lastConnection = nil
        }
        if let current = nodeManager.current, current.source == "manual",
           current.harnessId == node.harnessId,
           current.origin == node.origin {
            nodeManager.disconnect()
        }
    }

    /// Probe TLS and return the PEM to pin, prompting explicit trust for
    /// private/self-signed certificates. Returns nil for system-trusted HTTPS
    /// or debug loopback HTTP.
    private func trustedPinnedCert(origin: String, knownTrustedPEM: String? = nil) async throws -> String? {
        guard origin.hasPrefix("https://") else { return nil }
        connectingText = "正在校验节点 TLS 证书…"
        let result = await TlsProbe.probeResult(origin: origin)
        guard let info = result.info else {
            throw XgrassError.node("无法获取节点 TLS 证书，请确认与节点在同一 Wi-Fi",
                                   code: "tls_probe_failed", network: true, phase: .tls)
        }
        if info.systemTrusted {
            return nil
        }
        if let stored = store.trustedCert(origin: origin), stored == info.pem { return info.pem }
        if let knownTrustedPEM, knownTrustedPEM == info.pem { return info.pem }
        let trusted = await requestCertTrust(origin: origin, info: info)
        guard trusted else {
            throw XgrassError.node("已取消信任节点证书", code: "certificate_cancelled")
        }
        store.setTrustedCert(origin: origin, pem: info.pem)
        return info.pem
    }

    private func requestCertTrust(origin: String, info: TlsProbeInfo) async -> Bool {
        lastError = nil
        connectingText = nil
        return await withCheckedContinuation { continuation in
            certContinuation = continuation
            certPrompt = CertTrustPrompt(origin: origin, info: info)
        }
    }

    func resolveCertPrompt(trust: Bool) {
        certPrompt = nil
        let continuation = certContinuation
        certContinuation = nil
        continuation?.resume(returning: trust)
    }

    // MARK: claimed nodes + relay

    nonisolated static func trustedRelayOrigin(_ raw: String?) -> String? {
        guard let raw else { return nil }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let components = URLComponents(string: trimmed),
              components.scheme?.lowercased() == "https",
              components.host?.lowercased() == AppConfig.nodeDomainSuffix,
              components.port == nil || components.port == 443,
              components.user == nil, components.password == nil,
              components.query == nil, components.fragment == nil else { return nil }
        let path = components.path
        guard path.hasPrefix("/n/") else { return nil }
        let label = String(path.dropFirst(3))
        guard !label.isEmpty, !label.contains("/"), label.allSatisfy({ $0.isASCII && ($0.isLowercase || $0.isNumber || $0 == "-") }) else { return nil }
        return "https://\(AppConfig.nodeDomainSuffix)/n/\(label)"
    }

    func connectClaimedNode(_ key: ClaimedKey, forceRelay: Bool = false, waitForLan: Bool = false) async {
        guard account != nil else { return }
        if !waitForLan {
            restoreGeneration += 1
            restoring = false
        }
        connectionAttempt += 1
        let attempt = connectionAttempt
        connectingKeyId = key.id
        defer {
            if attempt == connectionAttempt {
                connectingKeyId = nil
                connectingText = nil
            }
        }
        guard let serverAPI = try? makeServerAPI() else {
            lastError = "尚未登录 Server 账号"
            return
        }
        await refreshKeys()
        if !forceRelay {
            connectingText = "正在发现局域网节点…"
            _ = await waitForLanCandidate(harnessId: key.harnessId)
            guard attempt == connectionAttempt else { return }
        }
        let liveKey = claimedKeys.first(where: { $0.id == key.id }) ?? key
        let relayAPI = liveKey.relayStatus == "ready" ? Self.trustedRelayOrigin(liveKey.relayEndpoint) : nil
        let lanCandidate = !forceRelay ? lanCandidates.first { $0.harnessId == liveKey.harnessId && !lanConflicts.contains($0.harnessId) } : nil
        var lanFallbackError: String?
        if let candidate = lanCandidate {
            connectingText = "正在连接局域网节点…"
            do {
                let pin = try await existingLanPinOrThrow(origin: candidate.origin)
                let meta = try await verifyNode(origin: candidate.origin, token: liveKey.token, pinnedPEM: pin,
                                                expectedHarnessId: liveKey.harnessId)
                guard attempt == connectionAttempt else { return }
                nodeManager.switchTo(harnessId: meta.harnessId, label: liveKey.displayName, origin: candidate.origin,
                                     token: liveKey.token, source: "claimed", meta: meta, trustedCertPEM: pin,
                                     bindingHarnessId: liveKey.harnessId)
                rememberLastDevice(meta.harnessId, source: "claimed")
                lastError = nil
                return
            } catch let error as XgrassError {
                if !isFallbackEligible(error) {
                    lastError = error.message
                    return
                }
                lanFallbackError = error.message
            } catch {
                lanFallbackError = error.localizedDescription
            }
        }
        guard let relayOrigin = relayAPI else {
            lastError = lanFallbackError ?? "无可用地址：局域网未发现该节点，中继未启用"
            return
        }
        connectingText = "正在通过中继连接…"
        guard let info = await TlsProbe.probe(origin: relayOrigin), info.systemTrusted else {
            lastError = "中继地址证书不受系统信任，已停止连接"
            return
        }
        let relayAccess = RelayAccess(api: serverAPI, harnessId: liveKey.harnessId, keyId: liveKey.id)
        do {
            let origin = relayOrigin
            // FetchMeta with relay ticket attached via HarnessAPI.
            let api = try HarnessAPI(origin: origin, token: liveKey.token, pinnedCertPEM: nil, relayAccess: relayAccess)
            let meta = try await api.fetchMeta(phase: .auth)
            guard meta.harnessId == liveKey.harnessId else {
                relayAccess.disconnect()
                throw XgrassError.node("节点身份不匹配：期望 \(liveKey.harnessId)，实际 \(meta.harnessId)", code: "identity_mismatch")
            }
            guard attempt == connectionAttempt else {
                relayAccess.disconnect()
                return
            }
            nodeManager.switchTo(harnessId: meta.harnessId, label: liveKey.displayName, origin: origin,
                                 token: liveKey.token, source: "claimed-relay", meta: meta, trustedCertPEM: nil,
                                 relayAccess: relayAccess, relayKeyId: liveKey.id, bindingHarnessId: liveKey.harnessId)
            rememberLastDevice(meta.harnessId, source: "claimed")
            lastError = nil
        } catch let error as XgrassError {
            relayAccess.disconnect()
            lastError = error.message
        } catch let error as ServerError {
            relayAccess.disconnect()
            lastError = error.message
        } catch {
            relayAccess.disconnect()
            lastError = error.localizedDescription
        }
    }

    private func verifyNode(origin: String, token: String, pinnedPEM: String?, expectedHarnessId: String) async throws -> NodeMeta {
        let api = try HarnessAPI(origin: origin, token: token, pinnedCertPEM: pinnedPEM,
                                 allowsLoopbackHTTP: AppConfig.isDebug && origin.hasPrefix("http://"))
        let meta = try await api.fetchMeta(phase: .auth)
        guard meta.harnessId == expectedHarnessId else {
            throw XgrassError.node("节点身份不匹配：期望 \(expectedHarnessId)，实际 \(meta.harnessId)", code: "identity_mismatch")
        }
        return meta
    }

    /// Probe TLS for account LAN connect without prompting. Untrusted certs fall through to relay.
    private func existingLanPinOrThrow(origin: String) async throws -> String? {
        guard origin.hasPrefix("https://") else { return nil }
        connectingText = "正在校验节点 TLS 证书…"
        let result = await TlsProbe.probeResult(origin: origin)
        guard let info = result.info else {
            throw XgrassError.node("无法获取节点 TLS 证书，请确认与节点在同一 Wi-Fi",
                                   code: "tls_probe_failed", network: true, phase: .tls)
        }
        if info.systemTrusted { return nil }
        if let stored = store.trustedCert(origin: origin), stored == info.pem { return info.pem }
        throw XgrassError.node("节点 TLS 证书不受信任", code: "tls_certificate", certificate: true, phase: .tls)
    }

    private func isFallbackEligible(_ error: XgrassError) -> Bool {
        if error.aborted || error.stale { return false }
        if error.status == 401 { return false }
        let terminal: Set<String> = ["protocol_mismatch", "invalid_meta", "identity_mismatch", "certificate_cancelled", "insecure_origin", "invalid_origin"]
        if terminal.contains(error.code) { return false }
        if error.status == 403 { return error.code == "forbidden_origin" }
        if error.status != nil { return false }
        if error.certificate || error.code == "tls_certificate" { return true }
        return error.network || error.phase == .tls || error.phase == .auth
    }

    // MARK: LAN

    func startLanScan() {
        bonjour.refresh()
    }

    func stopLanScan() {
        bonjour.stop()
        lanCandidates = []
        lanConflicts = []
        lanScanning = false
        lanNotice = nil
    }

    func refreshLanScan() {
        if bonjour.scanning == false && lanCandidates.isEmpty {
            bonjour.start()
        } else {
            bonjour.refresh()
        }
    }

    func selectLanCandidate(_ candidate: LanCandidate, didPromptTrust: Bool = false,
                            fromRestore: Bool = false) async {
        if !didPromptTrust && !fromRestore {
            restoreGeneration += 1
            connectionAttempt += 1
            restoring = false
        }
        guard !lanConflicts.contains(candidate.harnessId) else {
            lastError = "身份异常：同一 harness_id 出现在多个不同主机，已禁止连接"
            return
        }
        lastError = nil
        connectingText = "正在校验局域网节点…"
        defer { connectingText = nil }
        do {
            guard let info = await TlsProbe.probe(origin: candidate.origin) else {
                throw XgrassError.node("无法获取节点 TLS 证书，请确认与节点在同一 Wi-Fi",
                                       code: "tls_probe_failed", network: true, phase: .tls)
            }
            let binding = store.lanBinding(candidate.harnessId)
            var pin: String? = info.systemTrusted ? nil : info.pem
            if !info.systemTrusted {
                if let binding, binding.certPEM == info.pem {
                    pin = info.pem
                } else if let stored = store.trustedCert(origin: candidate.origin), stored == info.pem {
                    pin = info.pem
                } else {
                    let trusted = await requestCertTrust(origin: candidate.origin, info: info)
                    guard trusted else {
                        throw XgrassError.node("已取消信任节点证书", code: "certificate_cancelled")
                    }
                    store.setTrustedCert(origin: candidate.origin, pem: info.pem)
                    pin = info.pem
                }
            }
            if let binding, let token = binding.token, !token.isEmpty,
               binding.shouldReuseKey(on: candidate.host, certPEM: info.pem, trustedThisSession: didPromptTrust) {
                connectingText = "正在验证已记住的设备…"
                do {
                    let meta = try await verifyNode(origin: candidate.origin, token: token, pinnedPEM: pin,
                                                    expectedHarnessId: candidate.harnessId)
                    var updated = binding
                    updated.name = updated.name.isEmpty ? candidate.name : updated.name
                    updated.host = candidate.host
                    updated.port = candidate.port
                    updated.originHostUpdate(scheme: "https")
                    updated.certPEM = info.pem
                    updated.certHost = candidate.host
                    updated.host = candidate.host
                    updated.port = candidate.port
                    if !updated.routes.contains(where: { $0.host == candidate.host && $0.port == candidate.port }) {
                        updated.routes.append(NodeRoute(host: candidate.host, port: candidate.port))
                    }
                    store.saveLanBinding(updated)
                    nodeManager.switchTo(harnessId: meta.harnessId, label: updated.name, origin: candidate.origin,
                                         token: token, source: "lan", meta: meta, trustedCertPEM: pin,
                                         bindingHarnessId: candidate.harnessId)
                    rememberLastDevice(meta.harnessId, source: "lan")
                    return
                } catch let error as XgrassError where error.status == 401 {
                    var invalid = binding
                    invalid.needsReentry = true
                    invalid.credentialVersion += 1
                    store.saveLanBinding(invalid)
                    // Stale saved key: still probe 免密 in case the node no longer requires one.
                }
            }
            connectingText = "正在连接局域网节点…"
            do {
                let meta = try await verifyNode(origin: candidate.origin, token: "", pinnedPEM: pin,
                                                expectedHarnessId: candidate.harnessId)
                var openBinding = store.lanBinding(candidate.harnessId) ?? LanBinding(
                    harnessId: candidate.harnessId, name: candidate.name, host: candidate.host,
                    port: candidate.port, scheme: "https")
                if openBinding.name.isEmpty { openBinding.name = candidate.name }
                openBinding.host = candidate.host
                openBinding.port = candidate.port
                openBinding.scheme = "https"
                openBinding.certPEM = info.pem
                openBinding.certHost = candidate.host
                if openBinding.token != nil || openBinding.needsReentry {
                    openBinding.credentialVersion += 1
                }
                openBinding.token = nil
                openBinding.needsReentry = false
                store.saveLanBinding(openBinding)
                nodeManager.switchTo(harnessId: meta.harnessId, label: openBinding.name, origin: candidate.origin,
                                     token: "", source: "lan", meta: meta, trustedCertPEM: pin,
                                     bindingHarnessId: candidate.harnessId)
                rememberLastDevice(meta.harnessId, source: "lan")
                return
            } catch let error as XgrassError where error.status == 401 {
                let existing = store.lanBinding(candidate.harnessId)?.needsReentry == true
                    || !(binding?.token ?? "").isEmpty
                lanPrompt = LanKeyPrompt(candidate: candidate, certPEM: info.pem, systemTrusted: info.systemTrusted,
                                         existing: existing,
                                         error: existing ? "该节点已启用密钥，请输入 API Key" : nil)
            }
        } catch let error as XgrassError {
            if error.code == "certificate_cancelled" { return }
            if !didPromptTrust, error.certificate,
               let pem = error.certificatePEM, let info = TLSMaterial.info(fromPEM: pem, host: candidate.host) {
                let trusted = await requestCertTrust(origin: candidate.origin, info: info)
                if trusted {
                    store.setTrustedCert(origin: candidate.origin, pem: pem)
                    await selectLanCandidate(candidate, didPromptTrust: true, fromRestore: fromRestore)
                    return
                }
                return
            }
            lastError = error.message
        } catch {
            lastError = error.localizedDescription
        }
    }

    func submitLanKey(candidate: LanCandidate, certPEM: String, systemTrusted: Bool = false, rawKey: String, remember: Bool) async {
        let key = rawKey.trimmingCharacters(in: .whitespacesAndNewlines)
        guard var prompt = lanPrompt, prompt.candidate.id == candidate.id else { return }
        prompt.busy = true
        prompt.error = nil
        lanPrompt = prompt
        connectingText = "正在验证 API Key…"
        defer { connectingText = nil }
        do {
            let meta = try await verifyNode(origin: candidate.origin, token: key, pinnedPEM: systemTrusted ? nil : certPEM,
                                            expectedHarnessId: candidate.harnessId)
            var binding = store.lanBinding(candidate.harnessId) ?? LanBinding(
                harnessId: candidate.harnessId, name: candidate.name, host: candidate.host,
                port: candidate.port, scheme: "https")
            if binding.name.isEmpty { binding.name = candidate.name }
            binding.host = candidate.host
            binding.port = candidate.port
            binding.scheme = "https"
            binding.certPEM = certPEM
            binding.certHost = candidate.host
            binding.token = key.isEmpty ? nil : key
            binding.needsReentry = false
            binding.credentialVersion += 1
            if !binding.routes.contains(where: { $0.host == candidate.host && $0.port == candidate.port }) {
                binding.routes.append(NodeRoute(host: candidate.host, port: candidate.port))
            }
            if remember { store.saveLanBinding(binding) }
            lanPrompt = nil
            nodeManager.switchTo(harnessId: meta.harnessId, label: binding.name, origin: candidate.origin,
                                 token: key, source: "lan", meta: meta,
                                 trustedCertPEM: systemTrusted ? nil : certPEM,
                                 bindingHarnessId: candidate.harnessId)
            if remember { rememberLastDevice(meta.harnessId, source: "lan") }
        } catch let error as XgrassError {
            if error.status == 401 {
                if var binding = store.lanBinding(candidate.harnessId) {
                    binding.needsReentry = true
                    store.saveLanBinding(binding)
                }
                if var prompt = lanPrompt {
                    prompt.busy = false
                    prompt.error = key.isEmpty
                        ? "该节点已启用密钥，请输入 API Key"
                        : "节点拒绝该 API Key（401）"
                    lanPrompt = prompt
                }
            } else {
                if var prompt = lanPrompt {
                    prompt.busy = false
                    prompt.error = error.message
                    lanPrompt = prompt
                }
            }
        } catch {
            if var prompt = lanPrompt {
                prompt.busy = false
                prompt.error = error.localizedDescription
                lanPrompt = prompt
            }
        }
    }

    func dismissLanPrompt() { lanPrompt = nil }

    func forgetLanBinding(_ harnessId: String) {
        let binding = store.lanBinding(harnessId)
        store.forgetLanBinding(harnessId)
        store.setTrustedCert(origin: binding?.origin ?? "", pem: nil)
        if let current = nodeManager.current, current.source == "lan",
           current.bindingHarnessId == harnessId || current.harnessId == harnessId {
            nodeManager.disconnect()
        }
        ensureNoAutoConnectToForgotten()
    }

    private func ensureNoAutoConnectToForgotten() {
        restoreGeneration += 1
        connectionAttempt += 1
    }

    private func rememberLastDevice(_ harnessId: String, source: String, manualId: String? = nil) {
        let id = harnessId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !id.isEmpty else { return }
        store.lastConnection = LastConnection(source: source, harnessId: id, manualId: manualId)
        guard let account else { return }
        store.setLastDevice(serverURL: account.serverURL, userId: account.user.id, harnessId: id)
    }

    private func waitForLanCandidate(harnessId: String, timeoutMs: Int = 2600,
                                     generation: UInt64? = nil) async -> LanCandidate? {
        startLanScan()
        let deadline = Date().addingTimeInterval(Double(timeoutMs) / 1000.0)
        while Date() < deadline {
            if let generation, generation != restoreGeneration { return nil }
            if let match = lanCandidates.first(where: {
                $0.harnessId == harnessId && !lanConflicts.contains($0.harnessId)
            }) {
                return match
            }
            if lanConflicts.contains(harnessId) { return nil }
            try? await Task.sleep(nanoseconds: 150_000_000)
        }
        if let generation, generation != restoreGeneration { return nil }
        return lanCandidates.first { $0.harnessId == harnessId && !lanConflicts.contains($0.harnessId) }
    }

    // MARK: session auth handling

    func handleNodeAuthFailure(_ session: NodeSession, status: Int) {
        guard nodeManager.isCurrent(session.generation) else { return }
        if status == 403 {
            notice = "权限不足（403）；已保留连接与保存的 Key"
            return
        }
        if status != 401 { return }
        if session.source == "lan", var binding = store.lanBinding(session.harnessId) {
            binding.needsReentry = true
            binding.credentialVersion += 1
            store.saveLanBinding(binding)
            nodeManager.disconnect()
            if let candidate = lanCandidates.first(where: { $0.harnessId == binding.harnessId && $0.host == binding.host && $0.port == binding.port }) {
                Task { await selectLanCandidate(candidate) }
            } else {
                notice = "节点拒绝已保存的 API Key（401），请重新选择设备并输入 Key"
            }
            return
        }
        nodeManager.disconnect()
        notice = "节点鉴权失效（401），已断开；保存的 Key 未删除"
    }
}

private extension LanBinding {
    mutating func originHostUpdate(scheme: String) {
        self.scheme = scheme
    }
}

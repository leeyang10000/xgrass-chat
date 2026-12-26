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

    var onLogout: (() async -> Void)?

    init(store: SecureStore, nodeManager: NodeSessionManager, previewRepository: PreviewRepository) {
        self.store = store
        self.nodeManager = nodeManager
        self.previewRepository = previewRepository
        self.debugServerOverride = AppConfig.isDebug ? (store.getPref("debug_server_override", default: "") ) : ""
        self.manualNodes = store.manualNodes
        loadAccount()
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
    }

    func logout() async {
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

    func refreshKeys() async {
        guard account != nil, !keysLoading else { return }
        keysLoading = true
        keysError = nil
        defer { keysLoading = false }
        do {
            let api = try makeServerAPI()
            claimedKeys = try await api.listKeys()
        } catch let error as ServerError {
            keysError = error.message
            if error.status == 401 {
                store.clearAccount()
                account = nil
                claimedKeys = []
            }
        } catch {
            keysError = error.localizedDescription
        }
    }

    func claimKey(_ apiKey: String) async -> String? {
        guard !claiming else { return nil }
        claiming = true
        defer { claiming = false }
        do {
            let api = try makeServerAPI()
            _ = try await api.claimKey(apiKey)
            await refreshKeys()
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
        let token = rawToken.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !token.isEmpty else { return "请输入节点 API Key" }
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
                if let editingId, let index = nodes.firstIndex(where: { $0.id == editingId }) {
                    nodes[index] = ManualNode(id: editingId, name: label, origin: normalized.full, token: token, harnessId: meta.harnessId)
                } else {
                    nodes.append(ManualNode(id: UUID().uuidString, name: label, origin: normalized.full, token: token, harnessId: meta.harnessId))
                }
                store.manualNodes = nodes
                manualNodes = nodes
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
              components.host?.lowercased() == "chat-nodes.example.com",
              components.port == nil || components.port == 443,
              components.user == nil, components.password == nil,
              components.query == nil, components.fragment == nil else { return nil }
        let path = components.path
        guard path.hasPrefix("/n/") else { return nil }
        let label = String(path.dropFirst(3))
        guard !label.isEmpty, !label.contains("/"), label.allSatisfy({ $0.isASCII && ($0.isLowercase || $0.isNumber || $0 == "-") }) else { return nil }
        return "https://chat-nodes.example.com/n/\(label)"
    }

    func connectClaimedNode(_ key: ClaimedKey, forceRelay: Bool = false) async {
        guard account != nil, connectingKeyId == nil else { return }
        connectingKeyId = key.id
        lastError = nil
        defer { connectingKeyId = nil; connectingText = nil }
        guard let serverAPI = try? makeServerAPI() else {
            lastError = "尚未登录 Server 账号"
            return
        }
        let relayAPI = key.relayStatus == "ready" ? Self.trustedRelayOrigin(key.relayEndpoint) : nil
        let lanCandidate = !forceRelay ? lanCandidates.first { $0.harnessId == key.harnessId && !lanConflicts.contains($0.harnessId) } : nil
        if let candidate = lanCandidate {
            connectingText = "正在连接局域网节点…"
            do {
                let pin = try await trustedPinnedCert(origin: candidate.origin)
                let meta = try await verifyNode(origin: candidate.origin, token: key.token, pinnedPEM: pin,
                                                expectedHarnessId: key.harnessId)
                nodeManager.switchTo(harnessId: meta.harnessId, label: key.displayName, origin: candidate.origin,
                                     token: key.token, source: "claimed", meta: meta, trustedCertPEM: pin,
                                     bindingHarnessId: key.harnessId)
                return
            } catch let error as XgrassError {
                // Only network/unreachable failures may fall back to relay.
                // Certificate, identity, protocol and auth failures stop here.
                if !isFallbackEligible(error) {
                    lastError = error.message
                    return
                }
            } catch {
                // fall through to relay on network ambiguity
            }
        }
        guard let relayOrigin = relayAPI else {
            lastError = "无可用地址：局域网未发现该节点，中继未启用"
            return
        }
        connectingText = "正在通过中继连接…"
        guard let info = await TlsProbe.probe(origin: relayOrigin), info.systemTrusted else {
            lastError = "中继地址证书不受系统信任，已停止连接"
            return
        }
        let relayAccess = RelayAccess(api: serverAPI, harnessId: key.harnessId, keyId: key.id)
        do {
            let origin = relayOrigin
            // FetchMeta with relay ticket attached via HarnessAPI.
            let api = try HarnessAPI(origin: origin, token: key.token, pinnedCertPEM: nil, relayAccess: relayAccess)
            let meta = try await api.fetchMeta(phase: .auth)
            guard meta.harnessId == key.harnessId else {
                relayAccess.disconnect()
                throw XgrassError.node("节点身份不匹配：期望 \(key.harnessId)，实际 \(meta.harnessId)", code: "identity_mismatch")
            }
            nodeManager.switchTo(harnessId: meta.harnessId, label: key.displayName, origin: origin,
                                 token: key.token, source: "claimed-relay", meta: meta, trustedCertPEM: nil,
                                 relayAccess: relayAccess, relayKeyId: key.id, bindingHarnessId: key.harnessId)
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

    private func isFallbackEligible(_ error: XgrassError) -> Bool {
        if error.status != nil { return false }
        if error.certificate { return false }
        let terminal: Set<String> = ["protocol_mismatch", "invalid_meta", "identity_mismatch", "certificate_cancelled", "insecure_origin", "invalid_origin"]
        if terminal.contains(error.code) { return false }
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

    func selectLanCandidate(_ candidate: LanCandidate, didPromptTrust: Bool = false) async {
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
            if let binding, let token = binding.token, !binding.needsReentry,
               binding.port == candidate.port,
               binding.canReuseKeyOn(host: candidate.host, certPEM: info.pem) {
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
                    return
                } catch let error as XgrassError where error.status == 401 {
                    var invalid = binding
                    invalid.needsReentry = true
                    invalid.token = nil
                    invalid.credentialVersion += 1
                    store.saveLanBinding(invalid)
                    lanPrompt = LanKeyPrompt(candidate: candidate, certPEM: info.pem, systemTrusted: info.systemTrusted, existing: true,
                                             error: "节点拒绝已保存的 Key（401），请重新输入")
                    return
                }
            }
            lanPrompt = LanKeyPrompt(candidate: candidate, certPEM: info.pem, systemTrusted: info.systemTrusted,
                                     existing: binding?.needsReentry == true,
                                     error: binding?.needsReentry == true ? "需要重新输入 API Key" : nil)
        } catch let error as XgrassError {
            if error.code == "certificate_cancelled" { return }
            if !didPromptTrust, error.certificate,
               let pem = error.certificatePEM, let info = TLSMaterial.info(fromPEM: pem, host: candidate.host) {
                let trusted = await requestCertTrust(origin: candidate.origin, info: info)
                if trusted {
                    store.setTrustedCert(origin: candidate.origin, pem: pem)
                    await selectLanCandidate(candidate, didPromptTrust: true)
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
        guard !key.isEmpty else {
            lanPrompt?.error = "请输入节点 API Key"
            return
        }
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
            binding.token = key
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
        } catch let error as XgrassError {
            if error.status == 401 {
                if var binding = store.lanBinding(candidate.harnessId) {
                    binding.needsReentry = true
                    binding.token = nil
                    store.saveLanBinding(binding)
                }
                if var prompt = lanPrompt {
                    prompt.busy = false
                    prompt.error = "节点拒绝该 API Key（401）"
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

    private func ensureNoAutoConnectToForgotten() {}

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
            binding.token = nil
            binding.credentialVersion += 1
            store.saveLanBinding(binding)
            nodeManager.disconnect()
            if let candidate = lanCandidates.first(where: { $0.harnessId == binding.harnessId && $0.host == binding.host && $0.port == binding.port }) {
                lanPrompt = LanKeyPrompt(candidate: candidate, certPEM: binding.certPEM ?? "", existing: true,
                                         error: "节点拒绝已保存的 Key（401），请重新输入")
            } else {
                notice = "节点拒绝已保存的 API Key（401），请重新选择设备并输入 Key"
                nodeManager.disconnect()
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

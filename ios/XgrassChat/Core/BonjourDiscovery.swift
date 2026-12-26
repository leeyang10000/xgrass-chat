import Foundation
import Network

/// Bonjour browse/resolve for `_xgrass-harness._tcp` with 5s loss grace,
/// conflict detection, network-change invalidation and explicit permission
/// hints. Discovery never sends any API key and never auto-connects.
@MainActor
final class BonjourDiscovery: NSObject, ObservableObject {
    @Published private(set) var candidates: [LanCandidate] = []
    @Published private(set) var conflictIds: Set<String> = []
    @Published private(set) var scanning = false
    @Published private(set) var everResolved = false
    @Published private(set) var notice: String? = nil
    @Published private(set) var resolveFailureCount = 0

    var onCandidatesChanged: (([LanCandidate], Set<String>) -> Void)?

    private var browser: NetServiceBrowser?
    private var services: [String: NetService] = [:]
    private var resolvedByService: [String: String] = [:]
    private var candidateByService: [String: LanCandidate] = [:]
    private var removalTasks: [String: Task<Void, Never>] = [:]
    private var pendingResolve: [String: Task<Void, Never>] = [:]
    private var generation = 0
    private var noticeTask: Task<Void, Never>?
    private var pathMonitor: NWPathMonitor?
    private var lastPathSignature = ""
    private var running = false

    func start() {
        guard !running else { return }
        running = true
        everResolved = false
        beginBrowse(reason: "start")
        startPathMonitor()
    }

    func stop() {
        running = false
        generation += 1
        noticeTask?.cancel()
        noticeTask = nil
        browser?.stop()
        browser?.delegate = nil
        browser = nil
        services.removeAll()
        pendingResolve.values.forEach { $0.cancel() }
        pendingResolve.removeAll()
        removalTasks.values.forEach { $0.cancel() }
        removalTasks.removeAll()
        resolvedByService.removeAll()
        candidateByService.removeAll()
        candidates = []
        conflictIds = []
        scanning = false
        notice = nil
        pathMonitor?.cancel()
        pathMonitor = nil
    }

    func refresh() {
        guard running else { start(); return }
        beginBrowse(reason: "refresh")
    }

    private func beginBrowse(reason: String) {
        generation += 1
        let gen = generation
        browser?.stop()
        browser?.delegate = nil
        services.removeAll()
        resolvedByService.removeAll()
        pendingResolve.values.forEach { $0.cancel() }
        pendingResolve.removeAll()
        removalTasks.values.forEach { $0.cancel() }
        removalTasks.removeAll()
        // Network switch invalidates all old-network candidates immediately.
        candidates = []
        conflictIds = []
        notice = "正在发现局域网节点…"
        scanning = true
        let next = NetServiceBrowser()
        next.delegate = self
        browser = next
        next.searchForServices(ofType: "_xgrass-harness._tcp.", inDomain: "local.")
        noticeTask?.cancel()
        noticeTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 8_000_000_000)
            guard !Task.isCancelled else { return }
            guard let self, self.generation == gen, self.running, self.candidates.isEmpty else { return }
            self.scanning = false
            self.notice = "未收到局域网节点广播。请确认与节点在同一 Wi-Fi、允许本地网络权限，且节点已开启 LAN + TLS。"
        }
    }

    private func startPathMonitor() {
        let monitor = NWPathMonitor()
        monitor.pathUpdateHandler = { [weak self] path in
            let signature = "\(path.status)|\(path.isExpensive)|\(path.isConstrained)"
            Task { @MainActor [weak self] in
                guard let self, self.running else { return }
                if self.lastPathSignature.isEmpty {
                    self.lastPathSignature = signature
                } else if signature != self.lastPathSignature {
                    self.lastPathSignature = signature
                    self.beginBrowse(reason: "network")
                }
            }
        }
        monitor.start(queue: DispatchQueue(label: "com.xgrass.chat.path"))
        pathMonitor = monitor
    }

    private func removeService(_ service: NetService) {
        let name = service.name
        let taskKey = name
        removalTasks[taskKey]?.cancel()
        let harnessId = resolvedByService[name]
        let gen = generation
        removalTasks[taskKey] = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 5_000_000_000)
            guard !Task.isCancelled, let self, self.generation == gen, self.running else { return }
            // Only remove if not rediscovered under a different service record.
            if let existing = self.candidateByService[name], existing.harnessId == harnessId {
                self.candidateByService.removeValue(forKey: name)
                self.resolvedByService.removeValue(forKey: name)
                self.services.removeValue(forKey: name)
                self.rebuild()
            }
            self.removalTasks.removeValue(forKey: taskKey)
        }
    }

    private func rebuild() {
        var seen: [String: LanCandidate] = [:]
        var conflicts = Set<String>()
        for candidate in candidateByService.values.sorted(by: { $0.harnessId < $1.harnessId }) {
            if let existing = seen[candidate.harnessId] {
                if !sameIdentity(existing, candidate) {
                    conflicts.insert(candidate.harnessId)
                }
                // Keep the deterministic first candidate.
            } else {
                seen[candidate.harnessId] = candidate
            }
        }
        candidates = seen.values.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        conflictIds = conflicts
        onCandidatesChanged?(candidates, conflictIds)
    }

    private func sameIdentity(_ a: LanCandidate, _ b: LanCandidate) -> Bool {
        a.host.caseInsensitiveCompare(b.host) == .orderedSame && a.port == b.port && a.name == b.name
    }

    private func parseTXT(_ data: Data?) -> [String: String] {
        guard let data else { return [:] }
        let dict = NetService.dictionary(fromTXTRecord: data)
        var result: [String: String] = [:]
        for (key, value) in dict {
            result[key] = String(data: value, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        }
        return result
    }

    private func addressHost(_ service: NetService) -> String? {
        var ipv4: String? = nil
        var ipv6: String? = nil
        for data in service.addresses ?? [] {
            data.withUnsafeBytes { raw in
                guard let addr = raw.baseAddress?.assumingMemoryBound(to: sockaddr.self) else { return }
                var host = [CChar](repeating: 0, count: Int(NI_MAXHOST))
                let result = getnameinfo(addr, socklen_t(data.count), &host, socklen_t(host.count), nil, 0, NI_NUMERICHOST)
                guard result == 0 else { return }
                let text = String(cString: host)
                if addr.pointee.sa_family == UInt8(AF_INET) {
                    if ipv4 == nil { ipv4 = text }
                } else if addr.pointee.sa_family == UInt8(AF_INET6) {
                    if ipv6 == nil { ipv6 = text }
                }
            }
        }
        if let ipv4 { return ipv4 }
        if let hostName = service.hostName, !hostName.isEmpty { return hostName.trimmingCharacters(in: CharacterSet(charactersIn: ".")) }
        return ipv6
    }
}

extension BonjourDiscovery: NetServiceBrowserDelegate {
    nonisolated func netServiceBrowserWillSearch(_ browser: NetServiceBrowser) {
        Task { @MainActor [weak self] in
            self?.scanning = true
            self?.notice = "正在发现局域网节点…"
        }
    }

    nonisolated func netServiceBrowser(_ browser: NetServiceBrowser, didNotSearch errorDict: [String: NSNumber]) {
        let code = errorDict[NetService.errorCode]?.intValue ?? 0
        Task { @MainActor [weak self] in
            guard let self else { return }
            self.scanning = false
            // -65555 NSNetServicesPolicyDenied (local network permission denied).
            self.notice = code == -65555 || code == -65549
                ? "本地网络权限被拒绝。请在系统设置中允许 Xgrass 访问本地网络后刷新。"
                : "无法浏览局域网服务（错误 \(code)）"
        }
    }

    nonisolated func netServiceBrowser(_ browser: NetServiceBrowser, didFind service: NetService, moreComing: Bool) {
        Task { @MainActor [weak self] in
            guard let self, self.running else { return }
            let name = service.name
            self.removalTasks[name]?.cancel()
            self.removalTasks.removeValue(forKey: name)
            guard self.services[name] == nil else { return }
            service.delegate = self
            self.services[name] = service
            let gen = self.generation
            let task = Task { [weak self] in
                try? await Task.sleep(nanoseconds: 4_000_000_000)
                guard !Task.isCancelled, let self, self.generation == gen else { return }
                if let pending = self.services[name], self.resolvedByService[name] == nil {
                    pending.stop()
                    self.services.removeValue(forKey: name)
                    self.resolveFailureCount += 1
                    self.pendingResolve.removeValue(forKey: name)
                    // One short retry after 500ms, mirroring the Android resolver.
                    try? await Task.sleep(nanoseconds: 500_000_000)
                    guard !Task.isCancelled, self.generation == gen else { return }
                    if self.services[name] == nil { self.beginResolve(service, gen: gen) }
                }
            }
            self.pendingResolve[name] = task
            service.resolve(withTimeout: 4.0)
        }
    }

    private func beginResolve(_ service: NetService, gen: Int) {
        let name = service.name
        guard services[name] == nil, gen == generation else { return }
        service.delegate = self
        services[name] = service
        service.resolve(withTimeout: 4.0)
    }

    nonisolated func netServiceBrowser(_ browser: NetServiceBrowser, didRemove service: NetService, moreComing: Bool) {
        Task { @MainActor [weak self] in
            self?.removeService(service)
        }
    }
}

extension BonjourDiscovery: NetServiceDelegate {
    nonisolated func netServiceDidResolveAddress(_ sender: NetService) {
        Task { @MainActor [weak self] in
            guard let self, self.running else { return }
            let name = sender.name
            let gen = self.generation
            self.pendingResolve[name]?.cancel()
            self.pendingResolve.removeValue(forKey: name)
            let txt = self.parseTXT(sender.txtRecordData())
            let id = txt["id"]?.trimmingCharacters(in: .whitespaces) ?? ""
            let displayName = txt["name"]?.isEmpty == false ? txt["name"]! : sender.name
            let version = txt["ver"] ?? ""
            guard !id.isEmpty, sender.port > 0, sender.port <= 65535 else {
                self.resolveFailureCount += 1
                return
            }
            guard let host = self.addressHost(sender) else {
                self.resolveFailureCount += 1
                return
            }
            let hostForURL = host.contains(":") && !host.hasPrefix("[") ? "[\(host)]" : host
            let candidate = LanCandidate(harnessId: id, name: displayName, version: version,
                                         origin: "https://\(hostForURL):\(sender.port)",
                                         host: host, port: sender.port, discoveredAt: Date())
            self.candidateByService[name] = candidate
            self.resolvedByService[name] = id
            self.everResolved = true
            self.notice = nil
            self.rebuild()
            _ = gen
        }
    }

    nonisolated func netService(_ sender: NetService, didNotResolve errorDict: [String: NSNumber]) {
        Task { @MainActor [weak self] in
            guard let self else { return }
            let name = sender.name
            self.pendingResolve[name]?.cancel()
            self.pendingResolve.removeValue(forKey: name)
            self.resolveFailureCount += 1
            if self.services[name] != nil && self.resolvedByService[name] == nil {
                // Leave the pending retry task to perform the one short retry.
            }
        }
    }
}

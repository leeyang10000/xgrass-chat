import Foundation
import Combine

struct SessionInfo: Equatable, Identifiable {
    var id: Int64 { generation }
    let generation: Int64
    let harnessId: String
    let label: String
    let origin: String
    let source: String
    let provider: String
    let model: String
    let workdir: String
    let permission: String
    let thinking: String
    let capabilities: [String: Bool]
    let trustedCertPEM: String?
    let relayKeyId: String?
    let bindingHarnessId: String?
    var hasRelay: Bool { relayKeyId != nil }
}

struct NodeSession {
    let generation: Int64
    let harnessId: String
    let label: String
    let origin: String
    let source: String
    let token: String
    let trustedCertPEM: String?
    let meta: NodeMeta
    let api: HarnessAPI
    let relayAccess: RelayAccess?
    let relayKeyId: String?
    let bindingHarnessId: String?

    var info: SessionInfo {
        SessionInfo(generation: generation, harnessId: harnessId, label: label, origin: origin,
                    source: source, provider: meta.provider, model: meta.model, workdir: meta.workdir,
                    permission: meta.permission, thinking: meta.thinking, capabilities: meta.capabilities,
                    trustedCertPEM: trustedCertPEM, relayKeyId: relayKeyId, bindingHarnessId: bindingHarnessId)
    }
}

@MainActor
final class NodeSessionManager: ObservableObject {
    @Published private(set) var info: SessionInfo?
    private(set) var current: NodeSession?
    private var generation: Int64 = 1
    var onSessionReset: ((Int64) -> Void)?
    var onNodeAuthFailure: ((NodeSession, Int) -> Void)?

    func currentGeneration() -> Int64 { generation }
    func isCurrent(_ gen: Int64) -> Bool { current?.generation == gen }

    @discardableResult
    func switchTo(harnessId: String, label: String, origin: String, token: String, source: String,
                  meta: NodeMeta, trustedCertPEM: String? = nil, relayAccess: RelayAccess? = nil,
                  relayKeyId: String? = nil, bindingHarnessId: String? = nil) -> NodeSession? {
        guard let api = try? HarnessAPI(origin: origin, token: token, pinnedCertPEM: trustedCertPEM,
                                        allowsLoopbackHTTP: AppConfig.isDebug && origin.hasPrefix("http://"),
                                        relayAccess: relayAccess) else { return nil }
        let previous = current
        generation += 1
        let session = NodeSession(generation: generation, harnessId: harnessId, label: label, origin: origin,
                                  source: source, token: token, trustedCertPEM: trustedCertPEM, meta: meta,
                                  api: api, relayAccess: relayAccess, relayKeyId: relayKeyId,
                                  bindingHarnessId: bindingHarnessId)
        current = session
        info = session.info
        if let previous {
            previous.relayAccess?.disconnect()
        }
        onSessionReset?(generation)
        return session
    }

    func disconnect() {
        guard let previous = current else { return }
        previous.relayAccess?.disconnect()
        generation += 1
        current = nil
        info = nil
        onSessionReset?(generation)
    }

    func reportAuthFailure(_ gen: Int64, status: Int) {
        guard let session = current, session.generation == gen else { return }
        onNodeAuthFailure?(session, status)
    }
}

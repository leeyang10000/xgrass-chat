import Foundation
import Combine

/// Node settings/providers/skills/MCP/capabilities API facade. Every call is
/// bound to the generation that issued it; stale responses are discarded.
@MainActor
final class SettingsRepository: ObservableObject {
    private let nodeManager: NodeSessionManager
    private let store: SecureStore?
    private(set) var codeBlockCollapsed = true
    @Published private(set) var presentationPolicy = PresentationPolicy.default
    @Published private(set) var voicePrefs = VoicePrefs()

    init(nodeManager: NodeSessionManager, store: SecureStore? = nil) {
        self.nodeManager = nodeManager
        self.store = store
        self.voicePrefs = VoicePrefsStore.load(store)
    }

    func onSessionReset() {
        codeBlockCollapsed = true
        presentationPolicy = Presentation.policy()
    }

    func setVoicePrefs(_ prefs: VoicePrefs) {
        voicePrefs = prefs
        VoicePrefsStore.save(store, prefs)
    }

    func currentApi() -> HarnessAPI? { nodeManager.current?.api }

    private func call<T>(_ block: (NodeSession) async throws -> T) async throws -> T {
        guard let session = nodeManager.current else {
            throw XgrassError.node("尚未连接节点", code: "not_connected")
        }
        let gen = session.generation
        do {
            let result = try await block(session)
            guard nodeManager.isCurrent(gen) else {
                throw XgrassError(message: "连接已切换，旧响应已丢弃", code: "stale_connection", aborted: true, stale: true)
            }
            return result
        } catch let error as XgrassError {
            if error.isNodeAuthRejected, nodeManager.isCurrent(gen) {
                nodeManager.reportAuthFailure(gen, status: 401)
            }
            throw error
        }
    }

    func getSettings() async throws -> JSONValue {
        let value = try await call { try await $0.api.getJSON("/api/settings") ?? .object([:]) }
        adoptAppearance(value, replaceMissing: true)
        return value
    }

    func getMeta() async throws -> JSONValue {
        try await call { session in
            guard let value = try await session.api.getJSON("/api/meta") else {
                throw XgrassError.node("meta 响应为空")
            }
            return value
        }
    }

    func getProviders() async throws -> ProvidersPayload {
        try await call { session in
            ProvidersPayload.from(try await session.api.getJSON("/api/providers") ?? .object([:]))
        }
    }

    func saveProvider(_ provider: JSONValue) async throws -> ProvidersPayload {
        try await call { session in
            ProvidersPayload.from(try await session.api.postJSON("/api/providers", body: provider) ?? .object([:]))
        }
    }

    func deleteProvider(id: String) async throws -> ProvidersPayload {
        try await call { session in
            ProvidersPayload.from(try await session.api.requestJSON("DELETE", "/api/providers/\(ServerAPI.encodeComponent(id))") ?? .object([:]))
        }
    }

    func selectModel(provider: String, model: String) async throws -> ProvidersPayload {
        try await call { session in
            ProvidersPayload.from(try await session.api.postJSON("/api/providers/select",
                body: ["provider": .string(provider), "model": .string(model)]) ?? .object([:]))
        }
    }

    func setWorkerModels(_ models: [JSONValue]) async throws -> ProvidersPayload {
        try await call { session in
            ProvidersPayload.from(try await session.api.postJSON("/api/providers/worker-models",
                body: ["models": .array(models)]) ?? .object([:]))
        }
    }

    func listRemoteModels(baseUrl: String, apiKey: String?, providerId: String?) async throws -> [ProviderModel] {
        try await call { session in
            var body: JSONValue = ["baseUrl": .string(baseUrl)]
            if let apiKey, !apiKey.isEmpty { body.set("apiKey", .string(apiKey)) }
            if let providerId, !providerId.isEmpty { body.set("providerId", .string(providerId)) }
            let payload = try await session.api.postJSON("/api/models/list", body: body) ?? .object([:])
            return payload.objects("models").map { ProviderModel.from($0) }
        }
    }

    func envStatus(names: [String]) async throws -> [String: Bool] {
        guard !names.isEmpty else { return [:] }
        return try await call { session in
            let payload = try await session.api.postJSON("/api/env-status",
                body: ["names": .array(names.map { .string($0) })]) ?? .object([:])
            var result: [String: Bool] = [:]
            for (key, value) in payload.objectValue ?? [:] { result[key] = value.boolValue ?? false }
            return result
        }
    }

    func applyAppearance(_ body: JSONValue) async throws -> JSONValue {
        let value = try await call { session in
            guard let value = try await session.api.postJSON("/api/appearance", body: body) else {
                throw XgrassError.node("外观响应为空")
            }
            return value
        }
        adoptAppearance(value, replaceMissing: false)
        return value
    }

    private func adoptAppearance(_ value: JSONValue, replaceMissing: Bool) {
        if replaceMissing || value.has("codeBlockCollapsed") {
            codeBlockCollapsed = value.bool("codeBlockCollapsed", replaceMissing ? true : codeBlockCollapsed)
        }
        let mode = replaceMissing || value.has("transcriptView")
            ? Presentation.normalizeTranscriptView(value.str("transcriptView"))
            : presentationPolicy.mode
        let timing = replaceMissing || value.has("collapseTiming")
            ? Presentation.normalizeCollapseTiming(value.str("collapseTiming"))
            : presentationPolicy.collapseTiming
        let replies = replaceMissing || value.has("foldedReplies")
            ? Presentation.normalizeFoldedReplies(value.str("foldedReplies"))
            : presentationPolicy.foldedReplies
        presentationPolicy = Presentation.policy(mode: mode, collapseTiming: timing, foldedReplies: replies)
    }

    func applySettings(_ body: JSONValue) async throws -> JSONValue {
        try await call { session in try await session.api.postJSON("/api/settings", body: body) ?? .object([:]) }
    }

    func clearBrowserProfile() async throws -> JSONValue {
        try await call { session in try await session.api.postJSON("/api/browser-profile/clear") ?? .object([:]) }
    }

    func checkCua() async throws -> JSONValue? {
        try await call { session in try await session.api.postJSON("/api/cua/check") }
    }

    func revokeCua() async throws -> JSONValue? {
        try await call { session in try await session.api.postJSON("/api/cua/revoke") }
    }

    func saveMcp(_ server: JSONValue) async throws -> NodeMeta {
        try await call { session in
            guard let payload = try await session.api.postJSON("/api/mcp", body: server) else {
                throw XgrassError.node("MCP 响应为空")
            }
            return try HarnessAPI.validateMeta(payload)
        }
    }

    func toggleMcp(name: String, enabled: Bool) async throws -> NodeMeta {
        try await call { session in
            guard let payload = try await session.api.postJSON("/api/mcp/toggle",
                body: ["name": .string(name), "enabled": .bool(enabled)]) else {
                throw XgrassError.node("MCP 响应为空")
            }
            return try HarnessAPI.validateMeta(payload)
        }
    }

    func deleteMcp(name: String) async throws -> NodeMeta {
        try await call { session in
            guard let payload = try await session.api.requestJSON("DELETE", "/api/mcp/\(ServerAPI.encodeComponent(name))") else {
                throw XgrassError.node("MCP 响应为空")
            }
            return try HarnessAPI.validateMeta(payload)
        }
    }

    func createSkill(name: String) async throws -> NodeMeta {
        try await call { session in
            guard let payload = try await session.api.postJSON("/api/skills", body: ["name": .string(name)]) else {
                throw XgrassError.node("技能响应为空")
            }
            return try HarnessAPI.validateMeta(payload)
        }
    }

    func toggleSkill(name: String, disabled: Bool) async throws -> NodeMeta {
        try await call { session in
            guard let payload = try await session.api.postJSON("/api/skills/toggle",
                body: ["name": .string(name), "disabled": .bool(disabled)]) else {
                throw XgrassError.node("技能响应为空")
            }
            return try HarnessAPI.validateMeta(payload)
        }
    }

    /// Relay and host full-body limit is 64 MB; base64 grows 33%, so raw zips stay under 48 MB.
    static let maxSkillZipBytes = 48 * 1024 * 1024

    func importSkillZip(data: Data, fileName: String) async throws -> SkillImportOutcome {
        guard data.count <= Self.maxSkillZipBytes else {
            throw XgrassError.node("压缩包超过 48 MB 上限（中继 64 MB base64 限制）", code: "zip_too_large")
        }
        return try await importSkills([
            "data": .string(data.base64EncodedString()),
            "fileName": .string(fileName),
        ])
    }

    func importSkillMarkdown(_ markdown: String, fileName: String) async throws -> SkillImportOutcome {
        try await importSkills([
            "markdown": .string(markdown),
            "fileName": .string(fileName),
        ])
    }

    func importSkillSource(_ source: String) async throws -> SkillImportOutcome {
        try await importSkills(["source": .string(source)])
    }

    private func importSkills(_ body: [String: JSONValue]) async throws -> SkillImportOutcome {
        try await call { session in
            guard let payload = try await session.api.postJSON("/api/skills/import", body: .object(body)) else {
                throw XgrassError.node("技能导入响应为空")
            }
            let metaPayload = payload.obj("meta") ?? payload
            return SkillImportOutcome(
                imported: payload.strList("imported"),
                skipped: payload.strList("skipped"),
                meta: try HarnessAPI.validateMeta(metaPayload)
            )
        }
    }
}

struct SkillImportOutcome {
    var imported: [String]
    var skipped: [String]
    var meta: NodeMeta
}

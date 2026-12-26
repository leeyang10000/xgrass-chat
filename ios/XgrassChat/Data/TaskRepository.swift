import Foundation

/// Read-only task preview loader. Live task deltas arrive through the single
/// chat SSE stream. Views: outline (no tool bodies), meta (metadata only), and
/// turn&seq (one expanded process row).
@MainActor
final class TaskRepository: ObservableObject {
    private let nodeManager: NodeSessionManager

    init(nodeManager: NodeSessionManager) { self.nodeManager = nodeManager }

    func load(taskId: Int) async throws -> TaskPreviewPayload { try await loadView(taskId, "full") }
    func loadOutline(taskId: Int) async throws -> TaskPreviewPayload { try await loadView(taskId, "outline") }
    func loadMeta(taskId: Int) async throws -> TaskPreviewPayload { try await loadView(taskId, "meta") }

    private func loadView(_ taskId: Int, _ view: String) async throws -> TaskPreviewPayload {
        TaskPreviewPayload.from(try await getTaskJSON(taskId, "/api/tasks/\(taskId)/preview?view=\(view)"))
    }

    func loadTurn(taskId: Int, seq: Int) async throws -> TaskPreviewTurnPayload {
        let raw = try await getTaskJSON(taskId, "/api/tasks/\(taskId)/preview?view=turn&seq=\(seq)")
        return Self.normalizePreviewTurn(raw, seq: seq)
    }

    private func getTaskJSON(_ taskId: Int, _ path: String) async throws -> JSONValue {
        guard taskId > 0 else { throw XgrassError.node("任务 ID 无效", code: "invalid_task") }
        guard let session = nodeManager.current else {
            throw XgrassError.node("尚未连接节点", code: "not_connected")
        }
        let gen = session.generation
        do {
            guard let payload = try await session.api.getJSON(path) else {
                throw XgrassError.node("任务不存在或已删除", status: 404, code: "not_found")
            }
            guard nodeManager.isCurrent(gen) else {
                throw XgrassError(message: "连接已切换，旧响应已丢弃", code: "stale_connection", aborted: true, stale: true)
            }
            return payload
        } catch let error as XgrassError {
            if error.isNodeAuthRejected, nodeManager.isCurrent(gen) {
                nodeManager.reportAuthFailure(gen, status: 401)
            }
            throw error
        }
    }

    static func normalizePreviewTurn(_ raw: JSONValue, seq: Int) -> TaskPreviewTurnPayload {
        if raw.has("messages") {
            let messages = raw.objects("messages")
            if let item = messages.first(where: { $0.str("role") == "assistant" && $0.intOrNull("seq") == seq }) {
                return TaskPreviewTurnPayload(seq: seq, thinking: item.str("thinking"),
                                              tools: item.objects("tools"), raw: raw)
            }
            return TaskPreviewTurnPayload(seq: seq, thinking: "", tools: [], raw: raw)
        }
        return TaskPreviewTurnPayload(seq: raw.intOrNull("seq") ?? seq, thinking: raw.str("thinking"),
                                      tools: raw.objects("tools"), raw: raw)
    }
}

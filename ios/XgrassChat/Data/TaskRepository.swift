import Foundation

/// Read-only task preview loader. Live task deltas arrive through the single
/// chat SSE stream. Views: outline (no tool bodies), meta (metadata only), and
/// turn&seq (one expanded process row).
struct TaskListPage: Equatable, Sendable {
    let tasks: [TaskCard]
    let hasMore: Bool
    let beforeId: Int?
    let total: Int
}

@MainActor
final class TaskRepository: ObservableObject {
    private let nodeManager: NodeSessionManager

    init(nodeManager: NodeSessionManager) { self.nodeManager = nodeManager }

    func listTasks(beforeId: Int?) async throws -> TaskListPage {
        let path = beforeId.map { "/api/tasks?beforeId=\($0)" } ?? "/api/tasks"
        let raw = try await getJSON(path)
        return TaskListPage(
            tasks: raw.objects("tasks").map(TaskCard.from),
            hasMore: raw.bool("hasMore", false),
            beforeId: raw.intOrNull("beforeId"),
            total: max(0, raw.int("total"))
        )
    }

    private func postJSON(_ path: String, body: JSONValue) async throws -> JSONValue? {
        guard let session = nodeManager.current else {
            throw XgrassError.node("尚未连接节点", code: "not_connected")
        }
        let gen = session.generation
        do {
            let payload = try await session.api.postJSON(path, body: body)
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

    func sendTaskMessage(_ taskId: Int, text: String, plan: Bool = false,
                         mentions: [WorkspaceEntry] = [], now: Bool = false) async throws {
        guard taskId > 0 else { throw XgrassError.node("任务 ID 无效", code: "invalid_task") }
        _ = try await postJSON("/api/tasks/\(taskId)/message", body: [
            "text": .string(text),
            "mentions": .array(mentions.map { .object(["path": .string($0.path), "kind": .string($0.kind)]) }),
            "plan": .bool(plan),
            "now": .bool(now),
        ])
    }

    func setTaskMode(_ taskId: Int, active: Bool) async throws -> JSONValue {
        try await postJSON("/api/tasks/\(taskId)/mode", body: ["active": .bool(active)]) ?? .object([:])
    }

    func compactTask(_ taskId: Int) async throws {
        _ = try await postJSON("/api/tasks/\(taskId)/compact", body: .object([:]))
    }

    func interruptSubAgent(_ subAgentId: Int) async throws {
        guard subAgentId > 0 else { return }
        _ = try await postJSON(
            "/api/sub-agents/\(subAgentId)/interrupt",
            body: .object(["mode": .string("stop")])
        )
    }

    private func getJSON(_ path: String) async throws -> JSONValue {
        guard let session = nodeManager.current else {
            throw XgrassError.node("尚未连接节点", code: "not_connected")
        }
        let gen = session.generation
        do {
            guard let payload = try await session.api.getJSON(path) else {
                throw XgrassError.node("响应为空", code: "not_found")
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

    func loadKbPage(docId: String, pageNo: Int) async throws -> KbPage {
        guard !docId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, pageNo > 0 else {
            throw XgrassError.node("Invalid knowledge base page", code: "invalid_kb_page")
        }
        let allowed = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "-._~"))
        let encoded = docId.addingPercentEncoding(withAllowedCharacters: allowed) ?? docId
        let raw = try await getJSON("/api/kb/page?docId=\(encoded)&page=\(pageNo)")
        return KbPage.from(raw)
    }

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

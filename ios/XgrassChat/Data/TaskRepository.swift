import Foundation
import Combine

/// Read-only task preview loader. Live task deltas arrive through the single
/// chat SSE stream. Views: outline (no tool bodies), meta (metadata only), and
/// turn&seq (one expanded process row).
struct TaskListPage: Equatable, Sendable {
    let tasks: [TaskCard]
    let hasMore: Bool
    let beforeId: Int?
    let total: Int
}

struct CreatedTask: Equatable, Sendable {
    let task: TaskCard
    let reused: Bool

    static func from(_ raw: JSONValue?, fallbackTitle: String) throws -> CreatedTask {
        guard let raw, raw.bool("ok") else {
            let message = raw?.str("error") ?? ""
            throw XgrassError.node(message.isEmpty ? "新建任务失败" : message, code: "create_task_failed")
        }
        let item = raw.obj("task") ?? .object([:])
        var card = TaskCard.from(item)
        let id = raw.int("taskId") > 0 ? raw.int("taskId") : card.taskId
        guard id > 0 else { throw XgrassError.node("新建任务响应缺少任务 ID", code: "invalid_response") }
        if card.taskId != id {
            var fixed = item
            fixed.set("taskId", .number(Double(id)))
            card = TaskCard.from(fixed)
        }
        if item.str("status").isEmpty { card.status = TaskDraft.status }
        if card.title.isEmpty && card.task.isEmpty { card.title = fallbackTitle }
        return CreatedTask(task: card, reused: raw.bool("reused"))
    }
}

enum CreateTaskOutcome: Equatable {
    case created(TaskCard)
    case failed
    /// Duplicate tap, or the connection changed before the response arrived.
    case ignored
}

/// Drawer task list for one connection generation. Newest task first.
struct TaskListState: Equatable {
    var generation: Int64 = 0
    var tasks: [TaskCard] = []
    var hasMore = false
    var beforeId: Int? = nil
    var total = 0
    var loading = false
    var loaded = false
    var creating = false

    mutating func insert(_ created: CreatedTask) {
        let card = created.task
        if let index = tasks.firstIndex(where: { $0.taskId == card.taskId }) {
            tasks[index] = card
            return
        }
        let index = tasks.firstIndex { $0.taskId < card.taskId } ?? tasks.count
        tasks.insert(card, at: index)
        if !created.reused && total > 0 { total += 1 }
    }

    /// Replace the newest page and keep older pages already loaded.
    mutating func mergeFirstPage(_ page: TaskListPage) {
        let fresh = Set(page.tasks.map(\.taskId))
        let oldest = page.tasks.map(\.taskId).min() ?? Int.max
        let older = page.hasMore ? tasks.filter { $0.taskId < oldest && !fresh.contains($0.taskId) } : []
        tasks = page.tasks + older
        total = page.total
        if older.isEmpty {
            hasMore = page.hasMore
            beforeId = page.beforeId
        }
        loaded = true
    }

    mutating func update(_ taskId: Int, _ transform: (inout TaskCard) -> Void) {
        guard let index = tasks.firstIndex(where: { $0.taskId == taskId }) else { return }
        transform(&tasks[index])
    }
}

@MainActor
final class TaskRepository: ObservableObject {
    private let nodeManager: NodeSessionManager
    @Published private(set) var list = TaskListState()
    /// Tasks created while a first-page request was in flight.
    private var createdDuringLoad: [CreatedTask] = []
    private var loadsInFlight = 0
    /// Drafts started during this connection; their rows keep following live events.
    private var startedDrafts: Set<Int> = []
    private var refreshTask: Task<Void, Never>?
    private var refreshAgain = false
    /// Waits (ms) between refetches while the host still reports a started draft as idle.
    var draftRefreshDelays: [UInt64] = [400, 1200, 2500]

    init(nodeManager: NodeSessionManager) { self.nodeManager = nodeManager }

    func isCurrent(_ generation: Int64) -> Bool { nodeManager.isCurrent(generation) }

    func listState(for generation: Int64) -> TaskListState {
        list.generation == generation ? list : TaskListState(generation: generation)
    }

    func knownTask(_ taskId: Int) -> TaskCard? {
        guard nodeManager.isCurrent(list.generation) else { return nil }
        return list.tasks.first { $0.taskId == taskId }
    }

    private func bindList(to generation: Int64) {
        guard list.generation != generation else { return }
        refreshTask?.cancel()
        refreshTask = nil
        refreshAgain = false
        createdDuringLoad = []
        loadsInFlight = 0
        startedDrafts = []
        list = TaskListState(generation: generation)
    }

    func loadFirstPage(generation: Int64) async {
        guard nodeManager.isCurrent(generation) else { return }
        bindList(to: generation)
        list.loading = true
        let page = try? await fetchFirstPage(generation)
        guard list.generation == generation else { return }
        var next = list
        next.loading = false
        if let page, nodeManager.isCurrent(generation) { applyFirstPage(page, to: &next) }
        list = next
    }

    func loadOlderPage(generation: Int64) async {
        guard list.generation == generation, nodeManager.isCurrent(generation),
              list.hasMore, let before = list.beforeId, !list.loading else { return }
        list.loading = true
        let page = try? await listTasks(beforeId: before)
        guard list.generation == generation else { return }
        var next = list
        next.loading = false
        if let page, nodeManager.isCurrent(generation) {
            let known = Set(next.tasks.map(\.taskId))
            next.tasks += page.tasks.filter { !known.contains($0.taskId) }
            next.hasMore = page.hasMore
            next.beforeId = page.beforeId
            next.total = page.total
        }
        list = next
    }

    private func fetchFirstPage(_ generation: Int64) async throws -> TaskListPage {
        loadsInFlight += 1
        do {
            let page = try await listTasks(beforeId: nil)
            if list.generation == generation { loadsInFlight -= 1 }
            return page
        } catch {
            if list.generation == generation {
                loadsInFlight -= 1
                if loadsInFlight == 0 { createdDuringLoad = [] }
            }
            throw error
        }
    }

    private func applyFirstPage(_ page: TaskListPage, to state: inout TaskListState) {
        let local = Dictionary(state.tasks.map { ($0.taskId, $0) }, uniquingKeysWith: { first, _ in first })
        state.mergeFirstPage(page)
        // A snapshot taken before the first message landed must not undo the start.
        state.tasks = state.tasks.map { card in
            guard TaskDraft.isDraft(card.status), startedDrafts.contains(card.taskId),
                  let started = local[card.taskId] else { return card }
            return started
        }
        for created in createdDuringLoad where !state.tasks.contains(where: { $0.taskId == created.task.taskId }) {
            state.insert(created)
        }
        if loadsInFlight == 0 { createdDuringLoad = [] }
    }

    /// Refetch the newest page in the background, coalescing bursts.
    func refreshFirstPage() {
        let generation = list.generation
        guard nodeManager.isCurrent(generation) else { return }
        if refreshTask != nil {
            refreshAgain = true
            return
        }
        refreshTask = Task { [weak self] in
            guard let self else { return }
            var attempt = 0
            repeat {
                self.refreshAgain = false
                let page = try? await self.fetchFirstPage(generation)
                guard !Task.isCancelled, self.list.generation == generation else { return }
                guard self.nodeManager.isCurrent(generation) else { break }
                if let page {
                    var next = self.list
                    self.applyFirstPage(page, to: &next)
                    if next != self.list { self.list = next }
                    let lagging = page.tasks.contains {
                        TaskDraft.isDraft($0.status) && self.startedDrafts.contains($0.taskId)
                    }
                    if lagging, !self.refreshAgain, attempt < self.draftRefreshDelays.count {
                        try? await Task.sleep(nanoseconds: self.draftRefreshDelays[attempt] * 1_000_000)
                        attempt += 1
                        guard !Task.isCancelled, self.list.generation == generation else { return }
                        self.refreshAgain = true
                    } else if lagging, !self.refreshAgain {
                        // The host still reports a draft; trust it.
                        for card in page.tasks where TaskDraft.isDraft(card.status) {
                            self.startedDrafts.remove(card.taskId)
                        }
                        var settled = self.list
                        self.applyFirstPage(page, to: &settled)
                        self.list = settled
                    }
                }
            } while self.refreshAgain
            self.refreshTask = nil
        }
    }

    /// Pick up drafts started elsewhere while the event stream was down.
    func refreshIfTrackingDrafts() {
        guard !startedDrafts.isEmpty || list.tasks.contains(where: { TaskDraft.isDraft($0.status) }) else { return }
        refreshFirstPage()
    }

    func waitForRefresh() async {
        while let task = refreshTask { await task.value }
    }

    /// Create (or reuse) a blank task and merge it into the list.
    func createTask(locale: String, generation: Int64) async -> CreateTaskOutcome {
        guard nodeManager.isCurrent(generation) else { return .ignored }
        bindList(to: generation)
        guard !list.creating else { return .ignored }
        list.creating = true
        let title = TaskDraft.placeholderTitle(locale: locale)
        do {
            let raw = try await postJSON("/api/tasks/new", body: ["title": .string(title)])
            guard nodeManager.isCurrent(generation), list.generation == generation else { return .ignored }
            let created = try CreatedTask.from(raw, fallbackTitle: title)
            if loadsInFlight > 0 { createdDuringLoad.append(created) }
            var next = list
            next.creating = false
            next.insert(created)
            list = next
            // Without a loaded page the single row would hide the chat fallback list.
            if !next.loaded && !next.loading { refreshFirstPage() }
            return .created(created.task)
        } catch {
            guard nodeManager.isCurrent(generation), list.generation == generation else { return .ignored }
            list.creating = false
            return .failed
        }
    }

    /// The first message of a draft was accepted: show it as started and
    /// refetch the host's title and status.
    func noteDraftStarted(_ taskId: Int, generation: Int64, status: String = "running",
                          text: String, title: String = "") {
        guard nodeManager.isCurrent(generation), list.generation == generation else { return }
        startedDrafts.insert(taskId)
        let shown = status == "retrying" ? "running" : status
        list.update(taskId) { card in
            if TaskDraft.isDraft(card.status) {
                card = TaskDraft.started(card, status: shown, text: text, title: title)
            } else if !title.isEmpty {
                card.title = title
            }
        }
        refreshFirstPage()
    }

    /// Adopt authoritative fields from a detail load, including for rows
    /// beyond the first page.
    func syncStartedDraft(_ payload: TaskPreviewPayload, generation: Int64) {
        guard nodeManager.isCurrent(generation), list.generation == generation,
              !payload.status.isEmpty, !TaskDraft.isDraft(payload.status) else { return }
        guard startedDrafts.contains(payload.taskId)
                || knownTask(payload.taskId).map({ TaskDraft.isDraft($0.status) }) == true else { return }
        startedDrafts.insert(payload.taskId)
        var next = list
        next.update(payload.taskId) { card in
            if TaskDraft.isDraft(card.status) {
                card = TaskDraft.started(card, status: payload.status, text: payload.taskText, title: payload.title)
            }
            card.status = payload.status
            if !payload.taskText.isEmpty { card.task = payload.taskText }
            if !payload.title.isEmpty { card.title = payload.title }
            if payload.subAgentId > 0 { card.subAgentId = payload.subAgentId }
            if !payload.subAgentName.isEmpty { card.subAgentName = payload.subAgentName }
        }
        if next != list { list = next }
    }

    func handleEvent(generation: Int64, _ event: ChatEvent) {
        guard list.generation == generation, let taskId = TaskDraft.taskId(of: event),
              nodeManager.isCurrent(generation) else { return }
        let kind = event.agent?.str("event") ?? ""
        if startedDrafts.contains(taskId) {
            if event.type == "subagent", let agent = event.agent, kind.isEmpty || kind == "message" {
                let title = TaskDraft.eventTitle(agent)
                if let card = knownTask(taskId), card.task.isEmpty || (!title.isEmpty && title != card.title) {
                    list.update(taskId) { card in
                        card = TaskDraft.started(card, status: card.status, text: TaskDraft.eventTask(agent), title: title)
                    }
                }
            }
            if event.type != "subagent" || ["", "interrupted", "waiting-user", "question-answered",
                                            "question-unanswered"].contains(kind) {
                refreshFirstPage()
            }
            return
        }
        guard let card = list.tasks.first(where: { $0.taskId == taskId }) else {
            // Only a started draft announces its title; this one was created elsewhere.
            if event.type == "subagent", let agent = event.agent, !TaskDraft.eventTitle(agent).isEmpty {
                noteDraftStarted(taskId, generation: generation, text: TaskDraft.eventTask(agent))
            }
            return
        }
        guard TaskDraft.isDraft(card.status) else { return }
        if event.type == "subagent", let agent = event.agent {
            if kind == "mode" { return }
            if let status = TaskDraft.startedStatus(agent) {
                noteDraftStarted(taskId, generation: generation, status: status,
                                 text: TaskDraft.eventTask(agent), title: TaskDraft.eventTitle(agent))
                return
            }
        }
        refreshFirstPage()
    }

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
        let raw = try await postJSON("/api/tasks/\(taskId)/message", body: [
            "text": .string(text),
            "mentions": .array(mentions.map { .object(["path": .string($0.path), "kind": .string($0.kind)]) }),
            "plan": .bool(plan),
            "now": .bool(now),
        ])
        if let raw, raw.has("ok"), !raw.bool("ok", true) {
            throw XgrassError.node(raw.str("error", "发送失败"), code: "send_failed")
        }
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

import Foundation
import Combine

/// App-scoped chat controller: one SSE stream per node generation, buffered
/// initial history merge, single-shot writes, approval/question/plan actions
/// and notification hooks. All state mutation happens on the main actor.
@MainActor
final class ChatController: ObservableObject {
    @Published private(set) var state = ChatState()

    private let nodeManager: NodeSessionManager
    private let store: SecureStore
    private var activeGeneration: Int64 = 0
    private var buffering = false
    private var initialBuffer: [ChatEvent] = []
    private var historyLoaded = false
    private var olderCursorInFlight: Int?
    private var sseTask: Task<Void, Never>?
    private var eventListeners: [UUID: (Int64, ChatEvent) -> Void] = [:]
    var onNotification: ((String, String, String) -> Void)?
    var onEvent: ((Int64, ChatEvent) -> Void)?

    @discardableResult
    func addEventListener(_ handler: @escaping (Int64, ChatEvent) -> Void) -> UUID {
        let id = UUID()
        eventListeners[id] = handler
        return id
    }

    func removeEventListener(_ id: UUID) {
        eventListeners.removeValue(forKey: id)
    }
    var onNodeMetaOutdated: ((Int64) -> Void)?

    init(nodeManager: NodeSessionManager, store: SecureStore) {
        self.nodeManager = nodeManager
        self.store = store
    }

    private func publish(_ next: ChatState) { state = next }

    private func isActive(_ gen: Int64) -> Bool {
        gen == activeGeneration && nodeManager.isCurrent(gen)
    }

    func onAppForeground() {
        guard let session = nodeManager.current else { return }
        let gen = session.generation
        let streamOpen = state.streamStatus == "open"
        let taskAlive = sseTask != nil && sseTask?.isCancelled != true
        if !streamOpen || !taskAlive {
            sseTask?.cancel()
            sseTask = nil
            startStream(session)
        }
        // iOS can freeze URLSession SSE in the background while still reporting
        // `open`. Refresh silently: merge new turns, keep plan mode / older
        // pages, and do not remount the timeline.
        Task {
            await self.reloadHistory(gen: gen)
            await self.syncMode(gen: gen)
        }
    }

    func handleSessionReset(generation: Int64) {
        activeGeneration = generation
        sseTask?.cancel()
        sseTask = nil
        initialBuffer.removeAll()
        buffering = false
        historyLoaded = false
        olderCursorInFlight = nil
        publish(ChatState(streamStatus: "connecting", streamGeneration: generation, loadingHistory: true))
        guard let session = nodeManager.current, session.generation == generation else { return }
        startStream(session)
    }

    private func startStream(_ session: NodeSession) {
        let gen = session.generation
        sseTask = session.api.subscribeEvents(
            onStatus: { [weak self] status in
                Task { @MainActor [weak self] in self?.handleStatus(session, status) }
            },
            onReconnected: { [weak self] in
                await self?.reloadHistory(gen: gen)
            },
            onEvent: { [weak self] event in
                await self?.handleEvent(session, event)
            })
    }

    private func handleStatus(_ session: NodeSession, _ status: String) {
        let gen = session.generation
        guard isActive(gen) else { return }
        if status == "unauthorized" {
            nodeManager.reportAuthFailure(gen, status: 401)
            return
        }
        if status == "forbidden" {
            var next = state
            next.streamStatus = "forbidden"
            publish(next)
            return
        }
        var next = state
        next.streamStatus = status
        publish(next)
        if status == "open", !historyLoaded, !buffering {
            buffering = true
            initialBuffer.removeAll()
            Task { await loadInitialHistory(session) }
        }
    }

    private func loadInitialHistory(_ session: NodeSession) async {
        let gen = session.generation
        do {
            let payload = try await session.api.getJSON("/api/history").map { HistoryPayload.from($0) }
            guard isActive(gen) else { return }
            if let payload {
                var fresh = ChatReducer.adoptLocalSession(
                    ChatReducer.fromHistory(payload, generation: gen), preserved: state)
                fresh.busy = false
                fresh.submitError = nil
                publish(fresh)
            } else {
                var next = state
                next.loadingHistory = false
                next.historyError = "历史响应为空"
                publish(next)
            }
            finishBuffering(session)
            if state.hasMore, state.beforeSeq != nil, !state.loadingOlder {
                requestOlder(session, gen: gen, silent: true)
            }
        } catch let error as XgrassError {
            if isActive(gen), error.isNodeAuthRejected {
                nodeManager.reportAuthFailure(gen, status: 401)
                return
            }
            guard isActive(gen) else { return }
            var next = state
            next.loadingHistory = false
            next.historyError = friendlyError(error)
            publish(next)
            finishBuffering(session)
        } catch {
            guard isActive(gen) else { return }
            var next = state
            next.loadingHistory = false
            next.historyError = friendlyError(error)
            publish(next)
            finishBuffering(session)
        }
    }

    private func finishBuffering(_ session: NodeSession) {
        historyLoaded = true
        let buffered = initialBuffer
        initialBuffer.removeAll()
        buffering = false
        for event in buffered where isActive(session.generation) {
            applyEventLocked(session, event)
        }
    }

    private func reloadHistory(gen: Int64) async {
        guard let session = nodeManager.current, session.generation == gen else { return }
        if buffering { return }
        do {
            guard let raw = try await session.api.getJSON("/api/history") else { return }
            guard isActive(gen) else { return }
            let payload = HistoryPayload.from(raw)
            let next = ChatReducer.reconcileHistory(state, payload: payload)
            if next != state { publish(next) }
            historyLoaded = true
        } catch let error as XgrassError {
            if error.isNodeAuthRejected, isActive(gen) { nodeManager.reportAuthFailure(gen, status: 401) }
        } catch { }
    }

    private func syncMode(gen: Int64) async {
        guard let session = nodeManager.current, session.generation == gen else { return }
        do {
            guard let raw = try await session.api.getJSON("/api/meta") else { return }
            guard isActive(gen) else { return }
            let next = ChatReducer.applyMode(state, raw: raw)
            if next != state { publish(next) }
        } catch { }
    }

    private func handleEvent(_ session: NodeSession, _ event: ChatEvent) async {
        let gen = session.generation
        guard isActive(gen) else { return }
        onEvent?(gen, event)
        for listener in eventListeners.values { listener(gen, event) }
        var flushNext: QueuedMessage?
        var notify: (String, String, String)?
        if buffering {
            initialBuffer.append(event)
            return
        }
        applyEventLocked(session, event)
        switch event.type {
        case "done":
            let key = event.raw.strOrNull("event_id") ?? "done:\(event.turn.map(String.init) ?? ""):\(event.raw.str("duration_ms"))"
            notify = ("chat_done", session.harnessId, key)
            if !state.queued.isEmpty && !state.submitting {
                flushNext = state.queued.first
                var next = state
                next.queued.removeFirst()
                next.busy = false
                publish(next)
            }
        case "schedule-trigger":
            let key = event.raw.strOrNull("event_id") ?? "schedule:\(event.schedule?.id ?? ""):\(event.occurrenceAt.map(String.init) ?? "")"
            notify = ("schedule_reminder", session.harnessId, key)
        case "approval-ask":
            let key = event.raw.strOrNull("event_id") ?? "approval:\(event.requestId)"
            notify = ("approval_ask", session.harnessId, key)
        default: break
        }
        if let notify { onNotification?(notify.0, notify.1, notify.2) }
        if let flushNext, isActive(gen) {
            Task { await sendInternal(session, text: flushNext.text, files: flushNext.attachments,
                                     mentions: flushNext.mentions, now: false, plan: flushNext.plan, steer: false) }
        }
    }

    private func applyEventLocked(_ session: NodeSession, _ event: ChatEvent) {
        publish(ChatReducer.reduce(state, event))
    }

    // MARK: UI actions

    func updateDraft(_ text: String) {
        var next = state
        next.draft = text
        next.submitError = nil
        publish(next)
    }

    func addAttachment(_ attachment: PendingAttachment) {
        var next = state
        if next.draftAttachments.count >= 8 {
            next.submitError = "最多添加 8 个附件"
        } else {
            next.draftAttachments.append(attachment)
            next.submitError = nil
        }
        publish(next)
    }

    func removeAttachment(at index: Int) {
        guard state.draftAttachments.indices.contains(index) else { return }
        var next = state
        next.draftAttachments.remove(at: index)
        publish(next)
    }

    func removeQueued(_ id: String) {
        var next = state
        next.queued.removeAll { $0.id == id }
        publish(next)
    }

    func clearSubmitError() { var next = state; next.submitError = nil; publish(next) }

    func setNotice(_ text: String?) { var next = state; next.notice = text; publish(next) }

    func sendCurrentDraft(now: Bool = false) -> Bool {
        guard let session = nodeManager.current else { return false }
        guard !state.submitting else { return false }
        let busySendNow = store.getPref("busy_send", default: AppearanceDefaults.busySend) == "now"
        let text = state.draft.trimmingCharacters(in: .whitespacesAndNewlines)
        let files = state.draftAttachments
        let plan = state.planModeActive
        if text.isEmpty && files.isEmpty { return false }
        if state.busy && !busySendNow {
            var next = state
            next.queued.append(QueuedMessage(id: UUID().uuidString, text: text, attachments: files, plan: plan))
            next.draft = ""
            next.draftAttachments = []
            next.submitError = nil
            publish(next)
            return true
        }
        let steer = state.busy
        var next = state
        next.draft = ""
        next.draftAttachments = []
        next.submitError = nil
        publish(next)
        Task { await sendInternal(session, text: text, files: files, mentions: [], now: now, plan: plan, steer: steer) }
        return true
    }

    private func sendInternal(_ session: NodeSession, text: String, files: [PendingAttachment],
                              mentions: [WorkspaceEntry], now: Bool, plan: Bool, steer: Bool) async {
        let gen = session.generation
        guard isActive(gen), !state.submitting else { return }
        do { try await sendInternalThrowing(session, text: text, files: files, mentions: mentions, now: now, plan: plan, steer: steer) }
        catch { }
    }

    private func sendInternalThrowing(_ session: NodeSession, text: String, files: [PendingAttachment],
                                      mentions: [WorkspaceEntry], now: Bool, plan: Bool, steer: Bool) async throws {
        let gen = session.generation
        guard isActive(gen) else { return }
        if state.submitting { return }
        var next = state
        next.submitting = true
        next.submitError = nil
        let attachments = files.map { AttachmentRef(name: $0.name, path: "", size: Int64($0.data.count)) }
        next.entries.append(.user(UserEntry(id: "local-\(UUID().uuidString)", text: text,
                                            timestamp: Int64(Date().timeIntervalSince1970 * 1000),
                                            attachments: attachments, plan: plan, serverId: nil)))
        publish(next)
        do {
            let body: JSONValue = [
                "text": .string(text),
                "attachments": .array(files.map { .object(["name": .string($0.name), "data": .string($0.data.base64EncodedString())]) }),
                "mentions": .array(mentions.map { .object(["path": .string($0.path), "kind": .string($0.kind)]) }),
                "plan": .bool(plan),
            ]
            var payload = body
            if !steer { payload.set("now", .bool(now)) }
            let result = try await session.api.postJSON(steer ? "/api/steer" : "/api/chat", body: payload)
            if let result, result.has("ok"), !result.bool("ok", true) {
                throw XgrassError.node(result.str("error", "发送失败"), code: "send_failed")
            }
            guard isActive(gen) else { return }
            var latest = state
            latest.submitting = false
            publish(latest)
        } catch let error as XgrassError {
            if error.isNodeAuthRejected, isActive(gen) { nodeManager.reportAuthFailure(gen, status: 401) }
            restoreFailedSend(gen, text: text, files: files, error: error)
        } catch {
            restoreFailedSend(gen, text: text, files: files, error: error)
        }
    }

    func abort() {
        launchSession { session in
            _ = try await session.api.postJSON("/api/abort")
        }
        var next = state
        next.notice = "已请求停止"
        next.busy = false
        next.entries = next.entries.map { entry in
            guard case .assistant(var assistant) = entry, assistant.live else { return entry }
            assistant.live = false
            assistant.finalized = true
            assistant.thinkingRunning = false
            assistant.stopReason = "aborted"
            return .assistant(assistant)
        }
        publish(next)
    }

    func fetchAttachmentBytes(path: String) async -> Data? {
        guard let api = nodeManager.current?.api, !path.isEmpty else { return nil }
        return try? await api.fetchAttachment(path: path, maxBytes: 8 * 1024 * 1024).data
    }

    func compact() {
        launchSession { [weak self] session in
            let result = try await session.api.postJSON("/api/compact")
            if let result, result.has("ok"), !result.bool("ok", true) {
                throw XgrassError.node(result.str("error", "压缩失败"))
            }
            _ = self
        }
    }

    func setMode(active: Bool) {
        launchSession { [weak self] session in
            guard let result = try await session.api.postJSON("/api/mode", body: ["active": .bool(active)]) else { return }
            var next = self?.state ?? ChatState()
            next.planModeActive = result.bool("active", active)
            next.planModePending = result.bool("pending")
            self?.publish(next)
        }
    }

    func answerApproval(requestId: String, allowed: Bool, always: Bool = false) {
        launchSession(removeOnSuccess: { [weak self] in
            guard let self else { return }
            var next = self.state
            next.approvals.removeAll { $0.requestId == requestId }
            self.publish(next)
        }) { session in
            _ = try await session.api.postJSON("/api/approval", body: [
                "requestId": .string(requestId), "allowed": .bool(allowed), "always": .bool(always)])
        }
    }

    func answerQuestion(requestId: String, answers: [QuestionAnswer]) {
        launchSession(removeOnSuccess: { [weak self] in
            guard let self else { return }
            var next = self.state
            next.questions.removeAll { $0.requestId == requestId }
            self.publish(next)
        }) { session in
            _ = try await session.api.postJSON("/api/question", body: [
                "requestId": .string(requestId),
                "answers": .array(answers.map { .object(["id": .string($0.id), "selected": .array($0.selected.map { .string($0) })]) })])
        }
    }

    func cancelQuestion(requestId: String) {
        launchSession(removeOnSuccess: { [weak self] in
            guard let self else { return }
            var next = self.state
            next.questions.removeAll { $0.requestId == requestId }
            self.publish(next)
        }) { session in
            _ = try await session.api.postJSON("/api/question", body: ["requestId": .string(requestId), "cancelled": true])
        }
    }

    func answerPlanReview(requestId: String, approved: Bool, feedback: String? = nil) {
        launchSession(removeOnSuccess: { [weak self] in
            guard let self else { return }
            var next = self.state
            next.planReviews.removeAll { $0.requestId == requestId }
            self.publish(next)
        }) { session in
            var body: JSONValue = ["requestId": .string(requestId), "approved": .bool(approved)]
            if let feedback, !feedback.isEmpty { body.set("feedback", .string(feedback)) }
            _ = try await session.api.postJSON("/api/plan-review", body: body)
        }
    }

    func loadOlder() {
        guard let session = nodeManager.current else { return }
        requestOlder(session, gen: session.generation, silent: true)
    }

    private func requestOlder(_ session: NodeSession, gen: Int64, silent: Bool) {
        guard gen == activeGeneration, olderCursorInFlight == nil,
              !state.loadingOlder, state.hasMore, let cursor = state.beforeSeq else { return }
        olderCursorInFlight = cursor
        var next = state
        next.loadingOlder = true
        next.historyError = nil
        publish(next)
        Task {
            do {
                guard let raw = try await session.api.getJSON("/api/history?beforeSeq=\(cursor)") else {
                    if self.isActive(gen) {
                        self.olderCursorInFlight = nil
                        var s = self.state
                        s.loadingOlder = false
                        if !silent { s.historyError = "历史响应为空" }
                        self.publish(s)
                    }
                    return
                }
                guard self.isActive(gen) else { return }
                self.olderCursorInFlight = nil
                self.publish(ChatReducer.prependHistory(self.state, payload: HistoryPayload.from(raw), pageBoundary: cursor))
            } catch let error as XgrassError {
                if error.isNodeAuthRejected, self.isActive(gen) {
                    self.olderCursorInFlight = nil
                    self.nodeManager.reportAuthFailure(gen, status: 401)
                    return
                }
                if self.isActive(gen) {
                    self.olderCursorInFlight = nil
                    var s = self.state
                    s.loadingOlder = false
                    if !silent { s.historyError = self.friendlyError(error) }
                    self.publish(s)
                }
            } catch {
                if self.isActive(gen) {
                    self.olderCursorInFlight = nil
                    var s = self.state
                    s.loadingOlder = false
                    if !silent { s.historyError = self.friendlyError(error) }
                    self.publish(s)
                }
            }
        }
    }

    func retryHistory() {
        guard let session = nodeManager.current else { return }
        var next = state
        next.loadingHistory = true
        next.historyError = nil
        publish(next)
        buffering = true
        initialBuffer.removeAll()
        historyLoaded = false
        Task { await loadInitialHistory(session) }
    }

    private func launchSession(removeOnSuccess: (() -> Void)? = nil, block: @escaping (NodeSession) async throws -> Void) {
        guard let session = nodeManager.current else { return }
        let gen = session.generation
        Task {
            do {
                try await block(session)
                if self.isActive(gen) { removeOnSuccess?() }
            } catch let error as XgrassError {
                if error.isNodeAuthRejected {
                    if self.isActive(gen) { self.nodeManager.reportAuthFailure(gen, status: 401) }
                } else if self.isActive(gen) {
                    var next = self.state; next.submitError = self.friendlyError(error); self.publish(next)
                }
            } catch {
                if self.isActive(gen) {
                    var next = self.state; next.submitError = self.friendlyError(error); self.publish(next)
                }
            }
        }
    }

    private func restoreFailedSend(_ gen: Int64, text: String, files: [PendingAttachment], error: Error) {
        guard isActive(gen) else { return }
        var next = state
        next.entries.removeAll { entry in
            guard case .user(let u) = entry else { return false }
            return u.serverId == nil && u.text == text && u.id.hasPrefix("local-")
        }
        next.submitting = false
        next.submitError = friendlyError(error)
        if next.draft.isEmpty { next.draft = text }
        if next.draftAttachments.isEmpty { next.draftAttachments = files }
        publish(next)
    }

    private func friendlyError(_ error: Error) -> String {
        if let e = error as? XgrassError {
            if e.status == 401 { return "节点返回 401，已暂停自动重试；保存的 Key 未删除" }
            if e.status == 403 { return "权限不足（403）" }
            if e.certificate { return "节点 TLS 证书不受信任" }
            return e.message.isEmpty ? "操作失败" : e.message
        }
        if let e = error as? ServerError { return e.message.isEmpty ? "操作失败" : e.message }
        return error.localizedDescription
    }
}

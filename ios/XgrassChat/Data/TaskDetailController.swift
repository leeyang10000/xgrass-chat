import Foundation
import Combine

@MainActor
final class TaskDetailController: ObservableObject {
    struct State: Equatable {
        var taskId: Int
        var generation: Int64 = 0
        var payload: TaskPreviewPayload? = nil
        var entries: [ChatEntry] = []
        var loading = true
        var error: String? = nil
        var notFound = false
        var forbidden = false
        var status = ""
        var pendingQuestion: QuestionAsk? = nil
        var summaryTitle: String? = nil
        var summary: String? = nil
        var summaryFiles: [PresentedFile] = []
        var summaryCitations: [Citation] = []
        var retryText: String? = nil
        var live = false
        /// Outline (`view=outline`) has been accepted. Execution waits on this,
        /// matching Tauri `full` — hint/meta must not look like an empty transcript.
        var full = false
        var loadingProcess: Set<Int> = []
        var processErrors: [Int: String] = [:]
        var draft: String = ""
        var planModeActive = false
        var localSendTick: UInt64 = 0
        var title = ""
        /// First message of a draft is being delivered.
        var starting = false

        var isDraft: Bool { TaskDraft.isDraft(status) }
        var showsDraftHint: Bool { isDraft && entries.isEmpty }
        var canInterrupt: Bool { !isDraft && (payload?.subAgentId ?? 0) > 0 }

        func headerTitle(locale: String) -> String {
            let trimmed = title.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty { return trimmed }
            return locale == "en" ? "Task #\(taskId)" : "任务 #\(taskId)"
        }

        func headerSubtitle(locale: String) -> String {
            let label = statusLabel(status, locale: locale)
            guard !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return label }
            return [label, "#\(taskId)"].filter { !$0.isEmpty }.joined(separator: " · ")
        }

        var latestTodos: [TodoItem] {
            entries.compactMap(\.assistant).flatMap(\.tools)
                .filter { $0.name == "todo_write" && !$0.todos.isEmpty }
                .last?.todos ?? []
        }

        var latestWorkerSummary: WorkerSummaryCard? {
            entries.reversed().compactMap(\.assistant).compactMap(\.workerSummary).first
        }

        var latestFailure: String? {
            entries.reversed().compactMap(\.assistant).compactMap(\.error).first
        }

        func asChatState() -> ChatState {
            let transcript = entries
            // A draft has no transcript, so its composer opens before outline lands.
            let loadingTranscript = !isDraft &&
                ((loading && payload == nil) || (!full && error == nil && transcript.isEmpty))
            var chat = ChatState()
            chat.entries = transcript
            chat.busy = !isDraft && (live || status == "running" || status == "retrying")
            chat.submitting = starting
            chat.streamStatus = chat.busy ? "open" : "idle"
            chat.streamGeneration = generation
            if let pendingQuestion, !isDraft { chat.questions = [pendingQuestion] }
            chat.todos = latestTodos
            chat.planModeActive = planModeActive
            chat.draft = draft
            chat.localSendTick = localSendTick
            chat.historyError = payload != nil ? error : nil
            chat.loadingHistory = loadingTranscript
            chat.notice = nil
            return chat
        }
    }

    @Published private(set) var state: State

    private let taskId: Int
    private let chat: ChatController
    private let repository: TaskRepository
    private let nodeManager: NodeSessionManager
    private let store: SecureStore
    private var listenerId: UUID?
    private var loadingInitial = true
    private var buffered: [ChatEvent] = []
    private var pendingRefetch = false
    private var started = false
    private var counter = 0
    private var turnCache: [Int: TaskPreviewTurnPayload] = [:]
    private var turnTasks: [Int: Task<Void, Never>] = [:]
    private var loadTask: Task<Void, Never>?
    private var metaTask: Task<Void, Never>?
    /// This screen has shown the task as a draft.
    private var wasDraft = false
    /// The draft was started but no snapshot has confirmed it yet.
    private var awaitingStart = false
    private var liveConfirmedStart = false
    private var startEcho: UserEntry?
    private var startRefresh: Task<Void, Never>?
    private var modeTouched = false
    /// First message already loaded from the host before its live echo arrived.
    private var expectedEcho: String?
    private var sawStartMessage = false
    private static let echoId = "task-draft-echo"

    init(taskId: Int, chat: ChatController, repository: TaskRepository,
         nodeManager: NodeSessionManager, store: SecureStore) {
        self.taskId = taskId
        self.chat = chat
        self.repository = repository
        self.nodeManager = nodeManager
        self.store = store
        self.state = State(taskId: taskId, draft: Self.restoreDraft(store: store, nodeId: nodeManager.current?.harnessId, taskId: taskId))
    }

    private var draftKey: String {
        guard let nodeId = nodeManager.current?.harnessId, !nodeId.isEmpty else { return "" }
        return ComposerCommands.taskComposerDraftKey(nodeId: nodeId, taskId: taskId)
    }

    private static func restoreDraft(store: SecureStore, nodeId: String?, taskId: Int) -> String {
        guard let nodeId, !nodeId.isEmpty else { return "" }
        let key = ComposerCommands.taskComposerDraftKey(nodeId: nodeId, taskId: taskId)
        return ComposerCommands.decodeDraft(store.getPref(key, default: "")).text
    }

    func updateDraft(_ text: String) {
        state.draft = text
        guard !draftKey.isEmpty else { return }
        store.setPref(draftKey, ComposerCommands.encodeDraft(ComposerDraftSnapshot(text: text)))
    }

    private var boundGeneration: Int64 {
        state.generation != 0 ? state.generation : nodeManager.currentGeneration()
    }

    private var connectionChanged: Bool {
        state.generation != 0 && !nodeManager.isCurrent(state.generation)
    }

    @discardableResult
    func sendDraft() -> Bool {
        let text = state.draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return false }
        if state.isDraft { return startDraft(text) }
        let plan = state.planModeActive
        updateDraft("")
        state.localSendTick &+= 1
        Task { [weak self] in
            guard let self else { return }
            do {
                try await self.repository.sendTaskMessage(self.taskId, text: text, plan: plan)
            } catch {
                self.state.error = Self.friendly(error)
                if self.state.draft.isEmpty { self.updateDraft(text) }
            }
        }
        return true
    }

    private func startDraft(_ raw: String) -> Bool {
        guard !state.starting else { return false }
        guard !connectionChanged else {
            state.error = "连接已切换，任务详情已失效"
            return false
        }
        var text = raw
        var plan = state.planModeActive
        var switchMode = false
        if ComposerCommands.parseCompactCommand(raw) != nil {
            updateDraft("")
            compactTask()
            return true
        }
        if let command = ComposerCommands.parseModeCommand(raw) {
            if command.text.isEmpty {
                updateDraft("")
                if command.active != state.planModeActive { togglePlanMode() }
                return true
            }
            text = command.text
            plan = command.active
            switchMode = command.active != state.planModeActive
        }
        let gen = boundGeneration
        updateDraft("")
        state.error = nil
        state.starting = true
        state.localSendTick &+= 1
        let echo = UserEntry(id: Self.echoId, text: text,
                             timestamp: Int64(Date().timeIntervalSince1970 * 1000), plan: plan)
        startEcho = echo
        awaitingStart = true
        liveConfirmedStart = false
        state.entries.append(.user(echo))
        let repository = self.repository
        let taskId = self.taskId
        Task { [weak self] in
            do {
                guard repository.isCurrent(gen) else {
                    throw XgrassError(message: "连接已切换，旧响应已丢弃", code: "stale_connection", aborted: true, stale: true)
                }
                if switchMode {
                    let mode = try await repository.setTaskMode(taskId, active: plan)
                    self?.modeTouched = true
                    self?.state.planModeActive = mode.bool("active", plan)
                    guard repository.isCurrent(gen) else {
                        throw XgrassError(message: "连接已切换，旧响应已丢弃", code: "stale_connection", aborted: true, stale: true)
                    }
                }
                try await repository.sendTaskMessage(taskId, text: text, plan: plan)
                // The list refreshes even if this screen was closed meanwhile.
                repository.noteDraftStarted(taskId, generation: gen, text: text)
                guard let self, repository.isCurrent(gen) else { return }
                self.state.starting = false
                if self.state.isDraft {
                    self.markStarted(status: "running", text: text, title: "")
                }
                self.scheduleStartRefresh()
            } catch {
                guard let self else { return }
                self.state.starting = false
                guard repository.isCurrent(gen) else { return }
                if !self.liveConfirmedStart && self.state.isDraft {
                    self.awaitingStart = false
                    self.startEcho = nil
                    self.state.entries.removeAll { $0.id == Self.echoId }
                }
                self.state.error = Self.friendly(error)
                if self.state.draft.isEmpty { self.updateDraft(text) }
            }
        }
        return true
    }

    private func markStarted(status: String, text: String, title: String) {
        state.status = status
        state.live = ["running", "waiting_user", "retrying"].contains(status)
        let body = text.isEmpty ? (startEcho?.text ?? "") : text
        if state.payload?.taskText.isEmpty == true { state.payload?.taskText = body }
        if !title.isEmpty {
            state.title = title
        } else {
            let provisional = TaskDraft.provisionalTitle(body)
            if !provisional.isEmpty { state.title = provisional }
        }
    }

    /// Refetch title, status and transcript after a draft starts.
    private func scheduleStartRefresh() {
        guard started, startRefresh == nil else { return }
        let gen = state.generation
        startRefresh = Task { [weak self] in
            guard let self else { return }
            defer { if !Task.isCancelled { self.startRefresh = nil } }
            let delays = [0] + self.repository.draftRefreshDelays
            for delay in delays {
                if delay > 0 { try? await Task.sleep(nanoseconds: delay * 1_000_000) }
                guard !Task.isCancelled, self.started, self.nodeManager.isCurrent(gen) else { return }
                await self.load(silent: true, allowRefetch: false, keepOnError: true)
                guard !Task.isCancelled, self.nodeManager.isCurrent(gen) else { return }
                if !self.awaitingStart { break }
            }
            if self.awaitingStart {
                // Out of patience: a live-confirmed start stays, otherwise trust the host.
                self.awaitingStart = false
                if !self.liveConfirmedStart {
                    self.startEcho = nil
                    await self.load(silent: true, allowRefetch: false, keepOnError: true)
                }
            }
        }
    }

    func togglePlanMode() {
        let next = !state.planModeActive
        modeTouched = true
        Task { [weak self] in
            guard let self else { return }
            do {
                let raw = try await self.repository.setTaskMode(self.taskId, active: next)
                self.state.planModeActive = raw.bool("active", next)
            } catch {
                self.state.error = Self.friendly(error)
            }
        }
    }

    func compactTask() {
        Task { [weak self] in
            guard let self else { return }
            do { try await self.repository.compactTask(self.taskId) }
            catch { self.state.error = Self.friendly(error) }
        }
    }

    func interruptSubAgent() {
        let id = state.payload?.subAgentId ?? 0
        guard id > 0, state.canInterrupt else { return }
        Task { [weak self] in
            guard let self else { return }
            do { try await self.repository.interruptSubAgent(id) }
            catch { self.state.error = Self.friendly(error) }
        }
    }

    func start() {
        guard !started else { return }
        started = true
        let gen = nodeManager.currentGeneration()
        let known = repository.knownTask(taskId)
        let hint = known.flatMap { TaskDraft.isDraft($0.status) ? TaskPreview.hintToPayload($0) : nil }
            ?? TaskPreview.hintToPayload(taskId: taskId, chat: chat.state)
        state.generation = gen
        state.payload = hint
        state.status = hint?.status ?? state.status
        state.title = (hint?.title.isEmpty == false ? hint?.title : known?.title) ?? state.title
        if state.isDraft { wasDraft = true }
        state.full = false
        state.loading = hint == nil
        if state.draft.isEmpty {
            state.draft = Self.restoreDraft(store: store, nodeId: nodeManager.current?.harnessId, taskId: taskId)
        }
        listenerId = chat.addEventListener { [weak self] eventGen, event in
            self?.receive(generation: eventGen, event)
        }
        loadTask = Task { await load(silent: false, allowRefetch: true) }
    }

    func receive(generation: Int64, _ event: ChatEvent) {
        guard generation == nodeManager.currentGeneration(), matches(event) else { return }
        if wasDraft && generation != state.generation { return }
        if loadingInitial {
            buffered.append(event)
        } else {
            applyLive(event)
        }
    }

    func calibrate() {
        guard started else { return }
        loadTask?.cancel()
        loadTask = Task { await load(silent: true, allowRefetch: false) }
    }

    func retry() {
        state.loading = state.payload == nil
        state.full = false
        state.error = nil
        state.notFound = false
        state.forbidden = false
        loadTask?.cancel()
        loadTask = Task { await load(silent: false, allowRefetch: true) }
    }

    func loadKbPage(docId: String, pageNo: Int) async throws -> KbPage {
        try await repository.loadKbPage(docId: docId, pageNo: pageNo)
    }

    func close() {
        if let listenerId { chat.removeEventListener(listenerId) }
        listenerId = nil
        loadTask?.cancel()
        metaTask?.cancel()
        startRefresh?.cancel()
        startRefresh = nil
        turnTasks.values.forEach { $0.cancel() }
        turnTasks.removeAll()
        turnCache.removeAll()
        started = false
    }

    func revealProcess(_ entry: AssistantEntry) {
        guard started else { return }
        let seqs = entry.processSeqs
        guard !seqs.isEmpty else { return }
        let gen = nodeManager.currentGeneration()
        for seq in seqs {
            if let cached = turnCache[seq] {
                if gen == nodeManager.currentGeneration() {
                    applyTurnResult(entryId: entry.id, seq: seq, turn: cached)
                    state.loadingProcess.remove(seq)
                    state.processErrors.removeValue(forKey: seq)
                }
                continue
            }
            if turnTasks[seq] != nil { continue }
            state.loadingProcess.insert(seq)
            state.processErrors.removeValue(forKey: seq)
            let job = Task { [weak self] in
                guard let self else { return }
                do {
                    let turn = try await self.repository.loadTurn(taskId: self.taskId, seq: seq)
                    guard gen == self.nodeManager.currentGeneration() else { return }
                    self.turnCache[seq] = turn
                    self.applyTurnResult(entryId: entry.id, seq: seq, turn: turn)
                    self.state.loadingProcess.remove(seq)
                    self.state.processErrors.removeValue(forKey: seq)
                } catch is CancellationError {
                    self.state.loadingProcess.remove(seq)
                } catch {
                    if gen == self.nodeManager.currentGeneration() {
                        self.state.loadingProcess.remove(seq)
                        self.state.processErrors[seq] = Self.friendly(error)
                    }
                }
                self.turnTasks.removeValue(forKey: seq)
            }
            turnTasks[seq] = job
        }
    }

    func retryProcess(_ entry: AssistantEntry, seq: Int) {
        state.processErrors.removeValue(forKey: seq)
        var copy = entry
        copy.processSeqs = [seq]
        copy.processPending = true
        revealProcess(copy)
    }

    nonisolated static func hintToPayload(taskId: Int, chat: ChatState) -> TaskPreviewPayload? {
        TaskPreview.hintToPayload(taskId: taskId, chat: chat)
    }

    nonisolated static func resumeIfRunning(_ entries: [ChatEntry], status: String) -> [ChatEntry] {
        guard status == "running" || status == "waiting_user" || status == "retrying" else { return entries }
        guard let last = entries.lastIndex(where: { $0.assistant != nil }) else { return entries }
        guard var assistant = entries[last].assistant else { return entries }
        if assistant.live && !assistant.finalized && assistant.stopReason != "interrupted" && assistant.stopReason != "aborted" {
            return entries
        }
        var next = entries
        next[last] = .assistant(Presentation.reopenLiveAssistant(assistant))
        return next
    }

    nonisolated static func skipDuplicateTaskUser(_ entries: [ChatEntry], taskText: String) -> [ChatEntry] {
        let trimmed = taskText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return entries }
        guard let first = entries.firstIndex(where: { $0.isUser }),
              case .user(let user) = entries[first],
              user.text.trimmingCharacters(in: .whitespacesAndNewlines) == trimmed else { return entries }
        var next = entries
        next.remove(at: first)
        return next
    }

    private func load(silent: Bool, allowRefetch: Bool, keepOnError: Bool = false) async {
        let gen = nodeManager.currentGeneration()
        loadingInitial = true
        if !silent {
            if state.payload == nil {
                state.loading = true
            }
            state.error = nil
            state.notFound = false
            state.forbidden = false
        }
        // Layer 2: meta in parallel only when the chat card did not seed a hint.
        let wantsMeta = state.payload == nil
        if wantsMeta {
            metaTask?.cancel()
            metaTask = Task { [weak self] in
                guard let self else { return }
                do {
                    let meta = try await self.repository.loadMeta(taskId: self.taskId)
                    guard gen == self.nodeManager.currentGeneration(), meta.taskId > 0 else { return }
                    let next = TaskPreview.applyPreviewResponse(
                        PreviewLoadState(payload: self.state.payload, full: self.state.full),
                        incoming: meta, incomingFull: false)
                    guard next.payload != nil else { return }
                    self.state.payload = next.payload
                    self.state.full = next.full
                    self.state.generation = gen
                    if let status = next.payload?.status, !status.isEmpty { self.state.status = status }
                    if let accepted = next.payload { self.adoptMetadata(accepted) }
                } catch { }
            }
        }
        do {
            // Layer 3: outline transcript (no tool bodies).
            var payload = try await repository.loadOutline(taskId: taskId)
            metaTask?.cancel()
            guard gen == nodeManager.currentGeneration() else { return }
            if wasDraft && payload.title.isEmpty && !TaskDraft.isDraft(payload.status) {
                let page = try? await repository.listTasks(beforeId: nil)
                guard gen == nodeManager.currentGeneration() else { return }
                if let card = page?.tasks.first(where: { $0.taskId == taskId }), !TaskDraft.isDraft(card.status) {
                    payload.title = card.title
                }
                if payload.title.isEmpty { payload.title = TaskDraft.provisionalTitle(payload.taskText) }
            }
            if awaitingStart && TaskDraft.isDraft(payload.status) {
                // Snapshot predates the first message; keep what is on screen.
                if state.payload == nil || !state.full {
                    state.payload = payload
                    adoptMetadata(payload)
                }
                state.full = true
                state.loading = false
                loadingInitial = false
                let pending = buffered
                buffered.removeAll()
                for event in pending { applyLive(event) }
                return
            }
            let accepted = TaskPreview.applyPreviewResponse(
                PreviewLoadState(payload: state.payload, full: state.full),
                incoming: payload, incomingFull: true)
            var entries = TaskPreview.attachTrailingSummary(
                applyCachedTurns(Self.resumeIfRunning(
                    ChatReducer.fromHistory(
                        HistoryPayload(messages: payload.messages, schedules: [], hasMore: false, beforeSeq: nil, raw: .object([:])),
                        generation: gen
                    ).entries,
                    status: payload.status
                ), gen: gen),
                payload: payload
            )
            if wasDraft && !TaskDraft.isDraft(payload.status) {
                if awaitingStart, !sawStartMessage, let first = entries.first(where: \.isUser)?.user {
                    expectedEcho = first.text.trimmingCharacters(in: .whitespacesAndNewlines)
                }
                awaitingStart = false
                entries = reconcileStartEcho(entries, status: payload.status)
                repository.syncStartedDraft(payload, generation: gen)
            }
            adoptMetadata(payload)
            state.generation = gen
            state.payload = accepted.payload
            state.full = accepted.full
            state.entries = entries
            state.loading = false
            state.error = nil
            state.notFound = false
            state.forbidden = false
            state.status = payload.status
            state.pendingQuestion = payload.pendingQuestion
            if let summary = payload.summary { state.summary = summary }
            if let title = payload.summaryTitle { state.summaryTitle = title }
            if !payload.summaryFiles.isEmpty { state.summaryFiles = payload.summaryFiles }
            if !payload.summaryCitations.isEmpty { state.summaryCitations = payload.summaryCitations }
            state.live = ["running", "waiting_user", "retrying"].contains(payload.status)
            loadingInitial = false
            for case let .assistant(assistant) in entries where assistant.live && assistant.processPending {
                revealProcess(assistant)
            }
            let pending = buffered
            buffered.removeAll()
            for event in pending { applyLive(event) }
            if !pending.isEmpty, allowRefetch, !pendingRefetch {
                pendingRefetch = true
                loadTask = Task {
                    await self.load(silent: true, allowRefetch: false)
                    self.pendingRefetch = false
                }
            }
        } catch {
            metaTask?.cancel()
            guard gen == nodeManager.currentGeneration() else { return }
            loadingInitial = false
            if keepOnError {
                let pending = buffered
                buffered.removeAll()
                for event in pending { applyLive(event) }
                return
            }
            buffered.removeAll()
            let mapped = error as? XgrassError
            state.loading = false
            state.live = false
            state.notFound = mapped?.status == 404
            state.forbidden = mapped?.status == 403
            state.error = Self.friendly(error)
        }
    }

    private func adoptMetadata(_ payload: TaskPreviewPayload) {
        if !payload.title.isEmpty { state.title = payload.title }
        if TaskDraft.isDraft(payload.status) {
            wasDraft = true
            if !modeTouched, let active = payload.planModeActive { state.planModeActive = active }
        }
    }

    /// Keep the locally echoed first message until the host transcript has one.
    private func reconcileStartEcho(_ entries: [ChatEntry], status: String) -> [ChatEntry] {
        let active = ["pending", "running", "waiting_user", "retrying"].contains(status)
        var next = entries
        if active, !next.contains(where: { $0.assistant != nil }),
           let live = state.entries.last, live.assistant?.live == true {
            next.append(live)
        }
        guard let echo = startEcho else { return next }
        if next.contains(where: \.isUser) {
            startEcho = nil
            return next
        }
        if !active { startEcho = nil }
        return [.user(echo)] + next
    }

    private func matches(_ event: ChatEvent) -> Bool {
        switch event.type {
        case "subagent", "subagent-settled", "subagent-summary":
            guard let agent = event.agent else { return false }
            let id = agent.has("taskId") ? agent.intOrNull("taskId") : agent.intOrNull("task_id")
            return id == taskId
        case "subagent-report":
            return event.taskId == taskId || event.taskReport?.taskId == taskId
        default:
            return false
        }
    }

    private func applyLive(_ event: ChatEvent) {
        if state.isDraft, event.type == "subagent", let agent = event.agent {
            if agent.str("event") == "mode" {
                modeTouched = true
                state.planModeActive = agent.bool("active", state.planModeActive)
                return
            }
            guard let next = TaskDraft.startedStatus(agent) else {
                // Unrecognized change: ask the host what the task is now.
                if !TaskDraft.isDraft(agent.str("status")), !state.starting {
                    scheduleStartRefresh()
                }
                return
            }
            awaitingStart = true
            liveConfirmedStart = true
            let text = TaskDraft.eventTask(agent)
            let title = TaskDraft.eventTitle(agent)
            markStarted(status: next, text: text, title: title)
            let subAgentId = agent.int("subAgentId")
            if subAgentId > 0 { state.payload?.subAgentId = subAgentId }
            repository.noteDraftStarted(taskId, generation: state.generation, status: next,
                                        text: text.isEmpty ? (startEcho?.text ?? "") : text, title: title)
            applyAgent(event)
            scheduleStartRefresh()
            return
        }
        if awaitingStart, event.agent?.str("event") != "mode" {
            liveConfirmedStart = true
            if event.type == "subagent", let agent = event.agent {
                let title = TaskDraft.eventTitle(agent)
                if !title.isEmpty { state.title = title }
                if state.payload?.taskText.isEmpty == true {
                    let text = TaskDraft.eventTask(agent)
                    state.payload?.taskText = text
                    let shown = TaskDraft.provisionalTitle(text)
                    if title.isEmpty && !shown.isEmpty { state.title = shown }
                }
            }
        }
        switch event.type {
        case "subagent-summary":
            guard let agent = event.agent, let text = agent.strOrNull("summary"), !text.isEmpty else { return }
            if let title = agent.strOrNull("title") { state.summaryTitle = title }
            state.summary = text
            let files = agent.objects("files").compactMap { presentedFileFrom($0) }
            if !files.isEmpty { state.summaryFiles = files }
            let snapshot = Citation.parse(agent.arr("citations"))
            let fallback = state.entries.reversed().compactMap(\.assistant).first?.citations ?? []
            let citations = snapshot.isEmpty ? fallback : snapshot
            state.summaryCitations = citations
            state.entries = TaskPreview.applyWorkerSummary(
                state.entries,
                summary: WorkerSummaryCard(title: agent.strOrNull("title"), summary: text, files: files, citations: citations)
            )
        case "subagent-settled":
            guard let agent = event.agent else { return }
            let reason = agent.str("stopReason")
            let status: String
            switch reason {
            case "completed": status = "completed"
            case "interrupted": status = "interrupted"
            case "", "sleeping": status = "sleeping"
            default: status = "failed"
            }
            state.entries = settleLive(state.entries, stopReason: reason.isEmpty ? "stop" : reason)
            state.status = status
            state.retryText = nil
            state.live = false
            state.pendingQuestion = nil
            loadTask = Task { await load(silent: true, allowRefetch: false) }
        case "subagent-report":
            let report = event.taskReport
            switch report?.status {
            case "failed": state.status = "failed"
            case "interrupted": state.status = "interrupted"
            default: state.status = "completed"
            }
            if let summary = report?.summary, !summary.isEmpty {
                state.summary = summary
            } else if !event.summary.isEmpty {
                state.summary = event.summary
            }
            if let title = report?.title { state.summaryTitle = title }
            if !event.files.isEmpty { state.summaryFiles = event.files }
            let snapshot = report?.citations ?? []
            let fallback = state.entries.reversed().compactMap(\.assistant).first?.citations ?? []
            let citations = snapshot.isEmpty ? fallback : snapshot
            if !citations.isEmpty { state.summaryCitations = citations }
            state.entries = TaskPreview.applyWorkerSummary(
                state.entries,
                summary: WorkerSummaryCard(title: report?.title ?? state.summaryTitle,
                                           summary: report?.summary ?? state.summary ?? "",
                                           files: event.files.isEmpty ? state.summaryFiles : event.files,
                                           citations: citations)
            )
            state.live = false
            loadTask = Task { await load(silent: true, allowRefetch: false) }
        case "subagent":
            applyAgent(event)
        default:
            break
        }
    }

    private func applyAgent(_ event: ChatEvent) {
        guard let agent = event.agent else { return }
        let kind = agent.str("event")
        guard !kind.isEmpty else { return }
        switch kind {
        case "retry":
            let attempt = agent.int("attempt")
            let max = agent.int("maxAttempts", 1)
            let reason = agent.strOrNull("reason").map { "：\($0)" } ?? ""
            state.retryText = "第 \(attempt)/\(max) 次重试\(reason)"
            state.status = "retrying"
        case "message":
            let text = agent.str("text")
            guard !text.isEmpty else { return }
            if wasDraft {
                sawStartMessage = true
                if let expected = expectedEcho {
                    expectedEcho = nil
                    if expected == text.trimmingCharacters(in: .whitespacesAndNewlines) { return }
                }
            }
            state.entries = state.entries.map { entry in
                guard var assistant = entry.assistant, assistant.live else { return entry }
                assistant.live = false
                assistant.finalized = true
                assistant.stopReason = "aborted"
                return .assistant(assistant)
            }
            counter += 1
            var entry = UserEntry(id: "task-user-\(counter)", text: text, timestamp: Int64(Date().timeIntervalSince1970 * 1000))
            if let echo = startEcho, let index = state.entries.firstIndex(where: { $0.id == Self.echoId }) {
                entry.plan = echo.plan
                state.entries[index] = .user(entry)
                startEcho?.text = text
            } else {
                if wasDraft, startEcho == nil, !state.entries.contains(where: \.isUser) { startEcho = entry }
                state.entries.append(.user(entry))
            }
            state.status = "running"
            state.live = true
        case "turn-start":
            if state.status != "waiting_user" { state.status = "running" }
            state.live = true
        case "text-delta":
            let delta = agent.str("text")
            guard !delta.isEmpty else { return }
            updateLive { assistant in
                var next = assistant
                next.text += delta
                next.thinkingRunning = false
                next.retryText = nil
                return next
            }
            state.status = "running"
            state.retryText = nil
            state.live = true
        case "reasoning-delta":
            let delta = agent.str("text")
            guard !delta.isEmpty else { return }
            updateLive { assistant in
                var next = assistant
                next.thinking += delta
                next.thinkingRunning = true
                return next
            }
            state.status = "running"
            state.live = true
        case "tool-start":
            let name = agent.str("tool", "tool")
            let id = agent.str("toolCallId").isEmpty ? { counter += 1; return "child-tool-\(counter)" }() : agent.str("toolCallId")
            let args = agent.obj("args") ?? .object([:])
            updateLive { assistant in
                var next = assistant
                if let index = next.tools.firstIndex(where: { $0.id == id }) {
                    next.tools[index].name = name
                    next.tools[index].args = args
                    next.tools[index].running = true
                } else {
                    next.tools.append(ToolUI(id: id, name: name, args: args, running: true))
                }
                return next
            }
            state.status = "running"
            state.live = true
        case "tool-end":
            let id = agent.str("toolCallId")
            guard !id.isEmpty else { return }
            let content = agent.str("content")
            let details = agent.obj("details")
            let todos = ChatReducer.parseTodos(details)
            let files = details?.objects("files").compactMap { presentedFileFrom($0) } ?? []
            let toolCitations = Citation.parse(details?.arr("citations") ?? [])
            updateLive { assistant in
                var next = assistant
                var found = false
                next.tools = next.tools.map { tool in
                    guard tool.id == id else { return tool }
                    found = true
                    var updated = tool
                    updated.content = content.isEmpty ? tool.content : content
                    updated.isError = agent.bool("isError") || agent.bool("is_error")
                    updated.running = false
                    if !todos.isEmpty { updated.todos = todos }
                    if !toolCitations.isEmpty { updated.citations = toolCitations }
                    return updated
                }
                if !found {
                    next.tools.append(ToolUI(id: id, name: agent.str("tool"), content: content,
                                             isError: agent.bool("isError") || agent.bool("is_error"),
                                             running: false, todos: todos, citations: toolCitations))
                }
                next.presented = mergePresentedFiles(next.presented, files)
                next.citations = mergeDirectCitations(next.citations, toolCitations)
                return next
            }
            state.status = "running"
        case "error":
            let message = agent.str("message")
            updateLive { assistant in
                var next = assistant
                next.error = message
                return next
            }
        case "workspace-changes":
            let count = agent.obj("workspaceChanges")?.arr("files").count ?? 0
            if count > 0 {
                updateLive { assistant in
                    var next = assistant
                    next.notice = "工作区变更：\(count) 个文件"
                    return next
                }
            }
        case "turn-end":
            let reason = agent.str("reason", "stop")
            let now = Int64(Date().timeIntervalSince1970 * 1000)
            state.entries = state.entries.map { entry in
                guard var assistant = entry.assistant, assistant.live else { return entry }
                assistant.live = false
                assistant.finalized = true
                assistant.stopReason = reason
                assistant.thinkingRunning = false
                assistant.durationMs = max(1, now - assistant.timestamp)
                return .assistant(assistant)
            }
            state.live = false
            if state.status != "waiting_user" { state.status = "running" }
        case "waiting-user":
            let questions = agent.objects("questions").enumerated().map { index, raw -> QuestionSpec in
                var spec = QuestionSpec.from(raw)
                if spec.id.isEmpty { spec.id = "q\(index + 1)" }
                return spec
            }
            updateLive { assistant in
                var next = assistant
                next.live = true
                next.finalized = false
                return next
            }
            state.status = "waiting_user"
            state.pendingQuestion = QuestionAsk(requestId: agent.strOrNull("requestId").flatMap { $0.isEmpty ? nil : $0 } ?? "live", questions: questions)
            state.live = true
        case "question-answered", "question-unanswered":
            state.status = "running"
            state.pendingQuestion = nil
        default:
            break
        }
    }

    private func updateLive(_ transform: (AssistantEntry) -> AssistantEntry) {
        if let index = state.entries.lastIndex(where: { $0.assistant?.live == true && $0.assistant?.finalized == false }),
           let assistant = state.entries[index].assistant {
            state.entries[index] = .assistant(transform(assistant))
            return
        }
        counter += 1
        let base = AssistantEntry(id: "child-live-\(counter)", timestamp: Int64(Date().timeIntervalSince1970 * 1000),
                                  live: true, finalized: false)
        state.entries.append(.assistant(transform(base)))
    }

    private func settleLive(_ entries: [ChatEntry], stopReason: String) -> [ChatEntry] {
        let now = Int64(Date().timeIntervalSince1970 * 1000)
        return entries.map { entry in
            guard var assistant = entry.assistant, assistant.live else { return entry }
            assistant.live = false
            assistant.finalized = true
            assistant.thinkingRunning = false
            assistant.stopReason = stopReason
            assistant.durationMs = max(1, now - assistant.timestamp)
            return .assistant(assistant)
        }
    }

    private func applyTurnResult(entryId: String, seq: Int, turn: TaskPreviewTurnPayload) {
        var found = false
        state.entries = state.entries.map { item in
            guard var assistant = item.assistant, assistant.processSeqs.contains(seq),
                  item.id == entryId || !found else { return item }
            found = true
            assistant = applyTurn(assistant, turn: turn)
            return .assistant(assistant)
        }
    }

    private func applyTurn(_ entry: AssistantEntry, turn: TaskPreviewTurnPayload) -> AssistantEntry {
        var msg: JSONValue = .object([:])
        msg.set("role", .string("assistant"))
        msg.set("seq", .number(Double(turn.seq)))
        msg.set("thinking", .string(turn.thinking))
        msg.set("timestamp", .number(0))
        msg.set("tools", .array(turn.tools))
        let parsed = ChatReducer.fromHistory(
            HistoryPayload(messages: [msg], schedules: [], hasMore: false, beforeSeq: nil, raw: .object([:])),
            generation: state.generation, pageBoundary: Int.max
        ).entries.first?.assistant
        let remaining = entry.processSeqs.filter { $0 != turn.seq }
        var next = entry
        if let parsed {
            next.thinking = [entry.thinking, parsed.thinking].filter { !$0.isEmpty }.joined(separator: "\n")
            let existing = Set(entry.tools.map(\.id))
            next.tools = entry.tools + parsed.tools.filter { !existing.contains($0.id) }
            if !parsed.planCards.isEmpty { next.planCards = parsed.planCards }
            var seenTasks = Set(entry.taskCards.map(\.taskId))
            next.taskCards = entry.taskCards + parsed.taskCards.filter { seenTasks.insert($0.taskId).inserted }
            next.taskReports = entry.taskReports + parsed.taskReports
            next.citations = mergeDirectCitations(entry.citations, parsed.citations)
            next.presented = mergePresentedFiles(entry.presented, parsed.presented)
            var seenCards = Set(entry.cards.map(\.id))
            next.cards = entry.cards + parsed.cards.filter { seenCards.insert($0.id).inserted }
        }
        next.processSeqs = remaining
        next.processPending = !remaining.isEmpty
        return next
    }

    private func applyCachedTurns(_ entries: [ChatEntry], gen: Int64) -> [ChatEntry] {
        entries.map { item in
            guard var assistant = item.assistant, !assistant.processSeqs.isEmpty else { return item }
            for seq in assistant.processSeqs {
                guard let cached = turnCache[seq] else { continue }
                assistant = applyTurn(assistant, turn: cached)
            }
            return .assistant(assistant)
        }
    }

    nonisolated static func friendly(_ error: Error) -> String {
        if let e = error as? XgrassError {
            if e.status == 404 { return "任务不存在或已删除" }
            if e.status == 403 { return "权限不足，无法查看该任务（403）" }
            if e.status == 401 { return "节点凭据被拒绝（401），请重新鉴权" }
            if e.code == "not_connected" { return "连接已断开，请返回后重新连接节点" }
            if e.code == "stale_connection" { return "连接已切换，任务详情已失效" }
            return e.message.isEmpty ? "加载任务失败" : e.message
        }
        return error.localizedDescription.isEmpty ? "加载任务失败" : error.localizedDescription
    }
}

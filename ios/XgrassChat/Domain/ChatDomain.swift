import Foundation

// MARK: - Presented file equivalence

func presentedPathKey(_ path: String) -> String {
    var value = path.trimmingCharacters(in: .whitespacesAndNewlines)
        .replacingOccurrences(of: "\\", with: "/")
    if value.hasPrefix("//?/") || value.hasPrefix("//./") {
        value = String(value.dropFirst(4))
    }
    let chars = Array(value)
    if chars.count >= 2, chars[1] == ":", chars[0].isLetter {
        value = String(chars[0]).uppercased() + String(value.dropFirst())
    }
    let drive = value.count >= 2 && Array(value)[1] == ":" && Array(value)[0].isLetter
    let unc = value.hasPrefix("//")
    let absolute = value.hasPrefix("/")
    var parts: [String] = []
    for part in value.split(separator: "/", omittingEmptySubsequences: false) {
        let piece = String(part)
        if piece.isEmpty || piece == "." { continue }
        if piece == "..", let last = parts.last, last != ".." {
            parts.removeLast()
            continue
        }
        parts.append(piece)
    }
    let joined = parts.joined(separator: "/")
    if unc { return "//" + String(joined.drop(while: { $0 == "/" })) }
    if !drive && absolute { return "/" + joined }
    return joined
}

private func looksWindowsPathKey(_ key: String) -> Bool {
    let chars = Array(key)
    return chars.count >= 2 && chars[1] == ":" && chars[0].isLetter
}

private func presentedBasename(_ path: String) -> String {
    path.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init) ?? path
}

func presentedPathsMatch(_ a: String, _ b: String) -> Bool {
    let left = presentedPathKey(a)
    let right = presentedPathKey(b)
    if left.isEmpty || right.isEmpty { return false }
    if left == right { return true }
    let windows = looksWindowsPathKey(left) || looksWindowsPathKey(right)
    if windows && left.lowercased() == right.lowercased() { return true }
    let longer = left.count >= right.count ? left : right
    let shorter = left.count >= right.count ? right : left
    let suffix = shorter.hasPrefix("/") ? shorter : "/" + shorter
    if windows {
        return longer.lowercased().hasSuffix(suffix.lowercased())
    }
    return longer.hasSuffix(suffix)
}

private func isAbsolutePresentedPath(_ path: String) -> Bool {
    let key = presentedPathKey(path)
    return key.hasPrefix("/") || looksWindowsPathKey(key)
}

private func preferPresentedPath(_ current: String, _ incoming: String) -> String {
    let currentAbs = isAbsolutePresentedPath(current)
    let incomingAbs = isAbsolutePresentedPath(incoming)
    if currentAbs != incomingAbs { return currentAbs ? current : incoming }
    return presentedPathKey(incoming).count > presentedPathKey(current).count ? incoming : current
}

private func samePresentedFileReference(_ a: PresentedFile, _ b: PresentedFile) -> Bool {
    if let leftTask = a.taskId, let rightTask = b.taskId, leftTask != rightTask { return false }
    if presentedPathsMatch(a.path, b.path) { return true }
    guard let leftTask = a.taskId, let rightTask = b.taskId, leftTask > 0, leftTask == rightTask else {
        return false
    }
    let left = presentedBasename(a.path)
    let right = presentedBasename(b.path)
    if left.isEmpty || right.isEmpty { return false }
    let windows = looksWindowsPathKey(presentedPathKey(a.path)) || looksWindowsPathKey(presentedPathKey(b.path))
    return windows ? left.lowercased() == right.lowercased() : left == right
}

func mergePresentedFiles(_ current: [PresentedFile], _ incoming: [PresentedFile]) -> [PresentedFile] {
    if incoming.isEmpty && current.count <= 1 { return current }
    var next: [PresentedFile] = []
    for file in current + incoming {
        guard let index = next.firstIndex(where: { samePresentedFileReference($0, file) }) else {
            next.append(file)
            continue
        }
        let existing = next[index]
        let path = preferPresentedPath(existing.path, file.path)
        let description = file.description ?? existing.description
        let taskId = file.taskId ?? existing.taskId
        if existing.path == path && existing.description == description && existing.taskId == taskId { continue }
        next[index] = PresentedFile(path: path, description: description, taskId: taskId)
    }
    return next
}

func stampPresentedTaskId(_ files: [PresentedFile], _ taskId: Int?) -> [PresentedFile] {
    guard let taskId, taskId > 0, !files.isEmpty else { return files }
    return files.map { file in
        guard file.taskId == nil else { return file }
        return PresentedFile(path: file.path, description: file.description, taskId: taskId)
    }
}

func presentedFileFrom(_ f: JSONValue) -> PresentedFile? {
    let path = f.str("path").trimmingCharacters(in: .whitespaces)
    if path.isEmpty { return nil }
    let rawTaskId = f.intOrNull("taskId")
    let taskId = rawTaskId.flatMap { $0 > 0 ? $0 : nil }
    return PresentedFile(path: path, description: f.strOrNull("description"), taskId: taskId)
}

// MARK: - Entries

struct UserEntry: Equatable, Sendable {
    let id: String
    var text: String
    var timestamp: Int64
    var attachments: [AttachmentRef] = []
    var reminder: ReminderRef? = nil
    var plan: Bool = false
    var serverId: String? = nil
}

struct ToolUI: Equatable, Sendable, Identifiable {
    var id: String
    var name: String
    var title: String? = nil
    var args: JSONValue = .object([:])
    var content: String = ""
    var isError: Bool = false
    var running: Bool = false
    var todos: [TodoItem] = []
    var citations: [Citation] = []
}

struct AssistantEntry: Equatable, Sendable {
    let id: String
    var timestamp: Int64
    var thinking: String = ""
    var thinkingRunning: Bool = false
    var text: String = ""
    /// Consecutive history replies before merge; used when folded replies = final.
    var replyParts: [String] = []
    var tools: [ToolUI] = []
    var planCards: [PlanCard] = []
    var taskCards: [TaskCard] = []
    var taskReports: [TaskReportCard] = []
    var presented: [PresentedFile] = []
    var cards: [ScheduleRecord] = []
    var error: String? = nil
    var stopReason: String = "stop"
    var durationMs: Int64 = 0
    var live: Bool = false
    var finalized: Bool = false
    var retryText: String? = nil
    var notice: String? = nil
    var metrics: AssistantMetrics? = nil
    var processSeqs: [Int] = []
    var processPending: Bool = false
    var processCounts: ProcessCountBuckets = ProcessCountBuckets()
    var processSummary: String = ""
    var workerSummary: WorkerSummaryCard? = nil
    var workspaceChanges: [WorkspaceChangesView] = []
    var appMessages: [AppMessageView] = []
    /// Direct tool citations for this answer (legacy/plain answers only).
    var citations: [Citation] = []

    /// Outline counts, pending seqs, or already-loaded steps — one process bar.
    var hasProcessBar: Bool {
        !thinking.isEmpty || !tools.isEmpty || processPending || !processSeqs.isEmpty || !processCounts.isEmpty
    }
}

/// Outline `process` buckets. Consecutive assistant rows add these together
/// so task preview shows one collapsed bar, matching Tauri `processCounts`.
struct ProcessCountBuckets: Equatable, Sendable {
    var thoughts = 0
    var reads = 0
    var edits = 0
    var commands = 0
    var tools = 0

    static func from(_ process: JSONValue?) -> ProcessCountBuckets {
        guard let process else { return ProcessCountBuckets() }
        return ProcessCountBuckets(
            thoughts: process.int("thoughts"),
            reads: process.int("reads"),
            edits: process.int("edits"),
            commands: process.int("commands"),
            tools: process.int("tools")
        )
    }

    func adding(_ other: ProcessCountBuckets) -> ProcessCountBuckets {
        ProcessCountBuckets(
            thoughts: thoughts + other.thoughts,
            reads: reads + other.reads,
            edits: edits + other.edits,
            commands: commands + other.commands,
            tools: tools + other.tools
        )
    }

    var isEmpty: Bool {
        thoughts == 0 && reads == 0 && edits == 0 && commands == 0 && tools == 0
    }

    func formatted(locale: String = "zh") -> String {
        let en = locale == "en"
        func part(_ n: Int, zh: String, singular: String) -> String {
            let word = en ? (n == 1 ? singular : "\(singular)s") : zh
            return "\(n) \(word)"
        }
        var parts: [String] = []
        if commands > 0 { parts.append(part(commands, zh: "条命令", singular: "command")) }
        if edits > 0 { parts.append(part(edits, zh: "次修改", singular: "edit")) }
        if thoughts > 0 { parts.append(part(thoughts, zh: "次思考", singular: "thought")) }
        if reads > 0 { parts.append(part(reads, zh: "次读取", singular: "read")) }
        if tools > 0 { parts.append(part(tools, zh: "个工具", singular: "tool")) }
        return parts.isEmpty ? "" : "+ " + parts.joined(separator: en ? ", " : "，")
    }
}

struct CompactEntry: Equatable, Sendable {
    let id: String
    var timestamp: Int64
    var count: Int = 0
    var summary: String = ""
    var live: Bool = false
}

struct ReminderEntry: Equatable, Sendable {
    let id: String
    var schedule: ScheduleRecord
    var occurrenceAt: Int64?
    var prompt: String
}

struct JobEntry: Equatable, Sendable {
    let id: String
    var label: String
    var status: String
    var output: String?
    var timestamp: Int64
}

struct QueuedMessage: Equatable, Sendable, Identifiable {
    let id: String
    var text: String
    var attachments: [PendingAttachment] = []
    var mentions: [WorkspaceEntry] = []
    var plan: Bool = false
}

enum ChatEntry: Equatable, Sendable {
    case user(UserEntry)
    case assistant(AssistantEntry)
    case compact(CompactEntry)
    case reminder(ReminderEntry)
    case job(JobEntry)

    var id: String {
        switch self {
        case .user(let e): return e.id
        case .assistant(let e): return e.id
        case .compact(let e): return e.id
        case .reminder(let e): return e.id
        case .job(let e): return e.id
        }
    }
    var isUser: Bool { if case .user = self { return true }; return false }
    var user: UserEntry? { if case .user(let e) = self { return e }; return nil }
    var assistant: AssistantEntry? { if case .assistant(let e) = self { return e }; return nil }
}

struct ChatState: Equatable, Sendable {
    var entries: [ChatEntry] = []
    var schedules: [ScheduleRecord] = []
    var busy: Bool = false
    var queued: [QueuedMessage] = []
    var streamStatus: String = "idle"
    var streamGeneration: Int64 = 0
    var approvals: [ApprovalAsk] = []
    var questions: [QuestionAsk] = []
    var planReviews: [PlanReviewAsk] = []
    var todos: [TodoItem] = []
    var planModeActive: Bool = false
    var planModePending: Bool = false
    var stats = SessionStats()
    var hasMore: Bool = false
    var beforeSeq: Int? = nil
    var loadingHistory: Bool = false
    var loadingOlder: Bool = false
    var historyError: String? = nil
    var draft: String = ""
    var draftAttachments: [PendingAttachment] = []
    var draftMentions: [WorkspaceEntry] = []
    var draftQuotes: [String] = []
    var submitting: Bool = false
    var submitError: String? = nil
    var notice: String? = nil
    /// Bumped when the app returns to the foreground so the timeline can
    /// re-anchor. Not part of the node protocol.
    var resumeTick: UInt64 = 0
    /// Incremented only when task cards/reports may have changed, so the
    /// drawer projection does not rescan chat entries on text deltas.
    var taskRevision: Int = 0
    /// Incremented for a real local send (not remote events or queueing).
    var localSendTick: UInt64 = 0

    /// Session exists but history/stream has not arrived — show a loading pane, not the empty composer.
    var awaitingSessionData: Bool {
        entries.isEmpty && historyError == nil &&
            (loadingHistory || streamStatus == "connecting" || streamStatus == "reconnecting")
    }

    var runningTasks: [TaskCard] {
        var seen = Set<Int>()
        var result: [TaskCard] = []
        for entry in entries {
            guard case .assistant(let a) = entry else { continue }
            for card in a.taskCards where ["pending", "running", "waiting_user", "sleeping"].contains(card.status) {
                if seen.insert(card.taskId).inserted { result.append(card) }
            }
        }
        return result
    }

    /// A paged transcript can contain a completion report without its original task card.
    var recentTasks: [TaskCard] {
        var tasks: [Int: TaskCard] = [:]
        for entry in entries {
            guard let assistant = entry.assistant else { continue }
            for card in assistant.taskCards where card.taskId > 0 {
                tasks[card.taskId] = card
            }
            for report in assistant.taskReports where report.taskId > 0 {
                var card = tasks[report.taskId] ?? TaskCard(taskId: report.taskId)
                if TaskDraft.isDraft(card.status) { card.title = report.shortTitle ?? "" }
                if card.task.isEmpty { card.task = report.task.isEmpty ? report.title ?? "" : report.task }
                if card.subAgentName.isEmpty { card.subAgentName = report.subAgentName }
                card.status = report.status
                tasks[report.taskId] = card
            }
        }
        return tasks.values.sorted { $0.taskId > $1.taskId }
    }

    var allTasks: [TaskCard] {
        var seen = Set<Int>()
        var result: [TaskCard] = []
        for entry in entries {
            guard case .assistant(let a) = entry else { continue }
            for card in a.taskCards where seen.insert(card.taskId).inserted { result.append(card) }
        }
        return result
    }
}

// MARK: - Blank tasks

/// Blank tasks created from the drawer stay in `draft` until their first
/// message starts a worker. A draft is idle: not running, live, or terminal.
enum TaskDraft {
    static let status = "draft"

    static func isDraft(_ value: String) -> Bool { value == status }

    static func buttonLabel(locale: String) -> String { locale == "en" ? "New task" : "新建任务" }
    static func placeholderTitle(locale: String) -> String { locale == "en" ? "New task" : "新任务" }
    static func createFailed(locale: String) -> String { locale == "en" ? "Couldn't create task" : "新建任务失败" }
    static func emptyHint(locale: String) -> String {
        locale == "en" ? "Send a message to start this task" : "发送第一条消息开始这个任务"
    }

    static func taskId(of event: ChatEvent) -> Int? {
        switch event.type {
        case "subagent", "subagent-settled", "subagent-summary":
            guard let agent = event.agent else { return nil }
            return agent.has("taskId") ? agent.intOrNull("taskId") : agent.intOrNull("task_id")
        case "subagent-report":
            return event.taskId ?? event.taskReport?.taskId
        default:
            return nil
        }
    }

    /// Status a live `subagent` event moves a draft to. Mode switches and
    /// unrecognized idle events leave the draft untouched.
    static func startedStatus(_ agent: JSONValue) -> String? {
        switch agent.str("event") {
        case "mode", "interrupted":
            return nil
        case "waiting-user":
            return "waiting_user"
        case "retry":
            return "retrying"
        case "message", "turn-start", "step-start", "text-delta", "reasoning-delta",
             "tool-start", "tool-end", "question-answered", "question-unanswered":
            return "running"
        default:
            switch agent.str("status") {
            case "working", "running": return "running"
            case "pending", "waiting_user", "retrying": return agent.str("status")
            default: return nil
            }
        }
    }

    /// Task title carried by a `subagent` event, when the host sends one.
    static func eventTitle(_ agent: JSONValue) -> String {
        let nested = agent.obj("taskCard")?.str("title") ?? ""
        let title = nested.isEmpty ? agent.str("title") : nested
        return title.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    static func eventTask(_ agent: JSONValue) -> String {
        let nested = agent.obj("taskCard")?.str("task") ?? ""
        if !nested.isEmpty { return nested }
        let task = agent.str("task")
        if !task.isEmpty { return task }
        return agent.str("event") == "message" ? agent.str("text") : ""
    }

    /// Stand-in title shown until the host's derived title arrives.
    static func provisionalTitle(_ text: String) -> String {
        let line = text.split(whereSeparator: \.isNewline)
            .map { $0.split(whereSeparator: \.isWhitespace).joined(separator: " ") }
            .first { !$0.isEmpty } ?? ""
        guard line.count > 40 else { return line }
        return String(line.prefix(40)).trimmingCharacters(in: .whitespaces) + "…"
    }

    /// Local view of a draft that has just been started.
    static func started(_ card: TaskCard, status: String, text: String, title: String = "") -> TaskCard {
        var next = card
        next.status = status
        if next.task.isEmpty { next.task = text }
        if !title.isEmpty {
            next.title = title
        } else {
            let provisional = provisionalTitle(next.task)
            if !provisional.isEmpty { next.title = provisional }
        }
        return next
    }
}

// MARK: - Reducer

enum ChatReducer {
    static func fromHistory(_ payload: HistoryPayload, generation: Int64,
                            keepLive: AssistantEntry? = nil, pageBoundary: Int? = nil) -> ChatState {
        var entries: [ChatEntry] = []
        var ordinal = 0
        var roundStart: Int64? = nil
        var usedIds = Set<String>()
        let boundary = pageBoundary ?? payload.beforeSeq ?? Int.max

        func stableId(_ item: JSONValue, _ role: String) -> String {
            let explicit: String? = {
                if let id = item.strOrNull("id"), !id.trimmingCharacters(in: .whitespaces).isEmpty { return "id-\(id)" }
                if let seq = item.intOrNull("seq") { return "seq-\(seq)" }
                return nil
            }()
            let base = explicit != nil ? "h-\(explicit!)-\(role)" : "h-p\(max(0, boundary))-\(role)-\(ordinal)"
            ordinal += 1
            var candidate = base
            var suffix = 2
            while usedIds.contains(candidate) {
                candidate = "\(base)-\(suffix)"
                suffix += 1
            }
            usedIds.insert(candidate)
            return candidate
        }

        for item in payload.messages {
            let role = item.str("role")
            switch role {
            case "compact":
                entries.append(.compact(CompactEntry(id: stableId(item, "compact"), timestamp: item.long("timestamp"),
                                                     count: item.int("count"), summary: item.str("summary"))))
            case "job":
                let ts = item.long("timestamp")
                let tool = ToolUI(id: "job-\(item.str("jobId"))", name: "job",
                                  title: item.str("label").isEmpty ? "后台任务" : item.str("label"),
                                  content: item.str("output"))
                entries.append(.assistant(AssistantEntry(id: stableId(item, "job"), timestamp: roundStart ?? ts,
                                                         tools: [tool], finalized: true, metrics: AssistantMetrics())))
            case "user":
                let ts = item.long("timestamp")
                roundStart = ts
                if let reminder = item.obj("reminder") {
                    let scheduleId = reminder.strOrNull("scheduleId")
                    let title = reminder.strOrNull("title")
                    let prompt = reminder.strOrNull("prompt")
                    let schedule = payload.schedules.first { s in
                        (scheduleId != nil && s.id == scheduleId) || (title != nil && s.title == title)
                    } ?? ScheduleRecord(id: scheduleId ?? "reminder-\(ordinal)", title: title ?? "自动提醒",
                                        prompt: prompt ?? "", target: "this_session", frequency: "已触发",
                                        createdAt: ts, updatedAt: ts)
                    var adjusted = schedule
                    if let prompt, !prompt.isEmpty { adjusted.prompt = prompt }
                    entries.append(.reminder(ReminderEntry(id: stableId(item, "reminder"), schedule: adjusted,
                                                           occurrenceAt: reminder.longOrNull("occurrenceAt") ?? ts,
                                                           prompt: prompt ?? "")))
                } else {
                    entries.append(.user(UserEntry(id: stableId(item, "user"), text: item.str("text"),
                                                   timestamp: ts, attachments: parseAttachments(item),
                                                   plan: item.bool("plan"))))
                }
            case "assistant":
                let ts = item.long("timestamp")
                let toolObjects = item.objects("tools")
                let tools = toolObjects.map { t -> ToolUI in
                    let details = t.obj("details")
                    let idValue = t.str("id")
                    return ToolUI(id: idValue.isEmpty ? "\(item.intOrNull("seq") ?? ordinal)-tool" : idValue,
                                  name: t.str("name"), args: t.obj("args") ?? .object([:]), content: t.str("content"),
                                  isError: t.bool("isError"), running: false, todos: parseTodos(details),
                                  citations: Citation.parse(details?.arr("citations") ?? []))
                }
                var planCards: [PlanCard] = []
                var taskCards: [TaskCard] = []
                var presented: [PresentedFile] = []
                var schedules: [ScheduleRecord] = []
                for t in toolObjects {
                    guard let details = t.obj("details") else { continue }
                    let plan = details.strOrNull("plan")
                    if !(plan ?? "").isEmpty || t.str("name") == "exit_plan_mode" {
                        planCards.append(PlanCard(id: "plan-\(t.str("id"))", title: details.str("title", "计划"),
                                                  path: details.strOrNull("path"), plan: plan))
                    }
                    if let single = details.obj("taskCard") { taskCards.append(TaskCard.from(single)) }
                    for card in details.objects("taskCards") { taskCards.append(TaskCard.from(card)) }
                    for file in details.objects("files") {
                        if let parsed = presentedFileFrom(file) {
                            presented = mergePresentedFiles(presented, [parsed])
                        }
                    }
                    if let schedule = details.obj("schedule") { schedules.append(ScheduleRecord.from(schedule)) }
                }
                for file in item.objects("presented") {
                    if let parsed = presentedFileFrom(file) {
                        presented = mergePresentedFiles(presented, [parsed])
                    }
                }
                let report = item.obj("taskReport").map { TaskReportCard.from($0) }
                presented = stampPresentedTaskId(presented, report?.taskId)
                let usageRaw = item.obj("usage")
                let metrics = TurnMetrics.fromHistory(usageRaw) ?? AssistantMetrics()
                let usageDuration = TurnMetrics.historyDurationMs(usageRaw)
                let process = item.obj("process")
                let seq = item.intOrNull("seq")
                let processPending = process?.bool("pending") == true && seq != nil
                let processSeqs = processPending ? [seq!] : []
                let processCounts = ProcessCountBuckets.from(process)
                let processSummary = processCounts.formatted()
                let workerSummary: WorkerSummaryCard? = item.obj("workerSummary").map { ws in
                    WorkerSummaryCard(title: ws.strOrNull("title"), summary: ws.str("summary"),
                                      files: ws.objects("files").compactMap { presentedFileFrom($0) },
                                      citations: Citation.parse(ws.arr("citations")))
                }
                var directCitations = Citation.parse(item.arr("citations"))
                for t in toolObjects {
                    guard let details = t.obj("details") else { continue }
                    directCitations = mergeDirectCitations(directCitations, Citation.parse(details.arr("citations")))
                }
                if let files = workerSummary?.files {
                    presented = mergePresentedFiles(presented, stampPresentedTaskId(files, report?.taskId))
                }
                let workspaceChanges = parseWorkspaceChanges(item.obj("workspaceChanges"))
                let appMessages = item.objects("appMessages").map { m in
                    AppMessageView(id: m.str("id").isEmpty ? "app-msg-\(m.long("timestamp"))" : m.str("id"),
                                   appKey: m.str("appKey"), appId: m.str("appId"), appName: m.str("appName"), appIcon: m.strOrNull("appIcon"),
                                   appChannel: m.str("appChannel", "release"), text: m.str("text"),
                                   markdown: m.strOrNull("markdown"), timestamp: m.long("timestamp"))
                }
                let text = report == nil ? item.str("text") : ""
                let assistant = AssistantEntry(
                    id: stableId(item, "assistant"), timestamp: roundStart ?? ts,
                    thinking: item.str("thinking"),
                    text: text,
                    replyParts: Presentation.replyParts(text: text),
                    tools: report == nil ? tools : tools.filter { $0.name != "present" },
                    planCards: planCards, taskCards: taskCards, taskReports: report.map { [$0] } ?? [],
                    presented: presented, cards: schedules, error: item.strOrNull("error"),
                    stopReason: historyStopReason(item),
                    durationMs: usageDuration ?? max(0, ts - (roundStart ?? ts)),
                    finalized: true, metrics: metrics, processSeqs: processSeqs,
                    processPending: processPending, processCounts: processCounts, processSummary: processSummary,
                    workerSummary: workerSummary, workspaceChanges: workspaceChanges, appMessages: appMessages,
                    citations: directCitations)
                if let prev = entries.last?.assistant, isReportOnlyAssistant(prev) {
                    entries[entries.count - 1] = .assistant(foldReportIntoReply(prev, assistant))
                } else if let prev = entries.last?.assistant, report == nil {
                    entries[entries.count - 1] = .assistant(mergeHistoryAssistants(prev, assistant, ts: ts, usageDuration: usageDuration))
                } else {
                    entries.append(.assistant(assistant))
                }
            default: break
            }
        }
        foldTrailingReportOnly(&entries)
        if let live = keepLive, live.live { entries.append(.assistant(live)) }
        return ChatState(entries: entries, schedules: payload.schedules, streamGeneration: generation,
                         stats: SessionStats(history: payload.raw["stats"]),
                         hasMore: payload.hasMore, beforeSeq: payload.beforeSeq, taskRevision: 1)
    }

    /// Keep composer, plan mode, and in-flight prompts when the transcript is
    /// rebuilt from `/api/history`. History JSON does not include those fields.
    static func adoptLocalSession(_ fresh: ChatState, preserved: ChatState) -> ChatState {
        var next = fresh
        next.draft = preserved.draft
        next.draftAttachments = preserved.draftAttachments
        next.draftMentions = preserved.draftMentions
        next.draftQuotes = preserved.draftQuotes
        next.submitting = preserved.submitting
        next.submitError = preserved.submitError
        next.queued = preserved.queued
        next.busy = preserved.busy
        next.streamStatus = preserved.streamStatus
        next.loadingHistory = false
        next.loadingOlder = preserved.loadingOlder
        next.historyError = nil
        next.resumeTick = preserved.resumeTick
        next.taskRevision = preserved.taskRevision + 1
        next.localSendTick = preserved.localSendTick
        next.planModeActive = preserved.planModeActive
        next.planModePending = preserved.planModePending
        next.todos = preserved.todos
        next.approvals = preserved.approvals
        next.questions = preserved.questions
        next.planReviews = preserved.planReviews
        next.notice = preserved.notice
        return next
    }

    static func applyMode(_ state: ChatState, raw: JSONValue) -> ChatState {
        guard let mode = raw.obj("mode") else { return state }
        var next = state
        next.planModeActive = mode.bool("active")
        next.planModePending = mode.bool("pending")
        return next
    }

    /// Merge a history page into an already-shown transcript so a resume
    /// refresh does not drop older rows or wipe the live assistant.
    static func reconcileHistory(_ state: ChatState, payload: HistoryPayload) -> ChatState {
        let live = state.entries.last?.assistant.flatMap { $0.live ? $0 : nil }
        let incoming = fromHistory(payload, generation: state.streamGeneration, keepLive: live)
        var next = adoptLocalSession(incoming, preserved: state)
        guard !state.entries.isEmpty else { return next }
        var byId: [String: ChatEntry] = [:]
        for entry in state.entries { byId[entry.id] = entry }
        for entry in incoming.entries { byId[entry.id] = entry }
        var seen = Set<String>()
        var merged: [ChatEntry] = []
        merged.reserveCapacity(state.entries.count + incoming.entries.count)
        for entry in state.entries {
            if let updated = byId[entry.id] {
                merged.append(updated)
                seen.insert(entry.id)
            }
        }
        for entry in incoming.entries where !seen.contains(entry.id) {
            merged.append(entry)
            seen.insert(entry.id)
        }
        next.entries = merged
        next.taskRevision = merged == state.entries ? state.taskRevision : state.taskRevision + 1
        if state.entries.count > incoming.entries.count {
            next.hasMore = state.hasMore
            next.beforeSeq = state.beforeSeq
        }
        next.schedules = mergeSchedules(incoming.schedules, state.schedules)
        return next
    }

    static func prependHistory(_ state: ChatState, payload: HistoryPayload, pageBoundary: Int? = nil) -> ChatState {
        let older = fromHistory(payload, generation: state.streamGeneration, pageBoundary: pageBoundary)
        let existingIds = Set(state.entries.map(\.id))
        let fresh = older.entries.filter { !existingIds.contains($0.id) }
        let cursorStalled = payload.beforeSeq == state.beforeSeq || fresh.isEmpty
        var next = state
        next.entries = fresh + state.entries
        if !fresh.isEmpty { next.taskRevision = state.taskRevision + 1 }
        next.schedules = mergeSchedules(older.schedules, state.schedules)
        next.hasMore = payload.hasMore && !cursorStalled
        if !cursorStalled { next.beforeSeq = payload.beforeSeq }
        next.loadingOlder = false
        next.historyError = nil
        return next
    }

    static func reduce(_ state: ChatState, _ event: ChatEvent, now: Int64 = Int64(Date().timeIntervalSince1970 * 1000)) -> ChatState {
        switch event.type {
        case "user": return applyUserEvent(state, event, now: now)
        case "live-snapshot": return applyLiveSnapshot(state, event, now: now)
        case "turn-start":
            var entries = state.entries
            if let liveIndex = entries.lastIndex(where: { $0.assistant?.live == true }) {
                let live = entries[liveIndex].assistant!
                let hasUserAfter = entries.dropFirst(liveIndex + 1).contains { $0.isUser }
                if hasUserAfter {
                    var settled = live
                    settled.live = false
                    settled.finalized = true
                    settled.thinkingRunning = false
                    entries[liveIndex] = .assistant(settled)
                }
            }
            var next = state
            next.stats.start(event)
            next.entries = entries
            next.busy = true
            next.approvals = []
            next.questions = []
            next.planReviews = []
            next.notice = nil
            return withLive(next) { a in
                var copy = Presentation.reopenLiveAssistant(a)
                copy.retryText = nil
                return copy
            }
        case "step-start":
            var next = state
            next.stats.start(event)
            return next
        case "retry":
            return withLive(state) { a in
                var copy = a
                copy.retryText = "第 \(event.raw.int("attempt"))/\(event.raw.int("max_attempts")) 次重试：\(event.raw.str("reason"))"
                return copy
            }
        case "thinking-start": return withLive(state) { var a = $0; a.thinkingRunning = true; return a }
        case "thinking-delta": return withLive(state) { var a = $0; a.thinking += event.delta; a.thinkingRunning = true; return a }
        case "thinking-end": return withLive(state) { var a = $0; a.thinkingRunning = false; return a }
        case "text-delta": return withLive(state) { var a = $0; a.text += event.delta; return a }
        case "tool-start":
            return withLive(state) { a in
                var copy = a
                let id = event.toolCallId.isEmpty ? "tool-\(a.tools.count)" : event.toolCallId
                if let index = copy.tools.firstIndex(where: { $0.id == event.toolCallId && !event.toolCallId.isEmpty }) {
                    copy.tools[index].name = event.toolName
                    copy.tools[index].args = event.args
                    copy.tools[index].running = true
                } else {
                    copy.tools.append(ToolUI(id: id, name: event.toolName, args: event.args, running: true))
                }
                return copy
            }
        case "tool-update":
            return withLive(state) { a in
                var copy = a
                copy.tools = copy.tools.map { tool in
                    guard tool.id == event.toolCallId else { return tool }
                    var t = tool
                    if !event.toolName.isEmpty { t.name = event.toolName }
                    let text = event.delta.isEmpty ? event.raw.str("text") : event.delta
                    if !text.isEmpty { t.content = text }
                    if event.args.objectValue?.isEmpty == false { t.args = event.args }
                    return t
                }
                return copy
            }
        case "tool-end": return applyToolEnd(state, event, now: now)
        case "context":
            var next = state
            next.entries = withLatestAssistant(state.entries) { a in
                let metrics = TurnMetrics.applyContext(a.metrics, live: a.live, raw: event.raw)
                if metrics == a.metrics { return a }
                var copy = a; copy.metrics = metrics; return copy
            }
            next.stats.record(event)
            return next
        case "approval-ask":
            var next = state
            next.approvals.removeAll { $0.requestId == event.requestId }
            next.approvals.append(ApprovalAsk(requestId: event.requestId, toolName: event.toolName,
                                              permissions: event.permissions, justification: event.justification,
                                              command: event.command, rememberable: event.rememberable))
            next.busy = true
            return next
        case "approval-dismiss":
            var next = state; next.approvals.removeAll { $0.requestId == event.requestId }; return next
        case "question-ask":
            var next = state
            next.questions.removeAll { $0.requestId == event.requestId }
            let specs = event.questions.enumerated().map { index, q -> QuestionSpec in
                var copy = q
                if copy.id.isEmpty { copy.id = "q\(index + 1)" }
                return copy
            }
            next.questions.append(QuestionAsk(requestId: event.requestId, questions: specs))
            next.busy = true
            return next
        case "plan-review-ask":
            var next = state
            next.planReviews.removeAll { $0.requestId == event.requestId }
            next.planReviews.append(PlanReviewAsk(requestId: event.requestId, plan: event.plan,
                                                  title: event.title, path: event.path))
            next.busy = true
            return next
        case "mode":
            var next = state; next.planModeActive = event.active; next.planModePending = event.pending; return next
        case "todo":
            var next = state
            next.todos = event.todos
            next.entries = updateLatestAssistant(state.entries) { a in
                guard let index = a.tools.lastIndex(where: { $0.name == "todo_write" }) else { return a }
                var copy = a
                copy.tools[index].todos = event.todos
                return copy
            }
            return next
        case "subagent": return markTaskChange(state, applySubagentEvent(state, event, settled: false))
        case "subagent-settled": return markTaskChange(state, applySubagentEvent(state, event, settled: true))
        case "subagent-summary":
            return markTaskChange(state, applyTaskStatus(state, event.agent.flatMap { taskIdOf($0) }, status: "completed"))
        case "subagent-report": return markTaskChange(state, applySubagentReport(state, event, now: now))
        case "schedule-created":
            guard let schedule = event.schedule else { return state }
            var next = state
            next.schedules = mergeSchedules(state.schedules, [schedule])
            next.entries.append(.assistant(AssistantEntry(id: "schedule-\(schedule.id)-\(now)", timestamp: now,
                                                          cards: [schedule], finalized: true)))
            return next
        case "schedule-trigger":
            let schedule = event.schedule ?? ScheduleRecord(id: "reminder-\(now)", title: "提醒", frequency: "已触发")
            var next = state
            next.schedules = mergeSchedules(state.schedules, [schedule])
            next.entries = state.entries.map { entry in
                guard case .assistant(var a) = entry, a.live, !a.text.isEmpty || !a.tools.isEmpty else { return entry }
                a.live = false; a.finalized = true
                return .assistant(a)
            }
            next.entries.append(.reminder(ReminderEntry(id: "reminder-\(schedule.id)-\(event.occurrenceAt ?? now)",
                                                        schedule: schedule, occurrenceAt: event.occurrenceAt, prompt: schedule.prompt)))
            return next
        case "error":
            let logPath = event.raw.strOrNull("log_path")
            let message = logPath != nil ? "\(event.message)\n\(event.raw.str("log_path"))" : event.message
            var next = state
            next.busy = false
            next.entries = updateLatestAssistant(state.entries) { a in
                var copy = a; copy.error = message; copy.live = false; copy.finalized = true; return copy
            }
            return next
        case "done":
            var next = state
            var settledEntries: [ChatEntry] = []
            for entry in state.entries {
                guard case .assistant(let e) = entry, e.live else { settledEntries.append(entry); continue }
                let produced = !e.text.isEmpty || !e.tools.isEmpty
                var result = e
                result.live = false; result.finalized = true; result.thinkingRunning = false
                result.durationMs = event.raw.longOrNull("duration_ms") ?? max(1, now - e.timestamp)
                result.stopReason = settleStopReason(
                    current: e.stopReason,
                    produced: produced,
                    error: e.error,
                    doneReason: event.raw.strOrNull("stop_reason") ?? event.raw.strOrNull("stopReason")
                )
                result.metrics = TurnMetrics.applyDone(e.metrics, raw: event.raw)
                if assistantHasVisibleContent(result) { settledEntries.append(.assistant(result)) }
            }
            next.entries = settledEntries
            next.busy = false
            next.approvals = []
            next.questions = []
            next.planReviews = []
            next.stats.record(event)
            return next
        case "compaction-start":
            if state.entries.contains(where: { if case .compact(let c) = $0 { return c.live }; return false }) { return state }
            var next = state
            next.entries.append(.compact(CompactEntry(id: "compact-\(state.streamGeneration)-\(now)", timestamp: now, live: true)))
            next.busy = true
            return next
        case "compaction-end":
            let shadowed = event.raw.int("shadowed")
            let summary = event.raw.str("summary")
            var next = state
            next.entries = state.entries.compactMap { entry in
                guard case .compact(var c) = entry, c.live else { return entry }
                if shadowed <= 0 && summary.isEmpty { return nil }
                c.live = false; c.count = shadowed; c.summary = summary
                return .compact(c)
            }
            return next
        case "turn-end":
            var next = state
            next.entries = updateLatestAssistant(state.entries) { a in
                guard a.live else { return a }
                var copy = a; copy.thinkingRunning = false; return copy
            }
            return next
        case "job":
            guard let job = event.raw.obj("job") else { return state }
            let label = job.str("label").isEmpty ? job.str("kind", "后台任务") : job.str("label")
            let step = ToolUI(id: job.str("jobId", "job-\(now)"), name: "job", title: label,
                              content: job.str("output"), running: job.str("status") == "running")
            var next = state
            next.entries = updateLatestAssistant(state.entries) { a in
                var copy = a; copy.tools.append(step); return copy
            }
            return next
        case "composer-draft":
            let text = event.text.trimmingCharacters(in: .whitespacesAndNewlines)
            if text.isEmpty { return state }
            var next = state
            next.draft = text
            return next
        default: return state
        }
    }

    // MARK: helpers

    private static func applyUserEvent(_ state: ChatState, _ event: ChatEvent, now: Int64) -> ChatState {
        if !event.id.isEmpty, state.entries.contains(where: { if case .user(let u) = $0 { return u.serverId == event.id }; return false }) {
            return state
        }
        let attachments = event.raw.objects("attachments").map {
            AttachmentRef(name: $0.str("name"), path: $0.str("path"), size: $0.longOrNull("size"))
        }
        let plan = event.raw.bool("plan")
        var index = state.entries.count - 1
        while index >= 0 {
            if let a = state.entries[index].assistant, a.live, !a.finalized,
               a.text.isEmpty, a.thinking.isEmpty, a.tools.isEmpty {
                index -= 1
                continue
            }
            break
        }
        if index >= 0, case .user(var candidate) = state.entries[index], candidate.serverId == nil, candidate.text == event.text {
            candidate.serverId = event.id
            if candidate.attachments.isEmpty { candidate.attachments = attachments }
            candidate.plan = candidate.plan || plan
            var next = state
            next.entries[index] = .user(candidate)
            return next
        }
        let entry = UserEntry(id: event.id.isEmpty ? "user-\(now)" : event.id, text: event.text, timestamp: now,
                              attachments: attachments, plan: plan, serverId: event.id.isEmpty ? nil : event.id)
        var next = state
        for i in next.entries.indices {
            if case .assistant(var a) = next.entries[i], a.live {
                a.live = false
                a.finalized = true
                a.thinkingRunning = false
                next.entries[i] = .assistant(a)
            }
        }
        next.entries.append(.user(entry))
        return next
    }

    private static func applyLiveSnapshot(_ state: ChatState, _ event: ChatEvent, now: Int64) -> ChatState {
        let raw = event.raw
        let busy = raw.bool("busy")
        if !busy {
            var next = state
            next.busy = false; next.approvals = []; next.questions = []; next.planReviews = []
            return next
        }
        let tools = raw.objects("tools").map { t in
            ToolUI(id: t.str("tool_call_id").isEmpty ? "tool-\(t.hashValue)" : t.str("tool_call_id"),
                   name: t.str("tool_name"), args: t.obj("args") ?? .object([:]),
                   content: t.str("content"), isError: t.bool("is_error"),
                   running: t.bool("running", true), todos: parseTodos(t.obj("details")), citations: Citation.parse(t.obj("details")?.arr("citations") ?? []))
        }
        let approvals = raw.objects("approvals").map { a in
            ApprovalAsk(requestId: a.str("request_id"), toolName: a.str("tool_name"),
                        permissions: a.str("permissions"), justification: a.str("justification"),
                        command: a.strOrNull("command"), rememberable: a.bool("rememberable"))
        }
        let questions = raw.objects("questions").map { q -> QuestionAsk in
            let specs = q.objects("questions").enumerated().map { index, spec -> QuestionSpec in
                var parsed = QuestionSpec.from(spec)
                if parsed.id.isEmpty { parsed.id = "q\(index + 1)" }
                return parsed
            }
            return QuestionAsk(requestId: q.str("request_id"), questions: specs)
        }
        let reviews = raw.objects("plan_reviews").map {
            PlanReviewAsk(requestId: $0.str("request_id"), plan: $0.str("plan"),
                          title: $0.str("title"), path: $0.strOrNull("path"))
        }
        var entries = state.entries
        let liveIndex = entries.lastIndex { $0.assistant?.live == true }
        let stale = liveIndex.map { entries.dropFirst($0 + 1).contains { $0.isUser } } ?? false
        if stale {
            for i in entries.indices {
                if case .assistant(var a) = entries[i], a.live {
                    a.live = false
                    a.finalized = true
                    a.thinkingRunning = false
                    entries[i] = .assistant(a)
                }
            }
        }
        let existingIndex = stale ? nil : liveIndex
        var base = existingIndex.map { entries[$0].assistant! }
            ?? AssistantEntry(id: "live-\(state.streamGeneration)-\(now)", timestamp: now)
        let thinking = raw.str("thinking")
        base = Presentation.reopenLiveAssistant(base)
        base.thinking = thinking
        base.thinkingRunning = !thinking.isEmpty || tools.contains { $0.running }
        base.text = raw.str("text")
        base.tools = tools
        base.citations = mergeDirectCitations(base.citations, tools.flatMap(\.citations))
        if let existingIndex { entries[existingIndex] = .assistant(base) } else { entries.append(.assistant(base)) }
        var next = state
        next.entries = entries
        next.busy = true
        next.approvals = approvals
        next.questions = questions
        next.planReviews = reviews
        if let todos = tools.last(where: { $0.name == "todo_write" })?.todos, !todos.isEmpty { next.todos = todos }
        return next
    }

    private static func applyToolEnd(_ state: ChatState, _ event: ChatEvent, now: Int64) -> ChatState {
        let details = event.details
        let todos = parseTodos(details)
        var planCard: PlanCard? = nil
        var newTasks: [TaskCard] = []
        var files: [PresentedFile] = []
        var schedule: ScheduleRecord? = nil
        if let details {
            let plan = details.strOrNull("plan")
            if !(plan ?? "").isEmpty || event.toolName == "exit_plan_mode" {
                planCard = PlanCard(id: "plan-\(event.toolCallId)", title: details.str("title", "计划"),
                                    path: details.strOrNull("path"), plan: plan)
            }
            if let card = details.obj("taskCard") { let t = TaskCard.from(card); if t.taskId > 0 { newTasks.append(t) } }
            for card in details.objects("taskCards") { let t = TaskCard.from(card); if t.taskId > 0 { newTasks.append(t) } }
            if event.toolName == "present" || !details.arr("files").isEmpty {
                for file in details.objects("files") {
                    if let parsed = presentedFileFrom(file) { files.append(parsed) }
                }
            }
            if let value = details.obj("schedule") { schedule = ScheduleRecord.from(value) }
        }
        let toolCitations = Citation.parse(details?.arr("citations") ?? [])
        var next = withLive(state) { a in
            var copy = a
            if let index = copy.tools.firstIndex(where: { $0.id == event.toolCallId }) {
                if !event.toolName.isEmpty { copy.tools[index].name = event.toolName }
                if !event.content.isEmpty { copy.tools[index].content = event.content }
                copy.tools[index].isError = event.isError
                copy.tools[index].running = false
                if !todos.isEmpty { copy.tools[index].todos = todos }
                if !toolCitations.isEmpty { copy.tools[index].citations = toolCitations }
            } else {
                copy.tools.append(ToolUI(id: event.toolCallId.isEmpty ? "tool-\(copy.tools.count)" : event.toolCallId,
                                         name: event.toolName, content: event.content, isError: event.isError,
                                         running: false, todos: todos, citations: toolCitations))
            }
            copy.citations = mergeDirectCitations(copy.citations, toolCitations)
            if let planCard, !copy.planCards.contains(where: { $0.id == planCard.id }) { copy.planCards.append(planCard) }
            copy.taskCards = mergeTaskCards(copy.taskCards, newTasks)
            copy.presented = mergePresentedFiles(copy.presented, files)
            if let schedule, !copy.cards.contains(where: { $0.id == schedule.id }) { copy.cards.append(schedule) }
            return copy
        }
        if !todos.isEmpty { next.todos = todos }
        if let schedule { next.schedules = mergeSchedules(next.schedules, [schedule]) }
        if !newTasks.isEmpty { next.taskRevision = state.taskRevision + 1 }
        return next
    }

    private static func markTaskChange(_ before: ChatState, _ after: ChatState) -> ChatState {
        guard after != before else { return after }
        var next = after
        next.taskRevision = before.taskRevision + 1
        return next
    }

    private static func applySubagentEvent(_ state: ChatState, _ event: ChatEvent, settled: Bool) -> ChatState {
        guard let agent = event.agent, let taskId = taskIdOf(agent) else { return state }
        let existing = state.allTasks.first { $0.taskId == taskId }
        if !settled {
            // A draft has no worker: keep it out of the transcript and ignore
            // events (such as a plan-mode switch) that do not start it.
            if let existing, TaskDraft.isDraft(existing.status) {
                guard let started = TaskDraft.startedStatus(agent) else { return state }
                var card = TaskDraft.started(existing, status: started, text: TaskDraft.eventTask(agent),
                                             title: TaskDraft.eventTitle(agent))
                if card.subAgentId <= 0 { card.subAgentId = agent.int("subAgentId") }
                if card.sessionId == nil { card.sessionId = agent.strOrNull("childId") }
                return upsertTaskCard(state, card, now: Int64(Date().timeIntervalSince1970 * 1000))
            }
            if TaskDraft.isDraft(agent.str("status")) && TaskDraft.startedStatus(agent) == nil { return state }
            if existing == nil, agent.str("event") == "mode", agent.has("childId"),
               agent.str("childId").isEmpty { return state }
        }
        let status: String
        if settled {
            switch agent.str("stopReason") {
            case "completed": status = "completed"
            case "interrupted", "timeout": status = "interrupted"
            case "": status = "sleeping"
            default: status = "failed"
            }
        } else if agent.str("event") == "waiting-user" {
            status = "waiting_user"
        } else {
            let rawStatus = agent.str("status", "running")
            if TaskDraft.isDraft(rawStatus) {
                status = TaskDraft.startedStatus(agent) ?? "running"
            } else {
                status = rawStatus == "working" ? "running" : rawStatus
            }
        }
        var card = existing ?? TaskCard(taskId: taskId, sessionId: nil,
                                        subAgentId: agent.int("subAgentId"),
                                        subAgentName: agent.str("name", "子智能体"),
                                        task: agent.str("task", "任务 #\(taskId)"),
                                        title: settled ? "" : TaskDraft.eventTitle(agent), status: status)
        card.status = status
        card.capability = agent.strOrNull("capability") ?? card.capability
        card.capabilityApp = agent.strOrNull("capabilityApp") ?? card.capabilityApp
        return upsertTaskCard(state, card, now: Int64(Date().timeIntervalSince1970 * 1000))
    }

    private static func applySubagentReport(_ state: ChatState, _ event: ChatEvent, now: Int64) -> ChatState {
        let taskId = event.taskId ?? event.taskReport?.taskId
        let report = event.taskReport
        let status: String
        switch report?.status {
        case "failed": status = "failed"
        case "interrupted": status = "interrupted"
        default: status = "completed"
        }
        var next = taskId != nil ? applyTaskStatus(state, taskId, status: status) : state
        let assistant = AssistantEntry(
            id: "report-\(taskId.map(String.init) ?? "\(Int(Date().timeIntervalSince1970 * 1_000_000))")",
            timestamp: now,
            text: report == nil ? event.summary : "",
            taskReports: report.map { [$0] } ?? [],
            presented: mergePresentedFiles([], stampPresentedTaskId(event.files, taskId)),
            stopReason: "stop", finalized: true)
        if let taskId, !next.allTasks.contains(where: { $0.taskId == taskId }) {
            next = upsertTaskCard(next, TaskCard(taskId: taskId, subAgentName: report?.subAgentName ?? "",
                                                 task: report?.task ?? "", status: status), now: now)
        }
        if let liveIndex = next.entries.lastIndex(where: { entry in
            guard let a = entry.assistant, a.live else { return false }
            return a.text.isEmpty && a.tools.isEmpty && a.thinking.isEmpty && a.taskCards.isEmpty
        }) {
            next.entries.remove(at: liveIndex)
        }
        next.entries.append(.assistant(assistant))
        return next
    }

    private static func applyTaskStatus(_ state: ChatState, _ taskId: Int?, status: String) -> ChatState {
        guard let taskId, let existing = state.allTasks.first(where: { $0.taskId == taskId }) else { return state }
        var updated = existing
        updated.status = status
        return upsertTaskCard(state, updated, now: Int64(Date().timeIntervalSince1970 * 1000))
    }

    private static func upsertTaskCard(_ state: ChatState, _ card: TaskCard, now: Int64) -> ChatState {
        var entries = state.entries
        var found = false
        for i in entries.indices {
            guard case .assistant(var a) = entries[i] else { continue }
            if let index = a.taskCards.firstIndex(where: { $0.taskId == card.taskId }) {
                a.taskCards[index] = card
                entries[i] = .assistant(a)
                found = true
            }
        }
        if found {
            var next = state; next.entries = entries; return next
        }
        let index = entries.lastIndex { $0.assistant?.live == true } ?? entries.lastIndex { $0.assistant != nil }
        if let index {
            var a = entries[index].assistant!
            a.taskCards.append(card)
            entries[index] = .assistant(a)
            var next = state; next.entries = entries; return next
        }
        entries.append(.assistant(AssistantEntry(id: "task-\(card.taskId)", timestamp: now, taskCards: [card], finalized: true)))
        var next = state; next.entries = entries; return next
    }

    private static func withLatestAssistant(_ entries: [ChatEntry], _ transform: (AssistantEntry) -> AssistantEntry) -> [ChatEntry] {
        let live = entries.lastIndex { $0.assistant?.live == true && $0.assistant?.finalized == false }
        let index = live ?? entries.lastIndex { $0.assistant != nil }
        guard let index, var a = entries[index].assistant else { return entries }
        let next = transform(a)
        if next == a { return entries }
        a = next
        var copy = entries
        copy[index] = .assistant(a)
        return copy
    }

    private static func withLive(_ state: ChatState, _ transform: (AssistantEntry) -> AssistantEntry) -> ChatState {
        var entries = state.entries
        let liveIndex = entries.lastIndex(where: { $0.assistant?.live == true })
        if let index = liveIndex, entries.dropFirst(index + 1).contains(where: { $0.isUser }) {
            for i in entries.indices {
                if case .assistant(var a) = entries[i], a.live {
                    a.live = false
                    a.finalized = true
                    a.thinkingRunning = false
                    entries[i] = .assistant(a)
                }
            }
            let base = AssistantEntry(id: "live-\(state.streamGeneration)-\(Int(Date().timeIntervalSince1970 * 1_000_000))",
                                      timestamp: Int64(Date().timeIntervalSince1970 * 1000), live: true)
            entries.append(.assistant(transform(base)))
        } else if let index = liveIndex {
            let a = entries[index].assistant!
            entries[index] = .assistant(transform(a))
        } else {
            let base = AssistantEntry(id: "live-\(state.streamGeneration)-\(Int(Date().timeIntervalSince1970 * 1_000_000))",
                                      timestamp: Int64(Date().timeIntervalSince1970 * 1000), live: true)
            entries.append(.assistant(transform(base)))
        }
        var next = state
        next.entries = entries
        return next
    }

    private static func updateLatestAssistant(_ entries: [ChatEntry], _ transform: (AssistantEntry) -> AssistantEntry) -> [ChatEntry] {
        let live = entries.lastIndex { $0.assistant?.live == true }
        let index = live ?? entries.lastIndex { $0.assistant != nil }
        guard let index, let a = entries[index].assistant else { return entries }
        let next = transform(a)
        if next == a { return entries }
        var copy = entries
        copy[index] = .assistant(next)
        return copy
    }

    /// Settled worker completion with no lead reply yet. Continue-mode reports
    /// land here until the following short answer folds them in.
    private static func isReportOnlyAssistant(_ assistant: AssistantEntry) -> Bool {
        !assistant.taskReports.isEmpty &&
            assistant.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty &&
            assistant.thinking.isEmpty &&
            assistant.tools.isEmpty &&
            assistant.taskCards.isEmpty &&
            assistant.planCards.isEmpty &&
            assistant.cards.isEmpty &&
            assistant.appMessages.isEmpty &&
            assistant.workerSummary == nil
    }

    /// Keep the lead reply's process, metrics and text; take the completion card.
    private static func foldReportIntoReply(_ reportRow: AssistantEntry, _ reply: AssistantEntry) -> AssistantEntry {
        var next = reply
        next.taskReports = mergeTaskReports(reportRow.taskReports, reply.taskReports)
        next.presented = mergePresentedFiles(reportRow.presented, reply.presented)
        next.workspaceChanges = reportRow.workspaceChanges + reply.workspaceChanges
        next.citations = mergeDirectCitations(reportRow.citations, reply.citations)
        return next
    }

    private static func foldTrailingReportOnly(_ entries: inout [ChatEntry]) {
        guard let last = entries.last?.assistant, isReportOnlyAssistant(last),
              entries.count >= 2, let prior = entries[entries.count - 2].assistant,
              last.taskReports.contains(where: { report in prior.taskCards.contains(where: { $0.taskId == report.taskId }) })
        else { return }
        entries.removeLast()
        entries[entries.count - 1] = .assistant(foldReportIntoReply(last, prior))
    }

    private static func mergeHistoryAssistants(_ prev: AssistantEntry, _ incoming: AssistantEntry,
                                              ts: Int64, usageDuration: Int64?) -> AssistantEntry {
        let groupWall = max(0, ts - prev.timestamp)
        var merged = prev
        merged.thinking = [prev.thinking, incoming.thinking].filter { !$0.isEmpty }.joined(separator: "\n")
        merged.text = [prev.text, incoming.text].filter { !$0.isEmpty }.joined(separator: "\n")
        merged.replyParts = Presentation.mergeReplyParts(prev, incoming)
        merged.tools = prev.tools + incoming.tools
        merged.planCards = incoming.planCards.isEmpty ? prev.planCards : incoming.planCards
        merged.taskCards = mergeTaskCards(prev.taskCards, incoming.taskCards)
        merged.taskReports = mergeTaskReports(prev.taskReports, incoming.taskReports)
        merged.presented = mergePresentedFiles(prev.presented, incoming.presented)
        merged.cards = mergeSchedules(prev.cards, incoming.cards)
        merged.error = incoming.error ?? prev.error
        merged.stopReason = preferStopReason(prev.stopReason, incoming.stopReason)
        if groupWall > 0 { merged.durationMs = groupWall }
        else if let usageDuration { merged.durationMs = usageDuration }
        merged.metrics = TurnMetrics.addMetrics(prev.metrics, incoming.metrics ?? AssistantMetrics())
        merged.processSeqs = prev.processSeqs + incoming.processSeqs.filter { !prev.processSeqs.contains($0) }
        merged.processPending = prev.processPending || incoming.processPending
        merged.processCounts = prev.processCounts.adding(incoming.processCounts)
        merged.processSummary = merged.processCounts.formatted()
        merged.workerSummary = incoming.workerSummary ?? prev.workerSummary
        merged.citations = mergeDirectCitations(prev.citations, incoming.citations)
        var seenWorkspace = Set<String>()
        merged.workspaceChanges = (prev.workspaceChanges + incoming.workspaceChanges).filter {
            seenWorkspace.insert("\($0.turn)|\($0.cwd)|\($0.added)|\($0.deleted)|\($0.files.count)").inserted
        }
        var seenApps = Set<String>()
        merged.appMessages = (prev.appMessages + incoming.appMessages).filter { seenApps.insert($0.id).inserted }
        return merged
    }

    private static func mergeTaskReports(_ old: [TaskReportCard], _ incoming: [TaskReportCard]) -> [TaskReportCard] {
        var result = old
        for report in incoming where !result.contains(where: { $0.taskId == report.taskId }) {
            result.append(report)
        }
        return result
    }

    private static func mergeTaskCards(_ old: [TaskCard], _ incoming: [TaskCard]) -> [TaskCard] {
        var result = old
        for card in incoming {
            if let index = result.firstIndex(where: { $0.taskId == card.taskId }) { result[index] = card }
            else { result.append(card) }
        }
        return result
    }

    static func mergeSchedules(_ a: [ScheduleRecord], _ b: [ScheduleRecord]) -> [ScheduleRecord] {
        var order: [String] = []
        var map: [String: ScheduleRecord] = [:]
        for item in a + b {
            let key = item.id.isEmpty ? item.title + item.prompt : item.id
            if map[key] == nil { order.append(key) }
            map[key] = item
        }
        return order.compactMap { map[$0] }
    }

    private static func taskIdOf(_ agent: JSONValue) -> Int? {
        if agent.has("taskId") { return agent.intOrNull("taskId") }
        if agent.has("task_id") { return agent.intOrNull("task_id") }
        return nil
    }

    static func parseTodos(_ details: JSONValue?) -> [TodoItem] {
        guard let details else { return [] }
        let items = details.objects("todos").map {
            TodoItem(id: $0.str("id"), content: $0.str("content"), status: $0.str("status", "pending"))
        }
        return items
    }

    private static func parseAttachments(_ item: JSONValue) -> [AttachmentRef] {
        item.objects("attachments").compactMap { a in
            let path = a.str("path")
            var name = a.str("name")
            if name.isEmpty { name = path.split(separator: "/").last.map(String.init) ?? "" }
            if path.isEmpty && name.isEmpty { return nil }
            return AttachmentRef(name: name, path: path, size: a.longOrNull("size"))
        }
    }

    private static func parseWorkspaceChanges(_ raw: JSONValue?) -> [WorkspaceChangesView] {
        guard let raw else { return [] }
        let files = raw.objects("files").compactMap { f -> WorkspaceChangedFileView? in
            let path = f.str("path")
            if path.trimmingCharacters(in: .whitespaces).isEmpty { return nil }
            return WorkspaceChangedFileView(path: path, display: f.str("display").isEmpty ? path : f.str("display"),
                                            added: f.int("added"), deleted: f.int("deleted"),
                                            binary: f.bool("binary"), oversized: f.bool("oversized"))
        }
        guard !files.isEmpty else { return [] }
        return [WorkspaceChangesView(turn: raw.int("turn"), cwd: raw.str("cwd"), files: files,
                                     total: raw.has("total") ? raw.int("total") : files.count,
                                     added: raw.has("added") ? raw.int("added") : files.reduce(0) { $0 + $1.added },
                                     deleted: raw.has("deleted") ? raw.int("deleted") : files.reduce(0) { $0 + $1.deleted })]
    }

}

func historyStopReason(_ item: JSONValue) -> String {
    let explicit = item.str("stopReason")
    if explicit == "aborted" || explicit == "interrupted" || explicit == "error" { return explicit }
    if item.bool("interrupted") { return "aborted" }
    return explicit.isEmpty ? "stop" : explicit
}

func preferStopReason(_ current: String, _ incoming: String) -> String {
    func rank(_ reason: String) -> Int {
        switch reason {
        case "aborted": return 4
        case "interrupted": return 3
        case "error": return 2
        case "stop", "tool", "end_turn", "": return 0
        default: return 1
        }
    }
    return rank(current) >= rank(incoming) ? current : incoming
}

/// Visible transcript payload: reply, process, or any card. Used so `done`
/// does not drop a live row that only dispatched tasks / a worker summary.
func assistantHasVisibleContent(_ assistant: AssistantEntry) -> Bool {
    if assistant.error != nil { return true }
    if !assistant.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return true }
    if !assistant.thinking.isEmpty || !assistant.tools.isEmpty { return true }
    if !assistant.taskCards.isEmpty || !assistant.taskReports.isEmpty { return true }
    if assistant.workerSummary != nil { return true }
    if !assistant.planCards.isEmpty || !assistant.presented.isEmpty || !assistant.cards.isEmpty { return true }
    if !assistant.appMessages.isEmpty || !assistant.workspaceChanges.isEmpty { return true }
    if assistant.processPending || !assistant.processSeqs.isEmpty || !assistant.processCounts.isEmpty { return true }
    return false
}

func settleStopReason(current: String, produced: Bool, error: String?, doneReason: String?) -> String {
    if current == "aborted" || current == "interrupted" { return current }
    if doneReason == "aborted" || error?.lowercased().contains("abort") == true { return "aborted" }
    if doneReason == "interrupted" { return "interrupted" }
    if current == "error" { return "error" }
    return produced || error == nil ? "stop" : "error"
}

import Foundation

// MARK: - Errors

enum ErrorSource: String { case node, relayTicket, network, tls, client }
enum RequestPhase: String { case discovery, tls, auth, business, sse, attachment }

struct XgrassError: LocalizedError, Equatable {
    let message: String
    var status: Int? = nil
    var code: String = "error"
    var network: Bool = false
    var aborted: Bool = false
    var stale: Bool = false
    var certificate: Bool = false
    var certificatePEM: String? = nil
    var source: ErrorSource = .node
    var phase: RequestPhase = .business
    var upstreamStatus: Int? = nil
    var upstreamCode: String? = nil

    var errorDescription: String? { message }
    var isNodeAuthRejected: Bool {
        status == 401 && source == .node && code != "relay_ticket_failed"
    }
    var isNodeForbidden: Bool { status == 403 && source == .node }

    static func node(_ message: String, status: Int? = nil, code: String = "error",
                     network: Bool = false, certificate: Bool = false,
                     source: ErrorSource = .node, phase: RequestPhase = .business) -> XgrassError {
        XgrassError(message: message, status: status, code: code, network: network,
                    certificate: certificate, source: source, phase: phase)
    }
}

struct ServerError: LocalizedError, Equatable {
    let message: String
    var status: Int? = nil
    var code: String = "error"
    var network: Bool = false
    var source: String = "server"
    var phase: String = "server"
    var errorDescription: String? { message }
}

struct AppFailure: LocalizedError, Equatable {
    let message: String
    var code: String = "error"
    var status: Int? = nil
    var retryable: Bool = false
    var errorDescription: String? { message }
}

// MARK: - Wire models

struct ServerUser: Codable, Equatable, Sendable {
    let id: String
    let email: String
    var createdAt: String = ""
    var role: String = "user"
}

struct ServerAuth: Equatable, Sendable {
    let user: ServerUser
    let token: String
    let sessionId: String
    let expiresAt: String
    var clientCredential: String? = nil
}

struct ServerMe: Equatable, Sendable {
    let user: ServerUser
    let sessionId: String
    let kind: String
}

struct HealthResult: Equatable, Sendable {
    let ok: Bool
    let latencyMs: Int64
    let error: String?
}

struct ClaimedKey: Codable, Equatable, Sendable, Identifiable {
    let id: String
    let name: String
    let harnessId: String
    let token: String
    var lastSeen: String? = nil
    var local: Bool = false
    var harnessName: String? = nil
    var relayStatus: String? = nil
    var relayEndpoint: String? = nil
    var relayPolicyEpoch: Int64 = 0
    var displayName: String {
        if let name = harnessName?.trimmingCharacters(in: .whitespacesAndNewlines), !name.isEmpty { return name }
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? "Xgrass Node" : trimmed
    }
}

struct CreatedNodeKey: Equatable, Sendable {
    let id: String
    let name: String
    let token: String
}

struct RelaySessionCreated: Equatable, Sendable {
    let id: String
    let accessToken: String
    let expiresAt: String?
    let renewAfter: String?
}

struct RelaySessionRenewed: Equatable, Sendable {
    let id: String
    let accessToken: String
    let expiresAt: String?
    let renewAfter: String?
}

struct DeviceInfo: Codable, Equatable, Sendable, Identifiable {
    let id: String
    var platform: String = "ios"
    var deviceId: String = ""
    var pushProvider: String = "none"
    var lastSeen: String? = nil
    enum CodingKeys: String, CodingKey {
        case id, platform
        case deviceId = "device_id"
        case pushProvider = "push_provider"
        case lastSeen = "last_seen"
    }
}

struct NotificationPrefs: Codable, Equatable, Sendable {
    var chatDone: Bool
    var scheduleReminder: Bool
    var approvalAsk: Bool
    static let all = NotificationPrefs(chatDone: true, scheduleReminder: true, approvalAsk: true)
    enum CodingKeys: String, CodingKey {
        case chatDone = "chat_done"
        case scheduleReminder = "schedule_reminder"
        case approvalAsk = "approval_ask"
    }
}

struct NodeMeta: Equatable, Sendable {
    let harnessId: String
    let protocolVersion: Int
    let capabilities: [String: Bool]
    var provider: String = ""
    var model: String = ""
    var workdir: String = ""
    var thinking: String = ""
    var permission: String = ""
    var schedules: Int = 0
    var raw: JSONValue = .object([:])
}

struct AttachmentRef: Equatable, Sendable, Identifiable {
    var id: String { "\(name)-\(path)-\(size ?? 0)" }
    let name: String
    let path: String
    let size: Int64?
}

struct PendingAttachment: Equatable, Identifiable {
    let id = UUID()
    let name: String
    let data: Data
    let mime: String?
}

struct ReminderRef: Equatable, Sendable {
    var scheduleId: String?
    var title: String?
    var occurrenceAt: Int64?
    var prompt: String?
}

struct ScheduleRecord: Codable, Equatable, Sendable, Identifiable {
    var id: String = ""
    var title: String = ""
    var prompt: String = ""
    var rrule: String = ""
    var target: String = ""
    var frequency: String = ""
    var timeZone: String = ""
    var createdAt: Int64 = 0
    var updatedAt: Int64 = 0
    var nextAt: Int64? = nil
    var lastFiredAt: Int64? = nil
    var lastOccurrenceAt: Int64? = nil
    var paused: Bool = false

    init(id: String = "", title: String = "", prompt: String = "", rrule: String = "",
         target: String = "", frequency: String = "", timeZone: String = "",
         createdAt: Int64 = 0, updatedAt: Int64 = 0, nextAt: Int64? = nil,
         lastFiredAt: Int64? = nil, lastOccurrenceAt: Int64? = nil, paused: Bool = false) {
        self.id = id; self.title = title; self.prompt = prompt; self.rrule = rrule
        self.target = target; self.frequency = frequency; self.timeZone = timeZone
        self.createdAt = createdAt; self.updatedAt = updatedAt; self.nextAt = nextAt
        self.lastFiredAt = lastFiredAt; self.lastOccurrenceAt = lastOccurrenceAt
        self.paused = paused
    }

    static func from(_ o: JSONValue) -> ScheduleRecord {
        ScheduleRecord(
            id: o.str("id"), title: o.str("title"), prompt: o.str("prompt"),
            rrule: o.str("rrule"), target: o.str("target"), frequency: o.str("frequency"),
            timeZone: o.str("timeZone"), createdAt: o.long("createdAt"),
            updatedAt: o.long("updatedAt"), nextAt: o.longOrNull("nextAt"),
            lastFiredAt: o.longOrNull("lastFiredAt"), lastOccurrenceAt: o.longOrNull("lastOccurrenceAt"),
            paused: o.bool("paused"))
    }
}

struct TodoItem: Codable, Equatable, Sendable, Identifiable {
    let id: String
    let content: String
    var status: String = "pending"
}

struct QuestionOption: Codable, Equatable, Sendable {
    let label: String
    var description: String? = nil
}

struct QuestionSpec: Codable, Equatable, Sendable, Identifiable {
    var id: String
    let question: String
    var header: String? = nil
    var options: [QuestionOption] = []
    var multiSelect: Bool = false
    enum CodingKeys: String, CodingKey {
        case id, question, header, options
        case multiSelect = "multi_select"
    }
    static func from(_ o: JSONValue) -> QuestionSpec {
        QuestionSpec(id: o.str("id"), question: o.str("question"), header: o.strOrNull("header"),
                     options: o.objects("options").map { QuestionOption(label: $0.str("label"), description: $0.strOrNull("description")) },
                     multiSelect: o.bool("multi_select"))
    }
}

struct QuestionAnswer: Codable, Equatable, Sendable {
    let id: String
    let selected: [String]
}

struct ApprovalAsk: Equatable, Sendable, Identifiable {
    var id: String { requestId }
    let requestId: String
    let toolName: String
    let permissions: String
    let justification: String
    let command: String?
    let rememberable: Bool
}

struct QuestionAsk: Equatable, Sendable, Identifiable {
    var id: String { requestId }
    let requestId: String
    let questions: [QuestionSpec]
}

struct PlanReviewAsk: Equatable, Sendable, Identifiable {
    var id: String { requestId }
    let requestId: String
    let plan: String
    let title: String
    let path: String?
}

struct PlanCard: Equatable, Sendable, Identifiable {
    let id: String
    let title: String
    let path: String?
    let plan: String?
}

struct TaskCard: Codable, Equatable, Sendable, Identifiable {
    var id: Int { taskId }
    let taskId: Int
    var sessionId: String? = nil
    var subAgentId: Int = 0
    var subAgentName: String = ""
    var classId: Int = 0
    var className: String = ""
    var task: String = ""
    var title: String = ""
    var status: String = "pending"
    var capability: String? = nil
    var capabilityApp: String? = nil
    /// RFC 3339 or epoch millis, as sent by the node.
    var createdAt: String? = nil

    static func from(_ o: JSONValue) -> TaskCard {
        TaskCard(taskId: o.int("taskId", o.int("task_id")),
                 sessionId: o.strOrNull("sessionId") ?? o.strOrNull("session_id"),
                 subAgentId: o.int("subAgentId", o.int("sub_agent_id")),
                 subAgentName: o.str("subAgentName", o.str("sub_agent_name")),
                 classId: o.int("classId", o.int("class_id")),
                 className: o.str("className", o.str("class_name")),
                 task: o.str("task"), title: o.str("title"), status: o.str("status", "pending"),
                 capability: o.strOrNull("capability"), capabilityApp: o.strOrNull("capabilityApp"),
                 createdAt: o.strOrNull("createdAt") ?? o.longOrNull("createdAt").map { String($0) })
    }
}

struct Citation: Codable, Equatable, Hashable, Sendable {
    var index: Int
    var kind: String = "web"
    var title: String? = nil
    var url: String? = nil
    var snippet: String? = nil
    var published: String? = nil
    var host: String? = nil
    var siteName: String? = nil
    var image: String? = nil
    var filename: String? = nil
    var docId: String? = nil
    var pageNo: Int? = nil
    var titlePath: [String] = []

    static func from(_ o: JSONValue) -> Citation? {
        guard let index = o.intOrNull("index"), index > 0 else { return nil }
        let url = o.strOrNull("url")
        let rawKind = o.str("kind").trimmingCharacters(in: .whitespacesAndNewlines)
        let kind = rawKind.isEmpty ? ((url ?? "").isEmpty ? "" : "web") : rawKind
        guard !kind.isEmpty else { return nil }
        let page = o.intOrNull("pageNo").flatMap { $0 > 0 ? $0 : nil }
        return Citation(
            index: index, kind: kind,
            title: o.strOrNull("title"), url: url,
            snippet: o.strOrNull("snippet"), published: o.strOrNull("published"),
            host: o.strOrNull("host"), siteName: o.strOrNull("siteName"),
            image: o.strOrNull("image"), filename: o.strOrNull("filename"),
            docId: o.strOrNull("docId"), pageNo: page,
            titlePath: o.strList("titlePath").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        )
    }

    static func parse(_ values: [JSONValue]) -> [Citation] {
        var seen = Set<Int>()
        var out: [Citation] = []
        for value in values {
            guard let citation = Citation.from(value), seen.insert(citation.index).inserted else { continue }
            out.append(citation)
        }
        return out.sorted { $0.index < $1.index }
    }
}

struct KbPage: Equatable, Sendable {
    var filename: String = ""
    var page: Int = 0
    var pageCount: Int? = nil
    var titlePath: [String] = []
    var text: String = ""

    static func from(_ o: JSONValue) -> KbPage {
        KbPage(
            filename: o.str("filename"), page: o.int("page"),
            pageCount: o.intOrNull("pageCount").flatMap { $0 > 0 ? $0 : nil },
            titlePath: o.strList("titlePath").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty },
            text: o.str("text")
        )
    }
}

struct TaskReportCard: Codable, Equatable, Sendable {
    let taskId: Int
    var subAgentName: String = ""
    var task: String = ""
    var shortTitle: String? = nil
    var title: String? = nil
    var summary: String = ""
    var status: String = "completed"
    var citations: [Citation] = []
    static func from(_ o: JSONValue) -> TaskReportCard {
        TaskReportCard(taskId: o.int("taskId", o.int("task_id")),
                       subAgentName: o.str("subAgentName"), task: o.str("task"),
                       shortTitle: o.strOrNull("shortTitle"),
                       title: o.strOrNull("title"), summary: o.str("summary"),
                       status: o.str("status", "completed"),
                       citations: Citation.parse(o.arr("citations")))
    }
}

struct PresentedFile: Equatable, Sendable, Identifiable {
    var id: String { taskId.map { "\($0)|\(path)" } ?? path }
    let path: String
    let description: String?
    var taskId: Int? = nil
}

struct WorkerSummaryCard: Equatable, Sendable {
    let title: String?
    let summary: String
    let files: [PresentedFile]
    var citations: [Citation] = []
}

struct WorkspaceChangedFileView: Equatable, Sendable, Identifiable {
    var id: String { path }
    let path: String
    let display: String
    let added: Int
    let deleted: Int
    let binary: Bool
    let oversized: Bool
}

struct WorkspaceChangesView: Equatable, Sendable {
    let turn: Int
    let cwd: String
    let files: [WorkspaceChangedFileView]
    let total: Int
    let added: Int
    let deleted: Int
}

struct AppMessageView: Equatable, Sendable, Identifiable {
    let id: String
    let appKey: String
    let appId: String
    let appName: String
    var appIcon: String? = nil
    let appChannel: String
    let text: String
    let markdown: String?
    let timestamp: Int64
}

struct AssistantMetrics: Equatable, Sendable {
    var inputTokens: Int64 = 0
    var outputTokens: Int64 = 0
    var cacheReadTokens: Int64 = 0
    var cacheWriteTokens: Int64 = 0
    var totalTokens: Int64? = nil
    var provider: String? = nil
    var model: String? = nil
    var firstTokenMs: Int64? = nil
    var decodeMs: Int64? = nil
}

struct ChatEvent: Equatable, Sendable {
    let type: String
    var id: String = ""
    var text: String = ""
    var delta: String = ""
    var toolCallId: String = ""
    var toolName: String = ""
    var args: JSONValue = .object([:])
    var content: String = ""
    var isError: Bool = false
    var details: JSONValue? = nil
    var requestId: String = ""
    var permissions: String = ""
    var justification: String = ""
    var command: String? = nil
    var rememberable: Bool = false
    var questions: [QuestionSpec] = []
    var plan: String = ""
    var title: String = ""
    var path: String? = nil
    var active: Bool = false
    var pending: Bool = false
    var todos: [TodoItem] = []
    var schedule: ScheduleRecord? = nil
    var occurrenceAt: Int64? = nil
    var taskId: Int? = nil
    var taskReport: TaskReportCard? = nil
    var files: [PresentedFile] = []
    var summary: String = ""
    var agent: JSONValue? = nil
    var message: String = ""
    var turn: Int? = nil
    var snapshot: JSONValue? = nil
    var raw: JSONValue = .object([:])

    static func parse(_ raw: JSONValue) -> ChatEvent? {
        let type = raw.str("type")
        guard !type.isEmpty else { return nil }
        var event = ChatEvent(type: type)
        event.id = raw.str("id")
        event.text = raw.str("text")
        event.delta = raw.str("delta")
        event.toolCallId = raw.str("tool_call_id")
        event.toolName = raw.str("tool_name")
        event.args = raw.obj("args") ?? .object([:])
        event.content = raw.str("content")
        event.isError = raw.bool("is_error")
        event.details = raw.obj("details")
        event.requestId = raw.str("request_id")
        event.permissions = raw.str("permissions")
        event.justification = raw.str("justification")
        event.command = raw.strOrNull("command")
        event.rememberable = raw.bool("rememberable")
        event.questions = raw.objects("questions").map { QuestionSpec.from($0) }
        event.plan = raw.str("plan")
        event.title = raw.str("title")
        event.path = raw.strOrNull("path")
        event.active = raw.bool("active")
        event.pending = raw.bool("pending")
        event.todos = raw.objects("todos").map { TodoItem(id: $0.str("id"), content: $0.str("content"), status: $0.str("status", "pending")) }
        event.schedule = raw.obj("schedule").map { ScheduleRecord.from($0) }
        event.occurrenceAt = raw.longOrNull("occurrence_at")
        event.taskId = raw.intOrNull("task_id")
        event.taskReport = raw.obj("task_report").map { TaskReportCard.from($0) }
        event.files = raw.objects("files").compactMap { presentedFileFrom($0) }
        event.summary = raw.str("summary")
        event.agent = raw.obj("agent")
        event.message = raw.str("message")
        event.turn = raw.intOrNull("turn")
        event.snapshot = type == "live-snapshot" ? raw : nil
        event.raw = raw
        return event
    }
}

struct HistoryPayload: Equatable {
    let messages: [JSONValue]
    let schedules: [ScheduleRecord]
    let hasMore: Bool
    let beforeSeq: Int?
    let raw: JSONValue

    static func from(_ o: JSONValue) -> HistoryPayload {
        HistoryPayload(messages: o.objects("messages"),
                       schedules: o.objects("schedules").map { ScheduleRecord.from($0) },
                       hasMore: o.bool("hasMore"), beforeSeq: o.intOrNull("beforeSeq"), raw: o)
    }
}

struct TaskPreviewTurnPayload: Equatable {
    let seq: Int
    let thinking: String
    let tools: [JSONValue]
    let raw: JSONValue
}

struct TaskPreviewPayload: Equatable {
    var taskId: Int = 0
    var taskText: String = ""
    var status: String = ""
    var createdAt: String = ""
    var updatedAt: String = ""
    var subAgentId: Int = 0
    var subAgentName: String = ""
    var subAgentStatus: String = ""
    var classId: Int = 0
    var className: String = ""
    var classDescription: String = ""
    var skills: [ComposerSkill] = []
    var messages: [JSONValue] = []
    var summary: String? = nil
    var summaryTitle: String? = nil
    var summaryFiles: [PresentedFile] = []
    var summaryCitations: [Citation] = []
    var pendingQuestion: QuestionAsk? = nil
    var title: String = ""
    var planModeActive: Bool? = nil

    static func from(_ o: JSONValue) -> TaskPreviewPayload {
        let task = o.obj("task") ?? .object([:])
        let subAgent = o.obj("subAgent") ?? .object([:])
        let clazz = o.obj("class") ?? .object([:])
        let summary = o.obj("summary")
        let pending = o.obj("pendingQuestion")
        return TaskPreviewPayload(
            taskId: task.int("id"), taskText: task.str("task"), status: task.str("status"),
            createdAt: task.str("createdAt"), updatedAt: task.str("updatedAt"),
            subAgentId: subAgent.int("id", task.int("subAgentId")),
            subAgentName: subAgent.str("name"), subAgentStatus: subAgent.str("status"),
            classId: clazz.int("id", task.int("classId")),
            className: clazz.str("name"), classDescription: clazz.str("description"),
            skills: clazz.objects("skills").map {
                ComposerSkill(
                    name: $0.str("name"),
                    description: $0.str("description"),
                    disableModelInvocation: $0.bool("disableModelInvocation"))
            },
            messages: o.objects("messages"),
            summary: summary?.strOrNull("summary"), summaryTitle: summary?.strOrNull("title"),
            summaryFiles: summary?.objects("files").compactMap { presentedFileFrom($0) } ?? [],
            summaryCitations: Citation.parse(summary?.arr("citations") ?? []),
            pendingQuestion: pending.map { p in
                QuestionAsk(requestId: p.str("requestId"), questions: p.objects("questions").map { QuestionSpec.from($0) })
            },
            title: task.str("title"),
            planModeActive: o.obj("mode").map { $0.bool("active") })
    }
}

struct ProviderModel: Codable, Equatable, Sendable, Identifiable {
    let id: String
    var name: String = ""
    var contextWindow: Int? = nil
    var detectedContextWindow: Int? = nil
    var reasoningEfforts: JSONValue? = nil
    static func from(_ o: JSONValue) -> ProviderModel {
        ProviderModel(id: o.str("id"), name: o.str("name", o.str("id")),
                      contextWindow: o.intOrNull("contextWindow"),
                      detectedContextWindow: o.intOrNull("detectedContextWindow"),
                      reasoningEfforts: o["reasoningEfforts"].exists ? o["reasoningEfforts"] : nil)
    }
    func toJSON() -> JSONValue {
        var o: JSONValue = .object(["id": .string(id)])
        if !name.isEmpty && name != id { o.set("name", .string(name)) }
        if let contextWindow { o.set("contextWindow", .number(Double(contextWindow))) }
        if let reasoningEfforts { o.set("reasoningEfforts", reasoningEfforts) }
        return o
    }
}

struct ProviderView: Equatable, Sendable, Identifiable {
    let id: String
    let displayName: String
    let baseUrl: String
    let models: [ProviderModel]
    let source: String
    let hasApiKey: Bool
    let ready: Bool
    let env: [String]
    let baseUrlEnv: [String]
    let retryMode: String?
    static func from(_ o: JSONValue) -> ProviderView {
        ProviderView(id: o.str("id"), displayName: o.str("displayName", o.str("id")),
                     baseUrl: o.str("baseUrl"), models: o.objects("models").map { ProviderModel.from($0) },
                     source: o.str("source", "custom"), hasApiKey: o.bool("hasApiKey"),
                     ready: o.bool("ready"), env: o.strList("env"), baseUrlEnv: o.strList("baseUrlEnv"),
                     retryMode: o.strOrNull("retryMode"))
    }
}

struct ReasoningEffortView: Equatable, Sendable {
    let id: String
    let name: String
}

struct ModelReasoning: Equatable, Sendable {
    let efforts: [ReasoningEffortView]
}

struct ProvidersPayload: Equatable {
    let providers: [ProviderView]
    let activeProvider: String?
    let activeModel: String?
    let workerModels: [JSONValue]
    let thinking: String
    let reasoning: ModelReasoning?
    let raw: JSONValue
    static func from(_ o: JSONValue) -> ProvidersPayload {
        let reasoning = o.obj("reasoning").map { item in
            ModelReasoning(efforts: item.objects("efforts").map {
                ReasoningEffortView(id: $0.str("id"), name: $0.str("name", $0.str("id")))
            })
        }
        return ProvidersPayload(providers: o.objects("providers").map { ProviderView.from($0) },
                         activeProvider: o.strOrNull("activeProvider"), activeModel: o.strOrNull("activeModel"),
                         workerModels: o.arr("workerModels"), thinking: o.str("thinking"),
                         reasoning: reasoning, raw: o)
    }
}

struct WorkspaceEntry: Codable, Equatable, Sendable {
    let path: String
    var kind: String = "file"
}

struct LanCandidate: Equatable, Sendable, Identifiable {
    var id: String { harnessId }
    let harnessId: String
    let name: String
    var version: String = ""
    let origin: String
    let host: String
    let port: Int
    var discoveredAt: Date = Date()
}

struct NodeConnection: Equatable {
    let harnessId: String
    let label: String
    let origin: String
    let token: String
    let source: String
    var protocolVersion: Int = 1
    var capabilities: [String: Bool] = [:]
    var trustedCertPEM: String? = nil
}

enum ThemeMode: String, Codable, CaseIterable, Sendable {
    case system, light, dark
    var label: String { switch self { case .system: return "跟随系统"; case .light: return "浅色"; case .dark: return "深色" } }
}

enum PaletteId: String, Codable, CaseIterable, Sendable {
    case neutral, warm, forest, ocean, dusk, graphite
    var labelZh: String {
        switch self {
        case .neutral: return "中性"
        case .warm: return "暖纸"
        case .forest: return "森绿"
        case .ocean: return "海青"
        case .dusk: return "暮色"
        case .graphite: return "石墨"
        }
    }
    var labelEn: String {
        switch self {
        case .neutral: return "Neutral"
        case .warm: return "Warm paper"
        case .forest: return "Forest"
        case .ocean: return "Ocean"
        case .dusk: return "Dusk"
        case .graphite: return "Graphite"
        }
    }

    init(from decoder: Decoder) throws {
        self = Self.fromWire(try decoder.singleValueContainer().decode(String.self))
    }

    /// Unknown or missing stored/wire ids resolve to Neutral.
    static func fromWire(_ value: String?) -> PaletteId {
        value.flatMap(PaletteId.init(rawValue:)) ?? .neutral
    }
}

enum AppearanceDefaults {
    static let theme = ThemeMode.dark
    static let palette = PaletteId.neutral
    static let locale = "zh"
    static let fontSize = 13
    /// Transcript body sizes mirror desktop CHAT_FONT_SIZES; mobile default 16 (Doubao).
    static let chatFontSizes = [12, 13, 14, 15, 16, 18]
    static let chatFontSize = 16
    static func normalizeChatFontSize(_ value: Int?) -> Int {
        guard let value, chatFontSizes.contains(value) else { return chatFontSize }
        return value
    }
    static let busySend = "queue"
    static let afterDispatch = "continue"
    static let multiTask = "parallel"
    static let onCrashTasks = "stop"
    static let onInterrupt = "stop"
    static let imageRead = "tool"
    static let transcriptView = "compact"
    static let collapseTiming = "completion"
    static let foldedReplies = "final"
}

struct AppearanceState: Equatable {
    var theme: ThemeMode = AppearanceDefaults.theme
    var palette: PaletteId = AppearanceDefaults.palette
    var locale: String = AppearanceDefaults.locale
    /// Host/chrome font size (12–20, default 13).
    var fontSize: Int = AppearanceDefaults.fontSize
    /// Transcript body size (12/13/14/15/16/18, default 15).
    var chatFontSize: Int = AppearanceDefaults.chatFontSize
}

enum AppConfig {
    static let productionServerURL = "https://chat-server.example.com"
    static var isSimulator: Bool {
        #if targetEnvironment(simulator)
        true
        #else
        false
        #endif
    }
    static var serverURL: String {
        resolvedInfoString("XgrassServerURL") ?? productionServerURL
    }
    static var relayWebOrigin: String {
        resolvedInfoString("XgrassRelayWebOrigin") ?? "https://chat.example.com"
    }
    static var nodeDomainSuffix: String {
        resolvedInfoString("XgrassNodeDomainSuffix")?
            .trimmingCharacters(in: CharacterSet(charactersIn: "."))
            .lowercased()
            ?? "chat-nodes.example.com"
    }
    private static func resolvedInfoString(_ key: String) -> String? {
        guard let value = (Bundle.main.object(forInfoDictionaryKey: key) as? String)?
            .trimmingCharacters(in: .whitespacesAndNewlines),
              !value.isEmpty, !value.hasPrefix("$(") else { return nil }
        return value
    }
    static var isDebug: Bool {
        #if DEBUG
        return true
        #else
        return false
        #endif
    }
    static let maxDocumentBytes = 64 * 1024 * 1024
    static let maxCueBytes = 16 * 1024 * 1024
    static let maxAttachmentBytes = 20 * 1024 * 1024
    static let maxTextChars = 40_000
    static let maxArchiveEntries = 2_000
}

enum Loopback {
    static func isLoopbackHost(_ host: String) -> Bool {
        let value = host.lowercased()
        return value == "localhost" || value == "127.0.0.1" || value == "::1" || value == "[::1]"
    }
}

/// Accepts only literal IPv4 LAN-usable unicast addresses; never hostnames, loopback or wildcard.
/// Mirrors Android `parseUsableLanIpv4` so Bonjour never connects via `.local` / IPv6 that
/// the node certificate does not cover.
enum LanAddress {
    static func parseUsableIpv4(_ raw: String?) -> String? {
        var trimmed = (raw ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.hasPrefix("/") {
            trimmed = String(trimmed.drop(while: { $0 == "/" || $0.isWhitespace }))
        }
        if let zone = trimmed.split(separator: "%", maxSplits: 1, omittingEmptySubsequences: false).first {
            trimmed = String(zone)
        }
        if trimmed.lowercased().hasPrefix("::ffff:") {
            trimmed = String(trimmed.dropFirst(7))
        }
        let parts = trimmed.split(separator: ".", omittingEmptySubsequences: false)
        guard parts.count == 4 else { return nil }
        var octets = [Int]()
        octets.reserveCapacity(4)
        for part in parts {
            if part.isEmpty || part.count > 3 || part.contains(where: { !$0.isNumber }) { return nil }
            if part.count > 1 && part.hasPrefix("0") { return nil }
            guard let value = Int(part), value >= 0, value <= 255 else { return nil }
            octets.append(value)
        }
        let first = octets[0]
        let second = octets[1]
        if first == 0 || first == 127 || first >= 224 { return nil }
        if first == 169 && second == 254 { return nil }
        if first == 100 && second >= 64 && second <= 127 { return nil }
        if octets[3] == 0 || octets[3] == 255 { return nil }
        return octets.map(String.init).joined(separator: ".")
    }
}

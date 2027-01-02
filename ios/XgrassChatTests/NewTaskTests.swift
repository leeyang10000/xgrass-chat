import XCTest
import Network
@testable import XgrassChat

final class NewTaskParsingTests: XCTestCase {
    func testDraftCardParsesEmptyTaskAndNullSession() throws {
        let raw = try XCTUnwrap(JSONValue.parse("""
        {"ok":true,"taskId":17,"reused":false,"task":{"taskId":17,"sessionId":null,"subAgentId":4,
        "subAgentName":"task","classId":2,"className":"general","task":"","title":"新任务",
        "status":"draft","createdAt":"2027-01-03T00:00:00Z"}}
        """))
        let created = try CreatedTask.from(raw, fallbackTitle: "新任务")
        XCTAssertFalse(created.reused)
        XCTAssertEqual(created.task, TaskCard(taskId: 17, sessionId: nil, subAgentId: 4, subAgentName: "task",
                                              classId: 2, className: "general", task: "", title: "新任务",
                                              status: "draft", createdAt: "2027-01-03T00:00:00Z"))
    }

    func testNullFieldsAndMissingItemStillParse() throws {
        let card = TaskCard.from(["taskId": 3, "sessionId": .null, "subAgentId": .null, "subAgentName": .null,
                                  "classId": .null, "className": .null, "task": .null, "title": .null,
                                  "status": "draft"])
        XCTAssertEqual(card, TaskCard(taskId: 3, status: "draft"))
        let bare = try CreatedTask.from(["ok": true, "taskId": 9, "reused": true], fallbackTitle: "New task")
        XCTAssertEqual(bare, CreatedTask(task: TaskCard(taskId: 9, title: "New task", status: "draft"), reused: true))
    }

    func testRejectedOrMalformedCreateResponsesThrow() {
        XCTAssertThrowsError(try CreatedTask.from(nil, fallbackTitle: ""))
        XCTAssertThrowsError(try CreatedTask.from(["ok": false, "error": "nope"], fallbackTitle: ""))
        XCTAssertThrowsError(try CreatedTask.from(["ok": true], fallbackTitle: ""))
        XCTAssertThrowsError(try CreatedTask.from(["tasks": []], fallbackTitle: ""))
    }

    func testDraftPreviewParses() {
        let payload = TaskPreviewPayload.from([
            "task": ["id": 17, "task": "", "title": "新任务", "status": "draft", "sessionId": .null, "subAgentId": 4],
            "subAgent": .null, "class": .null, "messages": [], "summary": .null,
            "mode": ["active": true, "pending": false],
        ])
        XCTAssertEqual(payload.taskId, 17)
        XCTAssertEqual(payload.taskText, "")
        XCTAssertEqual(payload.title, "新任务")
        XCTAssertEqual(payload.status, "draft")
        XCTAssertEqual(payload.subAgentId, 4)
        XCTAssertEqual(payload.planModeActive, true)
        XCTAssertTrue(payload.messages.isEmpty)
    }

    func testCopyIsLocalized() {
        XCTAssertEqual(statusLabel("draft", locale: "zh"), "未开始")
        XCTAssertEqual(statusLabel("draft", locale: "en"), "Not started")
        XCTAssertEqual(TaskDraft.buttonLabel(locale: "zh"), "新建任务")
        XCTAssertEqual(TaskDraft.buttonLabel(locale: "en"), "New task")
        XCTAssertEqual(TaskDraft.placeholderTitle(locale: "zh"), "新任务")
        XCTAssertEqual(TaskDraft.placeholderTitle(locale: "en"), "New task")
        XCTAssertEqual(TaskDraft.createFailed(locale: "zh"), "新建任务失败")
        XCTAssertEqual(TaskDraft.createFailed(locale: "en"), "Couldn't create task")
        XCTAssertEqual(TaskDraft.emptyHint(locale: "zh"), "发送第一条消息开始这个任务")
        XCTAssertEqual(TaskDraft.emptyHint(locale: "en"), "Send a message to start this task")
        XCTAssertEqual(TaskDraft.provisionalTitle("\n  整理  周报 \n第二行"), "整理 周报")
        XCTAssertEqual(TaskDraft.provisionalTitle(String(repeating: "a", count: 50)), String(repeating: "a", count: 40) + "…")
    }

    func testDrawerRowMatchesDesktopSidebar() {
        let card = TaskCard.from(["taskId": 17, "subAgentName": "task", "title": "你好", "status": "completed",
                                  "createdAt": "2027-01-02T16:44:54.441817+00:00"])
        let zone = TimeZone(secondsFromGMT: 8 * 3600)!
        XCTAssertEqual(DrawerTaskRow.title(card), "#17 你好")
        XCTAssertEqual(DrawerTaskRow.title(TaskCard(taskId: 3, task: "\n one \ntwo")), "#3 one")
        XCTAssertEqual(DrawerTaskRow.title(TaskCard(taskId: 3)), "#3")
        XCTAssertEqual(DrawerTaskRow.meta(card, locale: "zh", timeZone: zone), "task · 已完成 · 1/3 00:44")
        XCTAssertEqual(DrawerTaskRow.meta(TaskCard(taskId: 3, status: "draft"), locale: "en"), "Not started")
        XCTAssertEqual(DrawerTaskRow.timestamp("1796229894000", timeZone: zone),
                       DrawerTaskRow.timestamp("2026-12-02T16:44:54Z", timeZone: zone))
        XCTAssertNil(DrawerTaskRow.timestamp("soon"))
        XCTAssertEqual(DrawerTaskRow.mark("interrupted"), .cancelled)
        XCTAssertEqual(DrawerTaskRow.mark("waiting_user"), .running)
        XCTAssertEqual(DrawerTaskRow.mark("draft"), .idle)
        XCTAssertEqual(DrawerTaskRow.summary(running: 0, total: 17, locale: "zh"), "17 项")
        XCTAssertEqual(DrawerTaskRow.summary(running: 2, total: 17, locale: "en"), "2 in progress")
    }

    func testDraftIsIdleEverywhere() {
        let draft = TaskCard(taskId: 5, subAgentId: 2, title: "新任务", status: "draft")
        let derived = DrawerTaskDerivation.derive(pageTasks: [draft], recentTasks: [], pageTotal: 1,
                                                  query: "未开始", locale: "zh")
        XCTAssertEqual(derived.runningCount, 0)
        XCTAssertEqual(derived.totalCount, 1)
        XCTAssertEqual(derived.visibleTasks, [draft])

        var chat = ChatState()
        chat.entries = [.assistant(AssistantEntry(id: "a", timestamp: 0, taskCards: [draft]))]
        XCTAssertTrue(chat.runningTasks.isEmpty)
        XCTAssertEqual(TaskMentions.reportFollowOn("draft", locale: "zh"), "")

        let colors = XTheme.colors(dark: true, palette: .neutral)
        XCTAssertEqual(statusColor("draft", colors), colors.secondary)
        XCTAssertEqual(taskTint("draft", colors), colors.secondary)
        XCTAssertEqual(taskIconBackground("draft", colors), colors.bgSoft)

        var state = TaskDetailController.State(taskId: 5)
        state.payload = TaskPreview.hintToPayload(draft)
        state.loading = false
        state.status = "draft"
        state.title = draft.title
        state.live = true
        XCTAssertFalse(state.canInterrupt)
        XCTAssertTrue(state.showsDraftHint)
        XCTAssertEqual(state.headerTitle(locale: "zh"), "新任务")
        XCTAssertEqual(state.headerSubtitle(locale: "zh"), "未开始 · #5")
        let ui = state.asChatState()
        XCTAssertFalse(ui.busy)
        XCTAssertFalse(ui.awaitingSessionData, "composer is available for a draft")
        let seats = composerSeats(busy: ui.busy, canSend: true, speechAvailable: true, recording: false)
        XCTAssertTrue(seats.showSend)
        XCTAssertFalse(seats.sendIsStop)
        XCTAssertTrue(composerSendEnabled(canSend: true, submitting: ui.submitting))

        state.status = "running"
        XCTAssertTrue(state.canInterrupt)
        XCTAssertFalse(state.showsDraftHint)
        state.title = ""
        XCTAssertEqual(state.headerTitle(locale: "zh"), "任务 #5")
        XCTAssertEqual(state.headerSubtitle(locale: "zh"), "运行中")
    }

    func testOnlyWorkEventsStartADraft() {
        XCTAssertEqual(TaskDraft.startedStatus(["status": "working"]), "running")
        XCTAssertEqual(TaskDraft.startedStatus(["event": "turn-start"]), "running")
        XCTAssertEqual(TaskDraft.startedStatus(["event": "message", "status": "draft"]), "running")
        XCTAssertEqual(TaskDraft.startedStatus(["event": "waiting-user", "status": "sleeping"]), "waiting_user")
        XCTAssertNil(TaskDraft.startedStatus(["event": "mode", "status": "working"]))
        XCTAssertNil(TaskDraft.startedStatus(["event": "mode", "status": "draft"]))
        XCTAssertNil(TaskDraft.startedStatus(["status": "draft"]))
        XCTAssertNil(TaskDraft.startedStatus(["event": "renamed"]))
        XCTAssertNil(TaskDraft.startedStatus(["status": "sleeping"]))
    }

    func testReducerKeepsDraftsIdleUntilWorkStarts() {
        let mode = agentEvent(["taskId": 5, "childId": .null, "status": "draft", "event": "mode", "active": true])
        XCTAssertTrue(ChatReducer.reduce(ChatState(), mode).entries.isEmpty)
        let legacyMode = agentEvent(["taskId": 5, "childId": .null, "status": "sleeping", "event": "mode"])
        XCTAssertTrue(ChatReducer.reduce(ChatState(), legacyMode).entries.isEmpty)

        var chat = ChatState()
        chat.entries = [.assistant(AssistantEntry(id: "a", timestamp: 0, taskCards: [
            TaskCard(taskId: 5, title: "新任务", status: "draft"),
        ]))]
        XCTAssertEqual(ChatReducer.reduce(chat, mode), chat)
        let started = ChatReducer.reduce(chat, agentEvent([
            "taskId": 5, "subAgentId": 8, "childId": "s1", "status": "working", "event": "message", "text": "Fix it",
        ]))
        let card = started.allTasks.first
        XCTAssertEqual(card?.status, "running")
        XCTAssertEqual(card?.title, "Fix it")
        XCTAssertEqual(card?.task, "Fix it")
        XCTAssertEqual(card?.subAgentId, 8)
        XCTAssertEqual(started.runningTasks.count, 1)
    }

    func testListInsertAndMerge() {
        let old = TaskCard(taskId: 3, task: "old", status: "completed")
        let mid = TaskCard(taskId: 6, task: "mid", status: "completed")
        var list = TaskListState(tasks: [mid, old], hasMore: true, beforeId: 3, total: 10)
        let draft = TaskCard(taskId: 9, title: "新任务", status: "draft")
        list.insert(CreatedTask(task: draft, reused: false))
        list.insert(CreatedTask(task: draft, reused: true))
        XCTAssertEqual(list.tasks.map(\.taskId), [9, 6, 3])
        XCTAssertEqual(list.total, 11)
        list.insert(CreatedTask(task: TaskCard(taskId: 4, status: "draft"), reused: true))
        XCTAssertEqual(list.tasks.map(\.taskId), [9, 6, 4, 3])
        XCTAssertEqual(list.total, 11)

        let started = TaskCard(taskId: 9, task: "go", title: "go", status: "running")
        list.mergeFirstPage(TaskListPage(tasks: [started, mid], hasMore: true, beforeId: 6, total: 12))
        XCTAssertEqual(list.tasks.map(\.taskId), [9, 6, 4, 3])
        XCTAssertEqual(list.tasks.first?.title, "go")
        XCTAssertEqual(list.beforeId, 3, "older pages keep their cursor")
        list.mergeFirstPage(TaskListPage(tasks: [started], hasMore: false, beforeId: nil, total: 1))
        XCTAssertEqual(list.tasks, [started])
        XCTAssertFalse(list.hasMore)
    }
}

@MainActor
final class NewTaskFlowTests: XCTestCase {
    private var node: FakeTaskNode!
    private var manager: NodeSessionManager!
    private var repository: TaskRepository!
    private var store: MemorySecureStore!
    private var chat: ChatController!
    private var generation: Int64 = 0

    override func setUp() async throws {
        node = try FakeTaskNode()
        try await node.start()
        manager = NodeSessionManager()
        repository = TaskRepository(nodeManager: manager)
        repository.draftRefreshDelays = [20, 20]
        store = MemorySecureStore()
        chat = ChatController(nodeManager: manager, store: store)
        generation = try connect()
    }

    override func tearDown() async throws {
        manager.disconnect()
        node.stop()
    }

    @discardableResult
    private func connect() throws -> Int64 {
        let meta = NodeMeta(harnessId: "h1", protocolVersion: 1, capabilities: [:])
        return try XCTUnwrap(manager.switchTo(harnessId: "h1", label: "node", origin: node.origin,
                                              token: "t", source: "manual", meta: meta)).generation
    }

    private func waitUntil(_ what: String, file: StaticString = #filePath, line: UInt = #line,
                           _ condition: () -> Bool) async {
        for _ in 0..<500 {
            if condition() { return }
            try? await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTFail("timed out waiting for \(what)", file: file, line: line)
    }

    private func openDraft() async -> TaskDetailController {
        await repository.loadFirstPage(generation: generation)
        _ = await repository.createTask(locale: "zh", generation: generation)
        let controller = TaskDetailController(taskId: 17, chat: chat, repository: repository,
                                              nodeManager: manager, store: store)
        controller.start()
        await waitUntil("outline") { controller.state.full }
        return controller
    }

    func testCreateInsertsThenReuses() async {
        await repository.loadFirstPage(generation: generation)
        let first = await repository.createTask(locale: "en", generation: generation)
        guard case .created(let card) = first else { return XCTFail("expected a task, got \(first)") }
        XCTAssertEqual(card.taskId, 17)
        XCTAssertEqual(card.status, "draft")
        XCTAssertNil(card.sessionId)
        XCTAssertEqual(node.requests("/api/tasks/new").first?.method, "POST")
        XCTAssertEqual(node.requests("/api/tasks/new").first?.body, ["title": "New task"])
        XCTAssertEqual(repository.list.tasks.map(\.taskId), [17, 3])
        XCTAssertEqual(repository.list.total, 2)

        let second = await repository.createTask(locale: "en", generation: generation)
        XCTAssertEqual(second, .created(card))
        XCTAssertEqual(repository.list.tasks.map(\.taskId), [17, 3])
        XCTAssertEqual(repository.list.total, 2)
    }

    func testSecondTapWhileInFlightIsIgnored() async {
        node.hold("/api/tasks/new")
        let repository = repository!, generation = generation
        let first = Task { await repository.createTask(locale: "zh", generation: generation) }
        await waitUntil("request") { !self.node.requests("/api/tasks/new").isEmpty }
        XCTAssertTrue(repository.list.creating)
        let second = await repository.createTask(locale: "zh", generation: generation)
        XCTAssertEqual(second, .ignored)
        node.release("/api/tasks/new")
        guard case .created = await first.value else { return XCTFail("expected a task") }
        XCTAssertFalse(repository.list.creating)
        XCTAssertEqual(node.requests("/api/tasks/new").count, 1)
        await repository.waitForRefresh()
    }

    func testFailuresReportAndReenable() async {
        await repository.loadFirstPage(generation: generation)
        for status in [400, 403, 404, 405] {
            node.fail("/api/tasks/new", status: status)
            let outcome = await repository.createTask(locale: "zh", generation: generation)
            XCTAssertEqual(outcome, .failed, "HTTP \(status)")
            XCTAssertFalse(repository.list.creating)
        }
        node.fail("/api/tasks/new", status: 200)
        let outcome = await repository.createTask(locale: "zh", generation: generation)
        XCTAssertEqual(outcome, .failed)
        XCTAssertEqual(repository.list.tasks.map(\.taskId), [3])
    }

    func testResponsesAfterConnectionSwitchAreDropped() async throws {
        for status in [nil, 500] as [Int?] {
            node.fail("/api/tasks/new", status: status)
            node.hold("/api/tasks/new")
            let before = node.requests("/api/tasks/new").count
            let repository = repository!, stale = generation
            let pending = Task { await repository.createTask(locale: "zh", generation: stale) }
            await waitUntil("request") { self.node.requests("/api/tasks/new").count > before }
            generation = try connect()
            XCTAssertTrue(repository.listState(for: generation).tasks.isEmpty)
            XCTAssertFalse(repository.listState(for: generation).creating)
            node.release("/api/tasks/new")
            let outcome = await pending.value
            XCTAssertEqual(outcome, .ignored)
            XCTAssertFalse(repository.list.tasks.contains { $0.taskId == 17 })
            XCTAssertNil(repository.knownTask(17))

            let late = await repository.createTask(locale: "zh", generation: stale)
            XCTAssertEqual(late, .ignored)
            XCTAssertEqual(node.requests("/api/tasks/new").count, before + 1)
        }
        await repository.loadFirstPage(generation: generation)
        XCTAssertEqual(repository.list.generation, generation)
    }

    func testTaskCreatedDuringFirstLoadSurvives() async {
        node.hold("/api/tasks")
        let repository = repository!, generation = generation
        let load = Task { await repository.loadFirstPage(generation: generation) }
        await waitUntil("list request") { !self.node.requests("/api/tasks").isEmpty }
        _ = await repository.createTask(locale: "zh", generation: generation)
        node.release("/api/tasks")
        await load.value
        XCTAssertEqual(repository.list.tasks.map(\.taskId), [17, 3])
        XCTAssertEqual(repository.list.total, 2)
    }

    func testFirstMessageStartsDraftAndUpdatesTitles() async {
        let controller = await openDraft()
        defer { controller.close() }
        XCTAssertTrue(controller.state.showsDraftHint)
        XCTAssertFalse(controller.state.live)
        XCTAssertFalse(controller.state.canInterrupt)
        XCTAssertEqual(controller.state.title, "新任务")
        controller.interruptSubAgent()

        controller.updateDraft("整理周报\n细节")
        XCTAssertTrue(controller.sendDraft())
        XCTAssertFalse(controller.state.showsDraftHint)
        XCTAssertEqual(controller.state.entries.first?.user?.text, "整理周报\n细节")
        controller.updateDraft("again")
        XCTAssertFalse(controller.sendDraft(), "one first message at a time")
        controller.updateDraft("")

        await waitUntil("host title") { controller.state.title == "Host: 整理周报" }
        await repository.waitForRefresh()
        XCTAssertEqual(controller.state.status, "running")
        XCTAssertTrue(controller.state.live)
        XCTAssertTrue(controller.state.canInterrupt)
        XCTAssertEqual(controller.state.entries.filter(\.isUser).count, 1)
        XCTAssertEqual(repository.knownTask(17)?.title, "Host: 整理周报")
        XCTAssertEqual(repository.knownTask(17)?.status, "running")
        XCTAssertEqual(node.requests("/api/tasks/17/message").count, 1)
        XCTAssertTrue(node.requests("/api/sub-agents/4/interrupt").isEmpty)
        controller.receive(generation: generation, agentEvent(["taskId": 17, "status": "working",
                                                               "event": "message", "text": "整理周报\n细节"]))
        XCTAssertEqual(controller.state.entries.filter(\.isUser).count, 1, "a late echo is not duplicated")

        node.setStatus("completed")
        repository.handleEvent(generation: generation, agentEvent(["taskId": 17, "stopReason": "completed"],
                                                                  type: "subagent-settled"))
        await repository.waitForRefresh()
        XCTAssertEqual(repository.knownTask(17)?.status, "completed")
    }

    func testLiveEventsBeforeResponseDoNotDuplicate() async {
        let controller = await openDraft()
        defer { controller.close() }
        node.hold("/api/tasks/17/message")
        controller.updateDraft("hello")
        controller.sendDraft()
        await waitUntil("send") { !self.node.requests("/api/tasks/17/message").isEmpty }
        controller.receive(generation: generation, agentEvent(["taskId": 17, "subAgentId": 4, "status": "working"]))
        controller.receive(generation: generation, agentEvent(["taskId": 17, "status": "working",
                                                               "event": "message", "text": "hello"]))
        XCTAssertEqual(controller.state.status, "running")
        XCTAssertEqual(controller.state.entries.filter(\.isUser).count, 1)
        node.release("/api/tasks/17/message")
        await waitUntil("host title") { controller.state.title == "Host: hello" && !controller.state.starting }
        XCTAssertEqual(controller.state.entries.filter(\.isUser).count, 1)
    }

    func testRemoteStartMovesDraftToWorking() async {
        node.omitPreviewTitle = true
        node.omitTranscript = true
        let controller = await openDraft()
        defer { controller.close() }
        let mode = agentEvent(["taskId": 17, "status": "draft", "event": "mode", "active": true])
        controller.receive(generation: generation, mode)
        repository.handleEvent(generation: generation, mode)
        XCTAssertTrue(controller.state.isDraft)
        XCTAssertTrue(controller.state.planModeActive)
        XCTAssertEqual(repository.knownTask(17)?.status, "draft")

        node.startTask("remote work")
        let spawn = agentEvent(["taskId": 17, "subAgentId": 4, "status": "working"])
        let message = agentEvent(["taskId": 17, "status": "working", "event": "message", "text": "remote work"])
        for event in [spawn, message] {
            repository.handleEvent(generation: generation, event)
            controller.receive(generation: generation, event)
        }
        XCTAssertEqual(controller.state.status, "running")
        XCTAssertTrue(controller.state.live)
        XCTAssertEqual(controller.state.title, "remote work")
        XCTAssertEqual(repository.knownTask(17)?.status, "running")
        XCTAssertEqual(repository.knownTask(17)?.title, "remote work")

        await waitUntil("title from list") { controller.state.title == "Host: remote work" }
        await repository.waitForRefresh()
        XCTAssertEqual(repository.knownTask(17)?.title, "Host: remote work")
        XCTAssertEqual(controller.state.entries.first?.user?.text, "remote work",
                       "the first message stays until the transcript has it")
    }

    func testTitledStartEventForUnknownDraftRefreshesList() async {
        await repository.loadFirstPage(generation: generation)
        node.seedDraft()
        node.startTask("elsewhere")
        repository.handleEvent(generation: generation, agentEvent([
            "taskId": 17, "status": "working", "title": "Host: elsewhere", "task": "elsewhere",
        ]))
        await repository.waitForRefresh()
        XCTAssertEqual(repository.knownTask(17)?.title, "Host: elsewhere")
        XCTAssertEqual(repository.list.total, 2)
    }

    func testFailedFirstMessageRestoresDraft() async {
        let controller = await openDraft()
        defer { controller.close() }
        node.fail("/api/tasks/17/message", status: 400)
        controller.updateDraft("hello")
        controller.sendDraft()
        await waitUntil("failure") { controller.state.error != nil }
        XCTAssertTrue(controller.state.showsDraftHint)
        XCTAssertEqual(controller.state.draft, "hello")
        XCTAssertFalse(controller.state.starting)
        XCTAssertEqual(repository.knownTask(17)?.status, "draft")
    }

    func testPlanCommandOnDraft() async {
        node.plan = true
        let controller = await openDraft()
        defer { controller.close() }
        XCTAssertTrue(controller.state.planModeActive)
        controller.updateDraft("/agent")
        controller.sendDraft()
        await waitUntil("mode") { !controller.state.planModeActive }
        XCTAssertTrue(controller.state.isDraft)
        XCTAssertTrue(node.requests("/api/tasks/17/message").isEmpty)

        controller.updateDraft("/plan map it out")
        controller.sendDraft()
        await waitUntil("started") { controller.state.status == "running" }
        let body = node.requests("/api/tasks/17/message").first?.body
        XCTAssertEqual(body?.str("text"), "map it out")
        XCTAssertEqual(body?.bool("plan"), true)
    }

    func testDraftFromOldConnectionIsNotSent() async throws {
        let controller = await openDraft()
        defer { controller.close() }
        try connect()
        controller.updateDraft("hello")
        XCTAssertFalse(controller.sendDraft())
        XCTAssertEqual(controller.state.draft, "hello")
        XCTAssertTrue(node.requests("/api/tasks/17/message").isEmpty)
    }
}

private func agentEvent(_ agent: JSONValue, type: String = "subagent") -> ChatEvent {
    ChatEvent.parse(["type": .string(type), "agent": agent])!
}

/// Loopback stand-in for the host's task API.
private final class FakeTaskNode: @unchecked Sendable {
    struct Request {
        let method: String
        let path: String
        let body: JSONValue
    }

    private let listener: NWListener
    private let queue = DispatchQueue(label: "fake-task-node")
    private let lock = NSLock()
    private var log: [Request] = []
    private var held: [String: [() -> Void]] = [:]
    private var failures: [String: Int] = [:]
    private var task: JSONValue?
    private var transcript: [JSONValue] = []
    private var _plan = false
    private var _omitPreviewTitle = false
    private var _omitTranscript = false
    private(set) var origin = ""

    var plan: Bool { get { locked { _plan } } set { locked { _plan = newValue } } }
    var omitPreviewTitle: Bool { get { locked { _omitPreviewTitle } } set { locked { _omitPreviewTitle = newValue } } }
    var omitTranscript: Bool { get { locked { _omitTranscript } } set { locked { _omitTranscript = newValue } } }

    init() throws {
        let params = NWParameters.tcp
        params.requiredLocalEndpoint = .hostPort(host: .ipv4(.loopback), port: .any)
        listener = try NWListener(using: params)
    }

    private func locked<T>(_ body: () -> T) -> T {
        lock.lock(); defer { lock.unlock() }
        return body()
    }

    func start() async throws {
        listener.newConnectionHandler = { [weak self] connection in
            guard let self else { return }
            connection.start(queue: self.queue)
            self.read(connection, Data())
        }
        let port: UInt16 = try await withCheckedThrowingContinuation { continuation in
            listener.stateUpdateHandler = { [weak listener] state in
                switch state {
                case .ready:
                    listener?.stateUpdateHandler = nil
                    continuation.resume(returning: listener?.port?.rawValue ?? 0)
                case .failed(let error):
                    listener?.stateUpdateHandler = nil
                    continuation.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: queue)
        }
        origin = "http://127.0.0.1:\(port)"
    }

    func stop() { listener.cancel() }
    func requests(_ path: String) -> [Request] { locked { log.filter { $0.path == path } } }
    func hold(_ path: String) { locked { held[path] = [] } }
    func fail(_ path: String, status: Int?) { locked { failures[path] = status } }
    func setStatus(_ status: String) { locked { task?.set("status", .string(status)) } }
    func startTask(_ text: String) { locked { begin(text) } }
    func seedDraft() { locked { _ = route(Request(method: "POST", path: "/api/tasks/new", body: ["title": "新任务"])) } }

    func release(_ path: String) {
        let pending = locked { held.removeValue(forKey: path) ?? [] }
        queue.async { pending.forEach { $0() } }
    }

    private func begin(_ text: String) {
        task?.set("status", "running")
        task?.set("task", .string(text))
        task?.set("sessionId", "s1")
        let first = text.split(separator: "\n").first.map(String.init) ?? text
        task?.set("title", .string("Host: \(first)"))
        transcript = _omitTranscript ? [] : [["role": "user", "seq": 1, "text": .string(text), "timestamp": 1]]
    }

    private func route(_ request: Request) -> (Int, JSONValue) {
        log.append(request)
        if let status = failures[request.path] { return (status, ["ok": false, "error": "nope"]) }
        switch request.path {
        case "/api/tasks":
            let old: JSONValue = ["taskId": 3, "task": "old", "title": "", "status": "completed"]
            let tasks = (task.map { [$0] } ?? []) + [old]
            return (200, ["tasks": .array(tasks), "hasMore": false, "beforeId": .null,
                          "total": .number(Double(tasks.count))])
        case "/api/tasks/new":
            let reused = task != nil
            if !reused {
                task = ["taskId": 17, "sessionId": .null, "subAgentId": 4, "subAgentName": "task",
                        "classId": 1, "className": "general", "task": "", "title": request.body["title"],
                        "status": "draft", "createdAt": "2027-01-03T00:00:00Z"]
            }
            return (200, ["ok": true, "taskId": 17, "reused": .bool(reused), "task": task!])
        case "/api/tasks/17/preview":
            guard var record = task else { return (404, ["error": "missing"]) }
            record.set("id", 17)
            if _omitPreviewTitle { record.remove("title") }
            return (200, ["task": record, "subAgent": ["id": 4, "name": "task", "status": "sleeping"],
                          "class": ["id": 1, "name": "general"], "messages": .array(transcript),
                          "summary": .null, "mode": ["active": .bool(_plan), "pending": false]])
        case "/api/tasks/17/message":
            begin(request.body.str("text"))
            return (200, ["ok": true])
        case "/api/tasks/17/mode":
            _plan = request.body.bool("active")
            return (200, ["active": .bool(_plan), "pending": false])
        default:
            return (404, ["error": "missing"])
        }
    }

    private func read(_ connection: NWConnection, _ buffer: Data) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { [weak self] data, _, done, error in
            guard let self, error == nil else { connection.cancel(); return }
            let bytes = buffer + (data ?? Data())
            guard let end = bytes.range(of: Data("\r\n\r\n".utf8)) else {
                if done { connection.cancel() } else { self.read(connection, bytes) }
                return
            }
            let lines = String(decoding: bytes[..<end.lowerBound], as: UTF8.self).components(separatedBy: "\r\n")
            let parts = lines[0].split(separator: " ").map(String.init)
            let length = lines.compactMap { line -> Int? in
                let pair = line.split(separator: ":", maxSplits: 1)
                guard pair.count == 2, pair[0].lowercased() == "content-length" else { return nil }
                return Int(pair[1].trimmingCharacters(in: .whitespaces))
            }.first ?? 0
            let body = Data(bytes[end.upperBound...])
            guard body.count >= length, parts.count >= 2 else {
                if done { connection.cancel() } else { self.read(connection, bytes) }
                return
            }
            let path = String(parts[1].split(separator: "?")[0])
            let request = Request(method: parts[0], path: path, body: JSONValue.parse(body) ?? .null)
            let immediate: (() -> Void)? = self.locked {
                let (status, payload) = self.route(request)
                let content = payload.data()
                var packet = Data("HTTP/1.1 \(status) X\r\nContent-Type: application/json\r\nContent-Length: \(content.count)\r\nConnection: close\r\n\r\n".utf8)
                packet.append(content)
                let send = {
                    connection.send(content: packet, contentContext: .finalMessage, isComplete: true,
                                    completion: .contentProcessed { _ in connection.cancel() })
                }
                if self.held[path] != nil {
                    self.held[path]?.append(send)
                    return nil
                }
                return send
            }
            immediate?()
        }
    }
}

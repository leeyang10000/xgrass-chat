import XCTest
import UIKit
@testable import XgrassChat

final class ChatDomainTests: XCTestCase {
    private func event(_ type: String, _ extra: JSONValue = .object([:])) -> ChatEvent {
        var obj: JSONValue = .object(["type": .string(type)])
        for (k, v) in extra.objectValue ?? [:] { obj.set(k, v) }
        return ChatEvent.parse(obj)!
    }

    func testHistoryMergesConsecutiveAssistantRowsAndKeepsStableIds() {
        let raw: JSONValue = [
            "messages": .array([
                .object(["role": "user", "seq": 1, "text": "hi", "timestamp": .number(1000)]),
                .object(["role": "assistant", "seq": 2, "timestamp": .number(2000), "text": "part1",
                         "usage": .object(["inputTokens": .number(10), "outputTokens": .number(5)])]),
                .object(["role": "assistant", "seq": 3, "timestamp": .number(2600), "text": "part2",
                         "usage": .object(["inputTokens": .number(3), "cacheReadTokens": .number(7), "outputTokens": .number(2)])]),
            ]),
            "schedules": .array([]),
            "hasMore": true,
            "beforeSeq": 1,
            "stats": .object(["contextWindow": .number(128000), "pressureTokens": .number(1000)]),
        ]
        let payload = HistoryPayload.from(raw)
        let state = ChatReducer.fromHistory(payload, generation: 3)
        XCTAssertEqual(state.entries.count, 2)
        XCTAssertEqual(state.streamGeneration, 3)
        XCTAssertEqual(state.beforeSeq, 1)
        XCTAssertTrue(state.hasMore)
        guard case .assistant(let a) = state.entries[1] else { return XCTFail("missing assistant") }
        XCTAssertEqual(a.text, "part1\npart2")
        XCTAssertEqual(a.replyParts, ["part1", "part2"])
        XCTAssertEqual(TurnMetrics.totalTokens(a.metrics ?? AssistantMetrics()), 27)
        XCTAssertFalse(a.live)
        XCTAssertTrue(a.finalized)
    }

    func testHistoryMergesOutlineProcessBucketsAndSeqs() {
        let raw: JSONValue = [
            "messages": .array([
                .object([
                    "role": "assistant", "seq": 2, "timestamp": .number(2000), "text": "one",
                    "process": .object(["commands": .number(2), "pending": .bool(true)]),
                ]),
                .object([
                    "role": "assistant", "seq": 5, "timestamp": .number(5000), "text": "two",
                    "process": .object(["reads": .number(3), "thoughts": .number(1), "pending": .bool(true)]),
                ]),
            ]),
        ]
        let state = ChatReducer.fromHistory(HistoryPayload.from(raw), generation: 1)
        XCTAssertEqual(state.entries.count, 1, "outline process rows must merge like Tauri")
        guard case .assistant(let a) = state.entries[0] else { return XCTFail("missing assistant") }
        XCTAssertEqual(a.text, "one\ntwo")
        XCTAssertEqual(a.processSeqs, [2, 5])
        XCTAssertTrue(a.processPending)
        XCTAssertEqual(a.processCounts.commands, 2)
        XCTAssertEqual(a.processCounts.reads, 3)
        XCTAssertEqual(a.processCounts.thoughts, 1)
        XCTAssertEqual(a.processSummary, "+ 2 条命令，1 次思考，3 次读取")
        XCTAssertTrue(a.hasProcessBar)
    }

    func testHistoryDoesNotDropProcessOnlyOutlineRows() {
        let raw: JSONValue = [
            "messages": .array([
                .object([
                    "role": "assistant", "seq": 2, "timestamp": .number(2000),
                    "process": .object(["thoughts": .number(1), "pending": .bool(true)]),
                ]),
            ]),
        ]
        let state = ChatReducer.fromHistory(HistoryPayload.from(raw), generation: 1)
        guard case .assistant(let a) = state.entries[0] else { return XCTFail() }
        XCTAssertTrue(a.text.isEmpty)
        XCTAssertEqual(a.processSeqs, [2])
        XCTAssertTrue(a.hasProcessBar)
        XCTAssertTrue(assistantHasVisibleContent(a))
    }

    func testHistoryReadsOutlinePresentedWithoutTools() {
        let raw: JSONValue = [
            "messages": .array([
                .object([
                    "role": "assistant", "seq": 2, "timestamp": .number(2000), "text": "done",
                    "process": .object(["tools": .number(1), "pending": .bool(true)]),
                    "presented": .array([
                        .object(["path": .string("out/game.html"), "description": .string("贪吃蛇")]),
                    ]),
                    "workerSummary": .object([
                        "title": .string("交付"),
                        "summary": .string("已完成"),
                        "files": .array([
                            .object(["path": .string("out/game.html"), "description": .string("贪吃蛇")]),
                        ]),
                    ]),
                ]),
            ]),
        ]
        let state = ChatReducer.fromHistory(HistoryPayload.from(raw), generation: 1)
        guard case .assistant(let a) = state.entries[0] else { return XCTFail() }
        XCTAssertEqual(a.presented.first?.path, "out/game.html")
        XCTAssertEqual(a.presented.first?.description, "贪吃蛇")
        XCTAssertEqual(a.workerSummary?.files.first?.path, "out/game.html")
        XCTAssertTrue(a.tools.isEmpty, "outline must not load present tool bodies")
        XCTAssertTrue(a.hasProcessBar)
    }

    func testHistoryStableIdsAcrossPagesDoNotDuplicate() {
        let page1: JSONValue = [
            "messages": .array([
                .object(["role": "user", "seq": .number(11), "text": "a", "timestamp": .number(1)]),
                .object(["role": "assistant", "seq": .number(12), "text": "b", "timestamp": .number(2)]),
            ]),
            "hasMore": true, "beforeSeq": 5,
        ]
        let page2: JSONValue = [
            "messages": .array([
                .object(["role": "user", "seq": .number(8), "text": "older", "timestamp": .number(-2)]),
                .object(["role": "assistant", "seq": .number(9), "text": "older reply", "timestamp": .number(-1)]),
            ]),
            "hasMore": false, "beforeSeq": 2,
        ]
        var state = ChatReducer.fromHistory(HistoryPayload.from(page1), generation: 1)
        let initial = state.entries.map(\.id)
        state = ChatReducer.prependHistory(state, payload: HistoryPayload.from(page2), pageBoundary: 5)
        XCTAssertEqual(state.entries.count, 4)
        XCTAssertEqual(Array(state.entries.suffix(2)).map(\.id), initial)
        XCTAssertFalse(state.hasMore)
        // Repeating the same page must add nothing and stall the cursor.
        let before = state.entries.count
        state = ChatReducer.prependHistory(state, payload: HistoryPayload.from(page2), pageBoundary: 5)
        XCTAssertEqual(state.entries.count, before)
        XCTAssertFalse(state.hasMore)
    }

    func testHistoryResumeKeepsPlanModeAndOlderRows() {
        let older: JSONValue = [
            "messages": .array([
                .object(["role": "user", "seq": 1, "text": "old", "timestamp": .number(1)]),
                .object(["role": "assistant", "seq": 2, "text": "old reply", "timestamp": .number(2)]),
            ]),
            "hasMore": false, "beforeSeq": 1,
        ]
        let latest: JSONValue = [
            "messages": .array([
                .object(["role": "user", "seq": 3, "text": "new", "timestamp": .number(3)]),
                .object(["role": "assistant", "seq": 4, "text": "new reply", "timestamp": .number(4)]),
            ]),
            "hasMore": true, "beforeSeq": 3,
        ]
        var state = ChatReducer.fromHistory(HistoryPayload.from(latest), generation: 1)
        state = ChatReducer.prependHistory(state, payload: HistoryPayload.from(older), pageBoundary: 3)
        state.planModeActive = true
        state.draft = "keep me"
        let resumed = ChatReducer.reconcileHistory(state, payload: HistoryPayload.from(latest))
        XCTAssertTrue(resumed.planModeActive)
        XCTAssertEqual(resumed.draft, "keep me")
        XCTAssertEqual(resumed.entries.count, 4)
        XCTAssertEqual(resumed.entries.first?.id, state.entries.first?.id)
        XCTAssertFalse(resumed.hasMore)
        XCTAssertEqual(resumed.beforeSeq, 1)
        let withMode = ChatReducer.applyMode(resumed, raw: ["mode": .object(["active": .bool(false), "pending": .bool(true)])])
        XCTAssertFalse(withMode.planModeActive)
        XCTAssertTrue(withMode.planModePending)
    }

    func testStreamingDeltasToolsApprovalAndDone() {
        var state = ChatReducer.reduce(ChatState(), event("turn-start"))
        XCTAssertTrue(state.busy)
        state = ChatReducer.reduce(state, event("thinking-delta", ["delta": .string("plan")]))
        state = ChatReducer.reduce(state, event("text-delta", ["delta": .string("Hel")]))
        state = ChatReducer.reduce(state, event("text-delta", ["delta": .string("lo")]))
        state = ChatReducer.reduce(state, event("tool-start", ["tool_call_id": .string("t1"), "tool_name": .string("present")]))
        let toolDetails: JSONValue = [
            "files": .array([.object(["path": .string("out/a.md"), "description": .string("delivery")])]),
            "taskCard": .object(["taskId": .number(7), "task": .string("do work"), "status": .string("running")]),
            "plan": .string("# Plan"),
        ]
        state = ChatReducer.reduce(state, event("tool-end", [
            "tool_call_id": .string("t1"), "tool_name": .string("present"),
            "content": .string("ok"), "details": toolDetails,
        ]))
        state = ChatReducer.reduce(state, event("approval-ask", [
            "request_id": .string("r1"), "tool_name": .string("shell"), "permissions": .string("exec"),
            "justification": .string("run"), "rememberable": .bool(true),
        ]))
        XCTAssertEqual(state.approvals.first?.requestId, "r1")
        state = ChatReducer.reduce(state, event("done", ["duration_ms": .number(1234)]))
        XCTAssertFalse(state.busy)
        XCTAssertTrue(state.approvals.isEmpty)
        guard case .assistant(let a) = state.entries.last else { return XCTFail() }
        XCTAssertEqual(a.text, "Hello")
        XCTAssertEqual(a.thinking, "plan")
        XCTAssertEqual(a.tools.first?.id, "t1")
        XCTAssertEqual(a.tools.first?.content, "ok")
        XCTAssertEqual(a.presented.first?.path, "out/a.md")
        XCTAssertEqual(a.planCards.first?.plan, "# Plan")
        XCTAssertEqual(a.taskCards.first?.taskId, 7)
        XCTAssertEqual(a.stopReason, "stop")
        XCTAssertEqual(a.durationMs, 1234)
        XCTAssertFalse(a.live)
        XCTAssertTrue(a.finalized)
    }

    func testDoneKeepsTaskCardsAndWorkerSummaryWithoutText() {
        var state = ChatReducer.reduce(ChatState(), event("turn-start"))
        state = ChatReducer.reduce(state, event("tool-end", [
            "tool_call_id": .string("t1"), "tool_name": .string("delegate"),
            "details": .object([
                "taskCard": .object(["taskId": .number(9), "task": .string("audit"), "status": .string("running")]),
            ]),
        ]))
        state = ChatReducer.reduce(state, event("done", ["duration_ms": .number(800)]))
        guard case .assistant(let a) = state.entries.last else { return XCTFail("live task row dropped") }
        XCTAssertFalse(a.live)
        XCTAssertEqual(a.taskCards.first?.taskId, 9)
        XCTAssertTrue(a.text.isEmpty)
    }

    func testSubagentReportOwnsSummaryInsideCardNotAsReplyText() {
        var state = ChatReducer.reduce(ChatState(), event("turn-start"))
        state = ChatReducer.reduce(state, event("subagent-report", [
            "task_id": .number(4),
            "summary": .string("worker wrote this"),
            "task_report": .object([
                "taskId": .number(4), "task": .string("write summary"),
                "title": .string("交付"), "summary": .string("## 凡人修仙传\n\n灵界。"),
                "status": .string("completed"), "subAgentName": .string("writer"),
            ]),
        ]))
        guard case .assistant(let report) = state.entries.last else { return XCTFail() }
        XCTAssertTrue(report.text.isEmpty)
        XCTAssertEqual(report.taskReports.first?.summary, "## 凡人修仙传\n\n灵界。")
        let footers = TurnActions.deriveTurnFooters(state.entries)
        XCTAssertEqual(footers[report.id]?.text.contains("凡人修仙传"), true)
    }

    func testRecentTasksShowNewestFirstAndMergePagedReports() {
        let state = ChatState(entries: [
            .assistant(AssistantEntry(id: "cards", timestamp: 1, taskCards: [
                TaskCard(taskId: 12, task: "Newest", status: "running"),
                TaskCard(taskId: 8, subAgentName: "writer", task: "Draft", status: "pending"),
                TaskCard(taskId: 0)
            ])),
            .assistant(AssistantEntry(id: "reports", timestamp: 2, taskReports: [
                TaskReportCard(taskId: 10, title: "Only report", status: "failed"),
                TaskReportCard(taskId: 8, status: "completed")
            ]))
        ])
        let tasks = state.recentTasks
        XCTAssertEqual(tasks.map(\.taskId), [12, 10, 8])
        XCTAssertEqual(tasks.map(\.task), ["Newest", "Only report", "Draft"])
        XCTAssertEqual(tasks.map(\.status), ["running", "failed", "completed"])
        XCTAssertEqual(tasks.last?.subAgentName, "writer")
        XCTAssertTrue(ChatState().recentTasks.isEmpty)
    }

    func testHistoryTaskReportDoesNotRepeatSummaryAsMarkdownBody() {
        let raw: JSONValue = [
            "messages": .array([
                .object(["role": "user", "seq": 1, "text": "go", "timestamp": .number(1)]),
                .object([
                    "role": "assistant", "seq": 2, "timestamp": .number(2),
                    "text": "## 凡人修仙传\n\n灵界。",
                    "taskReport": .object([
                        "taskId": .number(4), "task": .string("write"),
                        "title": .string("交付"), "summary": .string("## 凡人修仙传\n\n灵界。"),
                    ]),
                ]),
            ]),
        ]
        let state = ChatReducer.fromHistory(HistoryPayload.from(raw), generation: 1)
        guard case .assistant(let a) = state.entries.last else { return XCTFail() }
        XCTAssertEqual(a.text, "")
        XCTAssertEqual(a.taskReports.first?.summary.contains("凡人修仙传"), true)
        XCTAssertFalse(TurnActions.deriveTurnFooters(state.entries).isEmpty)
    }

    func testDispatchThenStopReportStayTwoTurns() {
        let raw: JSONValue = [
            "messages": .array([
                .object(["role": "user", "seq": 1, "text": "go", "timestamp": .number(1)]),
                .object([
                    "role": "assistant", "seq": 2, "timestamp": .number(2),
                    "text": "已创建 任务 #14 · cards，正在处理「修复BGM」。",
                    "tools": .array([.object([
                        "id": "t1", "name": "dispatch_task",
                        "details": .object(["taskCards": .array([.object([
                            "taskId": .number(14), "subAgentName": "cards",
                            "task": "修复BGM", "status": "running",
                        ])])]),
                    ])]),
                ]),
                .object([
                    "role": "assistant", "seq": 3, "timestamp": .number(3),
                    "text": "任务 #14 已被停止。",
                    "taskReport": .object([
                        "taskId": .number(14), "subAgentName": "cards", "task": "修复BGM",
                        "title": "修复BGM", "summary": "stopped", "status": "interrupted",
                    ]),
                ]),
            ]),
        ]
        let state = ChatReducer.fromHistory(HistoryPayload.from(raw), generation: 1)
        let assistants = state.entries.compactMap(\.assistant)
        XCTAssertEqual(assistants.count, 1)
        XCTAssertEqual(assistants[0].text, "已创建 任务 #14 · cards，正在处理「修复BGM」。")
        XCTAssertEqual(assistants[0].taskCards.first?.taskId, 14)
        XCTAssertEqual(assistants[0].taskReports.first?.taskId, 14)
    }

    func testReportOnlyThenShortAnswerFoldsIntoTheStopTurn() {
        let raw: JSONValue = [
            "messages": .array([
                .object([
                    "role": "assistant", "seq": 1, "timestamp": .number(1),
                    "text": "已创建 任务 #14",
                    "tools": .array([.object([
                        "id": "d", "name": "dispatch_task",
                        "details": .object(["taskCards": .array([.object([
                            "taskId": .number(14), "task": "fix", "status": "running",
                        ])])]),
                    ])]),
                ]),
                .object([
                    "role": "assistant", "seq": 2, "timestamp": .number(2), "text": "",
                    "taskReport": .object([
                        "taskId": .number(14), "title": "fix", "summary": "done", "status": "interrupted",
                    ]),
                ]),
                .object(["role": "assistant", "seq": 3, "timestamp": .number(3), "text": "任务 #14 已被停止。"]),
            ]),
        ]
        let assistants = ChatReducer.fromHistory(HistoryPayload.from(raw), generation: 1).entries.compactMap(\.assistant)
        XCTAssertEqual(assistants.count, 2)
        XCTAssertEqual(assistants[0].text, "已创建 任务 #14")
        XCTAssertEqual(assistants[1].text, "任务 #14 已被停止。")
        XCTAssertEqual(assistants[1].taskReports.first?.taskId, 14)
    }

    func testReportLongTextThenShortAnswerKeepsOnlyTheShortBody() {
        let raw: JSONValue = [
            "messages": .array([
                .object(["role": "assistant", "seq": 1, "timestamp": .number(1), "text": "现在是早上。"]),
                .object([
                    "role": "assistant", "seq": 2, "timestamp": .number(2),
                    "text": "devicePixel 下的 320-1440 尺寸；Safari 音频解锁。",
                    "taskReport": .object([
                        "taskId": .number(13), "subAgentName": "cards", "task": "fix",
                        "title": "fix", "summary": "devicePixel 下的 320-1440 尺寸；Safari 音频解锁。",
                        "status": "completed",
                    ]),
                    "tools": .array([.object([
                        "id": "p1", "name": "present",
                        "details": .object(["files": .array([.object(["path": "guji.html"])])]),
                    ])]),
                ]),
                .object([
                    "role": "assistant", "seq": 3, "timestamp": .number(3),
                    "text": "任务 #13 · cards 已完成，角色说话气泡不再排在底部输入框上方。",
                ]),
            ]),
        ]
        let assistants = ChatReducer.fromHistory(HistoryPayload.from(raw), generation: 1).entries.compactMap(\.assistant)
        XCTAssertEqual(assistants.count, 2)
        XCTAssertEqual(assistants[0].text, "现在是早上。")
        XCTAssertEqual(assistants[1].text, "任务 #13 · cards 已完成，角色说话气泡不再排在底部输入框上方。")
        XCTAssertEqual(assistants[1].taskReports.first?.taskId, 13)
        XCTAssertEqual(assistants[1].presented.first?.path, "guji.html")
        XCTAssertFalse(assistants[1].tools.contains(where: { $0.name == "present" }))
        XCTAssertFalse(assistants[1].text.contains("devicePixel"))
    }

    func testLiveSnapshotHydratesAndTurnStartSettlesPreviousLive() {
        var state = ChatReducer.reduce(ChatState(), event("turn-start"))
        let snapshot: JSONValue = [
            "type": "live-snapshot", "busy": .bool(true),
            "thinking": "x", "text": "live text",
            "tools": .array([.object(["tool_call_id": .string("t1"), "tool_name": .string("read"),
                                      "running": .bool(false), "content": .string("file")])]),
            "approvals": .array([.object(["request_id": .string("a"), "tool_name": "shell"])]),
            "questions": .array([]),
            "plan_reviews": .array([]),
        ]
        state = ChatReducer.reduce(state, ChatEvent.parse(snapshot)!)
        XCTAssertEqual(state.approvals.count, 1)
        guard case .assistant(let live) = state.entries.last else { return XCTFail() }
        XCTAssertEqual(live.text, "live text")
        XCTAssertEqual(live.tools.first?.id, "t1")
        XCTAssertTrue(live.live)
        // A user event followed by turn-start settles the previous live row.
        state = ChatReducer.reduce(state, event("user", ["id": .string("u2"), "text": .string("next")]))
        state = ChatReducer.reduce(state, event("turn-start"))
        let settled = state.entries.compactMap { entry -> AssistantEntry? in
            if case .assistant(let a) = entry, !a.live, a.text == "live text" { return a }
            return nil
        }
        XCTAssertEqual(settled.count, 1)
        let liveRows = state.entries.compactMap { entry -> AssistantEntry? in
            if case .assistant(let a) = entry, a.live { return a }
            return nil
        }
        XCTAssertEqual(liveRows.count, 1)
        let snapshotIdle: JSONValue = ["type": "live-snapshot", "busy": .bool(false)]
        state = ChatReducer.reduce(state, ChatEvent.parse(snapshotIdle)!)
        XCTAssertFalse(state.busy)
        XCTAssertTrue(state.approvals.isEmpty)
    }

    func testUserEventStampsOptimisticRowWithoutDuplicate() {
        var state = ChatState(entries: [.user(UserEntry(id: "local-1", text: "hello", timestamp: 1))])
        state = ChatReducer.reduce(state, event("user", ["id": .string("srv-1"), "text": .string("hello")]))
        XCTAssertEqual(state.entries.count, 1)
        guard case .user(let u) = state.entries[0] else { return XCTFail() }
        XCTAssertEqual(u.serverId, "srv-1")
        state = ChatReducer.reduce(state, event("user", ["id": .string("srv-1"), "text": .string("hello")]))
        XCTAssertEqual(state.entries.count, 1)
    }

    func testRemoteUserEventAppendsANewTurn() {
        var state = ChatState(entries: [
            .user(UserEntry(id: "u1", text: "old", timestamp: 1, serverId: "u1")),
            .assistant(AssistantEntry(id: "a1", timestamp: 2, text: "reply", live: false, finalized: true)),
        ])
        state = ChatReducer.reduce(state, event("user", ["id": .string("u2"), "text": .string("from desktop")]))
        XCTAssertEqual(state.entries.count, 3)
        guard case .user(let u) = state.entries[2] else { return XCTFail() }
        XCTAssertEqual(u.text, "from desktop")
        XCTAssertEqual(u.serverId, "u2")
        state = ChatReducer.reduce(state, event("turn-start"))
        let live = state.entries.compactMap { $0.assistant }.filter(\.live)
        XCTAssertEqual(live.count, 1)
    }

    func testCompactionAndScheduleTriggerRows() {
        var state = ChatReducer.reduce(ChatState(), event("compaction-start"))
        state = ChatReducer.reduce(state, event("compaction-end", ["shadowed": .number(12), "summary": .string("sum")]))
        guard case .compact(let c) = state.entries.last else { return XCTFail() }
        XCTAssertEqual(c.count, 12)
        XCTAssertFalse(c.live)
        var trigger: JSONValue = ["type": "schedule-trigger"]
        trigger.set("schedule", .object(["id": .string("s1"), "title": .string("daily"), "prompt": .string("ping")]))
        trigger.set("occurrence_at", .number(5000))
        state = ChatReducer.reduce(state, ChatEvent.parse(trigger)!)
        guard case .reminder(let reminder) = state.entries.last else { return XCTFail() }
        XCTAssertEqual(reminder.schedule.id, "s1")
        XCTAssertEqual(reminder.prompt, "ping")
        var draft: JSONValue = ["type": "composer-draft"]
        draft.set("text", .string("  请根据需求创建一个自动化任务。  "))
        state = ChatReducer.reduce(ChatState(), ChatEvent.parse(draft)!)
        XCTAssertEqual(state.draft, "请根据需求创建一个自动化任务。")
        XCTAssertTrue(state.entries.isEmpty)
        XCTAssertFalse(state.busy)
    }

    func testProviderCatalogListsPresetsAndFiltersTaken() {
        XCTAssertTrue(ProviderCatalog.all.contains(where: { $0.id == "opencode" && $0.displayName == "opencode" }))
        XCTAssertTrue(ProviderCatalog.all.contains(where: { $0.id == "openai" }))
        XCTAssertEqual(ProviderCatalog.byId("opencode-go")?.fetchesRemote, true)
        XCTAssertEqual(ProviderCatalog.byId("opencode")?.fetchesRemote, false)
        XCTAssertFalse(ProviderCatalog.available(taken: ["opencode", "openai"]).contains(where: { $0.id == "opencode" }))
        XCTAssertTrue(ProviderCatalog.available(taken: ["opencode"]).contains(where: { $0.id == "anthropic" }))
    }

    func testConnectionRouteLabelUsesLanRelayLocalOrDisconnected() {
        XCTAssertEqual(connectionRouteLabel(source: "lan", locale: "en"), "LAN")
        XCTAssertEqual(connectionRouteLabel(source: "account-lan", locale: "zh"), "局域网")
        XCTAssertEqual(connectionRouteLabel(source: "embedded", locale: "en"), "Local")
        XCTAssertEqual(connectionRouteLabel(source: "sidecar", locale: "zh"), "本机")
        XCTAssertEqual(connectionRouteLabel(source: "manual", locale: "en"), "Direct")
        XCTAssertEqual(connectionRouteLabel(source: "account-manual", locale: "zh"), "手填")
        XCTAssertEqual(connectionRouteLabel(source: "relay", locale: "en"), "Relay")
        XCTAssertEqual(connectionRouteLabel(source: "claimed-relay", locale: "zh"), "中继")
        XCTAssertEqual(connectionRouteLabel(source: "lan", locale: "zh"), "局域网")
        XCTAssertEqual(connectionRouteLabel(source: "relay", locale: "zh"), "中继")
    }

    func testConnectionChromeShowsAccountThenHarnessDevice() {
        let signedIn = connectionChromeIdentity(
            email: "you@example.com", deviceLabel: "macos", route: "局域网", connected: true)
        XCTAssertEqual(signedIn.primary, "macos")
        XCTAssertEqual(signedIn.secondary, "局域网")
        XCTAssertTrue(signedIn.secondaryIsStatus)
        let offline = connectionChromeIdentity(
            email: "you@example.com", deviceLabel: "macos", route: "局域网", connected: false)
        XCTAssertEqual(offline.primary, "macos")
        XCTAssertEqual(offline.secondary, "局域网")
        XCTAssertTrue(offline.secondaryIsStatus)
        let guest = connectionChromeIdentity(
            email: nil, deviceLabel: "macos", route: "本机", connected: true)
        XCTAssertEqual(guest.primary, "macos")
        XCTAssertEqual(guest.secondary, "本机")
        let lanGuest = connectionChromeIdentity(
            email: nil, deviceLabel: "4060ti", route: "局域网", connected: false)
        XCTAssertEqual(lanGuest.primary, "4060ti")
        XCTAssertEqual(lanGuest.secondary, "局域网")
        XCTAssertTrue(lanGuest.secondaryIsStatus)
        let accountOnly = connectionChromeIdentity(
            email: "you@example.com", deviceLabel: "", route: "局域网", connected: true)
        XCTAssertEqual(accountOnly.primary, "you@example.com")
        XCTAssertEqual(accountOnly.secondary, "局域网")
    }

    func testKeyboardDismissSkipsTextFieldsNotHostingAncestors() {
        final class HostView: UIView {
            override var canBecomeFirstResponder: Bool { true }
        }
        let field = UITextField()
        let label = UILabel()
        let button = UIButton()
        let host = HostView()
        host.addSubview(label)
        XCTAssertFalse(KeyboardDismissPolicy.shouldDismiss(from: field))
        XCTAssertFalse(KeyboardDismissPolicy.shouldDismiss(from: UITextView()))
        XCTAssertTrue(KeyboardDismissPolicy.shouldDismiss(from: label))
        XCTAssertTrue(KeyboardDismissPolicy.shouldDismiss(from: button))
        XCTAssertTrue(host.becomeFirstResponder())
        XCTAssertTrue(
            KeyboardDismissPolicy.shouldDismiss(from: label),
            "A first-responder SwiftUI host must not block taps on labels"
        )
        XCTAssertFalse(KeyboardDismissPolicy.shouldDismiss(from: field))
    }

    func testEmptyChatAwaitsSessionDataUntilHistoryOrStreamReady() {
        XCTAssertTrue(ChatState(streamStatus: "connecting", loadingHistory: true).awaitingSessionData)
        XCTAssertTrue(ChatState(streamStatus: "connecting", loadingHistory: false).awaitingSessionData)
        XCTAssertTrue(ChatState(streamStatus: "reconnecting", loadingHistory: false).awaitingSessionData)
        XCTAssertFalse(ChatState(streamStatus: "open", loadingHistory: false).awaitingSessionData)
        var failed = ChatState(streamStatus: "connecting", loadingHistory: false)
        failed.historyError = "超时"
        XCTAssertFalse(failed.awaitingSessionData)
        let payload = HistoryPayload.from([
            "messages": .array([.object(["role": "user", "seq": 1, "text": "hi", "timestamp": .number(1)])]),
        ])
        var withRow = ChatReducer.fromHistory(payload, generation: 1)
        withRow.loadingHistory = true
        withRow.streamStatus = "connecting"
        XCTAssertFalse(withRow.awaitingSessionData)
    }

    func testStateOrderingInvariantsInReducer() {
        // Guards against regression where new fields break memberwise ordering.
        let state = ChatState()
        XCTAssertEqual(state.streamStatus, "idle")
        XCTAssertNil(state.stats.contextPercent)
        let busy = ChatReducer.reduce(state, event("context", ["pressure_tokens": 50, "context_window": 200]))
        XCTAssertEqual(busy.stats.contextPercent, 25)
    }

    func testSessionStatsUseWholeHistoryAndKeepLatestPageTotals() {
        let history = HistoryPayload.from(["stats": [
            "turns": 19, "steps": 25, "decodeTokens": 2220, "decodeMs": 10000,
            "inputTokens": 44800, "cacheReadTokens": 133200, "cacheWriteTokens": 2000,
            "outputTokens": 8000, "contextWindow": 128000, "pressureTokens": 10000
        ]])
        let state = ChatReducer.fromHistory(history, generation: 1)
        let stats = state.stats
        XCTAssertEqual(stats.turns, 19)
        XCTAssertEqual(stats.steps, 25)
        XCTAssertEqual(stats.tokensPerSecond, 222)
        XCTAssertEqual(TurnMetrics.compactTokens(TurnMetrics.totalTokens(stats.metrics)), "188K")
        XCTAssertEqual(TurnMetrics.cacheHitPercent(cacheRead: stats.metrics.cacheReadTokens,
                                                   prompt: TurnMetrics.billedInputTokens(stats.metrics)), "74")
        XCTAssertEqual(stats.contextPercent, 8)
        let next = ChatReducer.reduce(state, event("step-start", ["turn": 19]))
        XCTAssertEqual(next.stats.turns, 19)
        XCTAssertEqual(next.stats.steps, 26)
        XCTAssertEqual(ChatReducer.prependHistory(next, payload: history).stats, next.stats)
        XCTAssertEqual(ChatReducer.reconcileHistory(next, payload: history).stats, stats)
    }

    func testSessionUsagePairsSplitTimingAndIgnoresRunTotals() {
        var state = ChatReducer.reduce(ChatState(), event("turn-start", ["turn": 1]))
        state = ChatReducer.reduce(state, event("step-start", ["turn": 1]))
        state = ChatReducer.reduce(state, event("context", ["input_tokens": 100, "cache_read_tokens": 50,
                                                             "cache_write_tokens": 10, "output_tokens": 20]))
        state = ChatReducer.reduce(state, event("context", ["decode_ms": 500]))
        state = ChatReducer.reduce(state, event("step-start", ["turn": 1]))
        state = ChatReducer.reduce(state, event("context", ["decode_ms": 250]))
        state = ChatReducer.reduce(state, event("context", ["input_tokens": 30, "cache_read_tokens": 70, "output_tokens": 40]))
        state = ChatReducer.reduce(state, event("done", ["input_tokens": 999, "output_tokens": 60,
                                                          "pressure_tokens": 200, "context_window": 1000]))
        XCTAssertEqual(state.stats.turns, 1)
        XCTAssertEqual(state.stats.steps, 2)
        XCTAssertEqual(TurnMetrics.totalTokens(state.stats.metrics), 320)
        XCTAssertEqual(state.stats.tokensPerSecond, 80)
        XCTAssertEqual(state.stats.contextPercent, 20)
        state = ChatReducer.reduce(state, event("turn-start", ["turn": 2]))
        state = ChatReducer.reduce(state, event("done", ["input_tokens": 15, "output_tokens": 5]))
        XCTAssertEqual(TurnMetrics.totalTokens(state.stats.metrics), 340)
        XCTAssertEqual(state.stats.turns, 2)
    }

    func testLateSessionUsageAfterDoneOnlyRefreshesOccupancy() {
        var state = ChatReducer.reduce(ChatState(), event("turn-start", ["turn": 1]))
        state = ChatReducer.reduce(state, event("done", ["input_tokens": 90, "output_tokens": 10, "decode_ms": 500]))
        state = ChatReducer.reduce(state, event("context", ["input_tokens": 90, "output_tokens": 10,
                                                            "decode_ms": 500, "pressure_tokens": 110, "context_window": 100]))
        XCTAssertEqual(TurnMetrics.totalTokens(state.stats.metrics), 100)
        XCTAssertEqual(state.stats.tokensPerSecond, 20)
        XCTAssertEqual(state.stats.contextPercent, 100)
    }

    func testSessionUsageWithoutContextWindowAndCacheRounding() {
        XCTAssertFalse(ChatState().stats.hasData)
        let state = ChatReducer.reduce(ChatState(), event("done", ["output_tokens": 40, "decode_ms": 800]))
        XCTAssertTrue(state.stats.hasData)
        XCTAssertNil(state.stats.contextPercent)
        XCTAssertEqual(state.stats.tokensPerSecond, 50)
        XCTAssertEqual(TurnMetrics.cacheHitPercent(cacheRead: 737, prompt: 1000), "74")
        XCTAssertEqual(TurnMetrics.cacheHitPercent(cacheRead: 9999, prompt: 10000), "99.99")
    }

    func testSessionStatsExposeLlmMsAndContextSegments() {
        let stats = SessionStats(history: [
            "turns": 2, "steps": 5, "llmMs": 1500, "ttftMs": 300, "ttftSteps": 3,
            "systemTokens": 10, "toolsTokens": 20, "contextWindow": 200, "pressureTokens": 20,
        ])
        XCTAssertEqual(stats.llmMs, 1500)
        XCTAssertEqual(stats.contextPercent, 10)
        XCTAssertEqual(stats.contextRows().map(\.key), ["system", "tools"])
        XCTAssertEqual(stats.contextSegments(occupancy: 10).map(\.key), ["system", "tools"])
        XCTAssertEqual(SessionStats(history: ["pressureTokens": 30, "contextWindow": 100]).contextSegments(occupancy: 30).map(\.key), ["fill"])
    }

    func testHistoryKeepsAbortedAndInterruptedStopReasons() {
        XCTAssertEqual(historyStopReason(.object(["stopReason": .string("aborted")])), "aborted")
        XCTAssertEqual(historyStopReason(.object(["interrupted": .bool(true)])), "aborted")
        XCTAssertEqual(historyStopReason(.object(["stopReason": .string("interrupted")])), "interrupted")
        XCTAssertEqual(preferStopReason("aborted", "stop"), "aborted")
        XCTAssertEqual(preferStopReason("stop", "interrupted"), "interrupted")
        XCTAssertEqual(settleStopReason(current: "aborted", produced: true, error: nil, doneReason: nil), "aborted")

        let raw: JSONValue = [
            "messages": .array([
                .object(["role": "user", "seq": 1, "text": "hi", "timestamp": .number(1000)]),
                .object(["role": "assistant", "seq": 2, "timestamp": .number(2000), "text": "a",
                         "stopReason": .string("aborted")]),
                .object(["role": "assistant", "seq": 3, "timestamp": .number(2600), "text": "b"]),
            ]),
        ]
        let state = ChatReducer.fromHistory(HistoryPayload.from(raw), generation: 1)
        guard case .assistant(let a) = state.entries.last else { return XCTFail("missing assistant") }
        XCTAssertEqual(a.stopReason, "aborted")
        XCTAssertEqual(a.text, "a\nb")

        var live = ChatReducer.reduce(ChatState(), event("turn-start"))
        live = ChatReducer.reduce(live, event("text-delta", ["delta": .string("partial")]))
        guard case .assistant(var row) = live.entries.last else { return XCTFail() }
        row.stopReason = "aborted"
        live.entries[live.entries.count - 1] = .assistant(row)
        live = ChatReducer.reduce(live, event("done", ["duration_ms": .number(2000)]))
        guard case .assistant(let settled) = live.entries.last else { return XCTFail() }
        XCTAssertEqual(settled.stopReason, "aborted")
        XCTAssertFalse(settled.live)
    }
}

final class TurnActionsTests: XCTestCase {
    private func assistant(id: String, text: String, live: Bool = false, reports: Int = 0, tools: [ToolUI] = []) -> ChatEntry {
        .assistant(AssistantEntry(id: id, timestamp: 1, text: text, tools: tools,
                                  taskReports: reports > 0 ? [TaskReportCard(taskId: 1, title: "r")] : [],
                                  live: live, finalized: !live))
    }

    func testOneFooterPerTurnHidesWhileStreamingAndIgnoresReports() {
        let entries: [ChatEntry] = [
            .user(UserEntry(id: "u1", text: "hi", timestamp: 1)),
            assistant(id: "a1", text: "hello"),
            assistant(id: "a2", text: "world"),
            .user(UserEntry(id: "u2", text: "next", timestamp: 2)),
            assistant(id: "a3", text: "report", reports: 1),
            assistant(id: "a4", text: "", tools: [ToolUI(id: "t", name: "bash")]),
        ]
        let footers = TurnActions.deriveTurnFooters(entries)
        XCTAssertEqual(Array(footers.keys).sorted(), ["a2", "a3"])
        XCTAssertEqual(footers["a2"]?.text, "world")
        XCTAssertTrue(footers["a3"]?.text.contains("r") == true)

        let streaming: [ChatEntry] = [
            .user(UserEntry(id: "u", text: "q", timestamp: 1)),
            assistant(id: "live", text: "partial", live: true),
        ]
        XCTAssertTrue(TurnActions.deriveTurnFooters(streaming).isEmpty)

        let settledThenLive: [ChatEntry] = [
            .user(UserEntry(id: "u", text: "q", timestamp: 1)),
            assistant(id: "body", text: "answer"),
            assistant(id: "live", text: "partial", live: true),
        ]
        XCTAssertEqual(Array(TurnActions.deriveTurnFooters(settledThenLive).keys), ["body"])
    }

    func testLastTurnStartIndexUsesLatestUserPrompt() {
        let entries: [ChatEntry] = [
            .user(UserEntry(id: "u1", text: "first", timestamp: 1)),
            assistant(id: "a1", text: "one"),
            .user(UserEntry(id: "u2", text: "second", timestamp: 2)),
            assistant(id: "a2", text: "two"),
            assistant(id: "a3", text: "same turn"),
        ]
        XCTAssertEqual(TurnActions.lastTurnStartIndex(entries), 2)
        XCTAssertEqual(TurnActions.lastTurnStartIndex([assistant(id: "a", text: "orphan")]), 0)
        XCTAssertEqual(TurnActions.lastTurnStartIndex([]), 0)
    }

    func testLastTurnOffscreenWaitsUntilTheRoundLeavesTheViewport() {
        let visible = TurnActions.LastTurnBounds(minY: 120, maxY: 900, present: true)
        XCTAssertFalse(TurnActions.lastTurnOffscreen(viewportHeight: 700, bounds: visible))
        let promptOnly = TurnActions.LastTurnBounds(minY: 600, maxY: 720, present: true)
        XCTAssertFalse(TurnActions.lastTurnOffscreen(viewportHeight: 700, bounds: promptOnly))
        let below = TurnActions.LastTurnBounds(minY: 700, maxY: 1100, present: true)
        XCTAssertTrue(TurnActions.lastTurnOffscreen(viewportHeight: 700, bounds: below))
        XCTAssertTrue(TurnActions.lastTurnOffscreen(viewportHeight: 700, bounds: TurnActions.LastTurnBounds()))
        XCTAssertFalse(TurnActions.lastTurnOffscreen(viewportHeight: 0, bounds: TurnActions.LastTurnBounds()))
    }

    func testMessageSelectionStartsInPressedParagraphWithoutLineBreaks() {
        let text = "标题\n第一段\r\n第二段 𝟠 和中文\n末段" as NSString
        for paragraph in ["标题", "第一段", "第二段 𝟠 和中文", "末段"] {
            let expected = text.range(of: paragraph)
            let range = MessageSelectionLayout.paragraph(in: text, at: NSMaxRange(expected) - 1)
            XCTAssertEqual(range, expected)
        }
    }

    func testCopyTextJoinsReplyAndTaskReportTitle() {
        guard case .assistant(let entry) = assistant(id: "a", text: "hello", reports: 1) else {
            return XCTFail("expected assistant entry")
        }
        let copied = TurnActions.copyText(of: entry)
        XCTAssertTrue(copied.contains("hello"))
        XCTAssertTrue(copied.contains("r"))
        XCTAssertFalse(copied.isEmpty)
    }

    func testPureTaskReportTurnGetsCopyFooter() {
        let entries: [ChatEntry] = [
            .user(UserEntry(id: "u", text: "q", timestamp: 1)),
            assistant(id: "report", text: "", reports: 1),
        ]
        let footers = TurnActions.deriveTurnFooters(entries)
        XCTAssertEqual(Array(footers.keys), ["report"])
        XCTAssertFalse(footers["report"]?.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ?? true)
    }

    func testDurationFormatting() {
        XCTAssertEqual(TurnActions.formatDuration(0), "")
        XCTAssertEqual(TurnActions.formatDuration(20), "20 毫秒")
        XCTAssertEqual(TurnActions.formatDuration(1500, locale: "en"), "1.5s")
        XCTAssertEqual(TurnActions.formatDuration(12_000, locale: "en"), "12s")
    }
}

final class TurnMetricsTests: XCTestCase {
    func testAccumulatesContextAndDoneFallback() {
        let first = TurnMetrics.applyContext(nil, live: true, raw: [
            "input_tokens": .number(100), "cache_read_tokens": .number(20),
            "output_tokens": .number(10), "first_token_ms": .number(250), "decode_ms": .number(500),
        ])
        XCTAssertEqual(TurnMetrics.totalTokens(first!), 130)
        let second = TurnMetrics.applyContext(first, live: true, raw: [
            "input_tokens": .number(5), "output_tokens": .number(7), "decode_ms": .number(250),
        ])
        XCTAssertEqual(TurnMetrics.totalTokens(second!), 142)
        XCTAssertEqual(second?.decodeMs, 750)
        // Settled row with token total skips late context notes.
        let late = TurnMetrics.applyContext(second, live: false, raw: ["input_tokens": .number(999)])
        XCTAssertEqual(late, second)
        // Done fallback skipped when tokens already exist.
        XCTAssertEqual(TurnMetrics.applyDone(second, raw: ["output_tokens": .number(999)]), second)
        let fallback = TurnMetrics.applyDone(nil, raw: ["input_tokens": .number(4), "output_tokens": .number(6)])
        XCTAssertEqual(TurnMetrics.totalTokens(fallback!), 10)
    }

    func testFormattingAndCacheHit() {
        XCTAssertEqual(TurnMetrics.compactTokens(999), "999")
        XCTAssertEqual(TurnMetrics.compactTokens(1500), "1.5K")
        XCTAssertEqual(TurnMetrics.compactTokens(2_000_000), "2M")
        XCTAssertEqual(TurnMetrics.exactTokens(1234567), "1,234,567")
        XCTAssertEqual(TurnMetrics.cacheHitPercent(cacheRead: 100, prompt: 100), "100")
        XCTAssertEqual(TurnMetrics.cacheHitPercent(cacheRead: 50, prompt: 100), "50")
        XCTAssertNil(TurnMetrics.cacheHitPercent(cacheRead: 0, prompt: 0))
        XCTAssertEqual(TurnMetrics.duration(999), "999 ms")
        XCTAssertEqual(TurnMetrics.duration(1234), "1.23 s")
    }
}

final class UiMetricsAndThemeTests: XCTestCase {
    func testLayoutPureFunctions() {
        XCTAssertEqual(UiMetrics.readingContentWidth(viewportWidth: 390), 362)
        XCTAssertEqual(UiMetrics.readingContentWidth(viewportWidth: 1000), 780)
        XCTAssertEqual(UiMetrics.drawerWidth(windowWidth: 320), 264)
        XCTAssertEqual(UiMetrics.drawerWidth(windowWidth: 800), 320)
        XCTAssertEqual(UiMetrics.drawerWidth(windowWidth: 390), 320)
        XCTAssertEqual(UiMetrics.drawerCardOffsetX(drawerWidth: 320, open: true), 320)
        XCTAssertEqual(UiMetrics.drawerCardOffsetX(drawerWidth: 264, open: false), 0)
        XCTAssertEqual(UiMetrics.drawerChatTopPadding(safeTop: 59), 59)
        XCTAssertEqual(UiMetrics.drawerChatTopPadding(safeTop: 0), 0)
        XCTAssertEqual(UiMetrics.drawerChatBottomPadding(safeBottom: 34, heightGap: 0), 34)
        XCTAssertEqual(UiMetrics.drawerChatBottomPadding(safeBottom: 34, heightGap: 300), 0)
        XCTAssertEqual(UiMetrics.drawerCardScale, 1)
        XCTAssertEqual(UiMetrics.drawerCardRadius, 16)
        XCTAssertEqual(UiMetrics.userBubbleRadius, 8)
        XCTAssertEqual(UiMetrics.composerRadius, 12)
        XCTAssertEqual(UiMetrics.composerMultilineRadius, 12)
        XCTAssertEqual(UiMetrics.composerFillOpacity, 0.72, accuracy: 0.001)
        XCTAssertEqual(UiMetrics.footerVeilOpacity, 0.48, accuracy: 0.001)
        XCTAssertEqual(UiMetrics.composerBorderAlpha(dark: false), 0.14, accuracy: 0.001)
        XCTAssertEqual(UiMetrics.composerBorderAlpha(dark: true), 0.15, accuracy: 0.001)
        XCTAssertEqual(UiMetrics.chatCanvasMix(dark: false), 0, accuracy: 0.001)
        XCTAssertEqual(UiMetrics.chatCanvasMix(dark: true), 0.05, accuracy: 0.001)
        XCTAssertEqual(UiMetrics.composerMix(dark: false), 0, accuracy: 0.001)
        XCTAssertEqual(UiMetrics.composerMix(dark: true), 0.08, accuracy: 0.001)
        XCTAssertEqual(UiMetrics.composerFocusGreenMix, 0.32, accuracy: 0.001)
        var r: CGFloat = 0, a: CGFloat = 0
        UIColor.white.mixed(with: UIColor.black, amount: 0.25).getRed(&r, green: nil, blue: nil, alpha: &a)
        XCTAssertEqual(r, 0.75, accuracy: 0.001)
        XCTAssertEqual(a, 1, accuracy: 0.001)
        XCTAssertEqual(UiMetrics.veilOpacity, 0.90, accuracy: 0.001)
        XCTAssertEqual(UiMetrics.headerVeilStop, 0.78, accuracy: 0.001)
        XCTAssertEqual(UiMetrics.headerVeilPad, 16)
        XCTAssertEqual(UiMetrics.headerHeight, 72)
        XCTAssertEqual(UiMetrics.footerVeilHeight, 80)
        XCTAssertEqual(HeaderOverlayHeightKey.defaultValue, 0, accuracy: 0.001)
        XCTAssertFalse(ShowBackToBottomKey.defaultValue)
        XCTAssertEqual(UiMetrics.transcriptTopGap, 18)
        XCTAssertEqual(UiMetrics.transcriptBottomGap, 16)
        XCTAssertEqual(
            UiMetrics.overlaySafeMinHeight(outerHeight: 800, topReserve: 100, bottomReserve: 120),
            800 - 100 - 120 - 18 - 16
        )
        XCTAssertEqual(
            UiMetrics.overlaySafeMinHeight(outerHeight: 200, topReserve: 80, bottomReserve: 80),
            180
        )
        XCTAssertEqual(UiMetrics.composerMaxWidth - 2 * UiMetrics.composerInset, UiMetrics.readingMaxWidth)
        XCTAssertEqual(UiMetrics.composerMaxLines(availableHeight: 400, lineHeight: 22), 6)
        XCTAssertEqual(UiMetrics.composerMaxLines(availableHeight: 100, lineHeight: 22), 2)
        let idleEmpty = composerSeats(busy: false, canSend: false, speechAvailable: true, recording: false)
        XCTAssertTrue(idleEmpty.showMic && idleEmpty.micPrimary && !idleEmpty.showSend)
        let idleDraft = composerSeats(busy: false, canSend: true, speechAvailable: true, recording: false)
        XCTAssertTrue(!idleDraft.showMic && idleDraft.showSend && !idleDraft.sendIsStop)
        let runningEmpty = composerSeats(busy: true, canSend: false, speechAvailable: true, recording: false)
        XCTAssertTrue(runningEmpty.showMic && !runningEmpty.micPrimary && runningEmpty.showSend && runningEmpty.sendIsStop)
        let runningDraft = composerSeats(busy: true, canSend: true, speechAvailable: true, recording: false)
        XCTAssertTrue(runningDraft.showMic && !runningDraft.micPrimary && runningDraft.showSend && !runningDraft.sendIsStop)
        XCTAssertEqual(composerAction(busy: true, canSend: false, speechAvailable: true), .stop)
        XCTAssertEqual(composerAction(busy: false, canSend: false, speechAvailable: true), .voice)
        XCTAssertEqual(composerAction(busy: false, canSend: false, speechAvailable: false), .voice)
        XCTAssertEqual(composerAction(busy: false, canSend: true, speechAvailable: false), .send)
        XCTAssertFalse(composerSendEnabled(canSend: true, submitting: true))
        XCTAssertFalse(composerShowsExpand(lineCount: 1, expanded: false))
        XCTAssertFalse(composerShowsExpand(lineCount: 2, expanded: false))
        XCTAssertTrue(composerShowsExpand(lineCount: 3, expanded: false))
        XCTAssertTrue(composerShowsExpand(lineCount: 1, expanded: true))
        XCTAssertEqual(TurnActions.processStatus(live: false, thinkingRunning: false, toolsRunning: false, stopReason: "aborted", hasError: false, durationMs: 0), "已停止")
        XCTAssertEqual(TurnActions.processStatus(live: false, thinkingRunning: false, toolsRunning: false, stopReason: "interrupted", hasError: false, durationMs: 2_000), "已暂停")
        XCTAssertEqual(TurnActions.processStatus(live: true, thinkingRunning: true, toolsRunning: false, stopReason: "stop", hasError: false, durationMs: 0), "正在思考")
        XCTAssertEqual(TurnActions.processStatus(live: true, thinkingRunning: false, toolsRunning: false, stopReason: "interrupted", hasError: false, durationMs: 0), "正在处理")
        var live = AssistantEntry(id: "live", timestamp: 1_000)
        live.live = true
        XCTAssertEqual(ProcessPresentation.liveRunningTitle(live), "正在思考")
        XCTAssertEqual(ProcessPresentation.runningStatusLabel(live, now: 3_000), "正在思考 2s ···")
        live.tools = [ToolUI(id: "1", name: "bash", running: true)]
        XCTAssertEqual(ProcessPresentation.liveRunningTitle(live), "正在运行")
        XCTAssertEqual(TurnActions.processCountsLabel("2 次思考 · 1 次读取"), "+ 2 次思考，1 次读取")
        let now = Date()
        XCTAssertEqual(RelativeTimestamp.short(Int64(now.timeIntervalSince1970 * 1000) - 12_000, now: now), "刚刚")
        var comps = Calendar.current.dateComponents([.year, .month, .day], from: now)
        comps.hour = 1
        comps.minute = 2
        comps.second = 0
        if let morning = Calendar.current.date(from: comps), now.timeIntervalSince(morning) >= 60 {
            XCTAssertEqual(RelativeTimestamp.short(Int64(morning.timeIntervalSince1970 * 1000), now: now), "今天 01:02")
        }
        XCTAssertTrue(RelativeTimestamp.exact(Int64(now.timeIntervalSince1970 * 1000)).contains("年"))
        XCTAssertEqual(timelineGapBefore(previous: nil, current: .user), 0)
        XCTAssertEqual(timelineGapBefore(previous: .user, current: .user), 32)
        XCTAssertEqual(timelineGapBefore(previous: .assistantProcess, current: .assistantProcess), 0)
        XCTAssertEqual(timelineGapBefore(previous: .assistantBody, current: .turnActions), 4)
        XCTAssertEqual(timelineGapBefore(previous: .assistantBody, current: .assistantBody), 32)
        XCTAssertTrue(needsOlderHistoryBuffer(contentMinY: 0, viewportHeight: 400))
        XCTAssertTrue(needsOlderHistoryBuffer(contentMinY: -100, viewportHeight: 400))
        XCTAssertFalse(needsOlderHistoryBuffer(contentMinY: -900, viewportHeight: 400))
        XCTAssertFalse(needsOlderHistoryBuffer(contentMinY: 0, viewportHeight: 0))
        // Short thread + keyboard-sized bottom inset used to produce a positive
        // offset that scrolled every row off-screen.
        XCTAssertEqual(timelineBottomOffset(contentHeight: 400, boundsHeight: 500, topInset: 0), 0)
        XCTAssertEqual(timelineBottomOffset(contentHeight: 800, boundsHeight: 500, topInset: 0), 300)
        XCTAssertEqual(timelineBottomOffset(contentHeight: 800, boundsHeight: 200, topInset: 0), 600)
        XCTAssertEqual(timelineBottomOffset(contentHeight: 100, boundsHeight: 0, topInset: 8), -8)
        XCTAssertEqual(CodeBlockChrome.lineCount("a"), 1)
        XCTAssertEqual(CodeBlockChrome.lineCount("a\nb\nc"), 3)
        XCTAssertFalse(CodeBlockChrome.showsCollapsedFade("a\nb"))
        XCTAssertTrue(CodeBlockChrome.showsCollapsedFade("a\nb\nc"))
        XCTAssertEqual(CodeBlockChrome.collapsedVisibleLines, 4)
        XCTAssertFalse(CodeBlockChrome.isCollapsible("short"))
        XCTAssertFalse(CodeBlockChrome.isCollapsible("a\nb\nc\nd"))
        XCTAssertTrue(CodeBlockChrome.isCollapsible("a\nb\nc\nd\ne"))
        XCTAssertTrue(CodeBlockChrome.isCollapsible(String(repeating: "字", count: 161)))
        XCTAssertGreaterThan(CodeBlockChrome.peekHeight(fontSize: 16, lineSpacing: 4), 60)
        XCTAssertEqual(ProcessPresentation.thinkingTitle(running: false), "思考完成")
        XCTAssertEqual(ProcessPresentation.thinkingTitle(running: true), "思考中")
        XCTAssertEqual(ProcessPresentation.thinkingPreview("第一行\n第二行", running: false), "第一行")
        XCTAssertEqual(ProcessPresentation.thinkingPreview("第一行\n第二行", running: true), "第二行")
        let image = ToolUI(id: "t1", name: "read_image", args: .object(["path": .string(".xgrass-chat/uploads/a.jpg")]))
        XCTAssertEqual(ProcessPresentation.toolTitle(image), "读取图片")
        XCTAssertEqual(ProcessPresentation.toolSummary(image), ".xgrass-chat/uploads/a.jpg")
        XCTAssertEqual(ProcessPresentation.toolSymbol("read_image"), "photo")
        XCTAssertEqual(
            ProcessPresentation.counts(thinking: "ok", tools: [image]),
            "+ 1 次思考，1 次读取"
        )
        let compact = Presentation.policy(mode: "compact")
        XCTAssertTrue(compact.foldCompletedTurns)
        XCTAssertFalse(compact.settledReasoningPreview)
        XCTAssertFalse(Presentation.defaultProcessExpanded(compact, live: false, isLatest: true))
        XCTAssertTrue(Presentation.defaultProcessExpanded(compact, live: true, isLatest: true))
        let nextInput = Presentation.policy(mode: "standard", collapseTiming: "next-input")
        XCTAssertTrue(Presentation.defaultProcessExpanded(nextInput, live: false, isLatest: true))
        let folded = AssistantEntry(id: "a", timestamp: 1, text: "draft\nfinal", replyParts: ["draft", "final"])
        let finalOnly = Presentation.policy(mode: "compact", foldedReplies: "final")
        XCTAssertEqual(Presentation.visibleReplyText(folded, policy: finalOnly, processExpanded: false), "final")
        XCTAssertEqual(Presentation.visibleReplyText(folded, policy: finalOnly, processExpanded: true), "final")
        var liveFolded = folded
        liveFolded.live = true
        liveFolded.thinkingRunning = true
        XCTAssertEqual(Presentation.visibleReplyText(liveFolded, policy: finalOnly, processExpanded: true), "")
        let all = Presentation.policy(mode: "compact", foldedReplies: "all")
        XCTAssertEqual(Presentation.visibleReplyText(folded, policy: all, processExpanded: false), "draft\nfinal")
        XCTAssertEqual(Presentation.visibleReplyText(liveFolded, policy: all, processExpanded: true), "draft\nfinal")
    }

    func testSixPalettesResolveDesktopTokensAndKeepPrimary() throws {
        for wire in ["neutral", "warm", "forest", "ocean", "dusk", "graphite"] {
            XCTAssertEqual(PaletteId.fromWire(wire), PaletteId(rawValue: wire))
            let data = try JSONEncoder().encode(wire)
            XCTAssertEqual(try JSONDecoder().decode(PaletteId.self, from: data), PaletteId(rawValue: wire))
        }
        for wire in [nil, "nope", ""] as [String?] {
            XCTAssertEqual(PaletteId.fromWire(wire), .neutral)
        }
        XCTAssertEqual(PaletteId.allCases.count, 6)
        XCTAssertEqual(PaletteId.warm.labelZh, "暖纸")
        XCTAssertEqual(PaletteId.forest.labelZh, "森绿")
        XCTAssertEqual(PaletteId.ocean.labelZh, "海青")
        XCTAssertEqual(PaletteId.dusk.labelZh, "暮色")
        XCTAssertEqual(PaletteId.graphite.labelZh, "石墨")

        let expected: [(PaletteId, Bool, String, String, String, String)] = [
            (.neutral, false, "#FFFFFF", "#0A0A0A", "#0969DA", "#F0F0F0"),
            (.neutral, true, "#0A0A0A", "#F0F0F0", "#4493F8", "#2C2C2C"),
            (.warm, false, "#F6EFDF", "#251D14", "#8A5A2B", "#E9E2D3"),
            (.warm, true, "#221B15", "#F2E9DC", "#E0B07A", "#403932"),
            (.forest, false, "#E9EFE4", "#16201A", "#3F6B47", "#DCE3D8"),
            (.forest, true, "#171F18", "#E8F0E8", "#9ECBA4", "#353D36"),
            (.ocean, false, "#E4EEF2", "#102026", "#2F6473", "#D7E2E6"),
            (.ocean, true, "#131E23", "#E5F0F4", "#8CC8DC", "#323C41"),
            (.dusk, false, "#F2E9EE", "#241820", "#7C4A62", "#E6DCE2"),
            (.dusk, true, "#211A20", "#F2E8F0", "#DDA6C6", "#3F383E"),
            (.graphite, false, "#E7EAEF", "#141A22", "#3C4658", "#DADEE3"),
            (.graphite, true, "#171B20", "#E9EEF4", "#9DB4D4", "#363A3F"),
        ]
        var signatures = Set<String>()
        for (palette, dark, bg, text, blue, bubble) in expected {
            let tokens = XTheme.tokens(dark: dark, palette: palette)
            XCTAssertEqual(tokens.bg, bg, "\(dark) \(palette) bg")
            XCTAssertEqual(tokens.text, text, "\(dark) \(palette) text")
            XCTAssertEqual(tokens.blue, blue, "\(dark) \(palette) blue")
            XCTAssertEqual(tokens.bubble, bubble, "\(dark) \(palette) bubble")
            let colors = XTheme.colors(dark: dark, palette: palette)
            XCTAssertEqual(colors.bg, XTheme.color(bg))
            XCTAssertEqual(colors.blue, XTheme.color(blue))
            XCTAssertEqual(colors.bubble, XTheme.color(bubble))
            XCTAssertEqual(colors.dark, dark)
            signatures.insert(bg + text + tokens.surface)
        }
        XCTAssertEqual(signatures.count, 12, "six palettes × light/dark must resolve distinct token sets")

        // --primary stays Orca in every palette so filled buttons keep contrast.
        for dark in [false, true] {
            let neutral = XTheme.colors(dark: dark, palette: .neutral)
            for palette in PaletteId.allCases {
                let colors = XTheme.colors(dark: dark, palette: palette)
                XCTAssertEqual(colors.primary, neutral.primary, "\(dark) \(palette) primary")
                XCTAssertEqual(colors.primaryForeground, neutral.primaryForeground)
                XCTAssertEqual(colors.onDanger, neutral.onDanger)
                XCTAssertEqual(colors.red, neutral.red)
                XCTAssertEqual(colors.green, neutral.green)
                XCTAssertEqual(colors.amber, neutral.amber)
            }
        }
        XCTAssertEqual(XTheme.colors(dark: false, palette: .neutral).brand, XTheme.color("#07C160"))
        XCTAssertEqual(AppearanceDefaults.fontSize, 13)
        XCTAssertEqual(AppearanceDefaults.chatFontSize, 16)
        XCTAssertEqual(AppearanceDefaults.chatFontSizes, [12, 13, 14, 15, 16, 18])
        XCTAssertEqual(AppearanceDefaults.normalizeChatFontSize(17), 16)
        XCTAssertEqual(AppearanceDefaults.normalizeChatFontSize(18), 18)
        XCTAssertEqual(UiMetrics.chatTextSize, 16)
        XCTAssertEqual(UiMetrics.chatLineRatio, 1.5)
        XCTAssertEqual(UiRadius.sm, 6)
        XCTAssertEqual(UiRadius.md, 8)
        XCTAssertEqual(UiRadius.lg, 10)
        XCTAssertEqual(UiRadius.xl, 14)
    }

    func testTaskPreviewHintAndTranscriptHelpers() {
        var chat = ChatState()
        chat.entries = [
            .assistant(AssistantEntry(
                id: "a1", timestamp: 1,
                taskCards: [TaskCard(taskId: 7, subAgentId: 2, subAgentName: "worker", classId: 1, className: "code", task: "fix bug", status: "running")],
                taskReports: [TaskReportCard(taskId: 7, title: "done", summary: "ok", status: "completed")]
            ))
        ]
        let hint = TaskPreview.hintToPayload(taskId: 7, chat: chat)
        XCTAssertEqual(hint?.taskId, 7)
        XCTAssertEqual(hint?.taskText, "fix bug")
        XCTAssertEqual(hint?.status, "running")
        XCTAssertEqual(hint?.subAgentId, 2)
        XCTAssertEqual(hint?.classId, 1)
        XCTAssertNil(hint?.summary, "hint must not carry the report summary; result waits for outline")
        XCTAssertNil(TaskPreview.hintToPayload(taskId: 99, chat: chat))

        let meta = TaskPreviewPayload(taskId: 5, taskText: "from meta", status: "running")
        var full = TaskPreviewPayload(taskId: 5, taskText: "from full", status: "running")
        full.messages = [.object(["role": .string("user"), "text": .string("hi")])]
        let afterMeta = TaskPreview.applyPreviewResponse(PreviewLoadState(), incoming: meta, incomingFull: false)
        XCTAssertEqual(afterMeta.full, false)
        XCTAssertEqual(afterMeta.payload?.taskText, "from meta")
        let afterFull = TaskPreview.applyPreviewResponse(afterMeta, incoming: full, incomingFull: true)
        XCTAssertEqual(afterFull.full, true)
        XCTAssertEqual(afterFull.payload?.messages.count, 1)
        let lateMeta = TaskPreview.applyPreviewResponse(afterFull, incoming: TaskPreviewPayload(taskId: 5, taskText: "late meta"), incomingFull: false)
        XCTAssertEqual(lateMeta.payload?.taskText, "from full")
        XCTAssertEqual(lateMeta.payload?.messages.count, 1)

        let withSummary = TaskPreviewPayload(taskId: 5, summary: "## 交付", summaryTitle: "done")
        let attached = TaskPreview.attachTrailingSummary([], payload: withSummary)
        XCTAssertEqual(attached.first?.assistant?.workerSummary?.summary, "## 交付")
        XCTAssertEqual(TaskPreview.attachTrailingSummary(attached, payload: withSummary).count, 1)

        let settled = [
            ChatEntry.user(UserEntry(id: "u", text: "fix bug", timestamp: 1)),
            ChatEntry.assistant(AssistantEntry(id: "a", timestamp: 2, text: "working", live: false, finalized: true)),
        ]
        let resumed = TaskDetailController.resumeIfRunning(settled, status: "running")
        XCTAssertEqual(resumed.last?.assistant?.live, true)
        XCTAssertEqual(resumed.last?.assistant?.finalized, false)
        var paused = AssistantEntry(id: "p", timestamp: 2, text: "mid", live: false, finalized: true)
        paused.stopReason = "interrupted"
        let resumedPaused = TaskDetailController.resumeIfRunning([.assistant(paused)], status: "running")
        XCTAssertEqual(resumedPaused.last?.assistant?.live, true)
        XCTAssertEqual(resumedPaused.last?.assistant?.stopReason, "stop")
        XCTAssertEqual(TaskDetailController.resumeIfRunning(settled, status: "completed").last?.assistant?.live, false)

        let skipped = TaskDetailController.skipDuplicateTaskUser(settled, taskText: "fix bug")
        XCTAssertEqual(skipped.count, 1)
        XCTAssertEqual(skipped.first?.assistant?.text, "working")
    }
}

final class ComposerHelpersTests: XCTestCase {
    func testSlashMenuStaysOpenWhileDraftStartsWithACommandToken() {
        XCTAssertEqual(ComposerCommands.slashQuery("/"), "")
        XCTAssertEqual(ComposerCommands.slashQuery("/rev"), "rev")
        XCTAssertEqual(ComposerCommands.slashQuery("/review the diff"), "review")
        XCTAssertEqual(ComposerCommands.slashQuery("/plan 改一下2D版本的那个"), "plan")
        XCTAssertNil(ComposerCommands.slashQuery("/usr/bin"))
        XCTAssertNil(ComposerCommands.slashQuery("hello /rev"))
        XCTAssertNil(ComposerCommands.slashQuery("https://example.com"))
        XCTAssertEqual(ComposerCommands.stripSlashToken("/plan 改一下"), "改一下")
        XCTAssertEqual(ComposerCommands.stripSlashToken("/agent"), "")
    }

    func testBuiltinCommandsFilterAndModeParsingMatchDesktop() {
        XCTAssertEqual(ComposerCommands.filterBuiltinCommands("").map(\.name), ["plan", "agent", "compact"])
        XCTAssertEqual(ComposerCommands.filterBuiltinCommands("pl").map(\.name), ["plan"])
        XCTAssertEqual(ComposerCommands.parseModeCommand("/plan"), ModeCommand(active: true, text: ""))
        XCTAssertEqual(ComposerCommands.parseModeCommand("/plan off"), ModeCommand(active: false, text: ""))
        XCTAssertEqual(ComposerCommands.parseModeCommand("/plan fix it"), ModeCommand(active: true, text: "fix it"))
        XCTAssertEqual(ComposerCommands.parseModeCommand("/agent"), ModeCommand(active: false, text: ""))
        XCTAssertNil(ComposerCommands.parseModeCommand("/agent extra"))
        XCTAssertNil(ComposerCommands.parseModeCommand("hello"))
        XCTAssertEqual(ComposerCommands.parseCompactCommand("/compact"), CompactCommand(usage: false))
        XCTAssertEqual(ComposerCommands.parseCompactCommand("/compact now"), CompactCommand(usage: true))
        XCTAssertNil(ComposerCommands.parseCompactCommand("/plan"))
        XCTAssertTrue(ComposerCommands.isComposerCommand("/plan hi"))
        XCTAssertFalse(ComposerCommands.isComposerCommand("plain text"))
    }

    func testMentionQueryAndStrippingMatchDesktop() {
        XCTAssertEqual(ComposerCommands.mentionQuery("@src", caret: 4), MentionQuery(start: 0, end: 4, query: "src"))
        XCTAssertEqual(ComposerCommands.mentionQuery("look @src/ma", caret: 12), MentionQuery(start: 5, end: 12, query: "src/ma"))
        XCTAssertEqual(ComposerCommands.mentionQuery("look @src/ma", caret: 9), MentionQuery(start: 5, end: 12, query: "src"))
        XCTAssertNil(ComposerCommands.mentionQuery("mail a@b.com", caret: 12))
        XCTAssertNil(ComposerCommands.mentionQuery("look @src done", caret: 14))
        XCTAssertNil(ComposerCommands.mentionQuery("", caret: 0))
        XCTAssertEqual(ComposerCommands.stripMentionQuery("see @cr now", range: MentionQuery(start: 4, end: 7, query: "cr")),
                       StrippedMention(text: "see now", caret: 3))
        XCTAssertEqual(ComposerCommands.stripMentionQuery("@src", range: MentionQuery(start: 0, end: 4, query: "src")),
                       StrippedMention(text: "", caret: 0))
        XCTAssertEqual(ComposerCommands.stripMentionQuery("look @src", range: MentionQuery(start: 5, end: 9, query: "src")),
                       StrippedMention(text: "look", caret: 4))
    }

    func testQuotesPrependBlockquotesBeforeDraftBody() {
        XCTAssertEqual(ComposerCommands.formatQuoteText("one\r\ntwo"), "> one\n> two")
        XCTAssertEqual(ComposerCommands.formatBodyWithQuotes([], body: "plain"), "plain")
        XCTAssertEqual(ComposerCommands.formatBodyWithQuotes(["quoted"], body: "  "), "> quoted")
        XCTAssertEqual(ComposerCommands.formatBodyWithQuotes(["q1", "q2"], body: " body "), "> q1\n\n> q2\n\nbody")
        XCTAssertEqual(ComposerCommands.chatComposerDraftKey(nodeId: "n"), "chat:n")
        XCTAssertEqual(ComposerCommands.taskComposerDraftKey(nodeId: "n", taskId: 7), "task:n:7")
        let raw = ComposerCommands.encodeDraft(ComposerDraftSnapshot(text: "hello", quotes: ["q"]))
        XCTAssertEqual(ComposerCommands.decodeDraft(raw).text, "hello")
        XCTAssertEqual(ComposerCommands.decodeDraft(raw).quotes, ["q"])
        XCTAssertEqual(ComposerCommands.decodeDraft("plain leftover").text, "plain leftover")
        XCTAssertEqual(ComposerCommands.encodeDraft(ComposerDraftSnapshot()), "")
    }

    func testFilterSkillsDropsDisabledAndMatchesPrefix() {
        let skills = [
            ComposerSkill(name: "review", description: "Review the diff", disableModelInvocation: false),
            ComposerSkill(name: "plan", description: "User-only", disableModelInvocation: true),
            ComposerSkill(name: "release", description: "Ship it", disableModelInvocation: false),
        ]
        XCTAssertEqual(ComposerCommands.filterSkills(skills, query: "").map(\.name), ["review", "release"])
        XCTAssertEqual(ComposerCommands.filterSkills(skills, query: "rev").map(\.name), ["review"])
    }

    func testTurnJumpListsUserTurns() {
        let items = TurnJump.items([
            .user(UserEntry(id: "u1", text: "hello", timestamp: 1)),
            .assistant(AssistantEntry(id: "a1", timestamp: 2)),
            .user(UserEntry(id: "u2", text: "  ", timestamp: 3, attachments: [AttachmentRef(name: "a.png", path: "a.png", size: 1)])),
        ])
        XCTAssertEqual(items.map(\.id), ["u1", "u2"])
        XCTAssertEqual(items.map(\.index), [1, 2])
        XCTAssertEqual(items[0].preview, "hello")
        XCTAssertEqual(items[1].preview, "（附件）")
    }
}

final class TaskMentionsTests: XCTestCase {
    private let researcher = TaskMentionRef(
        taskId: 13,
        subAgentName: "researcher",
        task: "look up prices",
        status: "running",
        subAgentId: 2
    )

    func testSplitHighlightsTaskHash() {
        let parts = TaskMentions.split("已派发 任务 #13 去查价", tasks: [researcher])
        XCTAssertEqual(parts.count, 3)
        XCTAssertEqual(parts[0], .text("已派发 "))
        if case .task(let task) = parts[1] {
            XCTAssertEqual(task.subAgentName, "researcher")
        } else {
            XCTFail("expected task mention")
        }
        XCTAssertEqual(parts[2], .text(" 去查价"))
        let english = TaskMentions.split("See Task #13 next.", tasks: [researcher])
        if case .task = english[1] {} else { XCTFail("expected Task #13") }
    }

    func testTrailingAgentNameIsConsumed() {
        let parts = TaskMentions.split("已创建 任务 #13 · researcher，正在处理。", tasks: [researcher])
        XCTAssertEqual(parts[0], .text("已创建 "))
        XCTAssertEqual(parts[2], .text("，正在处理。"))
        let bullet = TaskMentions.split("已创建 任务 #13 • researcher。", tasks: [researcher])
        XCTAssertEqual(bullet[2], .text("。"))
    }

    func testBareHashOnlyMatchesKnownTask() {
        let parts = TaskMentions.split("follow #13 not #99 or ##13", tasks: [researcher])
        let ids = parts.compactMap { part -> Int? in
            if case .task(let task) = part { return task.taskId }
            return nil
        }
        XCTAssertEqual(ids, [13])
    }

    func testProcessDurationMatchesTauri() {
        XCTAssertEqual(TurnActions.formatProcessDuration(0), "")
        XCTAssertEqual(TurnActions.formatProcessDuration(500), "500ms")
        XCTAssertEqual(TurnActions.formatProcessDuration(12_000), "12s")
        XCTAssertEqual(
            TurnActions.processStatus(
                live: false, thinkingRunning: false, toolsRunning: false,
                stopReason: "stop", hasError: false, durationMs: 12_000
            ),
            "已完成 12s"
        )
    }

    func testDrawerProgressFollowsTheFingerFromEitherRestState() {
        XCTAssertEqual(UiMetrics.drawerProgress(open: false, translation: 140, width: 280), 0.5, accuracy: 0.001)
        XCTAssertEqual(UiMetrics.drawerProgress(open: true, translation: -140, width: 280), 0.5, accuracy: 0.001)
        XCTAssertEqual(UiMetrics.drawerProgress(open: false, translation: -40, width: 280), 0, accuracy: 0.001)
        XCTAssertEqual(UiMetrics.drawerProgress(open: true, translation: 40, width: 280), 1, accuracy: 0.001)
        XCTAssertEqual(UiMetrics.drawerProgress(open: false, translation: 10, width: 0), 0, accuracy: 0.001)
    }

    func testDrawerShouldOpenUsesVelocityThenMidpoint() {
        XCTAssertTrue(UiMetrics.drawerShouldOpen(progress: 0.2, velocity: 800))
        XCTAssertFalse(UiMetrics.drawerShouldOpen(progress: 0.8, velocity: -800))
        XCTAssertTrue(UiMetrics.drawerShouldOpen(progress: 0.6, velocity: 0))
        XCTAssertFalse(UiMetrics.drawerShouldOpen(progress: 0.4, velocity: 0))
    }

    func testDrawerSwipeHostPicksOutermostSameSizeAncestor() {
        let stage = CGSize(width: 390, height: 844)
        XCTAssertFalse(DrawerSwipeHost.matches(CGSize(width: 10, height: 10), stage: stage))
        XCTAssertTrue(DrawerSwipeHost.matches(stage, stage: stage))
        XCTAssertEqual(
            DrawerSwipeHost.lastMatchingIndex(
                sizes: [CGSize(width: 10, height: 10), stage, stage],
                stage: stage
            ),
            2
        )
    }
}

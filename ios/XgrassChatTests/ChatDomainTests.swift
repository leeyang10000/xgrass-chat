import XCTest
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
        XCTAssertEqual(a.processSummary, "+ 1 次思考，3 次读取，2 条命令")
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
        XCTAssertTrue(a.text.isEmpty)
        XCTAssertEqual(a.taskReports.first?.summary.contains("凡人修仙传"), true)
        XCTAssertFalse(TurnActions.deriveTurnFooters(state.entries).isEmpty)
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
        XCTAssertEqual(UiMetrics.readingContentWidth(viewportWidth: 390), 358)
        XCTAssertEqual(UiMetrics.readingContentWidth(viewportWidth: 1000), 720)
        XCTAssertEqual(UiMetrics.drawerWidth(windowWidth: 320), 264)
        XCTAssertEqual(UiMetrics.drawerWidth(windowWidth: 800), 320)
        XCTAssertEqual(UiMetrics.drawerWidth(windowWidth: 390), 320)
        XCTAssertEqual(UiMetrics.drawerCardOffsetX(drawerWidth: 320, open: true), 320)
        XCTAssertEqual(UiMetrics.drawerCardOffsetX(drawerWidth: 264, open: false), 0)
        XCTAssertEqual(UiMetrics.drawerChatTopPadding(safeTop: 59), 59)
        XCTAssertEqual(UiMetrics.drawerChatTopPadding(safeTop: 0), 0)
        XCTAssertEqual(UiMetrics.drawerChatBottomPadding(safeBottom: 34, heightGap: 0), 34)
        XCTAssertEqual(UiMetrics.drawerChatBottomPadding(safeBottom: 34, heightGap: 300), 0)
        XCTAssertEqual(UiMetrics.drawerCardScale, 0.88)
        XCTAssertEqual(UiMetrics.drawerCardRadius, 16)
        XCTAssertEqual(UiMetrics.userBubbleRadius, 12)
        XCTAssertEqual(UiMetrics.composerRadius, 16)
        XCTAssertEqual(UiMetrics.composerMultilineRadius, 16)
        XCTAssertEqual(UiMetrics.composerMaxWidth, 696)
        XCTAssertEqual(UiMetrics.composerMaxLines(availableHeight: 400, lineHeight: 22), 6)
        XCTAssertEqual(UiMetrics.composerMaxLines(availableHeight: 100, lineHeight: 22), 2)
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
        XCTAssertEqual(timelineGapBefore(previous: nil, current: .user), 8)
        XCTAssertEqual(timelineGapBefore(previous: .user, current: .user), 32)
        XCTAssertEqual(timelineGapBefore(previous: .assistantProcess, current: .assistantProcess), 0)
        XCTAssertEqual(timelineGapBefore(previous: .assistantBody, current: .turnActions), 4)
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
    }

    func testRetiredPalettesResolveToTheSingleOrcaCanvas() throws {
        for wire in ["neutral", "warm", "forest", "ocean", "dusk", "graphite", "nope"] {
            XCTAssertEqual(PaletteId.fromWire(wire), .neutral)
            let data = try JSONEncoder().encode(wire)
            XCTAssertEqual(try JSONDecoder().decode(PaletteId.self, from: data), .neutral)
        }
        XCTAssertEqual(PaletteId.fromWire(nil), .neutral)
        let dark = XTheme.colors(dark: true, palette: .neutral)
        XCTAssertEqual(dark.bg, XTheme.color("#0A0A0A"))
        XCTAssertEqual(dark.primary, XTheme.color("#E5E5E5"))
        XCTAssertEqual(dark.primaryForeground, XTheme.color("#171717"))
        XCTAssertEqual(dark.onDanger, XTheme.color("#450A0A"))
        let light = XTheme.colors(dark: false, palette: .neutral)
        XCTAssertEqual(light.bg, XTheme.color("#FFFFFF"))
        XCTAssertEqual(light.primaryForeground, XTheme.color("#FAFAFA"))
        XCTAssertEqual(light.text, XTheme.color("#0A0A0A"))
        XCTAssertEqual(light.blue, XTheme.color("#0969DA"))
        XCTAssertEqual(light.primary, XTheme.color("#171717"))
        XCTAssertEqual(light.brand, XTheme.color("#07C160"))
        XCTAssertEqual(AppearanceDefaults.fontSize, 13)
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
        XCTAssertEqual(TaskDetailController.resumeIfRunning(settled, status: "completed").last?.assistant?.live, false)

        let skipped = TaskDetailController.skipDuplicateTaskUser(settled, taskText: "fix bug")
        XCTAssertEqual(skipped.count, 1)
        XCTAssertEqual(skipped.first?.assistant?.text, "working")
    }
}

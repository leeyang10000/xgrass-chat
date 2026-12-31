import XCTest
@testable import XgrassChat

final class CitationTests: XCTestCase {
    private func web(_ index: Int, _ url: String, title: String? = nil) -> Citation {
        Citation(index: index, kind: "web", title: title ?? "W\(index)", url: url,
                 snippet: "s\(index)", host: URL(string: url)?.host)
    }

    private func kb(_ index: Int, _ docId: String, _ pageNo: Int) -> Citation {
        Citation(index: index, kind: "kb", title: "Manual", snippet: "page \(pageNo)",
                 filename: "\(docId).pdf", docId: docId, pageNo: pageNo,
                 titlePath: ["Chapter", "Section \(pageNo)"])
    }

    func testCitationDecodingAndDeduplication() {
        let values: [JSONValue] = [
            .object(["index": 2, "url": "https://example.com/a", "title": "A", "snippet": "s"]),
            .object(["index": 2, "url": "https://duplicate.test", "title": "dup"]),
            .object(["index": 3, "kind": "kb", "docId": "doc-1", "pageNo": 4,
                     "filename": "doc-1.pdf", "titlePath": ["Chapter", "Section 4"]]),
            .object(["index": 0, "url": "https://ignored.test"]),
        ]
        let citations = Citation.parse(values)
        XCTAssertEqual(citations.map(\.index), [2, 3])
        XCTAssertEqual(citations[0].kind, "web")
        XCTAssertEqual(citations[0].url, "https://example.com/a")
        XCTAssertEqual(citations[1].kind, "kb")
        XCTAssertEqual(citations[1].pageNo, 4)
        XCTAssertEqual(citations[1].titlePath, ["Chapter", "Section 4"])

        let raw: JSONValue = [
            "task": .object(["id": 7]),
            "summary": .object([
                "summary": "answer",
                "citations": .array(values),
            ]),
        ]
        let payload = TaskPreviewPayload.from(raw)
        XCTAssertEqual(payload.summaryCitations.map(\.index), [2, 3])
        let attached = TaskPreview.attachTrailingSummary([], payload: payload)
        XCTAssertEqual(attached.first?.assistant?.workerSummary?.citations.map(\.index), [2, 3])
    }

    func testMultiTaskNumberingIsStableRegardlessOfReportOrder() {
        let task17 = TaskReportCard(taskId: 17, citations: [
            web(1, "https://a.test/1"), web(2, "https://a.test/2"),
        ])
        let task24 = TaskReportCard(taskId: 24, citations: [
            web(1, "https://b.test/1"), web(3, "https://b.test/3"),
        ])
        let first = buildAnswerCitations(taskReports: [task24, task17])
        let second = buildAnswerCitations(taskReports: [task17, task24])
        XCTAssertEqual(first.citations.map { "\($0.index)|\($0.url ?? "")" },
                       second.citations.map { "\($0.index)|\($0.url ?? "")" })
        XCTAssertEqual(first.citations.map(\.index), [1, 2, 3, 4])
        XCTAssertEqual(first.citations.map(\.url), [
            "https://a.test/1", "https://a.test/2",
            "https://b.test/3", "https://b.test/1",
        ])
        XCTAssertEqual(first.resolveTask(17, 1), 1)
        XCTAssertEqual(first.resolveTask(24, 1), 4)
        XCTAssertEqual(first.resolveTask(24, 3), 3)
        XCTAssertNil(first.resolveLegacy(1))
        XCTAssertEqual(first.resolveLegacy(2), 2)
        XCTAssertEqual(first.resolveLegacy(3), 3)
    }

    func testDedupesFragmentsAndKbPagesWhilePreservingAliases() {
        let scope = buildAnswerCitations(taskReports: [
            TaskReportCard(taskId: 7, citations: [
                web(1, "https://a.test/x#one"),
                web(2, "https://a.test/x#two"),
                kb(3, "doc-1", 2),
                kb(4, "doc-1", 3),
            ]),
            TaskReportCard(taskId: 8, citations: [
                kb(1, "doc-1", 2), web(2, "https://b.test"),
            ]),
        ])
        XCTAssertEqual(scope.citations.count, 4)
        XCTAssertEqual(scope.resolveTask(7, 1), 1)
        XCTAssertEqual(scope.resolveTask(7, 2), 1)
        XCTAssertEqual(scope.resolveTask(8, 1), 3)
        XCTAssertEqual(scope.resolveTask(8, 2), 2)
        XCTAssertNil(scope.resolveLegacy(1))
        XCTAssertNil(scope.resolveLegacy(2))
        XCTAssertEqual(scope.web.map(\.index), [1, 2])
        XCTAssertEqual(scope.kb.map(\.index), [3, 4])
    }

    func testHandoffExampleKeepsSharedNumberingForBothPanels() {
        let scope = buildAnswerCitations(taskReports: [
            TaskReportCard(taskId: 17, citations: [
                web(1, "https://a.test/1"),
                kb(2, "manual", 3),
                web(3, "https://b.test/3"),
                kb(4, "manual", 4),
            ]),
        ])
        let text = """
        - **结论**：事实为 8 小时。 [](cite:t17:2,3)
        - 建议按实际使用环境判断。
        """
        let projection = projectCitationMarkdown(text, scope: scope)
        XCTAssertEqual(projection.visibleNumbers, [2, 3])
        XCTAssertEqual(projection.itemNumbers[0], [2, 3])
        XCTAssertNil(projection.itemNumbers[1])
        XCTAssertTrue(projection.markdown.contains("[2](xgrass-cite:2) [3](xgrass-cite:3)"))
        XCTAssertFalse(projection.markdown.contains("cite:t17"))
        XCTAssertFalse(projection.markdown.contains("[]("))
        XCTAssertEqual(scope.web.map(\.index), [1, 3])
        XCTAssertEqual(scope.kb.map(\.index), [2, 4])
    }

    func testNestedListsAggregatePerItemAndAppendOnlyToOwnBody() {
        let scope = buildAnswerCitations(direct: [
            web(1, "https://a.test/1"), web(2, "https://a.test/2"), web(3, "https://a.test/3"),
        ])
        let text = """
        - Parent with **bold** [claim A](cite:1) and [claim B](cite:3)
          - Child **one** [1]
          - Child two
        - Sibling [2,1]
        """
        let projection = projectCitationMarkdown(text, scope: scope)
        XCTAssertEqual(projection.itemNumbers[0], [1, 3])
        XCTAssertEqual(projection.itemNumbers[1], [1])
        XCTAssertNil(projection.itemNumbers[2])
        XCTAssertEqual(projection.itemNumbers[3], [1, 2])
        XCTAssertEqual(projection.visibleNumbers, [1, 2, 3])
    }

    func testNonListMarkersAreStrippedWithoutBadges() {
        let scope = buildAnswerCitations(direct: [
            web(1, "https://a.test/1"), web(2, "https://a.test/2"),
        ])
        let text = """
        # Heading [1]

        Plain paragraph [2] and [1,2] plus [1](cite:2).

        | A | B |
        | --- | --- |
        | cell [1] | cell [](cite:1) |

        - Only real item [2]
        """
        let projection = projectCitationMarkdown(text, scope: scope)
        XCTAssertEqual(projection.visibleNumbers, [2])
        XCTAssertEqual(projection.itemNumbers[8], [2])
        XCTAssertEqual(projection.itemNumbers.count, 1)
        XCTAssertEqual(projection.markdown.components(separatedBy: "\n")[0]
            .trimmingCharacters(in: .whitespaces), "# Heading")
        XCTAssertFalse(projection.markdown.contains("Plain paragraph [2]"))
        XCTAssertFalse(projection.markdown.contains("| cell [1] |"))
        XCTAssertTrue(projection.markdown.contains("| cell  | cell  |"))
        XCTAssertFalse(projection.markdown.contains("(cite:"))
        XCTAssertFalse(projection.markdown.contains("cite:t"))
    }

    func testLegacyMarkersReferencesArraysCodeAndDefinitionsAreSafe() {
        let scope = buildAnswerCitations(direct: [
            web(1, "https://a.test/1"), web(2, "https://a.test/2"),
        ])
        let text = """
        - Arr `arr[1]` and normal [link](https://example.com/a) and [CoinGecko][2]
        - Code [1](cite:2) and [1][2]
        - [1]: https://example.com

        [1]: https://example.com
        """
        let projection = projectCitationMarkdown(text, scope: scope)
        XCTAssertEqual(projection.itemNumbers[0], [2])
        XCTAssertEqual(projection.itemNumbers[1], [1, 2])
        XCTAssertNil(projection.itemNumbers[2])
        XCTAssertEqual(projection.visibleNumbers, [1, 2])
        XCTAssertTrue(projection.markdown.contains("arr[1]"))
        XCTAssertTrue(projection.markdown.contains("[link](https://example.com/a)"))
        XCTAssertTrue(projection.markdown.contains("CoinGecko"))
        XCTAssertTrue(projection.markdown.contains("[1]: https://example.com"))
        XCTAssertFalse(projection.markdown.contains("[1](cite:2)"))
        XCTAssertFalse(projection.markdown.contains("(cite:"))
    }

    func testDefinedReferenceWinsOverCitationLikeBareNumber() {
        let scope = buildAnswerCitations(direct: [web(1, "https://a.test/1")])
        let text = "- See [1]\n\n[1]: https://example.com"
        let projection = projectCitationMarkdown(text, scope: scope)
        XCTAssertEqual(projection.visibleNumbers, [])
        XCTAssertNil(projection.itemNumbers[0])
        XCTAssertEqual(projection.markdown, text)
    }

    func testMarkerOnlyItemAndAmbiguousLegacyMarkers() {
        let single = buildAnswerCitations(direct: [web(1, "https://a.test/1")])
        let markerOnly = projectCitationMarkdown("- [](cite:1)\n- Real [1]", scope: single)
        XCTAssertEqual(markerOnly.visibleNumbers, [1])
        XCTAssertNil(markerOnly.itemNumbers[0])
        XCTAssertEqual(markerOnly.itemNumbers[1], [1])

        let ambiguous = buildAnswerCitations(taskReports: [
            TaskReportCard(taskId: 1, citations: [web(1, "https://a.test/1")]),
            TaskReportCard(taskId: 2, citations: [web(1, "https://b.test/1")]),
        ])
        XCTAssertNil(ambiguous.resolveLegacy(1))
        let projected = projectCitationMarkdown("- Legacy [1]\n- Scoped [](cite:t2:1)", scope: ambiguous)
        XCTAssertNil(projected.itemNumbers[0])
        XCTAssertEqual(projected.itemNumbers[1], [2])
        XCTAssertEqual(projected.visibleNumbers, [2])
        XCTAssertTrue(projected.markdown.components(separatedBy: "\n")[0].contains("[1]"))
    }

    func testMalformedScopedBodyDoesNotPartiallyResolve() {
        let scope = buildAnswerCitations(taskReports: [
            TaskReportCard(taskId: 17, citations: [web(1, "https://a.test/1")]),
        ])
        let projection = projectCitationMarkdown("- Bad [](cite:t17:1;1)\n- Good [](cite:t17:1)", scope: scope)
        XCTAssertEqual(projection.visibleNumbers, [1])
        XCTAssertNil(projection.itemNumbers[0])
        XCTAssertEqual(projection.itemNumbers[1], [1])
        XCTAssertTrue(projection.markdown.contains("- Bad "))
        XCTAssertFalse(projection.markdown.contains("Bad [1](xgrass-cite:1)"))
        XCTAssertTrue(projection.markdown.contains("- Good [1](xgrass-cite:1)"))
    }

    func testMathStaysLiteralAndDoesNotTriggerBadges() {
        let scope = buildAnswerCitations(direct: [
            web(1, "https://a.test/1"), web(2, "https://a.test/2"),
        ])
        let projection = projectCitationMarkdown("- Formula $x [1]$ and [2]", scope: scope)
        XCTAssertEqual(projection.visibleNumbers, [2])
        XCTAssertEqual(projection.itemNumbers[0], [2])
        XCTAssertTrue(projection.markdown.contains("$x [1]$"))
    }

    func testCopyStrippingKeepsNormalLinksArraysCodeAndFormulas() {
        let text = """
        - Fact [1] and [](cite:t17:1,3) and [claim](cite:2).
        - Code `x[1]` and arr[1] and [link](https://example.com/a).
        - Formula $x[1]$ and [CoinGecko][2].
        """
        let stripped = stripCitationsForCopy(text)
        XCTAssertTrue(stripped.contains("- Fact  and  and claim."))
        XCTAssertTrue(stripped.contains("Code `x[1]` and arr[1] and [link](https://example.com/a)."))
        XCTAssertTrue(stripped.contains("Formula $x[1]$ and CoinGecko."))
        XCTAssertFalse(stripped.contains("cite:"))
    }

    func testHistoryReportAndToolCitationsFeedAnswerScope() {
        let reportRaw: JSONValue = [
            "messages": .array([
                .object([
                    "role": "assistant", "seq": 1, "timestamp": .number(1000),
                    "taskReport": .object([
                        "taskId": 17, "title": "report", "summary": "- A [](cite:t17:2)",
                        "citations": .array([
                            .object(["index": 1, "url": "https://a.test/1"]),
                            .object(["index": 2, "url": "https://a.test/2"]),
                        ]),
                    ]),
                ]),
                .object([
                    "role": "assistant", "seq": 2, "timestamp": .number(2000),
                    "text": "- A [](cite:t17:2)",
                ]),
            ]),
        ]
        let reportState = ChatReducer.fromHistory(HistoryPayload.from(reportRaw), generation: 1)
        let reportAssistants = reportState.entries.compactMap(\.assistant)
        XCTAssertEqual(reportAssistants.count, 1)
        let reportScope = answerScopeForEntry(reportAssistants[0])
        XCTAssertEqual(reportAssistants[0].taskReports.first?.taskId, 17)
        XCTAssertEqual(visibleCitationNumbers(reportAssistants[0].text, scope: reportScope), [2])
        XCTAssertEqual(reportScope.resolveTask(17, 2), 2)

        let legacyRaw: JSONValue = [
            "messages": .array([
                .object([
                    "role": "assistant", "seq": 3, "timestamp": .number(3000),
                    "text": "- Legacy [1]",
                    "tools": .array([
                        .object([
                            "id": "tool-1", "name": "web_search",
                            "details": .object(["citations": .array([
                                .object(["index": 1, "url": "https://legacy.test/1"]),
                            ])]),
                        ]),
                    ]),
                ]),
            ]),
        ]
        let legacyState = ChatReducer.fromHistory(HistoryPayload.from(legacyRaw), generation: 1)
        let legacyAssistants = legacyState.entries.compactMap(\.assistant)
        XCTAssertEqual(legacyAssistants.count, 1)
        let legacyScope = answerScopeForEntry(legacyAssistants[0])
        XCTAssertEqual(visibleCitationNumbers(legacyAssistants[0].text, scope: legacyScope), [1])
        XCTAssertEqual(legacyAssistants[0].citations.first?.url, "https://legacy.test/1")
    }

    func testLiveToolCitationsMatchHistoryAfterDone() {
        var state = ChatReducer.reduce(ChatState(), event("turn-start"))
        state = ChatReducer.reduce(state, event("text-delta", ["delta": .string("- Result [1]")]))
        state = ChatReducer.reduce(state, event("tool-start", [
            "tool_call_id": .string("t1"), "tool_name": .string("web_search"),
        ]))
        state = ChatReducer.reduce(state, event("tool-end", [
            "tool_call_id": .string("t1"), "tool_name": .string("web_search"),
            "content": .string("ok"),
            "details": .object(["citations": .array([
                .object(["index": 1, "url": "https://live.test/1", "title": "Live"]),
            ])]),
        ]))
        guard case .assistant(let live) = state.entries.last else { return XCTFail("missing live assistant") }
        XCTAssertEqual(live.citations.map(\.url), ["https://live.test/1"])
        XCTAssertEqual(live.tools.first?.citations.map(\.url), ["https://live.test/1"])
        let liveScope = answerScopeForEntry(live)
        XCTAssertEqual(visibleCitationNumbers(live.text, scope: liveScope), [1])

        state = ChatReducer.reduce(state, event("done", ["duration_ms": .number(500)]))
        guard case .assistant(let done) = state.entries.last else { return XCTFail("missing done assistant") }
        XCTAssertEqual(done.citations.map(\.url), ["https://live.test/1"])
        let doneScope = answerScopeForEntry(done)
        XCTAssertEqual(visibleCitationNumbers(done.text, scope: doneScope), [1])
    }

    func testWorkerSummaryUsesItsOwnSnapshotWhenPresent() {
        let entry = AssistantEntry(
            id: "a1", timestamp: 1, text: "- Main [](cite:t17:1)",
            taskReports: [TaskReportCard(taskId: 17, citations: [web(1, "https://main.test/1")])],
            citations: [web(1, "https://fallback.test/1")]
        )
        let summary = WorkerSummaryCard(title: "Summary", summary: "- Worker [](cite:1)", files: [],
                                        citations: [web(1, "https://worker.test/1")])
        let summaryScope = answerScopeForWorkerSummary(entry, summary: summary)
        XCTAssertEqual(visibleCitationNumbers(summary.summary, scope: summaryScope), [1])
        XCTAssertEqual(summaryScope.byNumber[1]?.url, "https://worker.test/1")
        XCTAssertEqual(summaryScope.resolveLegacy(1), 1)

        let fallback = WorkerSummaryCard(title: "Summary", summary: "- Worker [1]", files: [])
        let fallbackScope = answerScopeForWorkerSummary(entry, summary: fallback)
        XCTAssertEqual(fallbackScope.byNumber[1]?.url, "https://fallback.test/1")
    }

    func testFullCopyRemovesCitationProtocolFromAnswer() {
        let scope = buildAnswerCitations(taskReports: [
            TaskReportCard(taskId: 17, citations: [web(1, "https://a.test/1")]),
        ])
        let entry = AssistantEntry(
            id: "a1", timestamp: 1, text: "- Answer [](cite:t17:1)",
            taskReports: [TaskReportCard(taskId: 17, title: "Report",
                                         summary: "- Detail [](cite:t17:1)",
                                         citations: [web(1, "https://a.test/1")])]
        )
        let footer = TurnActions.deriveTurnFooters([.assistant(entry)])["a1"]
        XCTAssertNotNil(footer)
        XCTAssertFalse(footer?.text.contains("cite:") ?? true)
        XCTAssertTrue(footer?.text.contains("- Answer") ?? false)
        XCTAssertTrue(footer?.text.contains("- Detail") ?? false)
        let projected = projectCitationMarkdown("- Answer [](cite:t17:1)", scope: scope)
        XCTAssertEqual(projected.visibleNumbers, [1])
        XCTAssertEqual(scope.web.count, 1)
    }

    func testAdjacentCitationBadgesGetInnerPaddingAndGap() throws {
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        let parsed = try AttributedString(
            markdown: "保暖。[1](xgrass-cite:1) [3](xgrass-cite:3)",
            options: options
        )
        let laidOut = layoutCitationBadges(parsed)
        let visible = String(laidOut.characters)
        XCTAssertEqual(CitationBadgeLayout.paddedLabel("1"), "\(CitationBadgeLayout.pad)1\(CitationBadgeLayout.pad)")
        XCTAssertTrue(visible.contains("\(CitationBadgeLayout.pad)1\(CitationBadgeLayout.pad)"))
        XCTAssertTrue(visible.contains("\(CitationBadgeLayout.pad)3\(CitationBadgeLayout.pad)"))
        XCTAssertFalse(visible.contains("13"), "adjacent 1 and 3 must not concatenate")
        XCTAssertTrue(
            visible.contains("1\(CitationBadgeLayout.pad)\(CitationBadgeLayout.gap)\(CitationBadgeLayout.pad)3"),
            "badges need a gap so they stay distinct chips"
        )
        let citeRuns = laidOut.runs.filter { $0.link?.scheme == "xgrass-cite" }
        XCTAssertEqual(citeRuns.count, 2)
        XCTAssertEqual(citeRuns.map { String(laidOut[$0.range].characters) }, [
            CitationBadgeLayout.paddedLabel("1"),
            CitationBadgeLayout.paddedLabel("3"),
        ])
    }

    func testSnippetRangeFindsApproximateExcerptIgnoringEllipsis() {
        let page = "Intro paragraph.\nThe exact answer appears here in the middle.\nOutro."
        let range = snippetNSRange(page, "…exact   answer appears…")
        XCTAssertNotNil(range)
        let ns = page as NSString
        XCTAssertEqual(ns.substring(with: range!), "exact answer appears")
        XCTAssertNil(snippetNSRange(page, "missing phrase"))
    }

    private func event(_ type: String, _ extra: JSONValue = .object([:])) -> ChatEvent {
        var obj: JSONValue = .object(["type": .string(type)])
        for (k, v) in extra.objectValue ?? [:] { obj.set(k, v) }
        return ChatEvent.parse(obj)!
    }
}

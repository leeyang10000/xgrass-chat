import Foundation

func citationKey(_ citation: Citation) -> String {
    if citation.kind == "kb" {
        let document = (citation.docId ?? citation.filename ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if document.isEmpty { return "" }
        return "kb:\(document):\(citation.pageNo ?? 0)"
    }
    let raw = (citation.url ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    if raw.isEmpty { return "" }
    let withoutHash = raw.split(separator: "#", maxSplits: 1, omittingEmptySubsequences: false).first.map { String($0) } ?? raw
    return withoutHash.lowercased()
}

struct CitationAnswerScope: Equatable, Sendable {
    var citations: [Citation] = []
    var numberByKey: [String: Int] = [:]
    var byNumber: [Int: Citation] = [:]
    var taskIndex: [Int: [Int: Int]] = [:]
    var legacyIndex: [Int: Int] = [:]
    var web: [Citation] = []
    var kb: [Citation] = []

    var isEmpty: Bool { citations.isEmpty }
    func resolveTask(_ taskId: Int, _ index: Int) -> Int? { taskIndex[taskId]?[index] }
    func resolveLegacy(_ index: Int) -> Int? { legacyIndex[index] }
}

private struct CitationSourceRecord {
    let key: String
    var citation: Citation
    var aliases: [(Int?, Int)]
    var display: Int? = nil
}

private func mergeCitationFields(_ base: Citation, _ incoming: Citation) -> Citation {
    func pick(_ first: String?, _ second: String?) -> String? {
        if let first, !first.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return first }
        if let second, !second.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return second }
        return first ?? second
    }
    var merged = base
    merged.title = pick(base.title, incoming.title)
    merged.url = pick(base.url, incoming.url)
    merged.snippet = pick(base.snippet, incoming.snippet)
    merged.published = pick(base.published, incoming.published)
    merged.host = pick(base.host, incoming.host)
    merged.siteName = pick(base.siteName, incoming.siteName)
    merged.image = pick(base.image, incoming.image)
    merged.filename = pick(base.filename, incoming.filename)
    merged.docId = pick(base.docId, incoming.docId)
    merged.pageNo = base.pageNo ?? incoming.pageNo
    if merged.titlePath.isEmpty { merged.titlePath = incoming.titlePath }
    return merged
}

func buildAnswerCitations(taskReports: [TaskReportCard], direct: [Citation] = []) -> CitationAnswerScope {
    var grouped: [Int: [Citation]] = [:]
    for report in taskReports where !report.citations.isEmpty {
        grouped[report.taskId, default: []].append(contentsOf: report.citations)
    }
    var scopes: [(Int?, [Citation])] = []
    for taskId in grouped.keys.sorted() {
        scopes.append((taskId, grouped[taskId]!.sorted { $0.index < $1.index }))
    }
    if scopes.isEmpty && !direct.isEmpty {
        scopes.append((nil, direct.sorted { $0.index < $1.index }))
    }
    var records: [CitationSourceRecord] = []
    var byKey: [String: Int] = [:]
    var sequence = 0
    for (taskId, list) in scopes {
        for citation in list where citation.index > 0 {
            var key = citationKey(citation)
            if key.isEmpty {
                key = "#\(taskId.map { String($0) } ?? "legacy"):\(sequence):\(citation.index)"
                sequence += 1
            }
            let alias: (Int?, Int) = (taskId, citation.index)
            if let index = byKey[key] {
                records[index].aliases.append(alias)
                records[index].citation = mergeCitationFields(records[index].citation, citation)
            } else {
                byKey[key] = records.count
                records.append(CitationSourceRecord(key: key, citation: citation, aliases: [alias]))
            }
        }
    }
    var used = Set<Int>()
    var pending: [Int] = []
    var maxOriginal = 0
    for (index, record) in records.enumerated() {
        let original = record.citation.index
        maxOriginal = max(maxOriginal, original)
        if used.insert(original).inserted {
            records[index].display = original
        } else {
            pending.append(index)
        }
    }
    var next = maxOriginal + 1
    for index in pending {
        while used.contains(next) { next += 1 }
        records[index].display = next
        used.insert(next)
        next += 1
    }
    let ordered = records.enumerated().sorted {
        ($0.element.display ?? $0.element.citation.index) < ($1.element.display ?? $1.element.citation.index)
    }.map { $0.element }
    var citations: [Citation] = []
    var numberByKey: [String: Int] = [:]
    var byNumber: [Int: Citation] = [:]
    var taskIndex: [Int: [Int: Int]] = [:]
    var legacyCandidates: [Int: Set<Int>] = [:]
    for record in ordered {
        let display = record.display ?? record.citation.index
        var citation = record.citation
        citation.index = display
        citations.append(citation)
        numberByKey[record.key] = display
        byNumber[display] = citation
        for (taskId, original) in record.aliases {
            if let taskId {
                taskIndex[taskId, default: [:]][original] = display
            }
            legacyCandidates[original, default: []].insert(display)
        }
    }
    var legacyIndex: [Int: Int] = [:]
    for (original, displays) in legacyCandidates where displays.count == 1 {
        legacyIndex[original] = displays.first
    }
    return CitationAnswerScope(
        citations: citations,
        numberByKey: numberByKey,
        byNumber: byNumber,
        taskIndex: taskIndex,
        legacyIndex: legacyIndex,
        web: citations.filter { $0.kind != "kb" },
        kb: citations.filter { $0.kind == "kb" }
    )
}

func buildAnswerCitations(direct: [Citation]) -> CitationAnswerScope {
    buildAnswerCitations(taskReports: [], direct: direct)
}

func mergeDirectCitations(_ current: [Citation], _ incoming: [Citation]) -> [Citation] {
    if incoming.isEmpty { return current }
    var byIndex: [Int: Citation] = [:]
    for citation in current { byIndex[citation.index] = citation }
    for citation in incoming {
        if let existing = byIndex[citation.index] {
            byIndex[citation.index] = mergeCitationFields(existing, citation)
        } else {
            byIndex[citation.index] = citation
        }
    }
    return byIndex.values.sorted { $0.index < $1.index }
}

func fallbackEntryCitations(_ entry: AssistantEntry) -> [Citation] {
    var merged = entry.citations
    for tool in entry.tools where !tool.citations.isEmpty {
        merged = mergeDirectCitations(merged, tool.citations)
    }
    return merged
}

func answerScopeForEntry(_ entry: AssistantEntry) -> CitationAnswerScope {
    buildAnswerCitations(taskReports: entry.taskReports, direct: entry.citations)
}

func answerScopeForWorkerSummary(_ entry: AssistantEntry, summary: WorkerSummaryCard) -> CitationAnswerScope {
    if !summary.citations.isEmpty { return buildAnswerCitations(direct: summary.citations) }
    return buildAnswerCitations(direct: fallbackEntryCitations(entry))
}

enum CitationSheetRequest: Equatable, Identifiable {
    case single(answerId: String, number: Int, scope: CitationAnswerScope)
    case all(answerId: String, kind: String, scope: CitationAnswerScope)

    var id: String {
        switch self {
        case .single(let answerId, let number, _): return "single:\(answerId):\(number)"
        case .all(let answerId, let kind, _): return "all:\(answerId):\(kind)"
        }
    }
    var answerId: String {
        switch self {
        case .single(let answerId, _, _), .all(let answerId, _, _): return answerId
        }
    }
    var scope: CitationAnswerScope {
        switch self {
        case .single(_, _, let scope), .all(_, _, let scope): return scope
        }
    }
}

struct CitationSheetItem: Identifiable {
    let id = UUID()
    let request: CitationSheetRequest
}

func snippetNSRange(_ text: String, _ snippet: String?) -> NSRange? {
    let raw = (snippet ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    guard !raw.isEmpty, !text.isEmpty else { return nil }
    let segments = raw.components(separatedBy: CharacterSet(charactersIn: "…\u{2026}"))
        .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
        .filter { $0.count >= 6 }
    let ns = text as NSString
    for segment in segments {
        let candidates = [segment, String(segment.prefix(80)), String(segment.prefix(40))]
        for candidate in candidates where candidate.count >= 6 {
            let words = candidate.split(whereSeparator: { $0.isWhitespace }).map { NSRegularExpression.escapedPattern(for: String($0)) }
            guard !words.isEmpty else { continue }
            let pattern = words.joined(separator: "\\s+")
            if let regex = try? NSRegularExpression(pattern: pattern) {
                if let match = regex.firstMatch(in: text, range: NSRange(location: 0, length: ns.length)) {
                    return match.range
                }
            }
        }
    }
    return nil
}

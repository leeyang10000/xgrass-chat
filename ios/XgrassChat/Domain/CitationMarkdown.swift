import Foundation

struct CitationMarkdownProjection: Equatable {
    var markdown: String
    var visibleNumbers: [Int] = []
    var itemNumbers: [Int: [Int]] = [:]
}

private func isAsciiDigit(_ ch: Character) -> Bool {
    let scalars = ch.unicodeScalars
    guard scalars.count == 1, let value = scalars.first?.value else { return false }
    return value >= 48 && value <= 57
}

private func parsePositiveList(_ raw: String) -> [Int]? {
    let value = raw.trimmingCharacters(in: .whitespacesAndNewlines)
    if value.isEmpty { return nil }
    let parts = value.split(separator: ",", omittingEmptySubsequences: false).map {
        String($0).trimmingCharacters(in: .whitespacesAndNewlines)
    }
    if parts.isEmpty { return nil }
    var out: [Int] = []
    for part in parts {
        guard !part.isEmpty, part.allSatisfy(isAsciiDigit),
              let number = Int(part), number > 0 else { return nil }
        if !out.contains(number) { out.append(number) }
    }
    return out.isEmpty ? nil : out
}

func resolveCiteBody(_ body: String, scope: CitationAnswerScope?, identity: Bool = false) -> [Int] {
    let raw = body.trimmingCharacters(in: .whitespacesAndNewlines)
    if raw.isEmpty { return [] }
    var out: [Int] = []
    func add(_ display: Int?) {
        if let display, display > 0, !out.contains(display) { out.append(display) }
    }
    if raw.contains(";") || raw.contains(":") {
        for part in raw.split(separator: ";", omittingEmptySubsequences: false) {
            let group = String(part).trimmingCharacters(in: .whitespacesAndNewlines)
            guard let colon = group.firstIndex(of: ":") else { return [] }
            let head = String(group[..<colon])
            guard head.lowercased().hasPrefix("t") else { return [] }
            let taskIdText = String(head.dropFirst())
            guard taskIdText.allSatisfy(isAsciiDigit), let taskId = Int(taskIdText), taskId > 0 else { return [] }
            let rest = String(group[group.index(after: colon)...])
            guard let indices = parsePositiveList(rest) else { return [] }
            for index in indices { add(identity ? index : scope?.resolveTask(taskId, index)) }
        }
    } else {
        guard let indices = parsePositiveList(raw) else { return [] }
        for index in indices { add(identity ? index : scope?.resolveLegacy(index)) }
    }
    return out
}

private func isAsciiWord(_ ch: Character) -> Bool {
    if ch == "_" { return true }
    let value = ch.unicodeScalars.first?.value ?? 0
    return value < 128 && (ch.isLetter || ch.isNumber)
}

private func hasCitePrefix(_ chars: [Character], at index: Int) -> Bool {
    let n = chars.count
    var i = index
    guard i < n, chars[i] == "(" else { return false }
    i += 1
    while i < n && chars[i].isWhitespace { i += 1 }
    let end = min(n, i + 5)
    guard end - i == 5 else { return false }
    return String(chars[i..<end]).lowercased() == "cite:"
}

private func scanCitationLine(
    _ line: String,
    scope: CitationAnswerScope?,
    identity: Bool = false,
    defined: Set<String> = []
) -> (String, [Int]) {
    let chars = Array(line)
    let n = chars.count
    var out = ""
    var numbers: [Int] = []
    func add(_ values: [Int]) {
        for value in values where !numbers.contains(value) { numbers.append(value) }
    }
    var i = 0
    while i < n {
        let ch = chars[i]
        if ch == "`" {
            var run = 0
            while i + run < n && chars[i + run] == "`" { run += 1 }
            let marker = String(repeating: "`", count: run)
            let rest = String(chars[(i + run)...])
            if let range = rest.range(of: marker) {
                let offset = rest.distance(from: rest.startIndex, to: range.lowerBound)
                let end = i + run + offset + run
                out += String(chars[i..<min(end, n)])
                i = end
            } else {
                out += String(chars[i..<n])
                break
            }
            continue
        }
        if ch == "$" {
            let double = i + 1 < n && chars[i + 1] == "$"
            let marker = double ? "$$" : "$"
            let start = i + marker.count
            let rest = String(chars[min(start, n)..<n])
            if let range = rest.range(of: marker) {
                let offset = rest.distance(from: rest.startIndex, to: range.lowerBound)
                let end = start + offset + marker.count
                out += String(chars[i..<min(end, n)])
                i = end
                continue
            }
        }
        if ch == "\\", i + 1 < n {
            out += String(chars[i..<(i + 2)])
            i += 2
            continue
        }
        guard ch == "[", let close = chars[(i + 1)...].firstIndex(of: "]") else {
            out.append(ch)
            i += 1
            continue
        }
        let inner = String(chars[(i + 1)..<close])
        if inner.contains("[") || inner.contains("\n") {
            out.append(ch)
            i += 1
            continue
        }
        if close + 1 < n && chars[close + 1] == "[",
           let refClose = chars[(close + 2)...].firstIndex(of: "]") {
            let refInner = String(chars[(close + 2)..<refClose]).trimmingCharacters(in: .whitespaces)
            if defined.contains(refInner.uppercased()) {
                out += String(chars[i...refClose])
                i = refClose + 1
                continue
            }
        }
        if !(close + 1 < n && (chars[close + 1] == "(" || chars[close + 1] == "[")),
           defined.contains(inner.trimmingCharacters(in: .whitespaces).uppercased()) {
            out += String(chars[i...close])
            i = close + 1
            continue
        }
        if close + 1 < n && chars[close + 1] == "(" {
            if hasCitePrefix(chars, at: close + 1) {
                guard let parenClose = chars[(close + 2)...].firstIndex(of: ")") else {
                    if !inner.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { out += inner }
                    break
                }
                let dest = String(chars[(close + 2)..<parenClose]).trimmingCharacters(in: .whitespacesAndNewlines)
                let body = String(dest.dropFirst(5)).trimmingCharacters(in: .whitespacesAndNewlines)
                add(resolveCiteBody(body, scope: scope, identity: identity))
                if !inner.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { out += inner }
                i = parenClose + 1
                continue
            }
            guard let parenClose = chars[(close + 2)...].firstIndex(of: ")") else {
                out.append(ch)
                i += 1
                continue
            }
            out += String(chars[i...parenClose])
            i = parenClose + 1
            continue
        }
        if let bare = parsePositiveList(inner) {
            let before: Character? = i > 0 ? chars[i - 1] : nil
            let after: Character? = close + 1 < n ? chars[close + 1] : nil
            if !(before.map(isAsciiWord) ?? false) && after != "(" {
                let resolved = resolveCiteBody(inner, scope: scope, identity: identity)
                if !resolved.isEmpty {
                    add(resolved)
                    i = close + 1
                    continue
                }
            }
            out += String(chars[i...close])
            i = close + 1
            continue
        }
        if close + 1 < n && chars[close + 1] == "[",
           let refClose = chars[(close + 2)...].firstIndex(of: "]") {
            let refInner = String(chars[(close + 2)..<refClose])
            if parsePositiveList(refInner) != nil {
                let resolved = resolveCiteBody(refInner, scope: scope, identity: identity)
                if !resolved.isEmpty {
                    add(resolved)
                    out += inner
                    i = refClose + 1
                    continue
                }
                out += String(chars[i...refClose])
                i = refClose + 1
                continue
            }
        }
        out.append(ch)
        i += 1
    }
    return (out, numbers)
}

private func leadingColumns(_ chars: [Character]) -> Int {
    var cols = 0
    for ch in chars {
        if ch == " " { cols += 1 }
        else if ch == "\t" { cols += 4 }
        else { break }
    }
    return cols
}

private struct SwiftListItemMarker {
    let indent: Int
    let contentStart: Int
    let contentIndent: Int
    let content: String
}

private func parseListMarker(_ chars: [Character]) -> SwiftListItemMarker? {
    let n = chars.count
    var i = 0
    var cols = 0
    while i < n && (chars[i] == " " || chars[i] == "\t") {
        cols += chars[i] == "\t" ? 4 : 1
        i += 1
    }
    let markerStart = i
    guard i < n else { return nil }
    if chars[i] == "-" || chars[i] == "+" || chars[i] == "*" {
        i += 1
    } else if isAsciiDigit(chars[i]) {
        var digits = 0
        while i < n && isAsciiDigit(chars[i]) && digits < 9 {
            i += 1
            digits += 1
        }
        guard i < n, chars[i] == "." || chars[i] == ")" else { return nil }
        i += 1
    } else {
        return nil
    }
    guard i < n, chars[i] == " " || chars[i] == "\t" else { return nil }
    let markerLength = i - markerStart
    var spaces = 0
    while i < n && (chars[i] == " " || chars[i] == "\t") {
        spaces += chars[i] == "\t" ? 4 : 1
        i += 1
    }
    let content = String(chars[i..<n])
    return SwiftListItemMarker(
        indent: cols,
        contentStart: i,
        contentIndent: cols + markerLength + min(spaces, 4),
        content: content
    )
}

private func referenceDefinitionLabel(_ line: String) -> String? {
    let chars = Array(line)
    let candidate: String
    if let marker = parseListMarker(chars) {
        candidate = marker.content.trimmingCharacters(in: .whitespaces)
    } else {
        candidate = line.trimmingCharacters(in: .whitespaces)
    }
    guard candidate.hasPrefix("["), let close = candidate.firstIndex(of: "]") else { return nil }
    let after = candidate.index(after: close)
    guard after < candidate.endIndex, candidate[after] == ":" else { return nil }
    let labelStart = candidate.index(after: candidate.startIndex)
    let label = String(candidate[labelStart..<close]).trimmingCharacters(in: .whitespaces)
    let rest = String(candidate[candidate.index(after: after)...]).trimmingCharacters(in: .whitespaces)
    guard !label.isEmpty, !rest.isEmpty, !label.contains("[") else { return nil }
    return label.uppercased()
}

private func definedReferences(in lines: [String]) -> Set<String> {
    var result = Set<String>()
    var fence: String? = nil
    for line in lines {
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        let marker: String? = trimmed.hasPrefix("```") ? "```" : (trimmed.hasPrefix("~~~") ? "~~~" : nil)
        if fence != nil {
            if marker == fence { fence = nil }
            continue
        }
        if marker != nil {
            fence = marker
            continue
        }
        if let label = referenceDefinitionLabel(line) { result.insert(label) }
    }
    return result
}

private func isThematic(_ line: String) -> Bool {
    let chars = Array(line.trimmingCharacters(in: .whitespaces))
    guard let marker = chars.first, marker == "-" || marker == "*" || marker == "_" else { return false }
    let nonSpace = chars.filter { $0 != " " && $0 != "\t" }
    return nonSpace.count >= 3 && nonSpace.allSatisfy { $0 == marker }
}

private func startsNonParagraphBlock(_ trimmed: String) -> Bool {
    let chars = Array(trimmed)
    if chars.first == "#" {
        var count = 0
        while count < chars.count && chars[count] == "#" { count += 1 }
        if (1...6).contains(count), count < chars.count, chars[count] == " " { return true }
    }
    if trimmed.hasPrefix(">") || trimmed.hasPrefix("|") || trimmed.hasPrefix("```") || trimmed.hasPrefix("~~~") { return true }
    return isThematic(trimmed)
}

private final class SwiftCitationItemFrame {
    let id: Int
    let indent: Int
    let contentIndent: Int
    var numbers = Set<Int>()
    var lastDirectLine: Int? = nil
    var hasBody = false
    init(id: Int, indent: Int, contentIndent: Int) {
        self.id = id
        self.indent = indent
        self.contentIndent = contentIndent
    }
}

func projectCitationMarkdown(_ text: String, scope: CitationAnswerScope) -> CitationMarkdownProjection {
    if text.isEmpty { return CitationMarkdownProjection(markdown: text) }
    var lines = text.components(separatedBy: "\n")
    let defined = definedReferences(in: lines)
    var stack: [SwiftCitationItemFrame] = []
    var frames: [SwiftCitationItemFrame] = []
    var nextId = 0
    var lastWasBlank = false
    var fence: String? = nil
    for index in lines.indices {
        let original = lines[index]
        let fenceTrimmed = original.trimmingCharacters(in: .whitespaces)
        let fenceMarker: String? = fenceTrimmed.hasPrefix("```") ? "```" : (fenceTrimmed.hasPrefix("~~~") ? "~~~" : nil)
        if fence != nil {
            if fenceMarker == fence { fence = nil }
            continue
        }
        if let fenceMarker {
            fence = fenceMarker
            continue
        }
        if original.trimmingCharacters(in: .whitespaces).isEmpty {
            lastWasBlank = true
            continue
        }
        let trimmed = original.trimmingCharacters(in: .whitespaces)
        if referenceDefinitionLabel(original) != nil {
            stack.removeAll()
            lastWasBlank = false
            continue
        }
        let chars = Array(original)
        if !isThematic(original), let marker = parseListMarker(chars) {
            while let last = stack.last, marker.indent <= last.indent { stack.removeLast() }
            let (clean, nums) = scanCitationLine(marker.content, scope: scope, defined: defined)
            let frame = SwiftCitationItemFrame(id: nextId, indent: marker.indent, contentIndent: marker.contentIndent)
            nextId += 1
            frame.numbers.formUnion(nums)
            lines[index] = String(chars[0..<marker.contentStart]) + clean
            if !clean.trimmingCharacters(in: .whitespaces).isEmpty {
                frame.hasBody = true
                frame.lastDirectLine = index
            }
            stack.append(frame)
            frames.append(frame)
            lastWasBlank = false
            continue
        }
        let indent = leadingColumns(chars)
        var frame: SwiftCitationItemFrame? = nil
        if let top = stack.last {
            if indent >= top.contentIndent {
                frame = top
            } else if !lastWasBlank && !startsNonParagraphBlock(trimmed) && top.lastDirectLine != nil {
                frame = top
            } else {
                stack.removeAll()
            }
        }
        if let frame, !startsNonParagraphBlock(trimmed) {
            let (clean, nums) = scanCitationLine(original, scope: scope, defined: defined)
            frame.numbers.formUnion(nums)
            lines[index] = clean
            if !clean.trimmingCharacters(in: .whitespaces).isEmpty {
                frame.hasBody = true
                frame.lastDirectLine = index
            }
        } else {
            let (clean, _) = scanCitationLine(original, scope: scope, defined: defined)
            lines[index] = clean
        }
        lastWasBlank = false
    }
    var visible = Set<Int>()
    var itemNumbers: [Int: [Int]] = [:]
    for frame in frames {
        guard !frame.numbers.isEmpty, frame.hasBody, let lineIndex = frame.lastDirectLine else { continue }
        let sorted = frame.numbers.sorted()
        itemNumbers[lineIndex] = sorted
        visible.formUnion(sorted)
        let badges = sorted.map { "[\($0)](xgrass-cite:\($0))" }.joined(separator: " ")
        lines[lineIndex] = lines[lineIndex].trimmingCharacters(in: .whitespaces) + " " + badges
    }
    return CitationMarkdownProjection(
        markdown: lines.joined(separator: "\n"),
        visibleNumbers: visible.sorted(),
        itemNumbers: itemNumbers
    )
}

func stripCitationsForCopy(_ text: String) -> String {
    if text.isEmpty { return text }
    let lines = text.components(separatedBy: "\n")
    let defined = definedReferences(in: lines)
    var fence: String? = nil
    var out: [String] = []
    for line in lines {
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        let marker: String? = trimmed.hasPrefix("```") ? "```" : (trimmed.hasPrefix("~~~") ? "~~~" : nil)
        if fence != nil {
            out.append(line)
            if marker == fence { fence = nil }
            continue
        }
        if let marker {
            fence = marker
            out.append(line)
            continue
        }
        if referenceDefinitionLabel(line) != nil {
            out.append(line)
            continue
        }
        out.append(scanCitationLine(line, scope: nil, identity: true, defined: defined).0)
    }
    return out.joined(separator: "\n")
}

func visibleCitationNumbers(_ text: String, scope: CitationAnswerScope) -> [Int] {
    projectCitationMarkdown(text, scope: scope).visibleNumbers
}

/// Inner padding and gap so adjacent badges ("1" "3") cannot be read as "13".
/// Matches desktop `.badge` coarse-pointer padding (`0.45em`) and `gap: 4px`.
enum CitationBadgeLayout {
    static let pad = "\u{2002}"
    static let gap = "\u{2002}"

    static func paddedLabel(_ raw: String) -> String {
        let number = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if number.isEmpty { return raw }
        return "\(pad)\(number)\(pad)"
    }

    static func isInterBadgeGap(_ raw: String) -> Bool {
        raw == " " || raw == "\u{00A0}" || raw == pad || raw == gap
    }
}

func layoutCitationBadges(_ text: AttributedString) -> AttributedString {
    var output = AttributedString()
    let runs = Array(text.runs)
    var previousCite = false
    for (index, run) in runs.enumerated() {
        let isCite = run.link?.scheme == "xgrass-cite"
        if isCite {
            if previousCite {
                output += AttributedString(CitationBadgeLayout.gap)
            }
            let raw = String(text[run.range].characters)
            var badge = AttributedString(CitationBadgeLayout.paddedLabel(raw))
            badge.link = run.link
            output += badge
            previousCite = true
            continue
        }
        let raw = String(text[run.range].characters)
        if previousCite && CitationBadgeLayout.isInterBadgeGap(raw) {
            let nextCite = index + 1 < runs.count && runs[index + 1].link?.scheme == "xgrass-cite"
            if nextCite { continue }
        }
        previousCite = false
        output += AttributedString(text[run.range])
    }
    return output
}

import Foundation

/// Built-in slash command that always takes priority over same-named skills.
struct BuiltinSlashCommand: Equatable, Sendable {
    let name: String
    let descriptionZh: String
    let descriptionEn: String
}

struct ModeCommand: Equatable, Sendable {
    let active: Bool
    let text: String
}

struct CompactCommand: Equatable, Sendable {
    let usage: Bool
}

struct ComposerSkill: Equatable, Sendable, Identifiable {
    var id: String { name }
    let name: String
    let description: String
    let disableModelInvocation: Bool
}

struct MentionQuery: Equatable, Sendable {
    /// UTF-16 offset of the leading `@`.
    let start: Int
    /// UTF-16 caret position (exclusive).
    let end: Int
    let query: String
}

struct StrippedMention: Equatable, Sendable {
    let text: String
    let caret: Int
}

/// Pure composer helpers mirrored from desktop `skills.ts`, `mentions.ts`,
/// `quotes.ts` and `composerDraft.ts`. The mobile composer menus, gestures and
/// draft keys all go through these so iOS and Android behave identically.
enum ComposerCommands {
    static let builtinSlashCommands: [BuiltinSlashCommand] = [
        BuiltinSlashCommand(name: "plan",
                            descriptionZh: "进入 Plan 模式；可继续输入描述作为计划提示",
                            descriptionEn: "Enter Plan mode; add text to send it as the plan prompt"),
        BuiltinSlashCommand(name: "agent",
                            descriptionZh: "退出 Plan 模式，回到 Agent",
                            descriptionEn: "Leave Plan mode and return to Agent"),
        BuiltinSlashCommand(name: "compact",
                            descriptionZh: "立即压缩较早上下文释放模型空间（不能带参数）",
                            descriptionEn: "Compact older context now to free space (takes no arguments)"),
    ]

    private static func units(_ value: String) -> [unichar] {
        Array(value.utf16)
    }

    private static func isSpace(_ unit: unichar) -> Bool {
        guard let scalar = UnicodeScalar(Int(unit)) else { return false }
        return CharacterSet.whitespacesAndNewlines.contains(scalar)
    }

    private static func string(_ units: [unichar]) -> String {
        String(decoding: units, as: UTF16.self)
    }

    /// First-token query while the composer should show its `/` menu.
    static func slashQuery(_ draft: String) -> String? {
        guard draft.hasPrefix("/") else { return nil }
        let tail = String(draft.dropFirst())
        let token = tail.prefix { !$0.isWhitespace }
        if token.contains("/") { return nil }
        return String(token)
    }

    /// Strip a leading `/command` token and its following whitespace.
    static func stripSlashToken(_ draft: String) -> String {
        guard draft.hasPrefix("/") else { return draft }
        let chars = Array(draft)
        var index = 1
        while index < chars.count && !chars[index].isWhitespace { index += 1 }
        while index < chars.count && chars[index].isWhitespace { index += 1 }
        return String(chars[index...])
    }

    static func filterBuiltinCommands(_ query: String) -> [BuiltinSlashCommand] {
        let needle = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if needle.isEmpty { return builtinSlashCommands }
        return builtinSlashCommands.filter { $0.name.hasPrefix(needle) }
    }

    /// Skills shown in the `/` menu when `enableSkills` is on (TaskPreview).
    static func filterSkills(_ skills: [ComposerSkill], query: String) -> [ComposerSkill] {
        let needle = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let usable = skills.filter { !$0.disableModelInvocation }
        if needle.isEmpty { return usable }
        return usable.filter { $0.name.lowercased().hasPrefix(needle) }
    }

    static func parseModeCommand(_ draft: String) -> ModeCommand? {
        let trimmed = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.hasPrefix("/") else { return nil }
        let chars = Array(trimmed)
        var headEnd = 0
        while headEnd < chars.count && !chars[headEnd].isWhitespace { headEnd += 1 }
        let head = String(chars[0..<headEnd])
        let name = String(head.dropFirst()).lowercased()
        let rest = String(chars[headEnd...]).trimmingCharacters(in: .whitespacesAndNewlines)
        if name == "agent" { return rest.isEmpty ? ModeCommand(active: false, text: "") : nil }
        guard name == "plan" else { return nil }
        if rest.isEmpty { return ModeCommand(active: true, text: "") }
        if rest.lowercased() == "off" { return ModeCommand(active: false, text: "") }
        return ModeCommand(active: true, text: rest)
    }

    static func parseCompactCommand(_ draft: String) -> CompactCommand? {
        let trimmed = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.hasPrefix("/") else { return nil }
        let chars = Array(trimmed)
        var headEnd = 0
        while headEnd < chars.count && !chars[headEnd].isWhitespace { headEnd += 1 }
        let head = String(chars[0..<headEnd])
        guard head.dropFirst().lowercased() == "compact" else { return nil }
        let rest = String(chars[headEnd...]).trimmingCharacters(in: .whitespacesAndNewlines)
        return CompactCommand(usage: !rest.isEmpty)
    }

    static func isComposerCommand(_ draft: String) -> Bool {
        parseModeCommand(draft) != nil || parseCompactCommand(draft) != nil
    }

    /// The `@` token currently being typed at the UTF-16 `caret`, if any.
    static func mentionQuery(_ draft: String, caret: Int) -> MentionQuery? {
        let units = units(draft)
        guard caret > 0, caret <= units.count else { return nil }
        var start = caret
        while start > 0 && !isSpace(units[start - 1]) { start -= 1 }
        guard start < units.count, units[start] == 0x40 /* @ */ else { return nil }
        if start > 0 && !isSpace(units[start - 1]) { return nil }
        var end = caret
        while end < units.count && !isSpace(units[end]) { end += 1 }
        let query = string(Array(units[(start + 1)..<caret]))
        return MentionQuery(start: start, end: end, query: query)
    }

    /// Remove the active `@query` fragment before the pick becomes a chip.
    static func stripMentionQuery(_ draft: String, range: MentionQuery) -> StrippedMention {
        let units = units(draft)
        let safeStart = max(0, min(range.start, units.count))
        let safeEnd = max(safeStart, min(range.end, units.count))
        let before = Array(units[0..<safeStart])
        let after = Array(units[safeEnd...])
        var textUnits = before + after
        var caret = safeStart
        let trailingSpace = before.last.map(isSpace) ?? false
        let leadingSpace = after.first.map(isSpace) ?? false
        if trailingSpace && leadingSpace {
            textUnits = Array(before.dropLast()) + after
            caret = max(0, safeStart - 1)
        } else if before.isEmpty {
            var dropCount = 0
            while dropCount < after.count && isSpace(after[dropCount]) { dropCount += 1 }
            textUnits = Array(after.dropFirst(dropCount))
            caret = 0
        } else if after.isEmpty {
            var end = before.count
            while end > 0 && isSpace(before[end - 1]) { end -= 1 }
            textUnits = Array(before[0..<end])
            caret = end
        }
        return StrippedMention(text: string(textUnits), caret: caret)
    }

    /// One `> ` prefix per line, mirroring desktop `formatQuoteText`.
    static func formatQuoteText(_ text: String) -> String {
        text.replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\r", with: "\n")
            .split(separator: "\n", omittingEmptySubsequences: false)
            .map { "> \($0)" }
            .joined(separator: "\n")
    }

    /// Prepend quote blocks to a draft body for the existing `text` wire field.
    static func formatBodyWithQuotes(_ quotes: [String], body: String) -> String {
        let blocks = quotes.filter { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
            .map(formatQuoteText)
        if blocks.isEmpty { return body }
        let prefix = blocks.joined(separator: "\n\n")
        let trimmed = body.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? prefix : "\(prefix)\n\n\(trimmed)"
    }

    static func chatComposerDraftKey(nodeId: String) -> String { "chat:\(nodeId)" }
    static func taskComposerDraftKey(nodeId: String, taskId: Int) -> String { "task:\(nodeId):\(taskId)" }

    static func encodeDraft(_ snapshot: ComposerDraftSnapshot) -> String {
        if snapshot.isEmpty { return "" }
        guard let data = try? JSONEncoder().encode(snapshot),
              let raw = String(data: data, encoding: .utf8) else { return snapshot.text }
        return raw
    }

    static func decodeDraft(_ raw: String) -> ComposerDraftSnapshot {
        if raw.isEmpty { return ComposerDraftSnapshot() }
        if let data = raw.data(using: .utf8),
           let snapshot = try? JSONDecoder().decode(ComposerDraftSnapshot.self, from: data) {
            return snapshot
        }
        return ComposerDraftSnapshot(text: raw)
    }
}

/// Persisted composer draft snapshot (text, mentions, quotes).
struct ComposerDraftSnapshot: Codable, Equatable, Sendable {
    var text: String = ""
    var mentions: [WorkspaceEntry] = []
    var quotes: [String] = []
    var isEmpty: Bool { text.isEmpty && mentions.isEmpty && quotes.isEmpty }
}

import SwiftUI
import UIKit

struct MarkdownListItem: Equatable {
    let ordered: Bool
    let number: Int
    let text: String
    let depth: Int
}

enum MarkdownBlock: Equatable {
    case heading(Int, String)
    case paragraph(String)
    case code(lang: String, text: String)
    case listItem(ordered: Bool, number: Int, text: String)
    case listBlock([MarkdownListItem])
    case quote(String)
    case table([[String]])
}

enum MarkdownBlocks {
    private struct ListMarker {
        let ordered: Bool
        let number: Int
        let text: String
    }

    private static let cacheLock = NSLock()
    private static var cache: [String: [MarkdownBlock]] = [:]
    private static var insertionOrder: [String] = []
    private static var cachedBytes = 0
    private static let maxCachedBytes = 512 * 1024

    static func clearCache() {
        cacheLock.lock()
        cache.removeAll(keepingCapacity: false)
        insertionOrder.removeAll(keepingCapacity: false)
        cachedBytes = 0
        cacheLock.unlock()
    }

    static var cachedEntryCount: Int {
        cacheLock.lock()
        defer { cacheLock.unlock() }
        return cache.count
    }

    /// Unstyled block parse. Settled replies are cached by exact source;
    /// streaming intermediates (`cacheable: false`) never occupy the LRU.
    static func parse(_ source: String, cacheable: Bool = true) -> [MarkdownBlock] {
        if cacheable {
            cacheLock.lock()
            if let cached = cache[source] {
                cacheLock.unlock()
                return cached
            }
            cacheLock.unlock()
        }
        let parsed = parseUncached(source)
        if cacheable {
            store(source, parsed)
        }
        return parsed
    }

    private static func store(_ source: String, _ parsed: [MarkdownBlock]) {
        let estimate = source.utf8.count + 64
        cacheLock.lock()
        if cache[source] == nil {
            cache[source] = parsed
            insertionOrder.append(source)
            cachedBytes += estimate
            var index = 0
            while cachedBytes > maxCachedBytes, index < insertionOrder.count {
                let key = insertionOrder[index]
                index += 1
                if let removed = cache.removeValue(forKey: key) {
                    _ = removed
                    cachedBytes -= key.utf8.count + 64
                }
            }
            if index > 0 {
                insertionOrder.removeFirst(index)
            }
        }
        cacheLock.unlock()
    }

    private static func parseUncached(_ source: String) -> [MarkdownBlock] {
        var blocks: [MarkdownBlock] = []
        let lines = source.components(separatedBy: "\n")
        var i = 0
        var paragraph: [String] = []
        func flushParagraph() {
            let text = paragraph.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
            if !text.isEmpty { blocks.append(.paragraph(text)) }
            paragraph.removeAll()
        }
        while i < lines.count {
            let line = lines[i]
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix("```") || trimmed.hasPrefix("~~~") {
                // Keep the original fence behavior for triple backticks.
                if trimmed.hasPrefix("```") {
                    flushParagraph()
                    let lang = String(trimmed.dropFirst(3)).trimmingCharacters(in: .whitespaces)
                    var code: [String] = []
                    i += 1
                    while i < lines.count, !lines[i].trimmingCharacters(in: .whitespaces).hasPrefix("```") {
                        code.append(lines[i]); i += 1
                    }
                    if i < lines.count { i += 1 }
                    blocks.append(.code(lang: lang, text: code.joined(separator: "\n")))
                    continue
                }
            }
            if trimmed.isEmpty { flushParagraph(); i += 1; continue }
            if let heading = headingLevel(trimmed) {
                flushParagraph()
                let text = String(trimmed.dropFirst(heading + 1)).trimmingCharacters(in: .whitespaces)
                blocks.append(.heading(heading, text)); i += 1; continue
            }
            if trimmed.hasPrefix(">") {
                flushParagraph()
                var quote: [String] = []
                while i < lines.count {
                    let current = lines[i].trimmingCharacters(in: .whitespaces)
                    guard current.hasPrefix(">") else { break }
                    quote.append(String(current.dropFirst()).trimmingCharacters(in: .whitespaces)); i += 1
                }
                blocks.append(.quote(quote.joined(separator: "\n"))); continue
            }
            if trimmed.contains("|"), i + 1 < lines.count, isTableSeparator(lines[i + 1]) {
                flushParagraph()
                let header = splitRow(trimmed)
                var rows: [[String]] = [header]
                i += 2
                while i < lines.count {
                    let current = lines[i].trimmingCharacters(in: .whitespaces)
                    guard current.contains("|"), !current.isEmpty else { break }
                    rows.append(splitRow(current)); i += 1
                }
                blocks.append(.table(rows)); continue
            }
            if listMarker(trimmed) != nil {
                flushParagraph()
                let parsed = parseList(lines, &i)
                if !parsed.isEmpty { blocks.append(.listBlock(parsed)) }
                continue
            }
            paragraph.append(line); i += 1
        }
        flushParagraph()
        return blocks
    }

    private static func parseList(_ lines: [String], _ i: inout Int) -> [MarkdownListItem] {
        var items: [MarkdownListItem] = []
        var indentStack: [Int] = []
        var pendingBlank = false
        while i < lines.count {
            let raw = lines[i]
            let trimmed = raw.trimmingCharacters(in: .whitespaces)
            if trimmed.isEmpty {
                var j = i + 1
                while j < lines.count && lines[j].trimmingCharacters(in: .whitespaces).isEmpty { j += 1 }
                guard j < lines.count else { break }
                let nextRaw = lines[j]
                let nextTrimmed = nextRaw.trimmingCharacters(in: .whitespaces)
                let nextLead = leadingSpaces(nextRaw)
                if listMarker(nextTrimmed) != nil || nextLead >= 2 {
                    pendingBlank = true
                    i = j
                    continue
                }
                break
            }
            if trimmed.hasPrefix("```") || trimmed.hasPrefix("~~~") || headingLevel(trimmed) != nil ||
                trimmed.hasPrefix(">") || trimmed.hasPrefix("|") || isTableSeparator(trimmed) {
                break
            }
            let lead = leadingSpaces(raw)
            if let marker = listMarker(trimmed) {
                while let last = indentStack.last, last >= lead { indentStack.removeLast() }
                let depth = indentStack.count
                indentStack.append(lead)
                items.append(MarkdownListItem(ordered: marker.ordered, number: marker.number, text: marker.text, depth: depth))
                pendingBlank = false
                i += 1
                continue
            }
            if let last = items.indices.last, lead >= 2 || !pendingBlank {
                let separator = pendingBlank ? "\n\n" : "\n"
                let previous = items[last]
                items[last] = MarkdownListItem(ordered: previous.ordered, number: previous.number,
                                               text: previous.text + separator + trimmed, depth: previous.depth)
                pendingBlank = false
                i += 1
                continue
            }
            break
        }
        return items
    }

    private static func leadingSpaces(_ line: String) -> Int {
        var count = 0
        for ch in line {
            if ch == " " { count += 1 }
            else if ch == "\t" { count += 4 }
            else { break }
        }
        return count
    }

    private static func headingLevel(_ line: String) -> Int? {
        var count = 0
        for ch in line { if ch == "#" { count += 1 } else { break } }
        guard (1...6).contains(count), line.dropFirst(count).hasPrefix(" ") else { return nil }
        return count
    }

    private static func listMarker(_ line: String) -> ListMarker? {
        for marker in ["- ", "* ", "+ "] where line.hasPrefix(marker) {
            return ListMarker(ordered: false, number: 0, text: String(line.dropFirst(marker.count)))
        }
        var digits = ""
        for ch in line {
            if ch.isNumber { digits.append(ch) } else { break }
        }
        if !digits.isEmpty {
            let rest = line.dropFirst(digits.count)
            if rest.hasPrefix(". ") || rest.hasPrefix(") ") {
                return ListMarker(ordered: true, number: Int(digits) ?? 1, text: String(rest.dropFirst(2)))
            }
        }
        return nil
    }

    private static func splitRow(_ line: String) -> [String] {
        var value = line
        if value.hasPrefix("|") { value.removeFirst() }
        if value.hasSuffix("|") { value.removeLast() }
        return value.split(separator: "|", omittingEmptySubsequences: false)
            .map { $0.trimmingCharacters(in: .whitespaces) }
    }

    private static func isTableSeparator(_ line: String) -> Bool {
        let cells = splitRow(line.trimmingCharacters(in: .whitespaces))
        guard !cells.isEmpty else { return false }
        return cells.allSatisfy { cell in
            let trimmed = cell.trimmingCharacters(in: CharacterSet(charactersIn: ":"))
            return !trimmed.isEmpty && trimmed.allSatisfy { $0 == "-" }
        }
    }
}

func inlineMarkdown(_ text: String) -> AttributedString {
    let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    return (try? AttributedString(markdown: text, options: options)) ?? AttributedString(text)
}

/// LLM reply on a raised surface so it reads against the chat canvas.
struct AssistantMarkdownBubble: View {
    let text: String
    var defaultCollapseCode: Bool = true
    var cacheable: Bool = true
    var onPreviewFence: ((String, String) -> Void)? = nil
    var tasks: [TaskMentionRef] = []
    var onOpenTask: ((Int) -> Void)? = nil
    var citationScope: CitationAnswerScope? = nil
    var onOpenCitation: ((Int) -> Void)? = nil
    @Environment(\.xColors) private var c

    var body: some View {
        ChatMarkdownView(text: text, defaultCollapseCode: defaultCollapseCode, cacheable: cacheable,
                         onPreviewFence: onPreviewFence, tasks: tasks, onOpenTask: onOpenTask,
                         citationScope: citationScope, onOpenCitation: onOpenCitation)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(c.surfaceStrong)
            .clipShape(RoundedRectangle(cornerRadius: UiMetrics.userBubbleRadius, style: .continuous))
    }
}

/// Streaming Markdown renderer with collapsible fenced code blocks, tables,
/// quotes, headings, lists and inline formatting. Code blocks keep the full
/// fence text for copy/preview even while collapsed.
struct ChatMarkdownView: View {
    let text: String
    var defaultCollapseCode: Bool = true
    var compact: Bool = false
    var cacheable: Bool = true
    var onPreviewFence: ((String, String) -> Void)? = nil
    var tasks: [TaskMentionRef] = []
    var onOpenTask: ((Int) -> Void)? = nil
    var citationScope: CitationAnswerScope? = nil
    var onOpenCitation: ((Int) -> Void)? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xLocale) private var locale

    @Environment(\.selectingMessage) private var selecting

    private var bodySize: CGFloat { (compact ? 13 : UiMetrics.chatTextSize) * scale }
    private var bodyColor: Color { compact ? c.secondary : c.text }

    var body: some View {
        let projected = citationScope.map { projectCitationMarkdown(text, scope: $0).markdown } ?? text
        let blocks = MarkdownBlocks.parse(projected, cacheable: cacheable)
        VStack(alignment: .leading, spacing: compact ? 4 : 6) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                blockView(block)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .environment(\.openURL, OpenURLAction { url in
            if url.scheme == "xgrass-cite" {
                let raw = url.absoluteString.replacingOccurrences(of: "xgrass-cite:", with: "")
                    .trimmingCharacters(in: CharacterSet(charactersIn: "/"))
                if let number = Int(raw), number > 0 { onOpenCitation?(number) }
                return .handled
            }
            guard url.scheme == "xgrass-task" else { return .systemAction }
            let raw = url.host ?? url.path.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
            if let id = Int(raw) {
                onOpenTask?(id)
                return .handled
            }
            return .systemAction
        })
    }

    private func inlineText(_ text: String, baseSize: CGFloat? = nil) -> AttributedString {
        let size = baseSize ?? bodySize
        guard !tasks.isEmpty else { return styleInlineMarkdown(inlineMarkdown(text), baseSize: size) }
        let parts = TaskMentions.split(text, tasks: tasks)
        if !parts.contains(where: { if case .task = $0 { return true }; return false }) {
            return styleInlineMarkdown(inlineMarkdown(text), baseSize: size)
        }
        var result = AttributedString()
        for part in parts {
            switch part {
            case .text(let value):
                result += inlineMarkdown(value)
            case .task(let task):
                var chip = AttributedString(TaskMentions.label(task, locale: locale))
                chip.link = URL(string: "xgrass-task://\(task.taskId)")
                chip.foregroundColor = c.blue
                chip.backgroundColor = c.blueSoft
                chip.inlinePresentationIntent = .stronglyEmphasized
                result += chip
            }
        }
        return styleInlineMarkdown(result, baseSize: size)
    }

    private func styleInlineMarkdown(_ text: AttributedString, baseSize: CGFloat? = nil, citationBadgeSize: CGFloat? = nil) -> AttributedString {
        var styled = layoutCitationBadges(text)
        let codeSize = (compact ? 12 : 13) * scale
        let size = baseSize ?? bodySize
        let badgeSize = citationBadgeSize ?? max(10, size * 0.78)
        for run in styled.runs {
            if run.link?.scheme == "xgrass-cite" {
                styled[run.range].font = .system(size: badgeSize, weight: .semibold)
                styled[run.range].foregroundColor = c.secondary
                styled[run.range].backgroundColor = mix(c.surface, c.text, 0.16)
                styled[run.range].underlineStyle = nil
                continue
            }
            guard run.inlinePresentationIntent?.contains(.code) == true else { continue }
            styled[run.range].font = .system(size: codeSize, design: .monospaced)
            styled[run.range].backgroundColor = c.codeBg
        }
        return styled
    }

    @ViewBuilder
    private func blockView(_ block: MarkdownBlock) -> some View {
        switch block {
        case .heading(let level, let text):
            Text.message(inlineText(text), selecting: selecting)
                .font(.system(size: headingSize(level) * scale, weight: .semibold))
                .tracking(0)
                .foregroundStyle(bodyColor)
                .padding(.top, compact ? 0 : 2)
                .nativeSelectionOutsideMessages(selecting)
        case .paragraph(let text):
            Text.message(inlineText(text), selecting: selecting)
                .font(.system(size: bodySize, weight: .regular))
                .tracking(0)
                .foregroundStyle(bodyColor)
                .lineSpacing(compact ? 1 : UiMetrics.chatLineSpacing(for: bodySize))
                .nativeSelectionOutsideMessages(selecting)
        case .code(let lang, let text):
            CodeBlockView(lang: lang, code: text, defaultCollapsed: defaultCollapseCode, onPreview: onPreviewFence)
        case .listItem(let ordered, let number, let text):
            listRow(ordered: ordered, number: number, text: text, depth: 0)
        case .listBlock(let items):
            VStack(alignment: .leading, spacing: compact ? 2 : 4) {
                ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                    listRow(ordered: item.ordered, number: item.number, text: item.text, depth: item.depth)
                }
            }
        case .quote(let text):
            HStack(alignment: .top, spacing: compact ? 8 : 10) {
                Rectangle().fill(c.borderStrong).frame(width: 3)
                Text.message(inlineText(text), selecting: selecting)
                    .font(.system(size: bodySize, weight: .regular))
                    .tracking(0)
                    .foregroundStyle(c.secondary)
                    .lineSpacing(compact ? 1 : UiMetrics.chatLineSpacing(for: bodySize))
                    .nativeSelectionOutsideMessages(selecting)
            }
            .padding(.vertical, compact ? 0 : 2)
        case .table(let rows):
            ScrollView(.horizontal, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(rows.enumerated()), id: \.offset) { rowIndex, row in
                        HStack(alignment: .top, spacing: 0) {
                            ForEach(Array(row.enumerated()), id: \.offset) { _, cell in
                                Text.message(styleInlineMarkdown(inlineMarkdown(cell), baseSize: 13 * scale, citationBadgeSize: 10 * scale), selecting: selecting)
                                    .font(.system(size: 13 * scale, weight: rowIndex == 0 ? .semibold : .regular))
                                    .foregroundStyle(c.text)
                                    .padding(.horizontal, compact ? 8 : 10).padding(.vertical, compact ? 5 : 7)
                                    .frame(minWidth: 72, alignment: .leading)
                                    .nativeSelectionOutsideMessages(selecting)
                            }
                        }
                        .background(rowIndex == 0 ? c.bgSoft : Color.clear)
                        if rowIndex < rows.count - 1 { Rectangle().fill(c.border).frame(height: 0.5) }
                    }
                }
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(c.border, lineWidth: 0.5))
                .clipShape(RoundedRectangle(cornerRadius: 8))
            }
        }
    }

    @ViewBuilder
    private func listRow(ordered: Bool, number: Int, text: String, depth: Int) -> some View {
        HStack(alignment: .top, spacing: compact ? 6 : 8) {
            Text(ordered ? "\(number)." : "•")
                .font(.system(size: bodySize, weight: .regular))
                .foregroundStyle(c.tertiary)
                .frame(minWidth: compact ? 14 : 16, alignment: .trailing)
            Text.message(inlineText(text, baseSize: bodySize), selecting: selecting)
                .font(.system(size: bodySize, weight: .regular))
                .tracking(0)
                .foregroundStyle(bodyColor)
                .lineSpacing(compact ? 1 : UiMetrics.chatLineSpacing(for: bodySize))
                .nativeSelectionOutsideMessages(selecting)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.leading, CGFloat(depth) * 14)
    }

    private func headingSize(_ level: Int) -> CGFloat {
        let size: CGFloat
        switch level { case 1: size = 20; case 2: size = 18; case 3: size = 16; default: size = 15 }
        return compact ? max(13, size - 4) : size
    }
}

/// Collapsed fences keep a 4-line peek and fade from the third line, matching
/// Tauri `.block[data-code-collapsed]`. Task summaries reuse the same peek.
enum CodeBlockChrome {
    static let collapsedVisibleLines = 4
    static let fadeAfterLines = 2
    /// A single wrapped paragraph with no newlines still counts as long.
    static let collapsibleCharacterCount = 160

    static func lineCount(_ code: String) -> Int {
        max(1, code.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline).count)
    }

    static func showsCollapsedFade(_ code: String) -> Bool {
        lineCount(code) > fadeAfterLines
    }

    static func isCollapsible(_ text: String) -> Bool {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return false }
        return lineCount(trimmed) > collapsedVisibleLines || trimmed.count > collapsibleCharacterCount
    }

    static func peekHeight(fontSize: CGFloat, lineSpacing: CGFloat) -> CGFloat {
        let lineHeight = UIFont.systemFont(ofSize: fontSize).lineHeight
        return CGFloat(collapsedVisibleLines) * (lineHeight + lineSpacing)
    }

    static func fadeHeight(fontSize: CGFloat) -> CGFloat {
        16 + CGFloat(fadeAfterLines) * (fontSize * 1.58)
    }
}

/// Task / worker summaries: same 4-line peek, bottom fade, and 展开/折叠
/// chrome as fenced code. Short copy stays fully visible with no toggle.
/// Optional [title] shares the toggle row so the header never wraps above 折叠.
struct CollapsibleMarkdownView: View {
    let text: String
    var title: String? = nil
    var defaultCollapseCode: Bool = true
    var compact: Bool = false
    var onPreviewFence: ((String, String) -> Void)? = nil
    var citationScope: CitationAnswerScope? = nil
    var onOpenCitation: ((Int) -> Void)? = nil
    @State private var collapsed: Bool
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xLocale) private var locale

    init(text: String, title: String? = nil, defaultCollapseCode: Bool = true, compact: Bool = false,
         onPreviewFence: ((String, String) -> Void)? = nil, defaultCollapsed: Bool = true,
         citationScope: CitationAnswerScope? = nil, onOpenCitation: ((Int) -> Void)? = nil) {
        self.text = text
        self.title = title
        self.defaultCollapseCode = defaultCollapseCode
        self.compact = compact
        self.onPreviewFence = onPreviewFence
        self.citationScope = citationScope
        self.onOpenCitation = onOpenCitation
        self._collapsed = State(initialValue: defaultCollapsed)
    }

    var body: some View {
        let collapsible = CodeBlockChrome.isCollapsible(text)
        let isCollapsed = collapsible && collapsed
        let trimmedTitle = title?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let fontSize = (compact ? 13 : UiMetrics.chatTextSize) * scale
        VStack(alignment: .leading, spacing: 0) {
            if collapsible || !trimmedTitle.isEmpty {
                HStack(alignment: .center, spacing: 6) {
                    if !trimmedTitle.isEmpty {
                        Image(systemName: "cpu")
                            .font(.system(size: 14, weight: .medium))
                            .foregroundStyle(c.green)
                        Text(trimmedTitle)
                            .font(.system(size: 13.5 * scale, weight: .semibold))
                            .foregroundStyle(c.text)
                            .lineLimit(1)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    } else {
                        Spacer(minLength: 0)
                    }
                    if collapsible {
                        Button {
                            withAnimation(.easeInOut(duration: 0.15)) { collapsed.toggle() }
                        } label: {
                            Text(collapsed
                                 ? (locale == "en" ? "Expand" : "展开")
                                 : (locale == "en" ? "Collapse" : "折叠"))
                                .font(.system(size: 11 * scale, weight: .medium))
                                .foregroundStyle(c.secondary)
                                .fixedSize()
                                .frame(minWidth: 44, minHeight: 32)
                        }
                        .buttonStyle(.plain)
                        .layoutPriority(1)
                        .accessibilityLabel(collapsed
                                            ? (locale == "en" ? "Expand summary" : "展开总结")
                                            : (locale == "en" ? "Collapse summary" : "折叠总结"))
                    }
                }
            }
            if !text.isEmpty {
                ChatMarkdownView(text: text, defaultCollapseCode: defaultCollapseCode,
                                 compact: compact, onPreviewFence: onPreviewFence,
                                 citationScope: citationScope, onOpenCitation: onOpenCitation)
                    .frame(maxHeight: isCollapsed
                           ? CodeBlockChrome.peekHeight(fontSize: fontSize, lineSpacing: compact ? 2 : 4)
                           : nil,
                           alignment: .top)
                    .clipped()
                    .overlay(alignment: .bottom) {
                        if isCollapsed && (CodeBlockChrome.showsCollapsedFade(text)
                                           || text.count > CodeBlockChrome.collapsibleCharacterCount) {
                            LinearGradient(
                                stops: [
                                    .init(color: c.surface.opacity(0), location: 0),
                                    .init(color: c.surface.opacity(0.72), location: 0.45),
                                    .init(color: c.surface, location: 1),
                                ],
                                startPoint: .top,
                                endPoint: .bottom
                            )
                            .frame(height: CodeBlockChrome.fadeHeight(fontSize: fontSize))
                            .allowsHitTesting(false)
                        }
                    }
            }
        }
    }
}

struct CodeBlockView: View {
    let lang: String
    let code: String
    let defaultCollapsed: Bool
    var onPreview: ((String, String) -> Void)?
    @State private var collapsed: Bool
    @State private var copied = false
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale

    init(lang: String, code: String, defaultCollapsed: Bool, onPreview: ((String, String) -> Void)?) {
        self.lang = lang
        self.code = code
        self.defaultCollapsed = defaultCollapsed
        self.onPreview = onPreview
        self._collapsed = State(initialValue: defaultCollapsed)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 10) {
                Text(lang.isEmpty ? "text" : lang)
                    .font(.system(size: 11 * scale, weight: .medium))
                    .foregroundStyle(c.tertiary)
                Spacer()
                Button {
                    UIPasteboard.general.string = code
                    copied = true
                    DispatchQueue.main.asyncAfter(deadline: .now() + 1.4) { copied = false }
                } label: {
                    Text(copied ? "已复制" : "复制")
                        .font(.system(size: 11 * scale, weight: .medium))
                        .foregroundStyle(captionColor)
                        .frame(minHeight: 32)
                }.buttonStyle(.plain)
                if onPreview != nil {
                    Button {
                        onPreview?(PreviewKindClassifier.fencePreviewName(lang), code)
                    } label: {
                        Text("预览").font(.system(size: 11 * scale, weight: .medium)).foregroundStyle(captionColor)
                            .frame(minHeight: 32)
                    }.buttonStyle(.plain)
                }
                Button { withAnimation(.easeInOut(duration: 0.15)) { collapsed.toggle() } } label: {
                    Text(collapsed ? "展开" : "折叠")
                        .font(.system(size: 11 * scale, weight: .medium)).foregroundStyle(captionColor)
                        .frame(minHeight: 32)
                }.buttonStyle(.plain)
            }
            .padding(.horizontal, 12).padding(.vertical, 4)
            .background(c.codeBg)
            Rectangle().fill(c.border).frame(height: 0.5)
            codeBody
        }
        .clipShape(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous).stroke(c.border, lineWidth: 0.5))
    }

    @Environment(\.selectingMessage) private var selecting

    private var codeBody: some View {
        Text.message(AttributedString(code), selecting: selecting)
            .font(.system(size: 13 * scale, design: .monospaced))
            .foregroundStyle(c.text)
            .nativeSelectionOutsideMessages(selecting)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16)
            .padding(.top, 16)
            .padding(.bottom, collapsed ? 8 : 16)
            .lineLimit(collapsed ? CodeBlockChrome.collapsedVisibleLines : nil)
            .overlay(alignment: .bottom) {
                if collapsed && CodeBlockChrome.showsCollapsedFade(code) {
                    LinearGradient(
                        stops: [
                            .init(color: c.codeBg.opacity(0), location: 0),
                            .init(color: c.codeBg.opacity(0.72), location: 0.45),
                            .init(color: c.codeBg, location: 1),
                        ],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                    .frame(height: 16 + 2 * (13 * scale * 1.58))
                    .allowsHitTesting(false)
                }
            }
            .background(c.codeBg)
            .clipped()
    }

    // Caption buttons use a blend so code-block chrome stays in the palette
    // family without inventing a new color token.
    private var captionColor: Color { c.secondary }
}

private func mix(_ a: Color, _ b: Color, _ t: CGFloat) -> Color {
    let from = UIColor(a)
    let to = UIColor(b)
    var fr = CGFloat(0), fg = CGFloat(0), fb = CGFloat(0), fa = CGFloat(0)
    var tr = CGFloat(0), tg = CGFloat(0), tb = CGFloat(0), ta = CGFloat(0)
    from.getRed(&fr, green: &fg, blue: &fb, alpha: &fa)
    to.getRed(&tr, green: &tg, blue: &tb, alpha: &ta)
    return Color(
        red: fr + (tr - fr) * t,
        green: fg + (tg - fg) * t,
        blue: fb + (tb - fb) * t,
        opacity: fa + (ta - fa) * t
    )
}

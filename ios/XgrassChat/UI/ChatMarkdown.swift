import SwiftUI
import UIKit

enum MarkdownBlock: Equatable {
    case heading(Int, String)
    case paragraph(String)
    case code(lang: String, text: String)
    case listItem(ordered: Bool, number: Int, text: String)
    case quote(String)
    case table([[String]])
}

enum MarkdownBlocks {
    static func parse(_ source: String) -> [MarkdownBlock] {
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
            if let item = listItem(trimmed) {
                flushParagraph()
                blocks.append(.listItem(ordered: item.ordered, number: item.number, text: item.text)); i += 1; continue
            }
            paragraph.append(line); i += 1
        }
        flushParagraph()
        return blocks
    }

    private static func headingLevel(_ line: String) -> Int? {
        var count = 0
        for ch in line { if ch == "#" { count += 1 } else { break } }
        guard (1...6).contains(count), line.dropFirst(count).hasPrefix(" ") else { return nil }
        return count
    }

    private static func listItem(_ line: String) -> (ordered: Bool, number: Int, text: String)? {
        for marker in ["- ", "* ", "+ "] where line.hasPrefix(marker) {
            return (false, 0, String(line.dropFirst(marker.count)))
        }
        var digits = ""
        for ch in line {
            if ch.isNumber { digits.append(ch) } else { break }
        }
        if !digits.isEmpty {
            let rest = line.dropFirst(digits.count)
            if rest.hasPrefix(". ") || rest.hasPrefix(") ") {
                return (true, Int(digits) ?? 1, String(rest.dropFirst(2)))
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

/// Streaming Markdown renderer with collapsible fenced code blocks, tables,
/// quotes, headings, lists and inline formatting. Code blocks keep the full
/// fence text for copy/preview even while collapsed.
struct ChatMarkdownView: View {
    let text: String
    var defaultCollapseCode: Bool = true
    var onPreviewFence: ((String, String) -> Void)? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        let blocks = MarkdownBlocks.parse(text)
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                blockView(block)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private func blockView(_ block: MarkdownBlock) -> some View {
        switch block {
        case .heading(let level, let text):
            Text(inlineMarkdown(text))
                .font(.system(size: headingSize(level) * scale, weight: .semibold))
                .foregroundStyle(c.text)
                .padding(.top, 2)
        case .paragraph(let text):
            Text(inlineMarkdown(text))
                .font(.system(size: 16 * scale))
                .foregroundStyle(c.text)
                .lineSpacing(4)
                .textSelection(.enabled)
        case .code(let lang, let text):
            CodeBlockView(lang: lang, code: text, defaultCollapsed: defaultCollapseCode, onPreview: onPreviewFence)
        case .listItem(let ordered, let number, let text):
            HStack(alignment: .top, spacing: 8) {
                Text(ordered ? "\(number)." : "•")
                    .font(.system(size: 15 * scale, weight: ordered ? .medium : .bold))
                    .foregroundStyle(c.tertiary)
                    .frame(minWidth: 18, alignment: .trailing)
                Text(inlineMarkdown(text))
                    .font(.system(size: 15 * scale))
                    .foregroundStyle(c.text)
                    .lineSpacing(3)
            }
        case .quote(let text):
            HStack(alignment: .top, spacing: 10) {
                Rectangle().fill(c.borderStrong).frame(width: 3)
                Text(inlineMarkdown(text))
                    .font(.system(size: 14 * scale))
                    .foregroundStyle(c.secondary)
                    .lineSpacing(3)
            }
            .padding(.vertical, 2)
        case .table(let rows):
            ScrollView(.horizontal, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(rows.enumerated()), id: \.offset) { rowIndex, row in
                        HStack(alignment: .top, spacing: 0) {
                            ForEach(Array(row.enumerated()), id: \.offset) { _, cell in
                                Text(inlineMarkdown(cell))
                                    .font(.system(size: 13 * scale, weight: rowIndex == 0 ? .semibold : .regular))
                                    .foregroundStyle(c.text)
                                    .padding(.horizontal, 10).padding(.vertical, 7)
                                    .frame(minWidth: 72, alignment: .leading)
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

    private func headingSize(_ level: Int) -> CGFloat {
        switch level { case 1: return 20; case 2: return 18; case 3: return 16; default: return 15 }
    }
}

struct CodeBlockView: View {
    let lang: String
    let code: String
    let defaultCollapsed: Bool
    var onPreview: ((String, String) -> Void)?
    @State private var collapsed: Bool
    @State private var copied = false
    @State private var initialized = false
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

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
                    Label(copied ? "已复制" : "复制", systemImage: copied ? "checkmark" : "doc.on.doc")
                        .font(.system(size: 11 * scale, weight: .medium))
                        .foregroundStyle(captionColor)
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
                    Label(collapsed ? "展开" : "折叠", systemImage: collapsed ? "chevron.down" : "chevron.up")
                        .font(.system(size: 11 * scale, weight: .medium)).foregroundStyle(captionColor)
                        .frame(minHeight: 32)
                }.buttonStyle(.plain)
            }
            .padding(.horizontal, 12).padding(.vertical, 4)
            .background(c.codeBg)
            if !collapsed {
                Rectangle().fill(c.border).frame(height: 0.5)
                ScrollView(.horizontal, showsIndicators: true) {
                    Text(code)
                        .font(.system(size: 13 * scale, design: .monospaced))
                        .foregroundStyle(c.text)
                        .textSelection(.enabled)
                        .padding(12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .background(c.codeBg)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous).stroke(c.border, lineWidth: 0.5))
    }

    // Caption buttons use a blend so code-block chrome stays in the palette
    // family without inventing a new color token.
    private var captionColor: Color { c.secondary }
}

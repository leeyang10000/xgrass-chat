import SwiftUI
import UIKit

private func citationSite(_ citation: Citation) -> String {
    if citation.kind == "kb" {
        return (citation.filename ?? citation.title ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    }
    let siteName = (citation.siteName ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    if !siteName.isEmpty { return siteName }
    var host = (citation.host ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    if host.lowercased().hasPrefix("www.") { host = String(host.dropFirst(4)) }
    if !host.isEmpty { return host }
    let url = (citation.url ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    if let parsedHost = URL(string: url)?.host, !parsedHost.isEmpty {
        return parsedHost.lowercased().hasPrefix("www.") ? String(parsedHost.dropFirst(4)) : parsedHost
    }
    return ""
}

private func citationTitle(_ citation: Citation) -> String {
    if citation.kind == "kb" {
        if let leaf = citation.titlePath.last(where: { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }) {
            return leaf.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        let title = (citation.title ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if !title.isEmpty && !title.lowercased().hasPrefix("http") { return title }
        return (citation.filename ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    }
    let title = (citation.title ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    if !title.isEmpty && !title.lowercased().hasPrefix("http://") &&
        !title.lowercased().hasPrefix("https://") && !title.lowercased().hasPrefix("www.") {
        return title
    }
    return citationSite(citation)
}

struct CitationSourcesRow: View {
    let visibleNumbers: [Int]
    let scope: CitationAnswerScope
    let answerId: String
    let onOpen: (CitationSheetRequest) -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xLocale) private var locale

    var body: some View {
        let kinds = Set(visibleNumbers.compactMap { scope.byNumber[$0] }.map { $0.kind == "kb" ? "kb" : "web" })
        let showWeb = kinds.contains("web") && !scope.web.isEmpty
        let showKb = kinds.contains("kb") && !scope.kb.isEmpty
        if showWeb || showKb {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) { pills(showWeb: showWeb, showKb: showKb) }
                VStack(alignment: .leading, spacing: 4) { pills(showWeb: showWeb, showKb: showKb) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    @ViewBuilder
    private func pills(showWeb: Bool, showKb: Bool) -> some View {
        if showWeb {
            CitationSourcePill(kind: "web", list: scope.web) {
                onOpen(.all(answerId: answerId, kind: "web", scope: scope))
            }
        }
        if showKb {
            CitationSourcePill(kind: "kb", list: scope.kb) {
                onOpen(.all(answerId: answerId, kind: "kb", scope: scope))
            }
        }
    }
}

private struct CitationSourcePill: View {
    let kind: String
    let list: [Citation]
    let action: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xLocale) private var locale

    private var label: String {
        let count = list.count
        let en = locale == "en"
        if kind == "kb" {
            return en ? "\(count) knowledge base \(count == 1 ? "page" : "pages")" : "\(count) 个知识库页面"
        }
        return en ? "\(count) web \(count == 1 ? "page" : "pages")" : "\(count) 个网页"
    }

    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                HStack(spacing: -7) {
                    ForEach(Array(list.prefix(3).enumerated()), id: \.offset) { _, citation in
                        Image(systemName: citation.kind == "kb" ? "doc.text" : "globe")
                            .font(.system(size: 10, weight: .medium))
                            .foregroundStyle(c.secondary)
                            .frame(width: 20, height: 20)
                            .background(c.bgSoft)
                            .clipShape(Circle())
                            .overlay(Circle().stroke(c.border, lineWidth: 0.5))
                    }
                }
                Text(label)
                    .font(.system(size: 12 * scale, weight: .medium))
                    .foregroundStyle(c.secondary)
                    .lineLimit(1)
            }
            .padding(.leading, 8)
            .padding(.trailing, 12)
            .padding(.vertical, 5)
            .background(c.surface)
            .clipShape(Capsule())
            .overlay(Capsule().stroke(c.borderStrong, lineWidth: 0.5))
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }
}

private struct CitationSheetHeader: View {
    let title: String
    let onClose: () -> Void
    var onBack: (() -> Void)? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xLocale) private var locale

    var body: some View {
        HStack(spacing: 2) {
            if let onBack {
                XIconButton(systemName: "chevron.left", label: locale == "en" ? "Back" : "返回",
                            tint: c.secondary, action: onBack)
            }
            Text(title)
                .font(.system(size: 15 * scale, weight: .semibold))
                .foregroundStyle(c.text)
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityAddTraits(.isHeader)
            XIconButton(systemName: "xmark", label: locale == "en" ? "Close" : "关闭",
                        tint: c.secondary, action: onClose)
        }
        .padding(.leading, onBack == nil ? 16 : 4)
        .padding(.trailing, 4)
        .frame(minHeight: 52)
    }
}

struct CitationBottomSheet: View {
    let request: CitationSheetRequest
    var loadKbPage: ((String, Int) async throws -> KbPage)? = nil
    @Environment(\.xColors) private var c
    @Environment(\.dismiss) private var dismiss
    @State private var reader: Citation? = nil
    @State private var singleHeight: CGFloat = 320

    private var isAll: Bool {
        if case .all(_, _, _) = request { return true }
        return false
    }

    private var maxSheetHeight: CGFloat {
        max(260, UIScreen.main.bounds.height * 0.72)
    }

    private var detents: Set<PresentationDetent> {
        if isAll || reader != nil { return [.fraction(0.92)] }
        return [.height(max(160, min(singleHeight, maxSheetHeight)))]
    }

    var body: some View {
        ZStack {
            baseContent
                .opacity(reader == nil ? 1 : 0)
                .allowsHitTesting(reader == nil)
                .accessibilityHidden(reader != nil)
            if let reader {
                KbReaderView(citation: reader, loadKbPage: loadKbPage,
                             onBack: { self.reader = nil },
                             onClose: { dismiss() })
                    .id("\(reader.docId ?? "")|\(reader.pageNo ?? 0)")
                    .background(c.bg.ignoresSafeArea())
            }
        }
        .presentationDetents(detents)
        .presentationDragIndicator(.visible)
        .presentationBackground(c.bg)
    }

    @ViewBuilder
    private var baseContent: some View {
        switch request {
        case .single(_, let number, let scope):
            if let citation = scope.byNumber[number] {
                SingleCitationContent(citation: citation, onClose: { dismiss() },
                                      onOpenKb: { reader = $0 },
                                      onHeight: { singleHeight = max(160, min($0, maxSheetHeight)) })
            } else {
                Color.clear.onAppear { dismiss() }
            }
        case .all(_, let kind, let scope):
            AllCitationsContent(kind: kind, scope: scope, onClose: { dismiss() },
                                onOpenKb: { reader = $0 })
        }
    }
}

private struct SingleCitationContent: View {
    let citation: Citation
    let onClose: () -> Void
    let onOpenKb: (Citation) -> Void
    let onHeight: (CGFloat) -> Void
    @Environment(\.xLocale) private var locale
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xColors) private var c

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                CitationSheetHeader(title: locale == "en" ? "Source \(citation.index)" : "来源 \(citation.index)",
                                    onClose: onClose)
                CitationSourceCard(citation: citation, number: citation.index,
                                   snippetLines: nil, onOpenKb: onOpenKb)
                    .padding(.horizontal, 16)
                    .padding(.bottom, 20)
            }
            .onGeometryChange(for: CGFloat.self) { ceil($0.size.height) } action: { onHeight($0) }
        }
        .scrollBounceBehavior(.basedOnSize)
        .frame(maxHeight: max(260, UIScreen.main.bounds.height * 0.72))
    }
}

private struct AllCitationsContent: View {
    let kind: String
    let scope: CitationAnswerScope
    let onClose: () -> Void
    let onOpenKb: (Citation) -> Void
    @Environment(\.xLocale) private var locale
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xColors) private var c

    private var items: [Citation] {
        (kind == "kb" ? scope.kb : scope.web).sorted { $0.index < $1.index }
    }

    private var title: String {
        let en = locale == "en"
        if kind == "kb" { return en ? "Knowledge base search results" : "知识库搜索结果" }
        return en ? "Search results" : "搜索结果"
    }

    var body: some View {
        VStack(spacing: 0) {
            CitationSheetHeader(title: title, onClose: onClose)
            ScrollView {
                LazyVStack(spacing: 8) {
                    ForEach(items, id: \.index) { citation in
                        CitationSourceCard(citation: citation, number: citation.index,
                                           snippetLines: 2, onOpenKb: onOpenKb)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.bottom, 20)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }
}

private struct CitationSourceCard: View {
    let citation: Citation
    let number: Int
    let snippetLines: Int?
    let onOpenKb: (Citation) -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xLocale) private var locale
    @Environment(\.openURL) private var openURL
    @State private var copied = false

    private var en: Bool { locale == "en" }
    private var isKb: Bool { citation.kind == "kb" }
    private var site: String { citationSite(citation) }
    private var rawTitle: String { (citation.title ?? "").trimmingCharacters(in: .whitespacesAndNewlines) }
    private var displayTitle: String { citationTitle(citation) }
    private var snippet: String { (citation.snippet ?? "").trimmingCharacters(in: .whitespacesAndNewlines) }
    private var published: String { (citation.published ?? "").trimmingCharacters(in: .whitespacesAndNewlines) }
    private var section: String { citation.titlePath.joined(separator: " / ").trimmingCharacters(in: .whitespacesAndNewlines) }
    private var copyValue: String {
        isKb ? snippet : (citation.url ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    }
    private var showTitle: Bool {
        let title = displayTitle
        guard !title.isEmpty, title != site else { return false }
        if isKb { return !citation.titlePath.isEmpty || !rawTitle.isEmpty }
        return !rawTitle.isEmpty
    }
    private var openLabel: String {
        let label = displayTitle.isEmpty ? site : displayTitle
        return en ? "Source \(number): \(label)" : "来源 \(number)：\(label)"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button(action: openSource) {
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 6) {
                        Image(systemName: isKb ? "doc.text" : "globe")
                            .font(.system(size: 10, weight: .medium))
                            .foregroundStyle(c.tertiary)
                            .frame(width: 18, height: 18)
                            .background(c.bgSoft)
                            .clipShape(Circle())
                        Text(site.isEmpty ? (en ? "Source" : "来源") : site)
                            .font(.system(size: 12 * scale, weight: .medium))
                            .foregroundStyle(c.secondary)
                            .lineLimit(1)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        if !isKb && !published.isEmpty {
                            Text("· \(published)")
                                .font(.system(size: 11 * scale))
                                .foregroundStyle(c.tertiary)
                                .lineLimit(1)
                        }
                        Text("\(number)")
                            .font(.system(size: 11 * scale, weight: .medium))
                            .foregroundStyle(c.tertiary)
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(c.bgSoft)
                            .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                    }
                    if isKb {
                        HStack(spacing: 6) {
                            if let pageNo = citation.pageNo {
                                Text(en ? "p. \(pageNo)" : "第 \(pageNo) 页")
                                    .font(.system(size: 11 * scale, weight: .medium))
                                    .foregroundStyle(c.secondary)
                                    .padding(.horizontal, 6)
                                    .padding(.vertical, 1)
                                    .background(c.bgSoft)
                                    .clipShape(Capsule())
                            }
                            if !section.isEmpty {
                                Text(section)
                                    .font(.system(size: 11 * scale))
                                    .foregroundStyle(c.tertiary)
                                    .lineLimit(1)
                            }
                        }
                    }
                    if showTitle {
                        Text(displayTitle)
                            .font(.system(size: 14 * scale, weight: .semibold))
                            .foregroundStyle(c.text)
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                    }
                    if !snippet.isEmpty {
                        Text(snippet)
                            .font(.system(size: 12 * scale))
                            .foregroundStyle(c.secondary)
                            .lineSpacing(2)
                            .lineLimit(snippetLines)
                            .multilineTextAlignment(.leading)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(openLabel)
            .accessibilityHint(en ? (isKb ? "Opens the page" : "Opens in the browser")
                                  : (isKb ? "打开该页" : "在浏览器中打开"))

            HStack(spacing: 0) {
                if !copyValue.isEmpty {
                    Button {
                        UIPasteboard.general.string = copyValue
                        copied = true
                        DispatchQueue.main.asyncAfter(deadline: .now() + 1.4) { copied = false }
                    } label: {
                        HStack(spacing: 5) {
                            Image(systemName: copied ? "checkmark" : "doc.on.doc")
                                .font(.system(size: 11, weight: .medium))
                            Text(copyLabel)
                                .font(.system(size: 11 * scale))
                        }
                        .foregroundStyle(c.tertiary)
                        .padding(.horizontal, 4)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(copyLabel)
                }
                Spacer(minLength: 0)
            }
            .padding(.leading, 8)
            .padding(.trailing, 8)
            .padding(.bottom, 2)
        }
        .background(c.surface)
        .clipShape(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous)
            .stroke(c.border, lineWidth: 0.5))
    }

    private var copyLabel: String {
        if copied { return en ? "Copied" : "已复制" }
        if isKb { return en ? "Copy excerpt" : "复制摘录" }
        return en ? "Copy link" : "复制链接"
    }

    private func openSource() {
        if isKb {
            onOpenKb(citation)
            return
        }
        let raw = (citation.url ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let lower = raw.lowercased()
        guard (lower.hasPrefix("http://") || lower.hasPrefix("https://")), let url = URL(string: raw) else { return }
        openURL(url)
    }
}

private struct KbReaderView: View {
    let citation: Citation
    var loadKbPage: ((String, Int) async throws -> KbPage)? = nil
    let onBack: () -> Void
    let onClose: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xLocale) private var locale
    @State private var page: KbPage? = nil
    @State private var loading = true
    @State private var error: String? = nil
    @State private var attempt = 0

    private var en: Bool { locale == "en" }
    private var docId: String { (citation.docId ?? "").trimmingCharacters(in: .whitespacesAndNewlines) }
    private var pageNo: Int { citation.pageNo ?? 0 }
    private var title: String {
        let fromPage = (page?.filename ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if !fromPage.isEmpty { return fromPage }
        let fromCitation = (citation.filename ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if !fromCitation.isEmpty { return fromCitation }
        if !docId.isEmpty { return docId }
        return en ? "Knowledge base page" : "知识库页面"
    }

    var body: some View {
        VStack(spacing: 0) {
            CitationSheetHeader(title: title, onClose: onClose, onBack: onBack)
            metaRow
            content
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .task(id: "\(docId)|\(pageNo)|\(attempt)") { await load() }
    }

    private var metaRow: some View {
        let label = (page?.page ?? 0) > 0 ? (page?.page ?? 0) : pageNo
        let path = ((page?.titlePath.isEmpty == false ? page?.titlePath : nil) ?? citation.titlePath)
            .joined(separator: " / ")
        return HStack(spacing: 8) {
            if label > 0 {
                Text(en ? "p. \(label)" : "第 \(label) 页")
                    .font(.system(size: 12 * scale, weight: .medium))
                    .foregroundStyle(c.secondary)
                    .padding(.horizontal, 7)
                    .padding(.vertical, 2)
                    .background(c.bgSoft)
                    .clipShape(Capsule())
            }
            if let total = page?.pageCount {
                Text("/ \(total)")
                    .font(.system(size: 11 * scale))
                    .foregroundStyle(c.tertiary)
            }
            if !path.isEmpty {
                Text(path)
                    .font(.system(size: 11 * scale))
                    .foregroundStyle(c.tertiary)
                    .lineLimit(2)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 2)
    }

    @ViewBuilder
    private var content: some View {
        if loading {
            VStack(spacing: 10) {
                ProgressView().tint(c.blue)
                Text(en ? "Loading page…" : "正在加载页面…")
                    .font(.system(size: 12 * scale))
                    .foregroundStyle(c.secondary)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if let error {
            VStack(alignment: .leading, spacing: 10) {
                Text(error)
                    .font(.system(size: 13 * scale))
                    .foregroundStyle(c.red)
                    .textSelection(.enabled)
                XButton(text: en ? "Retry" : "重试", kind: .secondary) { attempt += 1 }
            }
            .padding(16)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        } else if let page {
            pageText(page)
        } else {
            Spacer(minLength: 0)
        }
    }

    private func pageText(_ page: KbPage) -> some View {
        let text = page.text
        let highlight = snippetNSRange(text, citation.snippet)
        let lines = text.components(separatedBy: "\n")
        let offsets = lineOffsets(lines)
        let target = highlight.map { lineIndex(for: $0.location, offsets: offsets) }
        return ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(lines.enumerated()), id: \.offset) { index, line in
                        Text(attributedLine(line, offset: offsets[index], highlight: highlight))
                            .font(.system(size: 14 * scale))
                            .foregroundStyle(c.text)
                            .lineSpacing(4)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .id(index)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
            }
            .onAppear {
                guard let target else { return }
                DispatchQueue.main.async { proxy.scrollTo(target, anchor: .center) }
            }
            .onChange(of: target) { _, value in
                guard let value else { return }
                withAnimation(.easeOut(duration: 0.2)) { proxy.scrollTo(value, anchor: .center) }
            }
        }
    }

    private func lineOffsets(_ lines: [String]) -> [Int] {
        var offsets: [Int] = []
        var cursor = 0
        for line in lines {
            offsets.append(cursor)
            cursor += (line as NSString).length + 1
        }
        return offsets
    }

    private func lineIndex(for location: Int, offsets: [Int]) -> Int {
        guard !offsets.isEmpty else { return 0 }
        var low = 0
        var high = offsets.count - 1
        var result = 0
        while low <= high {
            let mid = (low + high) / 2
            if offsets[mid] <= location {
                result = mid
                low = mid + 1
            } else {
                high = mid - 1
            }
        }
        return result
    }

    private func attributedLine(_ line: String, offset: Int, highlight: NSRange?) -> AttributedString {
        if line.isEmpty { return AttributedString(" ") }
        let ns = line as NSString
        guard let highlight, highlight.location != NSNotFound, highlight.length > 0 else {
            return AttributedString(line)
        }
        let lineStart = offset
        let lineEnd = offset + ns.length
        let overlapStart = max(highlight.location, lineStart)
        let overlapEnd = min(highlight.location + highlight.length, lineEnd)
        guard overlapStart < overlapEnd else { return AttributedString(line) }
        let localStart = overlapStart - lineStart
        let localLength = overlapEnd - overlapStart
        var out = AttributedString(ns.substring(to: localStart))
        var mid = AttributedString(ns.substring(with: NSRange(location: localStart, length: localLength)))
        mid.backgroundColor = c.amber.opacity(0.3)
        out += mid
        out += AttributedString(ns.substring(from: localStart + localLength))
        return out
    }

    @MainActor
    private func load() async {
        loading = true
        error = nil
        page = nil
        let doc = docId
        let number = pageNo
        guard !doc.isEmpty, number > 0 else {
            loading = false
            error = en ? "This source has no readable page." : "该来源没有可读取的页面。"
            return
        }
        guard let loadKbPage else {
            loading = false
            error = en ? "Knowledge base is unavailable." : "知识库暂不可用。"
            return
        }
        do {
            let result = try await loadKbPage(doc, number)
            try Task.checkCancellation()
            if !Task.isCancelled {
                page = result
                loading = false
            }
        } catch is CancellationError {
        } catch {
            if !Task.isCancelled {
                loading = false
                self.error = error.localizedDescription
            }
        }
    }
}

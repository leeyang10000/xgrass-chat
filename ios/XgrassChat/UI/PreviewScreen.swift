import SwiftUI
import WebKit
import PDFKit
import AVKit
import UIKit

struct PreviewScreen: View {
    @ObservedObject var repository: PreviewRepository
    let source: PreviewSource
    var onBack: () -> Void

    @State private var prepared: PreparedPreview? = nil
    @State private var media: MediaStreamInfo? = nil
    @State private var loading = true
    @State private var error: String? = nil
    @State private var showSource = false
    @State private var sourceText = ""
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        VStack(spacing: 0) {
            XScreenHeader(title: source.displayName, subtitle: subtitle,
                          onBack: onBack,
                          trailing: AnyView(trailingActions))
            Group {
                if loading {
                    LoadingPane(text: "正在准备预览…")
                    Spacer()
                } else if let error {
                    ContentUnavailableViewSimple(icon: "exclamationmark.triangle", title: "无法预览", subtitle: error)
                    Spacer()
                } else if let prepared {
                    content(prepared)
                }
            }
        }
        .background(c.bg.ignoresSafeArea())
        .task(id: source.displayName + String(describing: source)) { await prepare() }
    }

    private var subtitle: String {
        guard let prepared else { return "" }
        var parts = [prepared.kind]
        if prepared.size > 0 { parts.append(ByteCountFormatter.string(fromByteCount: prepared.size, countStyle: .file)) }
        if prepared.truncatedText { parts.append("已截断至 4 万字符") }
        return parts.joined(separator: " · ")
    }

    @ViewBuilder
    private var trailingActions: some View {
        HStack(spacing: 2) {
            if let prepared, (prepared.kind == "text" || prepared.kind == "docx" || prepared.kind == "xlsx" || prepared.kind == "pptx") {
                if prepared.kind == "text" {
                    Button(showSource ? "预览" : "源码") { showSource.toggle() }
                        .font(.system(size: 12 * scale, weight: .medium)).foregroundStyle(c.blue)
                        .padding(.horizontal, 8).frame(minHeight: 44)
                }
            }
            if let prepared, let url = prepared.fileURL {
                ShareLink(item: url) {
                    Image(systemName: "square.and.arrow.up").font(.system(size: 16, weight: .medium))
                        .foregroundStyle(c.text).frame(width: 44, height: 44)
                }
            }
        }
    }

    @ViewBuilder
    private func content(_ prepared: PreparedPreview) -> some View {
        switch prepared.kind {
        case "image":
            imageContent(prepared)
        case "audio", "video":
            MediaPlayerView(info: media, fallbackKind: prepared.kind)
        case "pdf":
            if let url = prepared.fileURL { PDFPreviewView(url: url) } else { unsupported(prepared) }
        case "text":
            textContent(prepared)
        case "docx":
            DocxPreviewView(docx: prepared.docx ?? ParsedDocx(blocks: []))
        case "xlsx":
            XlsxPreviewView(xlsx: prepared.xlsx ?? ParsedXlsx(sheets: []))
        case "pptx":
            PptxPreviewView(pptx: prepared.pptx ?? ParsedPptx(slides: []))
        case "archive":
            archiveContent(prepared)
        default:
            unsupported(prepared)
        }
    }

    @ViewBuilder
    private func imageContent(_ prepared: PreparedPreview) -> some View {
        if PreviewKindClassifier.isSVG(prepared.displayName), let text = prepared.inlineText ?? prepared.fileURL.flatMap({ try? String(contentsOf: $0, encoding: .utf8) }) {
            if showSource {
                Text(text).font(.system(size: 12 * scale, design: .monospaced)).foregroundStyle(c.text)
                    .padding(12).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            } else {
                ScriptlessWebView(html: HTMLSanitizer.svgDocument(text))
            }
        } else if let url = prepared.fileURL, let image = UIImage(contentsOfFile: url.path) {
            ScrollView([.horizontal, .vertical]) {
                Image(uiImage: image).resizable().scaledToFit().frame(maxWidth: .infinity)
            }
            .padding(12)
        } else {
            unsupported(prepared)
        }
    }

    @ViewBuilder
    private func textContent(_ prepared: PreparedPreview) -> some View {
        let text = prepared.inlineText ?? ""
        if !showSource && PreviewKindClassifier.isMarkdown(prepared.displayName) {
            ScrollView {
                ChatMarkdownView(text: text, defaultCollapseCode: false)
                    .padding(16)
            }
        } else if !showSource && PreviewKindClassifier.isHTML(prepared.displayName) {
            ScriptlessWebView(html: HTMLSanitizer.htmlDocument(text))
        } else if !showSource && PreviewKindClassifier.isSVG(prepared.displayName) {
            ScriptlessWebView(html: HTMLSanitizer.svgDocument(text))
        } else {
            ScrollView([.horizontal, .vertical]) {
                Text(text)
                    .font(.system(size: 12 * scale, design: .monospaced))
                    .foregroundStyle(c.text)
                    .textSelection(.enabled)
                    .padding(14)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }

    private func archiveContent(_ prepared: PreparedPreview) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                if let archive = prepared.archive {
                    if archive.encrypted { XBanner(text: "压缩包已加密，无法列出目录。", kind: .warn) }
                    if archive.truncated { XBanner(text: "条目过多，仅显示前 \(archive.entries.count) 项。", kind: .warn) }
                    Text("\(archive.format.uppercased()) 压缩包 · \(archive.entries.count) 个条目")
                        .font(.system(size: 12 * scale, weight: .semibold)).foregroundStyle(c.secondary)
                    SettingsGroup {
                        ForEach(Array(archive.entries.enumerated()), id: \.offset) { index, entry in
                            if index > 0 { XDivider() }
                            HStack(spacing: 8) {
                                Image(systemName: entry.directory ? "folder" : "doc").foregroundStyle(c.tertiary)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(entry.name).font(.system(size: 12 * scale, design: .monospaced))
                                        .foregroundStyle(entry.unsafe ? c.red : c.text).lineLimit(2)
                                    if entry.unsafe { Text("不安全路径").font(.system(size: 10 * scale)).foregroundStyle(c.red) }
                                }
                                Spacer()
                                if !entry.directory {
                                    Text(ByteCountFormatter.string(fromByteCount: entry.size, countStyle: .file))
                                        .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                                }
                            }
                            .padding(.horizontal, 12).padding(.vertical, 8)
                        }
                    }
                    Text("仅列出目录元数据；解压与执行由节点或用户明确操作，手机不自动解压。")
                        .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                } else {
                    Text("无法读取压缩包目录。").font(.system(size: 13 * scale)).foregroundStyle(c.secondary)
                }
            }.padding(16)
        }
    }

    private func unsupported(_ prepared: PreparedPreview) -> some View {
        VStack(spacing: 12) {
            Image(systemName: "doc").font(.system(size: 34)).foregroundStyle(c.tertiary)
            Text(prepared.displayName).font(.system(size: 15 * scale, weight: .semibold)).foregroundStyle(c.text)
            Text("该格式不提供内嵌预览。仅在你主动操作时可导出/分享文件。")
                .font(.system(size: 12 * scale)).foregroundStyle(c.secondary).multilineTextAlignment(.center)
                .padding(.horizontal, 30)
            if let url = prepared.fileURL {
                ShareLink(item: url) {
                    Text("导出 / 分享").font(.system(size: 14 * scale, weight: .semibold))
                        .padding(.horizontal, 18).frame(minHeight: 44)
                        .background(c.blue).foregroundStyle(c.dark ? c.bg : .white)
                        .clipShape(RoundedRectangle(cornerRadius: UiRadius.sm))
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func prepare() async {
        loading = true
        error = nil
        prepared = nil
        media = nil
        defer { loading = false }
        do {
            let value = try await repository.prepare(source)
            prepared = value
            if value.kind == "audio" || value.kind == "video" {
                media = await repository.mediaStream(source)
            }
        } catch {
            self.error = friendlyError(error)
        }
    }
}

// MARK: - Scriptless WebView (HTML / SVG)

enum HTMLSanitizer {
    static func stripDangerous(_ input: String) -> String {
        var text = input
        // Remove scripts/styles can stay but inline CSS is allowed; strip
        // scripts, iframes, objects, embeds, forms, meta refresh and all event
        // handler attributes / javascript: URLs.
        let patterns = [
            #"(?is)<script\b[^>]*>.*?</script\s*>"#,
            #"(?is)<script\b[^>]*/>"#,
            #"(?is)<iframe\b[^>]*>.*?</iframe\s*>"#,
            #"(?is)<iframe\b[^>]*/>"#,
            #"(?is)<object\b[^>]*>.*?</object\s*>"#,
            #"(?is)<embed\b[^>]*/?>"#,
            #"(?is)<form\b[^>]*>.*?</form\s*>"#,
            #"(?is)<meta\b[^>]*http-equiv\s*=\s*["']?refresh[^>]*>"#,
            #"(?i)\son[a-z]+\s*=\s*"[^"]*""#,
            #"(?i)\son[a-z]+\s*=\s*'[^']*'"#,
            #"(?i)\son[a-z]+\s*=\s*[^\s>]+"#,
            #"(?i)javascript\s*:"#,
            #"(?i)vbscript\s*:"#,
            #"(?i)data\s*:\s*text/html"#,
        ]
        for pattern in patterns {
            if let regex = try? NSRegularExpression(pattern: pattern) {
                text = regex.stringByReplacingMatches(in: text, range: NSRange(text.startIndex..., in: text), withTemplate: "")
            }
        }
        return text
    }

    static func htmlDocument(_ source: String) -> String {
        let body = stripDangerous(source)
        let csp = #"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:;">"#
        if body.range(of: "<html", options: .caseInsensitive) != nil {
            if let range = body.range(of: "<head>", options: .caseInsensitive) {
                var modified = body
                modified.insert(contentsOf: csp, at: range.upperBound)
                return modified
            }
            return csp + body
        }
        return """
        <!doctype html><html><head><meta charset="utf-8">\(csp)
        <style>body{font-family:-apple-system;font-size:15px;line-height:1.6;margin:16px;color:#111;background:#fff;}img{max-width:100%;}</style>
        </head><body>\(body)</body></html>
        """
    }

    static func svgDocument(_ source: String) -> String {
        let svg = stripDangerous(source)
        let csp = #"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:;">"#
        return """
        <!doctype html><html><head><meta charset="utf-8">\(csp)
        <style>html,body{margin:0;height:100%;display:flex;align-items:center;justify-content:center;background:transparent;}svg{max-width:100%;max-height:100%;height:auto;width:auto;}</style>
        </head><body>\(svg)</body></html>
        """
    }
}

struct ScriptlessWebView: UIViewRepresentable {
    let html: String

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.defaultWebpagePreferences.allowsContentJavaScript = false
        config.preferences.javaScriptEnabled = false
        let view = WKWebView(frame: .zero, configuration: config)
        view.isOpaque = false
        view.backgroundColor = .clear
        view.navigationDelegate = context.coordinator
        return view
    }

    func updateUIView(_ webView: WKWebView, context: Context) {
        if context.coordinator.lastHTML != html {
            context.coordinator.lastHTML = html
            webView.loadHTMLString(html, baseURL: nil)
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    final class Coordinator: NSObject, WKNavigationDelegate {
        var lastHTML: String? = nil
        func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
            // Never navigate to external URLs from embedded previews.
            if let url = navigationAction.request.url, url.scheme?.lowercased() == "about" {
                decisionHandler(.allow)
            } else if navigationAction.navigationType == .other && navigationAction.request.url == nil {
                decisionHandler(.allow)
            } else {
                decisionHandler(.cancel)
            }
        }
    }
}

// MARK: - PDF / Media

struct PDFPreviewView: UIViewRepresentable {
    let url: URL

    func makeUIView(context: Context) -> PDFView {
        let view = PDFView()
        view.autoScales = true
        view.displayMode = .singlePageContinuous
        view.displayDirection = .vertical
        view.backgroundColor = .clear
        return view
    }

    func updateUIView(_ view: PDFView, context: Context) {
        if view.document?.documentURL != url {
            view.document = PDFDocument(url: url)
        }
    }
}

struct MediaPlayerView: View {
    let info: MediaStreamInfo?
    let fallbackKind: String
    @State private var player: AVPlayer? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        VStack(spacing: 10) {
            if let player {
                VideoPlayer(player: player)
                    .onAppear { player.play() }
                    .onDisappear { player.pause() }
            } else {
                Image(systemName: fallbackKind == "audio" ? "music.note" : "film")
                    .font(.system(size: 34)).foregroundStyle(c.tertiary)
                Text("无法建立受控媒体流").font(.system(size: 13 * scale)).foregroundStyle(c.secondary)
            }
            Text("媒体通过受控 Range/206 流式加载；仅向已验证节点附带凭据，不写入缓存。")
                .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary).multilineTextAlignment(.center).padding(.horizontal, 20)
        }
        .padding(.top, 12)
        .onAppear { setup() }
        .onDisappear { player?.pause(); player = nil }
    }

    private func setup() {
        guard let info else { return }
        var options: [String: Any] = [:]
        if !info.headers.isEmpty { options["AVURLAssetHTTPHeaderFieldsKey"] = info.headers }
        let asset = AVURLAsset(url: info.url, options: options)
        let item = AVPlayerItem(asset: asset)
        player = AVPlayer(playerItem: item)
    }
}

// MARK: - Office views

struct DocxPreviewView: View {
    let docx: ParsedDocx
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                if docx.blocks.isEmpty {
                    Text("文档没有可显示的文字内容。").font(.system(size: 13 * scale)).foregroundStyle(c.tertiary)
                }
                ForEach(Array(docx.blocks.enumerated()), id: \.offset) { _, block in
                    switch block {
                    case .heading(let level, let text):
                        Text(text).font(.system(size: headingSize(level) * scale, weight: .semibold)).foregroundStyle(c.text)
                    case .paragraph(let text):
                        Text(text).font(.system(size: 15 * scale)).foregroundStyle(c.text).textSelection(.enabled)
                    case .listItem(let text, let ordered, let level):
                        HStack(alignment: .top, spacing: 8) {
                            Text(ordered ? "•" : "•").foregroundStyle(c.tertiary)
                            Text(text).font(.system(size: 14 * scale)).foregroundStyle(c.text)
                        }
                        .padding(.leading, CGFloat(min(level, 6)) * 16)
                    case .table(let rows):
                        ScrollView(.horizontal, showsIndicators: false) {
                            VStack(alignment: .leading, spacing: 0) {
                                ForEach(Array(rows.enumerated()), id: \.offset) { rowIndex, row in
                                    HStack(alignment: .top, spacing: 0) {
                                        ForEach(Array(row.enumerated()), id: \.offset) { _, cell in
                                            Text(cell).font(.system(size: 12 * scale, weight: rowIndex == 0 ? .semibold : .regular))
                                                .foregroundStyle(c.text).padding(8).frame(minWidth: 80, alignment: .leading)
                                        }
                                    }
                                    .background(rowIndex == 0 ? c.bgSoft : Color.clear)
                                    if rowIndex < rows.count - 1 { Rectangle().fill(c.border).frame(height: 0.5) }
                                }
                            }
                            .overlay(RoundedRectangle(cornerRadius: 8).stroke(c.border, lineWidth: 0.5))
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(16)
        }
    }
    private func headingSize(_ level: Int) -> CGFloat {
        switch level { case 1: return 22; case 2: return 19; case 3: return 17; default: return 15 }
    }
}

struct XlsxPreviewView: View {
    let xlsx: ParsedXlsx
    @State private var selected = 0
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        VStack(spacing: 0) {
            if xlsx.sheets.isEmpty {
                Text("表格没有可显示的内容。").font(.system(size: 13 * scale)).foregroundStyle(c.tertiary).padding(16)
            } else {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(Array(xlsx.sheets.enumerated()), id: \.offset) { index, sheet in
                            Button { selected = index } label: {
                                Text(sheet.name).font(.system(size: 12 * scale, weight: selected == index ? .semibold : .regular))
                                    .foregroundStyle(selected == index ? c.blue : c.secondary)
                                    .padding(.horizontal, 12).padding(.vertical, 8)
                                    .background(selected == index ? c.blueSoft : c.bgSoft).clipShape(Capsule())
                            }.buttonStyle(.plain)
                        }
                    }.padding(.horizontal, 12).padding(.vertical, 8)
                }
                let sheet = xlsx.sheets[min(selected, xlsx.sheets.count - 1)]
                if sheet.truncatedRows || sheet.truncatedCols {
                    XBanner(text: "表格较大，仅显示前 \(OfficeParsers.maxXlsxRows) 行 × \(OfficeParsers.maxXlsxCols) 列。", kind: .warn).padding(.horizontal, 12)
                }
                ScrollView([.horizontal, .vertical]) {
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(Array(sheet.rows.enumerated()), id: \.offset) { rowIndex, row in
                            HStack(alignment: .top, spacing: 0) {
                                ForEach(Array(row.enumerated()), id: \.offset) { _, cell in
                                    Text(cell).font(.system(size: 12 * scale, weight: rowIndex == 0 ? .semibold : .regular))
                                        .foregroundStyle(c.text).padding(.horizontal, 9).padding(.vertical, 6)
                                        .frame(minWidth: 72, alignment: .leading)
                                        .overlay(Rectangle().fill(c.border).frame(width: 0.5), alignment: .trailing)
                                }
                            }
                            .background(rowIndex == 0 ? c.bgSoft : Color.clear)
                            Rectangle().fill(c.border).frame(height: 0.5)
                        }
                    }
                }
            }
        }
        .onChange(of: xlsx.sheets.count) { _, _ in selected = 0 }
    }
}

struct PptxPreviewView: View {
    let pptx: ParsedPptx
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                if pptx.slides.isEmpty {
                    Text("演示文稿没有可显示的幻灯片。").font(.system(size: 13 * scale)).foregroundStyle(c.tertiary)
                }
                ForEach(pptx.slides, id: \.index) { slide in
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Text("第 \(slide.index) 页").font(.system(size: 11 * scale, weight: .semibold)).foregroundStyle(c.tertiary)
                            Spacer()
                            if slide.empty { Text("空白").font(.system(size: 10 * scale)).foregroundStyle(c.caption) }
                        }
                        if !slide.title.isEmpty {
                            Text(slide.title).font(.system(size: 18 * scale, weight: .semibold)).foregroundStyle(c.text)
                        }
                        ForEach(Array(slide.paragraphs.dropFirst(slide.title.isEmpty ? 0 : 1).enumerated()), id: \.offset) { _, line in
                            Text(line).font(.system(size: 14 * scale)).foregroundStyle(c.secondary)
                        }
                    }
                    .padding(14).frame(maxWidth: .infinity, alignment: .leading)
                    .background(c.surface).clipShape(RoundedRectangle(cornerRadius: 16))
                    .overlay(RoundedRectangle(cornerRadius: 16).stroke(c.border, lineWidth: 0.5))
                }
            }.padding(16)
        }
    }
}

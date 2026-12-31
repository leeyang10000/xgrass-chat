import SwiftUI
import WebKit
import PDFKit
import AVKit
import AVFoundation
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

    private var isMedia: Bool {
        prepared?.kind == "audio" || prepared?.kind == "video"
    }

    var body: some View {
        VStack(spacing: 0) {
            if !isMedia {
                XScreenHeader(title: source.displayName, subtitle: subtitle,
                              onBack: onBack,
                              trailing: AnyView(trailingActions))
            }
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
            MediaPlayerView(
                info: media,
                fallbackKind: prepared.kind,
                name: prepared.displayName,
                shareURL: prepared.fileURL,
                onBack: onBack
            )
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
                PreviewWebView(html: HTMLSanitizer.svgDocument(text), allowScripts: false)
            }
        } else if let url = prepared.fileURL, let image = UIImage(contentsOfFile: url.path) {
            ZoomableLightboxImage(image: image)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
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
            PreviewWebView(html: HTMLSanitizer.htmlDocument(text), allowScripts: true)
        } else if !showSource && PreviewKindClassifier.isSVG(prepared.displayName) {
            PreviewWebView(html: HTMLSanitizer.svgDocument(text), allowScripts: false)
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
                        .background(c.primary).foregroundStyle(c.primaryForeground)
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

// MARK: - Isolated HTML / SVG preview

enum PreviewSandbox {
    static let baseURL = URL(string: "https://xgrass-html-preview.invalid/")!
    static let storageShim = #"<style>:where(html,body){margin:0}</style><script>(function(){function make(){var d={};return{getItem:function(k){return Object.prototype.hasOwnProperty.call(d,k)?d[k]:null},setItem:function(k,v){d[k]=String(v)},removeItem:function(k){delete d[k]},clear:function(){d={}},key:function(i){return Object.keys(d)[i]||null},get length(){return Object.keys(d).length}}}['localStorage','sessionStorage'].forEach(function(n){try{void window[n].getItem('x')}catch(e){try{Object.defineProperty(window,n,{value:make(),configurable:true})}catch(_){}}})})();</script>"#

    static func isAllowedURL(_ url: URL?) -> Bool {
        guard let url else { return false }
        return isAllowedURLString(url.absoluteString)
    }

    static func isAllowedURLString(_ raw: String?) -> Bool {
        let value = (raw ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if value.isEmpty { return false }
        let lower = value.lowercased()
        if lower.hasPrefix("about:") || lower.hasPrefix("data:") || lower.hasPrefix("blob:") { return true }
        let withoutHash = value.split(separator: "#", maxSplits: 1, omittingEmptySubsequences: false)[0]
            .trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        let origin = baseURL.absoluteString.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        return withoutHash.caseInsensitiveCompare(origin) == .orderedSame
    }

    static var storageShimJavaScript: String {
        #"(function(){function make(){var d={};return{getItem:function(k){return Object.prototype.hasOwnProperty.call(d,k)?d[k]:null},setItem:function(k,v){d[k]=String(v)},removeItem:function(k){delete d[k]},clear:function(){d={}},key:function(i){return Object.keys(d)[i]||null},get length(){return Object.keys(d).length}}}['localStorage','sessionStorage'].forEach(function(n){try{void window[n].getItem('x')}catch(e){try{Object.defineProperty(window,n,{value:make(),configurable:true})}catch(_){}}})})();"#
    }

    static func withStorageShim(_ html: String) -> String {
        if let range = html.range(of: "<head[^>]*>", options: [.regularExpression, .caseInsensitive]) {
            var next = html
            next.insert(contentsOf: storageShim, at: range.upperBound)
            return next
        }
        return storageShim + html
    }

    static func withCSP(_ html: String, allowingScripts: Bool) -> String {
        let scripts = allowingScripts
            ? "script-src 'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval' blob:; worker-src blob: 'unsafe-inline';"
            : "script-src 'none';"
        let csp = #"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; \#(scripts) style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'">"#
        if let range = html.range(of: "<head[^>]*>", options: [.regularExpression, .caseInsensitive]) {
            var next = html
            next.insert(contentsOf: csp, at: range.upperBound)
            return next
        }
        return "<!doctype html><html><head><meta charset=\"utf-8\">\(csp)</head><body>\(html)</body></html>"
    }
}

enum HTMLSanitizer {
    static func stripDangerous(_ input: String) -> String {
        var text = input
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
        var html = source
        if html.range(of: "<html", options: .caseInsensitive) == nil {
            html = """
            <!doctype html><html><head><meta charset="utf-8">
            <meta name="viewport" content="width=device-width,initial-scale=1">
            <style>body{font-family:-apple-system;font-size:15px;line-height:1.6;margin:16px;}</style>
            </head><body>\(source)</body></html>
            """
        } else if html.range(of: "<head", options: .caseInsensitive) == nil,
                  let htmlTag = html.range(of: "<html[^>]*>", options: [.regularExpression, .caseInsensitive]) {
            html.insert(contentsOf: "<head></head>", at: htmlTag.upperBound)
        }
        return PreviewSandbox.withCSP(PreviewSandbox.withStorageShim(html), allowingScripts: true)
    }

    static func svgDocument(_ source: String) -> String {
        let svg = stripDangerous(source)
        let wrapped = """
        <!doctype html><html><head><meta charset="utf-8">
        <style>html,body{margin:0;height:100%;display:flex;align-items:center;justify-content:center;background:transparent;}svg{max-width:100%;max-height:100%;height:auto;width:auto;}</style>
        </head><body>\(svg)</body></html>
        """
        return PreviewSandbox.withCSP(wrapped, allowingScripts: false)
    }
}

struct PreviewWebView: UIViewRepresentable {
    let html: String
    var allowScripts: Bool = false

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.defaultWebpagePreferences.allowsContentJavaScript = allowScripts
        config.preferences.javaScriptCanOpenWindowsAutomatically = false
        config.suppressesIncrementalRendering = false
        config.allowsInlineMediaPlayback = true
        if allowScripts {
            config.userContentController.addUserScript(
                WKUserScript(source: PreviewSandbox.storageShimJavaScript, injectionTime: .atDocumentStart, forMainFrameOnly: true)
            )
        }
        let view = WKWebView(frame: .zero, configuration: config)
        view.isOpaque = false
        view.backgroundColor = .clear
        view.scrollView.backgroundColor = .clear
        view.navigationDelegate = context.coordinator
        view.uiDelegate = context.coordinator
        view.allowsLinkPreview = false
        return view
    }

    func updateUIView(_ webView: WKWebView, context: Context) {
        context.coordinator.allowScripts = allowScripts
        if context.coordinator.lastHTML != html {
            context.coordinator.lastHTML = html
            webView.loadHTMLString(html, baseURL: PreviewSandbox.baseURL)
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(allowScripts: allowScripts) }

    final class Coordinator: NSObject, WKNavigationDelegate, WKUIDelegate {
        var lastHTML: String? = nil
        var allowScripts: Bool
        init(allowScripts: Bool) { self.allowScripts = allowScripts }

        func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction,
                     preferences: WKWebpagePreferences,
                     decisionHandler: @escaping (WKNavigationActionPolicy, WKWebpagePreferences) -> Void) {
            preferences.allowsContentJavaScript = allowScripts
            let url = navigationAction.request.url
            if url == nil || PreviewSandbox.isAllowedURL(url) {
                decisionHandler(.allow, preferences)
            } else {
                decisionHandler(.cancel, preferences)
            }
        }

        func webView(_ webView: WKWebView, decidePolicyFor navigationResponse: WKNavigationResponse,
                     decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void) {
            let url = navigationResponse.response.url
            decisionHandler(url == nil || PreviewSandbox.isAllowedURL(url) ? .allow : .cancel)
        }

        func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                     for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
            nil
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

struct PlayerLayerView: UIViewRepresentable {
    let player: AVPlayer

    func makeUIView(context: Context) -> PlayerUIView {
        let view = PlayerUIView()
        view.playerLayer.player = player
        view.playerLayer.videoGravity = .resizeAspect
        view.backgroundColor = .black
        return view
    }

    func updateUIView(_ view: PlayerUIView, context: Context) {
        view.playerLayer.player = player
    }
}

final class PlayerUIView: UIView {
    override class var layerClass: AnyClass { AVPlayerLayer.self }
    var playerLayer: AVPlayerLayer { layer as! AVPlayerLayer }
    override func layoutSubviews() {
        super.layoutSubviews()
        playerLayer.frame = bounds
    }
}

struct MediaPlayerView: View {
    let info: MediaStreamInfo?
    let fallbackKind: String
    var name: String = ""
    var shareURL: URL? = nil
    var onBack: () -> Void = {}
    @State private var player: AVPlayer? = nil
    @State private var playing = false
    @State private var ended = false
    @State private var ready = false
    @State private var current: Double = 0
    @State private var duration: Double = 0
    @State private var scrubbing = false
    @State private var showControls = true
    @State private var locked = false
    @State private var fullscreen = false
    @State private var speed: Float = 1
    @State private var hud: String? = nil
    @State private var savedBrightness: CGFloat?
    @State private var timeObserver: Any? = nil
    @State private var endObserver: NSObjectProtocol? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.xLocale) private var locale

    private var isAudio: Bool { fallbackKind == "audio" }
    private var en: Bool { locale == "en" }
    private let rates: [Float] = [0.5, 0.75, 1, 1.25, 1.5, 2]

    var body: some View {
        GeometryReader { geo in
            let landscape = geo.size.width > geo.size.height
            ZStack {
                c.bg
                Group {
                    if let player, !isAudio {
                        PlayerLayerView(player: player)
                    } else {
                        audioStage
                    }
                }
                .contentShape(Rectangle())
                .gesture(videoGestures(size: geo.size))
                if player != nil && !ready {
                    ProgressView()
                }
                if let hud {
                    Text(hud)
                        .font(.system(size: 14 * scale, weight: .semibold))
                        .foregroundStyle(c.text)
                        .padding(.horizontal, 14).padding(.vertical, 8)
                        .background(c.surface.opacity(0.88), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                }
                if chromeVisible {
                    chrome(landscape: landscape)
                }
            }
            .statusBarHidden(fullscreen && !isAudio)
            .persistentSystemOverlays(fullscreen && !isAudio ? .hidden : .automatic)
            .ignoresSafeArea(edges: fullscreen && !isAudio ? .all : [])
        }
        .onAppear { setup() }
        .onDisappear { teardown() }
        .onChange(of: fullscreen) { _, on in
            applyInterfaceOrientation(landscape: on && !isAudio)
        }
        .task(id: "\(showControls)-\(playing)-\(locked)-\(isAudio)") {
            guard showControls, playing, !isAudio, !locked else { return }
            try? await Task.sleep(nanoseconds: 3_000_000_000)
            if playing && !locked { showControls = false }
        }
        .task(id: hud ?? "") {
            guard let hud, hud != "2.0x" else { return }
            try? await Task.sleep(nanoseconds: 700_000_000)
            self.hud = nil
        }
    }

    private var chromeVisible: Bool {
        isAudio || showControls || !playing || locked
    }

    private var audioStage: some View {
        VStack(spacing: 16) {
            ZStack {
                RoundedRectangle(cornerRadius: 28, style: .continuous).fill(c.blueSoft)
                Image(systemName: "music.note")
                    .font(.system(size: 64, weight: .medium))
                    .foregroundStyle(c.blue)
            }
            .frame(width: 220, height: 220)
            if !name.isEmpty {
                Text(name).font(.system(size: 16 * scale, weight: .semibold))
                    .foregroundStyle(c.text).lineLimit(2).multilineTextAlignment(.center)
                    .padding(.horizontal, 24)
            }
            if player == nil {
                Text("无法建立受控媒体流").font(.system(size: 13 * scale)).foregroundStyle(c.secondary)
            }
        }
    }

    @ViewBuilder
    private func chrome(landscape: Bool) -> some View {
        ZStack {
            VStack(spacing: 0) {
                if !locked {
                    HStack(spacing: 4) {
                        XIconButton(systemName: "chevron.left", label: en ? "Back" : "返回", action: onBack)
                        Text(name).font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                            .lineLimit(1)
                        Spacer(minLength: 8)
                        if let shareURL {
                            ShareLink(item: shareURL) {
                                Image(systemName: "square.and.arrow.up")
                                    .font(.system(size: 16, weight: .medium))
                                    .foregroundStyle(c.text)
                                    .frame(width: 44, height: 44)
                            }
                        }
                    }
                    .padding(.horizontal, 8)
                    .padding(.top, 8)
                    .background(
                        LinearGradient(colors: [c.bg.opacity(0.72), c.bg.opacity(0)], startPoint: .top, endPoint: .bottom)
                    )
                }
                Spacer(minLength: 0)
                if !isAudio && !locked && !playing {
                    Button(action: togglePlay) {
                        Image(systemName: ended ? "arrow.counterclockwise" : "play.fill")
                            .font(.system(size: 28, weight: .semibold))
                            .foregroundStyle(c.text)
                            .frame(width: 64, height: 64)
                            .background(c.surface.opacity(0.82), in: Circle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(ended ? (en ? "Replay" : "重播") : (en ? "Play" : "播放"))
                }
                Spacer(minLength: 0)
                bottomBar()
            }
            if !isAudio && (landscape || fullscreen) {
                HStack {
                    Spacer()
                    XIconButton(
                        systemName: locked ? "lock.fill" : "lock.open",
                        label: locked ? (en ? "Unlock" : "解锁") : (en ? "Lock" : "锁定")
                    ) {
                        locked.toggle()
                        showControls = true
                    }
                }
                .padding(.trailing, 12)
            }
        }
        .allowsHitTesting(true)
    }

    @ViewBuilder
    private func bottomBar() -> some View {
        VStack(spacing: 6) {
            if isAudio {
                Slider(
                    value: Binding(get: { current }, set: { current = $0 }),
                    in: 0...max(duration, 0.001),
                    onEditingChanged: seekEnded
                )
                .tint(c.blue)
                .disabled(duration <= 0)
                HStack {
                    Text(formatClock(current)).font(.system(size: 12 * scale, design: .monospaced)).foregroundStyle(c.tertiary)
                    Spacer()
                    Text(formatClock(duration)).font(.system(size: 12 * scale, design: .monospaced)).foregroundStyle(c.tertiary)
                }
            } else {
                Text("\(formatClock(current)) / \(formatClock(duration))")
                    .font(.system(size: 12 * scale, design: .monospaced))
                    .foregroundStyle(c.text)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Slider(
                    value: Binding(get: { current }, set: { current = $0 }),
                    in: 0...max(duration, 0.001),
                    onEditingChanged: seekEnded
                )
                .tint(c.blue)
                .disabled(duration <= 0)
            }
            if !locked {
                HStack(spacing: 8) {
                    if isAudio {
                        skipButton(-15, "gobackward.15", en ? "Skip back 15 seconds" : "快退 15 秒")
                    }
                    XIconButton(
                        systemName: playing ? "pause.fill" : (ended ? "arrow.counterclockwise" : "play.fill"),
                        label: playing ? (en ? "Pause" : "暂停") : (ended ? (en ? "Replay" : "重播") : (en ? "Play" : "播放")),
                        action: togglePlay
                    )
                    if isAudio {
                        skipButton(15, "goforward.15", en ? "Skip forward 15 seconds" : "快进 15 秒")
                    }
                    Menu {
                        ForEach(rates, id: \.self) { rate in
                            Button(rate == 1 ? (en ? "Normal" : "正常") : String(format: "%gx", rate)) {
                                applySpeed(rate)
                            }
                        }
                    } label: {
                        Text(speed == 1 ? (en ? "Speed" : "倍速") : String(format: "%gx", speed))
                            .font(.system(size: 13 * scale, weight: .semibold))
                            .foregroundStyle(c.blue)
                            .frame(minWidth: 44, minHeight: 44)
                    }
                    if !isAudio {
                        XIconButton(
                            systemName: fullscreen ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right",
                            label: fullscreen ? (en ? "Exit full screen" : "退出全屏") : (en ? "Full screen" : "全屏")
                        ) {
                            fullscreen.toggle()
                        }
                    }
                    Spacer(minLength: 0)
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.bottom, 12)
        .background(
            LinearGradient(colors: [c.bg.opacity(0), c.bg.opacity(0.82)], startPoint: .top, endPoint: .bottom)
        )
    }

    private func skipButton(_ seconds: Double, _ icon: String, _ label: String) -> some View {
        XIconButton(systemName: icon, label: label) { seek(by: seconds) }
    }

    private func videoGestures(size: CGSize) -> some Gesture {
        let tap = TapGesture().onEnded {
            if isAudio || locked { return }
            showControls.toggle()
        }
        let doubleTap = SpatialTapGesture(count: 2).onEnded { event in
            if isAudio || locked { return }
            seek(by: event.location.x < size.width / 2 ? -10 : 10)
            hud = event.location.x < size.width / 2 ? "-10s" : "+10s"
        }
        let drag = DragGesture(minimumDistance: 16).onChanged { value in
            if isAudio || locked { return }
            if value.startLocation.x < 24 { return }
            let dy = value.translation.height
            let dx = value.translation.width
            guard abs(dy) > abs(dx) else { return }
            let frac = (-dy / max(size.height, 1)).clamped(lo: -1, hi: 1)
            if value.startLocation.x < size.width * 0.42 {
                if savedBrightness == nil { savedBrightness = UIScreen.main.brightness }
                let next = (UIScreen.main.brightness + frac).clamped(lo: 0.05, hi: 1)
                UIScreen.main.brightness = next
                hud = en ? "Brightness \(Int(next * 100))%" : "亮度 \(Int(next * 100))%"
            } else if value.startLocation.x > size.width * 0.58 {
                let next = (CGFloat(player?.volume ?? 1) + frac).clamped(lo: 0, hi: 1)
                player?.volume = Float(next)
                hud = en ? "Volume \(Int(next * 100))%" : "音量 \(Int(next * 100))%"
            }
        }
        let pressHold = LongPressGesture(minimumDuration: 0.45)
            .sequenced(before: DragGesture(minimumDistance: 0))
            .onChanged { value in
                guard !isAudio, !locked else { return }
                if case .second(true, _) = value, player?.rate != 2 {
                    player?.rate = 2
                    hud = "2.0x"
                }
            }
            .onEnded { _ in
                guard !isAudio, !locked else { return }
                player?.rate = speed
                if playing { player?.play(); player?.rate = speed }
                if hud == "2.0x" { hud = nil }
            }
        return doubleTap.exclusively(before: tap).simultaneously(with: drag).simultaneously(with: pressHold)
    }

    private func togglePlay() {
        guard let player else { return }
        if ended {
            player.seek(to: .zero)
            ended = false
        }
        if playing { player.pause() } else { player.play(); player.rate = speed }
        playing = player.rate > 0
        showControls = true
    }

    private func seek(by seconds: Double) {
        let next = max(0, min(duration, current + seconds))
        player?.seek(to: CMTime(seconds: next, preferredTimescale: 600))
        current = next
        ended = false
    }

    private func seekEnded(_ editing: Bool) {
        scrubbing = editing
        if !editing {
            player?.seek(to: CMTime(seconds: current, preferredTimescale: 600))
            ended = false
        }
    }

    private func applySpeed(_ rate: Float) {
        speed = rate
        if playing { player?.rate = rate }
        hud = rate == 1 ? (en ? "Normal" : "正常") : String(format: "%gx", rate)
    }

    private func setup() {
        guard let info else { return }
        var options: [String: Any] = [:]
        if !info.headers.isEmpty { options["AVURLAssetHTTPHeaderFieldsKey"] = info.headers }
        let asset = AVURLAsset(url: info.url, options: options)
        let item = AVPlayerItem(asset: asset)
        let next = AVPlayer(playerItem: item)
        next.actionAtItemEnd = .pause
        let interval = CMTime(seconds: 0.25, preferredTimescale: 600)
        timeObserver = next.addPeriodicTimeObserver(forInterval: interval, queue: .main) { time in
            if !scrubbing { current = time.seconds }
            let itemDuration = next.currentItem?.duration
            if let itemDuration, itemDuration.isNumeric, itemDuration.seconds > 0 {
                duration = itemDuration.seconds
                ready = true
            }
        }
        endObserver = NotificationCenter.default.addObserver(
            forName: .AVPlayerItemDidPlayToEndTime,
            object: item,
            queue: .main
        ) { _ in
            playing = false
            ended = true
        }
        player = next
        Task {
            if let loaded = try? await asset.load(.duration), loaded.isNumeric, loaded.seconds > 0 {
                duration = loaded.seconds
                ready = true
            } else {
                ready = true
            }
        }
    }

    private func teardown() {
        if let timeObserver, let player {
            player.removeTimeObserver(timeObserver)
        }
        if let endObserver {
            NotificationCenter.default.removeObserver(endObserver)
        }
        player?.pause()
        player = nil
        timeObserver = nil
        endObserver = nil
        playing = false
        ready = false
        applyInterfaceOrientation(landscape: false)
        if let savedBrightness {
            UIScreen.main.brightness = savedBrightness
        }
    }

    private func applyInterfaceOrientation(landscape: Bool) {
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first else { return }
        let mask: UIInterfaceOrientationMask = landscape ? .landscape : .portrait
        scene.requestGeometryUpdate(.iOS(interfaceOrientations: mask)) { _ in }
    }

    private func formatClock(_ seconds: Double) -> String {
        guard seconds.isFinite, seconds >= 0 else { return "00:00" }
        let total = Int(seconds)
        let h = total / 3600
        let m = (total % 3600) / 60
        let s = total % 60
        if h > 0 { return String(format: "%d:%02d:%02d", h, m, s) }
        return String(format: "%02d:%02d", m, s)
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

private extension CGFloat {
    func clamped(lo: CGFloat, hi: CGFloat) -> CGFloat { min(hi, max(lo, self)) }
}

private extension Double {
    func clamped(lo: Double, hi: Double) -> Double { min(hi, max(lo, self)) }
}

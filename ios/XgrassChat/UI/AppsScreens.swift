import SwiftUI
import UniformTypeIdentifiers
import WebKit

// MARK: - Trusted built-in bridge policy (pure, unit-testable)

enum AppBridgePolicy {
    static let listenerName = "xgrassTasksNative"
    static let typeReady = "xgrass.tasksReady"
    static let typeActive = "xgrass.tasksActive"
    static let typeOpenPreview = "xgrass.openTaskPreview"
    static let typeOpenLibrary = "xgrass.openLibraryTask"
    static let typeOpenKnowledge = "xgrass.openKnowledgeImport"
    static let tasksPrefix = "/apps/release/tasks"
    static let libraryPrefix = "/apps/release/library"
    static let knowledgePrefix = "/apps/release/knowledge"
    static let maxSafeInteger: Int64 = 9_007_199_254_740_991

    /// Path of an app that may use the native bridge, or nil for every other
    /// app. Navigation is scoped by the opened entry, see `allowsNavigation`.
    static func pathPrefix(for appKey: String) -> String? {
        switch appKey {
        case "release:tasks": return tasksPrefix
        case "release:library": return libraryPrefix
        case "release:knowledge": return knowledgePrefix
        default: return nil
        }
    }

    static func bridgePrefix(appKey: String, entry: AppEntry, builtin: Bool) -> String? {
        guard builtin, let prefix = pathPrefix(for: appKey), prefix == entry.pathPrefix else { return nil }
        return prefix
    }

    /// Keeps the WebView inside the opened app. Bridged apps confine their
    /// subframes to the same `/ui/` documents that may reach the bridge.
    static func allowsNavigation(_ rawURL: String, expectedOrigin: String, entry: AppEntry,
                                 bridgePrefix: String?, isSubframe: Bool) -> Bool {
        if rawURL == "about:blank" { return true }
        if isSubframe, let bridgePrefix {
            return isAllowedDocumentURL(rawURL, expectedOrigin: expectedOrigin, pathPrefix: bridgePrefix)
        }
        return AppUrlPolicy.isAllowedAbsoluteURL(rawURL, expectedOrigin: expectedOrigin, pathPrefix: entry.pathPrefix)
    }

    static func isAllowedDocumentURL(_ rawURL: String?, expectedOrigin: String, pathPrefix: String) -> Bool {
        guard let rawURL, !rawURL.isEmpty else { return false }
        guard AppUrlPolicy.isAllowedAbsoluteURL(rawURL, expectedOrigin: expectedOrigin, pathPrefix: pathPrefix) else { return false }
        guard let components = URLComponents(string: rawURL) else { return false }
        let basePath = (URLComponents(string: expectedOrigin)?.percentEncodedPath ?? "").trimmingTrailingSlash()
        return components.percentEncodedPath.hasPrefix(basePath + pathPrefix + "/ui/")
    }

    static func sameOrigin(_ rawOrigin: String, expectedOrigin: String) -> Bool {
        guard let a = URLComponents(string: rawOrigin), let b = URLComponents(string: expectedOrigin),
              let ah = a.host, let bh = b.host else { return false }
        return a.scheme?.lowercased() == b.scheme?.lowercased()
            && ah.lowercased() == bh.lowercased()
            && (a.port ?? 443) == (b.port ?? 443)
    }

    static func securityOriginString(scheme: String, host: String, port: Int?) -> String {
        let defaultPort = scheme.lowercased() == "https" ? 443 : 80
        if let port, port != defaultPort { return "\(scheme)://\(host):\(port)" }
        return "\(scheme)://\(host)"
    }

    /// Strict JSON positive integer: rejects strings, floats, zero, negatives,
    /// overflow and booleans (mirrors Android `positiveInteger`).
    static func positiveInteger(_ value: JSONValue?, max: Int64 = Int64(Int32.max)) -> Int64? {
        guard let value else { return nil }
        guard case .number(let number) = value else { return nil }
        guard number.isFinite, number >= 1, number <= Double(max), number.rounded() == number else { return nil }
        return Int64(number)
    }

    static func validArtifactId(_ raw: String) -> Bool {
        let id = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !id.isEmpty, id.count <= 160 else { return false }
        return id.allSatisfy { ch in
            ch.isASCII && (ch.isLetter || ch.isNumber || ch == "." || ch == "_" || ch == ":" || ch == "-")
        }
    }
}

/// WebView TLS uses the same session pin as native chat. It never trusts every
/// user CA, skips host checks, or falls back to HTTP.
enum AppWebTLS {
    enum Decision: Equatable {
        case systemDefault
        case evaluatePin
        case cancel
    }

    static func hostMatches(challengeHost: String, challengePort: Int, expectedOrigin: String) -> Bool {
        guard let components = URLComponents(string: expectedOrigin.trimmingCharacters(in: .whitespacesAndNewlines)),
              let host = components.host, !host.isEmpty else { return false }
        let scheme = (components.scheme ?? "https").lowercased()
        let expectedPort = components.port ?? (scheme == "https" ? 443 : 80)
        let port = challengePort == 0 ? expectedPort : challengePort
        return challengeHost.caseInsensitiveCompare(host) == .orderedSame && port == expectedPort
    }

    static func decision(challengeHost: String, challengePort: Int, expectedOrigin: String, pinnedPEM: String?) -> Decision {
        guard hostMatches(challengeHost: challengeHost, challengePort: challengePort, expectedOrigin: expectedOrigin) else {
            return .cancel
        }
        let pin = pinnedPEM?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return pin.isEmpty ? .systemDefault : .evaluatePin
    }
}

// MARK: - Apps launchpad

struct ZipDocument: FileDocument {
    static var readableContentTypes: [UTType] { [.zip] }
    var data: Data

    init(data: Data) { self.data = data }
    init(configuration: ReadConfiguration) throws {
        data = configuration.file.regularFileContents ?? Data()
    }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        FileWrapper(regularFileWithContents: data)
    }
}

struct AppsLaunchpadScreen: View {
    @ObservedObject var apps: AppsController
    @ObservedObject var appearance: AppearanceController
    var onClose: () -> Void
    @State private var query = ""
    @State private var category: String? = nil
    @State private var detailApp: AppSummary? = nil
    @State private var showZipImporter = false
    @State private var exportDocument: ZipDocument? = nil
    @State private var exportName = "app.zip"
    @State private var showZipExporter = false
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.xLocale) private var locale

    private var categories: [String] {
        Array(Set(apps.listState.apps.compactMap { $0.category?.isEmpty == false ? $0.category : nil })).sorted()
    }

    private var filtered: [AppSummary] {
        apps.listState.apps.filter { app in
            if let category, app.category != category { return false }
            let q = query.trimmingCharacters(in: .whitespaces).lowercased()
            if q.isEmpty { return true }
            return app.name.lowercased().contains(q) || app.key.lowercased().contains(q)
                || app.localizedName(locale).lowercased().contains(q) || app.description.lowercased().contains(q)
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            XScreenHeader(title: "应用中心", subtitle: "\(apps.listState.apps.count) 个应用", onBack: onClose,
                          trailing: AnyView(HStack(spacing: 2) {
                              XIconButton(systemName: "square.and.arrow.down", label: "导入应用压缩包",
                                          action: { showZipImporter = true })
                              XIconButton(systemName: "arrow.clockwise", label: "刷新列表", action: { apps.refreshList() })
                          }))
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    if let notice = apps.listState.notice { XBanner(text: notice, kind: .success) }
                    if let error = apps.listState.error { XBanner(text: error, kind: .error) }
                    if let error = apps.listState.actionError { XBanner(text: error, kind: .error) }
                    HStack(spacing: 8) {
                        Image(systemName: "magnifyingglass").foregroundStyle(c.tertiary)
                        TextField("搜索应用", text: $query).font(.system(size: 14 * scale)).foregroundStyle(c.text)
                        if !query.isEmpty {
                            Button { query = "" } label: { Image(systemName: "xmark.circle.fill").foregroundStyle(c.tertiary) }.buttonStyle(.plain)
                        }
                    }
                    .padding(.horizontal, 12).frame(minHeight: 44)
                    .background(c.bgSoft).clipShape(RoundedRectangle(cornerRadius: 14))
                    .overlay(RoundedRectangle(cornerRadius: 14).stroke(c.border, lineWidth: 0.5))
                    if !categories.isEmpty {
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 8) {
                                categoryChip("全部", selected: category == nil) { category = nil }
                                ForEach(categories, id: \.self) { item in
                                    categoryChip(categoryTitle(item), selected: category == item) { category = item }
                                }
                            }
                        }
                    }
                    if apps.listState.loading && !apps.listState.loaded && apps.listState.apps.isEmpty {
                        LoadingPane(text: "加载应用列表…")
                    } else if filtered.isEmpty {
                        ContentUnavailableViewSimple(icon: "square.grid.2x2", title: apps.listState.loaded ? "没有匹配的应用" : "尚未加载",
                                                     subtitle: apps.listState.loaded ? "可刷新列表或更换搜索词。" : "点击刷新读取节点应用。")
                    } else {
                        LazyVGrid(columns: columns, spacing: 12) {
                            ForEach(filtered) { app in appCard(app) }
                        }
                    }
                    if !apps.listState.diagnostics.isEmpty {
                        XGroupTitle(text: "诊断")
                        ForEach(Array(apps.listState.diagnostics.enumerated()), id: \.offset) { _, item in
                            XBanner(text: "\(item.path.isEmpty ? (item.key ?? "") : item.path): \(item.message)", kind: .warn)
                        }
                    }
                    Text("关闭应用只释放手机视图并撤销该应用会话，不会停止节点应用；停止应用会停止节点上的运行时。")
                        .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                }
                .padding(16).padding(.bottom, 30)
            }
        }
        .background(c.bg.ignoresSafeArea())
        .onAppear { apps.refreshList() }
        .onChange(of: apps.exportFile) { _, file in
            guard let file else { return }
            exportName = file.fileName
            exportDocument = ZipDocument(data: file.data)
            showZipExporter = true
        }
        .fileImporter(isPresented: $showZipImporter, allowedContentTypes: [.zip], allowsMultipleSelection: false) { result in
            guard case .success(let urls) = result, let url = urls.first else { return }
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            let data = try? Data(contentsOf: url)
            if let data {
                apps.installZip(data: data, fileName: url.lastPathComponent)
            } else {
                apps.reportActionError("读取压缩包失败")
            }
        }
        .fileExporter(isPresented: $showZipExporter,
                      document: exportDocument,
                      contentType: .zip,
                      defaultFilename: exportName) { _ in
            exportDocument = nil
            apps.exportFile = nil
        }
        .sheet(item: $detailApp) { item in
            let live = apps.listState.apps.first { $0.key == item.key } ?? item
            AppDetailSheet(app: live, busy: apps.listState.busyKey == live.key,
                           onOpen: { detailApp = nil; apps.openApp(live.key) },
                           onToggle: { apps.toggleApp(live.key) },
                           onExport: { detailApp = nil; apps.exportZip(live.key) },
                           onUninstall: { purge in detailApp = nil; apps.uninstallApp(live.key, purgeData: purge) })
                .presentationDetents([.medium, .large])
                .presentationDragIndicator(.visible)
        }
    }

    private func categoryChip(_ title: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(.system(size: 12 * scale, weight: selected ? .semibold : .regular))
                .foregroundStyle(selected ? c.blue : c.secondary)
                .padding(.horizontal, 12).padding(.vertical, 7)
                .background(selected ? c.blueSoft : c.bgSoft).clipShape(Capsule())
                .overlay(Capsule().stroke(selected ? c.blueBorder : c.border, lineWidth: 0.5))
        }.buttonStyle(.plain)
    }

    private let columns = [GridItem(.flexible(), spacing: 12), GridItem(.flexible(), spacing: 12)]

    private func categoryTitle(_ key: String) -> String {
        switch key {
        case "system": return "系统"
        case "productivity": return "效率"
        case "tools": return "工具"
        case "devtools": return "开发"
        default: return key
        }
    }

    private func statusColor(_ app: AppSummary) -> Color {
        switch app.status {
        case "running": return c.green
        case "error": return c.red
        default: return c.tertiary
        }
    }

    private func appCard(_ app: AppSummary) -> some View {
        let localized = app.localizedName(locale)
        let title = localized.isEmpty ? app.name : localized
        let busy = apps.listState.busyKey == app.key
        let shape = RoundedRectangle(cornerRadius: UiRadius.md + 4, style: .continuous)
        return Button { apps.openApp(app.key) } label: {
            VStack(alignment: .leading, spacing: 14) {
                AppIconView(icon: app.icon, appKey: app.key, logo: app.logo, size: 52)
                VStack(alignment: .leading, spacing: 5) {
                    Text(title)
                        .font(.system(size: 15 * scale, weight: .semibold)).foregroundStyle(c.text).lineLimit(1)
                    HStack(spacing: 5) {
                        Circle().fill(statusColor(app)).frame(width: 6, height: 6)
                        Text(app.statusLabel).font(.system(size: 11 * scale)).foregroundStyle(statusColor(app))
                        if app.channel == "dev" {
                            Text("DEV").font(.system(size: 9 * scale, weight: .bold)).foregroundStyle(c.amber)
                                .padding(.horizontal, 5).padding(.vertical, 1).background(c.amber.opacity(0.12)).clipShape(Capsule())
                        }
                    }
                }
            }
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(c.surface)
            .clipShape(shape)
            .overlay(shape.stroke(c.border, lineWidth: 0.5))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .overlay(alignment: .topTrailing) {
            if busy {
                ProgressView().tint(c.blue).frame(width: 40, height: 40)
            } else {
                Menu {
                    Button { detailApp = app } label: { Label("详情", systemImage: "info.circle") }
                    Button(role: app.isRunning ? .destructive : nil) { apps.toggleApp(app.key) } label: {
                        Label(app.isRunning ? "停止" : "启动", systemImage: app.isRunning ? "stop.circle" : "play.circle")
                    }
                    .disabled(apps.listState.busyKey != nil)
                } label: {
                    Image(systemName: "ellipsis")
                        .font(.system(size: 15, weight: .semibold)).foregroundStyle(c.tertiary)
                        .frame(width: 40, height: 40).contentShape(Rectangle())
                }
                .accessibilityLabel("更多操作")
            }
        }
    }
}

extension AppSummary {
    var statusLabel: String {
        switch status {
        case "running": return "运行中"
        case "error": return "出错"
        case "uninstalled": return "已卸载"
        default: return "已停止"
        }
    }
}

/// Single app-logo renderer. Everything comes from the Harness: the validated PNG logo (`appKey` + `logo`
/// revision, loaded lazily through `AppLogoLoader`) → the manifest `icon` emoji → `square.grid.2x2`.
/// Emoji paths/URLs are rejected (same rule as desktop `appEmojiIcon`). Old call sites that pass only
/// `icon` keep working and never touch the network.
struct AppIconView: View {
    let icon: String?
    var appKey: String? = nil
    var logo: String? = nil
    var size: CGFloat = 44
    @Environment(\.xAppLogos) private var loader

    static func glyph(_ raw: String?) -> String? {
        let t = raw?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        guard !t.isEmpty, t.count <= 2 else { return nil }
        if t.contains(where: { "\\/.:".contains($0) }) { return nil }
        return t
    }

    var body: some View {
        if let loader, let appKey, !appKey.isEmpty, let rev = AppLogoPolicy.normalizedRev(logo) {
            AppLogoBackedIcon(loader: loader, icon: icon, appKey: appKey, rev: rev, size: size)
                .accessibilityHidden(true)
        } else {
            AppIconPlaceholder(icon: icon, size: size)
                .accessibilityHidden(true)
        }
    }
}

/// Emoji → `square.grid.2x2` fallback on the themed plate. Fixed `size` so swapping in a logo never shifts layout.
struct AppIconPlaceholder: View {
    let icon: String?
    var size: CGFloat = 44
    @Environment(\.xColors) private var c

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.28, style: .continuous)
        ZStack {
            shape.fill(c.blueSoft)
            shape.stroke(c.blueBorder, lineWidth: 0.5)
            if let glyph = AppIconView.glyph(icon) {
                Text(glyph).font(.system(size: size * 0.5))
            } else {
                Image(systemName: "square.grid.2x2")
                    .font(.system(size: size * 0.4, weight: .medium)).foregroundStyle(c.blue)
            }
        }
        .frame(width: size, height: size)
    }
}

/// Keeps the placeholder while the logo loads, then cross-fades to it (instant under Reduce Motion).
/// A cached logo is used immediately so recycled rows never flicker. A failed load just keeps the placeholder.
/// The full-bleed opaque PNG is clipped to the same continuous rounded rect (radius `size * 0.28`) with a
/// 0.5pt `blueBorder` hairline; the `blueSoft` plate is not drawn once the logo is showing.
@MainActor
private struct AppLogoBackedIcon: View {
    @ObservedObject var loader: AppLogoLoader
    let icon: String?
    let appKey: String
    let rev: String
    let size: CGFloat
    @State private var image: UIImage?
    @Environment(\.xColors) private var c
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private struct LoadID: Hashable {
        let key: String
        let rev: String
        let epoch: Int
    }

    init(loader: AppLogoLoader, icon: String?, appKey: String, rev: String, size: CGFloat) {
        self._loader = ObservedObject(wrappedValue: loader)
        self.icon = icon
        self.appKey = appKey
        self.rev = rev
        self.size = size
        self._image = State(initialValue: loader.cachedImage(key: appKey, rev: rev))
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.28, style: .continuous)
        ZStack {
            AppIconPlaceholder(icon: icon, size: size).opacity(image == nil ? 1 : 0)
            if let image {
                Image(uiImage: image)
                    .resizable()
                    .scaledToFill()
                    .frame(width: size, height: size)
                    .clipShape(shape)
                    .transition(.opacity)
            }
            shape.stroke(c.blueBorder, lineWidth: 0.5)
        }
        .frame(width: size, height: size)
        .task(id: LoadID(key: appKey, rev: rev, epoch: loader.epoch)) { await load() }
    }

    private func load() async {
        if let cached = loader.cachedImage(key: appKey, rev: rev) {
            image = cached
            return
        }
        image = nil
        guard let loaded = await loader.load(key: appKey, rev: rev), !Task.isCancelled else { return }
        withAnimation(reduceMotion ? nil : .easeOut(duration: 0.2)) { image = loaded }
    }
}

/// Icon for an app message in the chat timeline. Messages only carry the app key, so the logo revision is
/// looked up from the already-loaded app list; if it is not known (list not loaded, app has no logo, app
/// removed) the emoji fallback is shown and no logo request is made. When the list has not been loaded yet,
/// one list refresh is requested so a later render can pick the revision up.
struct AppMessageIcon: View {
    let appKey: String
    let icon: String?
    var size: CGFloat = 18
    @Environment(\.xAppLogos) private var loader

    var body: some View {
        if let loader {
            Observed(loader: loader, appKey: appKey, icon: icon, size: size)
        } else {
            AppIconView(icon: icon, size: size)
        }
    }

    @MainActor
    private struct Observed: View {
        @ObservedObject var loader: AppLogoLoader
        let appKey: String
        let icon: String?
        let size: CGFloat

        var body: some View {
            AppIconView(icon: icon, appKey: appKey, logo: loader.revision(for: appKey), size: size)
                .task { if !loader.revisionsKnown { loader.requestRevisions() } }
        }
    }
}

private struct AppLogoLoaderKey: EnvironmentKey {
    static var defaultValue: AppLogoLoader? { nil }
}

extension EnvironmentValues {
    var xAppLogos: AppLogoLoader? {
        get { self[AppLogoLoaderKey.self] }
        set { self[AppLogoLoaderKey.self] = newValue }
    }
}

struct AppDetailSheet: View {
    let app: AppSummary
    let busy: Bool
    let onOpen: () -> Void
    let onToggle: () -> Void
    var onExport: () -> Void = {}
    var onUninstall: (Bool) -> Void = { _ in }
    @State private var confirmUninstall = false
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.xLocale) private var locale

    private var title: String {
        let localized = app.localizedName(locale)
        return localized.isEmpty ? app.name : localized
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                HStack(spacing: 14) {
                    AppIconView(icon: app.icon, appKey: app.key, logo: app.logo, size: 60)
                    VStack(alignment: .leading, spacing: 4) {
                        Text(title).font(.system(size: 20 * scale, weight: .semibold)).foregroundStyle(c.text)
                        HStack(spacing: 6) {
                            Circle().fill(app.isRunning ? c.green : c.caption).frame(width: 7, height: 7)
                            Text(app.statusLabel).font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                            if app.builtin {
                                Text("内置").font(.system(size: 10 * scale, weight: .bold)).foregroundStyle(c.tertiary)
                                    .padding(.horizontal, 6).padding(.vertical, 2).background(c.bgSoft).clipShape(Capsule())
                            }
                        }
                    }
                    Spacer(minLength: 0)
                }
                let description = app.localizedDescription(locale)
                if !description.isEmpty {
                    Text(description).font(.system(size: 14 * scale)).foregroundStyle(c.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                VStack(spacing: 0) {
                    infoRow("版本", app.version.isEmpty ? "" : "v\(app.version)")
                    infoRow("分类", app.category ?? "")
                    infoRow("标识", app.key)
                }
                .background(c.bgSoft).clipShape(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous))
                if let error = app.error, !error.isEmpty {
                    XBanner(text: "错误：\(error)", kind: .error)
                }
                if !app.diagnostics.isEmpty {
                    XBanner(text: app.diagnostics.joined(separator: " · "), kind: .warn)
                }
                HStack(spacing: 10) {
                    XButton(text: "打开", kind: .primary) { onOpen() }
                    XButton(text: app.isRunning ? "停止" : "启动", kind: app.isRunning ? .danger : .secondary, enabled: !busy) { onToggle() }
                    if busy { ProgressView().tint(c.blue) }
                    Spacer(minLength: 0)
                }
                if !app.builtin {
                    HStack(spacing: 10) {
                        XButton(text: "导出 zip", kind: .secondary, enabled: !busy) { onExport() }
                        XButton(text: "卸载", kind: .danger, enabled: !busy) { confirmUninstall = true }
                        Spacer(minLength: 0)
                    }
                } else {
                    Text("内置应用不可卸载。")
                        .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                }
            }
            .padding(20)
        }
        .background(c.bg.ignoresSafeArea())
        .confirmationDialog("卸载应用", isPresented: $confirmUninstall, titleVisibility: .visible) {
            Button("保留数据卸载") { onUninstall(false) }
            Button("连同数据卸载", role: .destructive) { onUninstall(true) }
            Button("取消", role: .cancel) {}
        } message: {
            Text("卸载会移除节点上的应用文件；「连同数据卸载」还会永久删除该应用数据，且无法恢复。")
        }
    }

    @ViewBuilder
    private func infoRow(_ label: String, _ value: String) -> some View {
        if !value.isEmpty {
            HStack {
                Text(label).font(.system(size: 13 * scale)).foregroundStyle(c.tertiary)
                Spacer(minLength: 12)
                Text(value).font(.system(size: 13 * scale)).foregroundStyle(c.text).lineLimit(1).truncationMode(.middle)
            }
            .padding(.horizontal, 14).padding(.vertical, 11)
        }
    }
}

// MARK: - App viewer

struct AppViewerScreen: View {
    @ObservedObject var apps: AppsController
    @ObservedObject var chat: ChatController
    let host: AppWebHost
    let tasksActive: Bool
    var onOpenTask: (Int) -> Void
    var onOpenLibrary: (Int) -> Void
    var onOpenKnowledge: (String) -> Void

    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        VStack(spacing: 0) {
            switch apps.viewerState {
            case .closed:
                EmptyView()
            case .opening(let key, let name, _):
                header(title: name ?? key, onClose: { apps.closeView() }, trailing: nil)
                LoadingPane(text: "正在打开应用…")
                Spacer()
            case .closing(let key, let name, _):
                header(title: name ?? key, onClose: {}, trailing: nil)
                LoadingPane(text: "正在关闭应用…")
                Spacer()
            case .failed(let key, let name, let message, _, _):
                header(title: name ?? key ?? "应用", onClose: { apps.closeView() }, trailing: nil)
                ContentUnavailableViewSimple(icon: "exclamationmark.triangle", title: "应用打开失败", subtitle: message)
                HStack(spacing: 10) {
                    XButton(text: "关闭", kind: .secondary) { apps.closeView() }
                    XButton(text: "重试", kind: .primary) { apps.retryFailed() }
                }
                Spacer()
            case .showing(let key, let name, let openId, let generation, let origin, let entry, let builtin, let pinnedCertPEM):
                header(title: name, onClose: { apps.closeView() }, trailing: AnyView(
                    HStack(spacing: 2) {
                        XIconButton(systemName: "arrow.clockwise", label: "刷新应用", action: { apps.refreshActiveApp() })
                    }))
                AppWKWebView(
                    openId: openId,
                    generation: generation,
                    appKey: key,
                    origin: origin,
                    entry: entry,
                    builtin: builtin,
                    pinnedCertPEM: pinnedCertPEM,
                    dataStore: host.dataStore,
                    host: host,
                    isStillValid: {
                        if case .showing(let k, _, let id, let gen, _, _, _, _) = apps.viewerState {
                            return k == key && id == openId && gen == generation
                        }
                        return false
                    },
                    isActive: { tasksActive },
                    onOpenTask: onOpenTask,
                    onOpenLibrary: onOpenLibrary,
                    onOpenKnowledge: onOpenKnowledge,
                    pendingLibraryTask: { key == "release:library" ? apps.consumePendingLibraryTask() : nil },
                    pendingKnowledgeArtifact: { key == "release:knowledge" ? apps.consumePendingKnowledgeArtifact() : nil },
                    onLoadFailed: { message in apps.failView(openId: openId, message: message) }
                )
                .id(openId)
            }
        }
        .background(c.bg.ignoresSafeArea())
    }

    @ViewBuilder
    private func header(title: String, onClose: @escaping () -> Void, trailing: AnyView?) -> some View {
        HStack(spacing: 6) {
            XIconButton(systemName: "chevron.left", label: "关闭应用", action: onClose)
            Text(title).font(.system(size: 16 * scale, weight: .semibold)).foregroundStyle(c.text).lineLimit(1)
            Spacer()
            if let trailing { trailing }
        }
        .padding(.horizontal, 4).frame(minHeight: 52).background(c.bg)
    }
}

struct AppWKWebView: UIViewRepresentable {
    let openId: Int64
    let generation: Int64
    let appKey: String
    let origin: String
    let entry: AppEntry
    let builtin: Bool
    let pinnedCertPEM: String?
    let dataStore: WKWebsiteDataStore
    let host: AppWebHost
    let isStillValid: () -> Bool
    let isActive: () -> Bool
    let onOpenTask: (Int) -> Void
    let onOpenLibrary: (Int) -> Void
    let onOpenKnowledge: (String) -> Void
    let pendingLibraryTask: () -> Int?
    let pendingKnowledgeArtifact: () -> String?
    let onLoadFailed: (String) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = dataStore
        config.defaultWebpagePreferences.allowsContentJavaScript = true
        config.preferences.javaScriptCanOpenWindowsAutomatically = false
        config.allowsInlineMediaPlayback = true
        config.limitsNavigationsToAppBoundDomains = false
        let controller = WKUserContentController()
        if AppBridgePolicy.bridgePrefix(appKey: appKey, entry: entry, builtin: builtin) != nil {
            let shim = """
            (function(){
              if (window.xgrassTasksNative) return;
              var bridge = {
                onmessage: null,
                postMessage: function(message) {
                  window.webkit.messageHandlers[`\(AppBridgePolicy.listenerName)`].postMessage(String(message));
                }
              };
              Object.defineProperty(window, 'xgrassTasksNative', { value: bridge, configurable: false, writable: false });
            })();
            """
            controller.addUserScript(WKUserScript(source: shim, injectionTime: .atDocumentStart, forMainFrameOnly: true))
            controller.add(context.coordinator, name: AppBridgePolicy.listenerName)
        }
        config.userContentController = controller
        let view = WKWebView(frame: .zero, configuration: config)
        view.navigationDelegate = context.coordinator
        view.uiDelegate = context.coordinator
        view.allowsBackForwardNavigationGestures = false
        view.allowsLinkPreview = false
        view.isOpaque = true
        context.coordinator.webView = view
        host.attach(view)
        let full = origin.trimmingCharacters(in: .whitespacesAndNewlines).trimmingTrailingSlash() + entry.relativeURL
        if let url = URL(string: full) {
            view.load(URLRequest(url: url))
        } else {
            onLoadFailed("应用地址无效")
        }
        return view
    }

    func updateUIView(_ webView: WKWebView, context: Context) {
        context.coordinator.parent = self
        context.coordinator.syncActive()
    }

    static func dismantleUIView(_ webView: WKWebView, coordinator: Coordinator) {
        webView.stopLoading()
        webView.navigationDelegate = nil
        webView.uiDelegate = nil
        webView.configuration.userContentController.removeAllScriptMessageHandlers()
        coordinator.webView = nil
    }

    final class Coordinator: NSObject, WKNavigationDelegate, WKUIDelegate, WKScriptMessageHandler {
        var parent: AppWKWebView
        weak var webView: WKWebView?
        private var ready = false
        private var lastFocusSeq: Int64 = 0

        init(_ parent: AppWKWebView) {
            self.parent = parent
        }

        private var bridgePrefix: String? {
            AppBridgePolicy.bridgePrefix(appKey: parent.appKey, entry: parent.entry, builtin: parent.builtin)
        }
        private var expectedOrigin: String { parent.origin.trimmingCharacters(in: .whitespacesAndNewlines).trimmingTrailingSlash() }

        func syncActive() {
            guard ready, parent.builtin, parent.isStillValid(), let webView else { return }
            let message = JSONValue.obj([("type", .string(AppBridgePolicy.typeActive)), ("active", .bool(parent.isActive()))])
            evaluate("window.xgrassTasksNative && window.xgrassTasksNative.onmessage && window.xgrassTasksNative.onmessage({data: JSON.stringify(\(message.text()) )});", webView: webView)
        }

        private func post(_ message: JSONValue) {
            guard ready, parent.isStillValid(), let webView else { return }
            evaluate("window.xgrassTasksNative && window.xgrassTasksNative.onmessage && window.xgrassTasksNative.onmessage({data: JSON.stringify(\(message.text()))});", webView: webView)
        }

        private func evaluate(_ script: String, webView: WKWebView) {
            DispatchQueue.main.async {
                webView.evaluateJavaScript(script, completionHandler: nil)
            }
        }

        func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
            guard message.name == AppBridgePolicy.listenerName else { return }
            guard let webView, message.frameInfo.isMainFrame else { return }
            guard parent.builtin, parent.isStillValid() else { return }
            guard let pathPrefix = bridgePrefix,
                  AppBridgePolicy.isAllowedDocumentURL(webView.url?.absoluteString, expectedOrigin: expectedOrigin, pathPrefix: pathPrefix) else { return }
            let origin = message.frameInfo.securityOrigin
            let originText = AppBridgePolicy.securityOriginString(scheme: origin.protocol, host: origin.host, port: origin.port == 0 ? nil : origin.port)
            guard AppBridgePolicy.sameOrigin(originText, expectedOrigin: expectedOrigin) else { return }
            guard let text = message.body as? String, let payload = JSONValue.parse(text) else { return }
            let type = payload.str("type")
            switch type {
            case AppBridgePolicy.typeReady:
                ready = true
                syncActive()
                if parent.appKey == "release:library", let taskId = parent.pendingLibraryTask(), taskId > 0 {
                    post(JSONValue.obj([("type", .string(AppBridgePolicy.typeOpenLibrary)), ("taskId", .number(Double(taskId)))]))
                }
                if parent.appKey == "release:knowledge", let artifact = parent.pendingKnowledgeArtifact(), AppBridgePolicy.validArtifactId(artifact) {
                    post(JSONValue.obj([("type", .string("xgrass.knowledgePendingArtifact")), ("artifactId", .string(artifact.trimmingCharacters(in: .whitespacesAndNewlines)))]))
                }
            case AppBridgePolicy.typeOpenPreview:
                guard ready, parent.isActive() else { return }
                guard let taskId = AppBridgePolicy.positiveInteger(payload["taskId"]) else { return }
                if payload.has("focusSeq") {
                    guard let focus = AppBridgePolicy.positiveInteger(payload["focusSeq"], max: AppBridgePolicy.maxSafeInteger) else { return }
                    if focus <= lastFocusSeq { return }
                    lastFocusSeq = focus
                }
                parent.onOpenTask(Int(taskId))
            case AppBridgePolicy.typeOpenLibrary:
                guard ready, parent.isActive(), pathPrefix == AppBridgePolicy.tasksPrefix else { return }
                guard let taskId = AppBridgePolicy.positiveInteger(payload["taskId"]) else { return }
                parent.onOpenLibrary(Int(taskId))
            case AppBridgePolicy.typeOpenKnowledge:
                guard ready, parent.isActive(), pathPrefix == AppBridgePolicy.libraryPrefix else { return }
                let artifact = payload.str("artifactId").trimmingCharacters(in: .whitespacesAndNewlines)
                guard AppBridgePolicy.validArtifactId(artifact) else { return }
                parent.onOpenKnowledge(artifact)
            default: break
            }
        }

        func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
            guard let url = navigationAction.request.url else { decisionHandler(.cancel); return }
            let allowed = AppBridgePolicy.allowsNavigation(
                url.absoluteString, expectedOrigin: expectedOrigin, entry: parent.entry,
                bridgePrefix: bridgePrefix, isSubframe: navigationAction.targetFrame?.isMainFrame == false)
            decisionHandler(allowed ? .allow : .cancel)
        }

        func webView(_ webView: WKWebView, decidePolicyFor navigationResponse: WKNavigationResponse, decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void) {
            if let http = navigationResponse.response as? HTTPURLResponse, http.statusCode >= 400 {
                decisionHandler(.cancel)
                return
            }
            decisionHandler(.allow)
        }

        func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
            let ns = error as NSError
            if ns.domain == NSURLErrorDomain && ns.code == NSURLErrorCancelled { return }
            presentFailure(error)
        }

        func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
            presentFailure(error)
        }

        func webView(_ webView: WKWebView, didReceive challenge: URLAuthenticationChallenge, completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
            guard challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust,
                  let trust = challenge.protectionSpace.serverTrust else {
                completionHandler(.performDefaultHandling, nil)
                return
            }
            let host = challenge.protectionSpace.host
            let port = challenge.protectionSpace.port
            switch AppWebTLS.decision(challengeHost: host, challengePort: port, expectedOrigin: expectedOrigin, pinnedPEM: parent.pinnedCertPEM) {
            case .systemDefault:
                completionHandler(.performDefaultHandling, nil)
            case .cancel:
                parent.onLoadFailed("应用页面证书主机与节点地址不一致。")
                completionHandler(.cancelAuthenticationChallenge, nil)
            case .evaluatePin:
                if TLSMaterial.evaluate(trust: trust, host: host, pinnedPEM: parent.pinnedCertPEM) {
                    completionHandler(.useCredential, URLCredential(trust: trust))
                } else {
                    parent.onLoadFailed("节点证书与当前会话钉扎不匹配。请重新连接节点后再打开应用。")
                    completionHandler(.cancelAuthenticationChallenge, nil)
                }
            }
        }

        func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
            parent.onLoadFailed("应用渲染进程已终止，请重新打开。")
        }

        func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
            nil
        }

        func webView(_ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping () -> Void) {
            completionHandler()
        }

        func webView(_ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping (Bool) -> Void) {
            completionHandler(false)
        }

        func webView(_ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String, defaultText: String?, initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping (String?) -> Void) {
            completionHandler(nil)
        }

        private func presentFailure(_ error: Error) {
            let ns = error as NSError
            let certificateCodes: Set<Int> = [NSURLErrorServerCertificateUntrusted, NSURLErrorServerCertificateHasBadDate,
                NSURLErrorServerCertificateHasUnknownRoot, NSURLErrorServerCertificateNotYetValid]
            if ns.domain == NSURLErrorDomain && certificateCodes.contains(ns.code) {
                parent.onLoadFailed("节点证书不受系统信任。请重新连接节点以使用会话钉扎，或为节点配置系统受信证书。")
            } else {
                parent.onLoadFailed("加载应用页面失败：\(error.localizedDescription)")
            }
        }
    }
}

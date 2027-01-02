import SwiftUI

enum SettingsPage: String, CaseIterable, Identifiable {
    case appearance, models, search, general, voice, auth, browser, desktop, proxy, skills, mcp, notifications, about, opensource
    var id: String { rawValue }
    var title: String {
        switch self {
        case .auth: return "鉴权"
        case .appearance: return "外观"
        case .models: return "模型"
        case .search: return "搜索"
        case .general: return "通用"
        case .voice: return "语音助手"
        case .browser: return "浏览器"
        case .desktop: return "桌面"
        case .proxy: return "代理"
        case .skills: return "技能"
        case .mcp: return "MCP"
        case .notifications: return "后台提醒"
        case .about: return "关于"
        case .opensource: return "开源"
        }
    }
    var icon: String {
        switch self {
        case .auth: return "key.horizontal"
        case .appearance: return "paintpalette"
        case .models: return "cpu"
        case .search: return "magnifyingglass"
        case .general: return "gearshape"
        case .voice: return "waveform"
        case .browser: return "globe"
        case .desktop: return "desktopcomputer"
        case .proxy: return "link"
        case .skills: return "puzzlepiece.extension"
        case .mcp: return "wrench.and.screwdriver"
        case .notifications: return "bell"
        case .about: return "info.circle"
        case .opensource: return "doc.text"
        }
    }
    var requiresNode: Bool {
        switch self {
        case .auth, .appearance, .voice, .notifications, .about, .opensource: return false
        default: return true
        }
    }
}

struct SettingsScreen: View {
    @ObservedObject var connections: ConnectionController
    @ObservedObject var appearance: AppearanceController
    @ObservedObject var settings: SettingsRepository
    @ObservedObject var pushManager: PushManager
    let session: SessionInfo?
    @ObservedObject var reveal: ThemeRevealController
    let onClose: () -> Void

    @State private var page: SettingsPage? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        ZStack {
            c.bg.ignoresSafeArea()
            if let page {
                pageView(page)
            } else {
                directory
            }
        }
        .onChange(of: session?.generation) { _, _ in page = nil }
    }

    private var directory: some View {
        VStack(spacing: 0) {
            XScreenHeader(title: "设置", subtitle: session.map { "正在配置：\($0.label)" },
                          onBack: onClose,
                          trailing: AnyView(XIconButton(systemName: "xmark", label: "关闭设置", action: onClose)))
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    if let session {
                        HStack(spacing: 10) {
                            Image(systemName: "server.rack").foregroundStyle(c.blue)
                            VStack(alignment: .leading, spacing: 1) {
                                Text(session.label).font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                                Text(session.hasRelay ? "账号节点 · 中继可用" : session.source).font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                            }
                            Spacer()
                        }
                        .padding(12).background(c.bgSoft).clipShape(RoundedRectangle(cornerRadius: UiRadius.group))
                    }
                    VStack(spacing: 0) {
                        ForEach(Array(SettingsPage.allCases.enumerated()), id: \.element.id) { index, item in
                            if index > 0 { XDivider() }
                            Button {
                                page = item
                            } label: {
                                XSettingRow(title: item.title, icon: item.icon) {
                                    HStack(spacing: 6) {
                                        if item.requiresNode && session == nil {
                                            Text("需连接节点").font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                                        }
                                        Image(systemName: "chevron.right").font(.system(size: 12, weight: .semibold)).foregroundStyle(c.caption)
                                    }
                                }.contentShape(Rectangle())
                            }.buttonStyle(.plain)
                            .disabled(item.requiresNode && session == nil)
                            .opacity(item.requiresNode && session == nil ? 0.55 : 1)
                        }
                    }
                    .background(c.surface).clipShape(RoundedRectangle(cornerRadius: UiRadius.group))
                    .overlay(RoundedRectangle(cornerRadius: UiRadius.group).stroke(c.border, lineWidth: 0.5))
                    Text(session == nil ? "鉴权、外观、语音助手、后台提醒与关于可离线查看；语音助手只保存在本机。其余设置需要连接节点。" : "节点设置保存在「\(session?.label ?? "")」上，会影响使用同一节点的其他客户端。语音助手只保存在本机，不会同步。")
                        .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                }
                .padding(16)
            }
        }
    }

    @ViewBuilder
    private func pageView(_ page: SettingsPage) -> some View {
        VStack(spacing: 0) {
            XScreenHeader(title: page.title,
                          subtitle: page.requiresNode ? (session.map { "正在配置：\($0.label)" } ?? "需要连接节点") : nil,
                          onBack: { self.page = nil })
            if page.requiresNode && session == nil {
                XBanner(text: "请先连接节点后再配置此项。", kind: .warn).padding(16)
                Spacer()
            } else {
                switch page {
                case .auth: AuthSettingsPage(connections: connections, session: session)
                case .appearance: AppearanceSettingsPage(appearance: appearance, settings: settings, reveal: reveal)
                case .models: ModelsSettingsPage(settings: settings)
                case .search: SearchSettingsPage(settings: settings)
                case .general: GeneralSettingsPage(settings: settings, appearance: appearance)
                case .voice: VoiceSettingsPage(settings: settings, api: settings.currentApi(), locale: appearance.state.locale)
                case .browser: BrowserSettingsPage(settings: settings)
                case .desktop: DesktopSettingsPage(settings: settings)
                case .proxy: ProxySettingsPage(settings: settings)
                case .skills: SkillsSettingsPage(settings: settings)
                case .mcp: McpSettingsPage(settings: settings)
                case .notifications: NotificationsSettingsPage(pushManager: pushManager)
                case .about: AboutSettingsPage(connections: connections, session: session, pushManager: pushManager, appearance: appearance)
                case .opensource: OpensourceSettingsPage()
                }
            }
        }
    }
}

// MARK: - Shared page helpers

struct OpensourceSettingsPage: View {
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    private var notices: String {
        guard let url = Bundle.main.url(forResource: "THIRD_PARTY_NOTICES", withExtension: "md"),
              let text = try? String(contentsOf: url, encoding: .utf8) else {
            return "Third-party notices unavailable."
        }
        return text
    }

    var body: some View {
        SettingsPageScroll {
            SettingsGroup {
                Text(notices)
                    .font(.system(size: 12 * scale))
                    .foregroundStyle(c.text)
                    .textSelection(.enabled)
                    .padding(14)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            Text("Geist 字体按 SIL OFL 1.1 分发；许可证全文与第三方声明随安装包打包。")
                .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
        }
    }
}

struct SettingsPageScroll<Content: View>: View {
    @ViewBuilder var content: Content
    @Environment(\.xColors) private var c
    var body: some View {
        ScrollView { VStack(alignment: .leading, spacing: 14) { content }.padding(16).padding(.bottom, 30) }
            .scrollDismissesKeyboard(.immediately)
            .background(c.bg)
    }
}

struct SettingsGroup<Content: View>: View {
    @ViewBuilder var content: Content
    @Environment(\.xColors) private var c
    var body: some View {
        VStack(spacing: 0) { content }
            .background(c.surface)
            .clipShape(RoundedRectangle(cornerRadius: UiRadius.group))
            .overlay(RoundedRectangle(cornerRadius: UiRadius.group).stroke(c.border, lineWidth: 0.5))
    }
}

struct SettingsToast: View {
    let text: String
    var kind: XBanner.Kind = .success
    var body: some View { XBanner(text: text, kind: kind) }
}

func friendlyError(_ error: Error) -> String {
    if let e = error as? XgrassError { return e.message.isEmpty ? "操作失败" : e.message }
    if let e = error as? ServerError { return e.message }
    return error.localizedDescription
}

// MARK: - 1 Auth

struct AuthSettingsPage: View {
    @ObservedObject var connections: ConnectionController
    let session: SessionInfo?
    @State private var keys: [JSONValue] = []
    @State private var loading = false
    @State private var error: String? = nil
    @State private var newName = ""
    @State private var newToken = ""
    @State private var created: CreatedNodeKey? = nil
    @State private var createdCopied = false
    @State private var busy = false
    @State private var renameTarget: JSONValue? = nil
    @State private var renameDraft = ""
    @State private var revokeTarget: JSONValue? = nil
    @State private var notice: String? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        SettingsPageScroll {
            if let notice { XBanner(text: notice, kind: .success) }
            if let error { XBanner(text: error, kind: .error) }
            XBanner(text: "节点会保留一把初始化中继密钥（不可删除），只用于远程访问，不锁局域网。局域网未添加其他用户密钥前可免密连接。新 Key 只显示一次。", kind: .info)
            XGroupTitle(text: "账号")
            SettingsGroup {
                if let account = connections.account {
                    SettingsInfoLine(label: "邮箱", value: account.user.email)
                        .padding(.horizontal, 14).padding(.vertical, 10)
                    XDivider()
                    SettingsInfoLine(label: "服务器", value: account.serverURL)
                        .padding(.horizontal, 14).padding(.vertical, 10)
                } else {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("未登录").font(.system(size: 14 * scale, weight: .medium)).foregroundStyle(c.text)
                        Text("节点直连仍可管理本机节点 Key。").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                    }
                    .padding(.horizontal, 14).padding(.vertical, 12)
                }
                if let session {
                    XDivider()
                    SettingsInfoLine(label: "当前节点", value: session.label)
                        .padding(.horizontal, 14).padding(.vertical, 10)
                }
            }
            if session == nil {
                XBanner(text: "连接节点后可查看与管理节点 API Key。", kind: .warn)
            } else {
                XGroupTitle(text: "创建节点 API Key")
                SettingsGroup {
                    VStack(alignment: .leading, spacing: 8) {
                        if let key = created {
                            CreatedKeyView(created: key, copied: $createdCopied,
                                           onClaim: { token in
                                Task {
                                    let err = await connections.claimKey(token)
                                    if let err { self.error = err } else {
                                        notice = "已认领到账号"
                                        created = nil
                                    }
                                }
                            }, onDismiss: {
                                created = nil
                                createdCopied = false
                            })
                        } else {
                            XFieldLabel(text: "密钥名称", hint: "例如 iPhone")
                            XTextField(placeholder: "密钥名称", text: $newName, enabled: !busy, onSubmit: { createKey() })
                            XFieldLabel(text: "API Key", hint: "留空则自动生成；手填须为字母或数字")
                            XTextField(placeholder: "留空则自动生成", text: $newToken, secure: true, enabled: !busy, onSubmit: { createKey() })
                            XButton(text: busy ? "创建中…" : "创建 API Key", kind: .primary, enabled: !busy) {
                                createKey()
                            }
                        }
                    }
                    .padding(14)
                }
                XGroupTitle(text: "节点 Key 列表")
                if loading {
                    LoadingPane(text: "读取节点 Key…")
                } else if keys.isEmpty {
                    SettingsGroup {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("暂无节点 Key").font(.system(size: 14 * scale, weight: .medium)).foregroundStyle(c.text)
                            Text("创建后会出现在这里。若无法读取列表，请检查当前节点凭据权限。")
                                .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                        }
                        .padding(.horizontal, 14).padding(.vertical, 16)
                    }
                } else {
                    SettingsGroup {
                        ForEach(Array(keys.enumerated()), id: \.offset) { index, key in
                            if index > 0 { XDivider() }
                            let name = key.str("name", key.str("id"))
                            let revoked = key.strOrNull("revoked_at") != nil
                            let isRelayDefault = key.bool("default") && !revoked
                            let subtitle: String = {
                                var parts = [key.str("id")]
                                if isRelayDefault { parts.append("仅用于远程访问，不影响局域网") }
                                if revoked { parts.append("已撤销") }
                                return parts.joined(separator: " · ")
                            }()
                            XSettingRow(title: name, subtitle: subtitle) {
                                HStack(spacing: 6) {
                                    if isRelayDefault {
                                        AuthKeyKindBadge(text: "中继默认", tone: .relay)
                                    } else if revoked {
                                        AuthKeyKindBadge(text: "已撤销", tone: .revoked)
                                    }
                                    if !revoked && !key.bool("default") {
                                        Button("重命名") {
                                            renameTarget = key
                                            renameDraft = name
                                        }.font(.system(size: 12 * scale)).foregroundStyle(c.blue)
                                        Button("撤销") { revokeTarget = key }
                                            .font(.system(size: 12 * scale)).foregroundStyle(c.red)
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Text("本机只保存连接所用的 Key；列表中的元数据不会返回明文令牌。忘记本机记录不会撤销远端节点 Key。")
                .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
        }
        .task(id: session?.generation) {
            created = nil
            createdCopied = false
            newName = ""
            newToken = ""
            notice = nil
            error = nil
            await loadKeys()
        }
        .onAppear { Task { if connections.claimedKeys.isEmpty { await connections.refreshKeys() } } }
        .alert("重命名节点 Key", isPresented: Binding(get: { renameTarget != nil }, set: { if !$0 { renameTarget = nil } })) {
            TextField("新名称", text: $renameDraft)
            Button("取消", role: .cancel) { renameTarget = nil }
            Button("保存") {
                if let target = renameTarget {
                    Task { await renameKey(target, name: renameDraft) }
                }
                renameTarget = nil
            }
        }
        .confirmationDialog("撤销该节点 Key？", isPresented: Binding(get: { revokeTarget != nil }, set: { if !$0 { revokeTarget = nil } }), titleVisibility: .visible) {
            Button("撤销 Key", role: .destructive) {
                if let target = revokeTarget { Task { await revokeKey(target) } }
                revokeTarget = nil
            }
            Button("取消", role: .cancel) { revokeTarget = nil }
        } message: {
            Text("撤销后使用该 Key 的其他客户端会立即失效。")
        }
    }

    private func describeCreateKeyError(_ error: XgrassError) -> String {
        switch error.code {
        case "invalid_token": return "API Key 格式无效，须为字母或数字"
        case "token_conflict": return "该 API Key 已存在"
        default: return error.message
        }
    }

    private func loadKeys() async {
        guard let session, session.generation == connections.nodeManager.current?.generation,
              let api = connections.nodeManager.current?.api else { keys = []; return }
        loading = true
        error = nil
        defer { loading = false }
        do {
            let payload = try await api.requestJSON("GET", "/api/node/keys") ?? .object([:])
            if connections.nodeManager.isCurrent(session.generation) {
                keys = payload.objects("keys")
            }
        } catch let e as XgrassError {
            error = e.message
            if e.isNodeAuthRejected, connections.nodeManager.isCurrent(session.generation) {
                connections.nodeManager.reportAuthFailure(session.generation, status: 401)
            }
        } catch { self.error = friendlyError(error) }
    }

    private func createKey() {
        let name = newName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { error = "请填写密钥名称"; return }
        guard let session = connections.nodeManager.current, session.generation == (self.session?.generation ?? -1) else { return }
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                var body: JSONValue = ["name": .string(name)]
                let customToken = newToken.trimmingCharacters(in: .whitespacesAndNewlines)
                if !customToken.isEmpty { body.set("token", .string(customToken)) }
                let payload = try await session.api.requestJSON("POST", "/api/node/keys", body: body)
                guard connections.nodeManager.isCurrent(session.generation) else { return }
                guard let payload, let token = payload.strOrNull("token"), !token.isEmpty else {
                    throw XgrassError.node("节点未返回新 Key 令牌", code: "invalid_response")
                }
                let key = payload.obj("key")
                let id = key?.str("id") ?? ""
                let keyName = key?.str("name", name) ?? name
                created = CreatedNodeKey(id: id, name: keyName, token: token)
                createdCopied = false
                newName = ""
                newToken = ""
                await loadKeys()
            } catch let e as XgrassError {
                if e.isNodeAuthRejected, connections.nodeManager.isCurrent(session.generation) {
                    connections.nodeManager.reportAuthFailure(session.generation, status: 401)
                }
                error = describeCreateKeyError(e)
            } catch { self.error = friendlyError(error) }
        }
    }

    private func renameKey(_ target: JSONValue, name: String) async {
        guard let session = connections.nodeManager.current else { return }
        let id = target.str("id")
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { error = "请输入新名称"; return }
        do {
            let body: JSONValue = ["name": .string(trimmed)]
            _ = try await session.api.requestJSON("PATCH", "/api/node/keys/\(ServerAPI.encodeComponent(id))", body: body)
            notice = "已重命名"
            await loadKeys()
        } catch { self.error = friendlyError(error) }
    }

    private func revokeKey(_ target: JSONValue) async {
        guard let session = connections.nodeManager.current else { return }
        let id = target.str("id")
        do {
            _ = try await session.api.requestJSON("DELETE", "/api/node/keys/\(ServerAPI.encodeComponent(id))")
            notice = "已撤销节点 Key"
            await loadKeys()
        } catch { self.error = friendlyError(error) }
    }
}

private enum AuthKeyBadgeTone {
    case relay, revoked
}

private struct AuthKeyKindBadge: View {
    let text: String
    let tone: AuthKeyBadgeTone
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        Text(text)
            .font(.system(size: 10 * scale, weight: .medium))
            .foregroundStyle(foreground)
            .lineLimit(1)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(background, in: Capsule())
            .overlay(Capsule().stroke(border, lineWidth: 0.5))
            .accessibilityLabel(text)
    }

    private var foreground: Color {
        switch tone {
        case .relay: return c.blue
        case .revoked: return c.red
        }
    }

    private var background: Color {
        switch tone {
        case .relay: return c.blueSoft
        case .revoked: return c.red.opacity(0.12)
        }
    }

    private var border: Color {
        switch tone {
        case .relay: return c.blueBorder
        case .revoked: return c.red.opacity(0.28)
        }
    }
}

struct CreatedKeyView: View {
    let created: CreatedNodeKey
    @Binding var copied: Bool
    let onClaim: (String) -> Void
    let onDismiss: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            XBanner(text: "已创建「\(created.name)」，请立即复制保存；关闭后不再显示。", kind: .warn)
            HStack(spacing: 8) {
                Text(created.token).font(.system(size: 11 * scale, design: .monospaced))
                    .foregroundStyle(c.text).textSelection(.enabled).lineLimit(3)
                Spacer(minLength: 0)
                Button(copied ? "已复制" : "复制") {
                    UIPasteboard.general.string = created.token
                    copied = true
                }.font(.system(size: 12 * scale, weight: .medium)).foregroundStyle(c.blue)
            }
            .padding(10).background(c.codeBg).clipShape(RoundedRectangle(cornerRadius: 8))
            HStack {
                Button("认领到账号") { onClaim(created.token) }
                    .font(.system(size: 12 * scale, weight: .medium)).foregroundStyle(c.blue)
                Spacer()
                Button("我已保存，关闭展示") { onDismiss() }
                    .font(.system(size: 12 * scale, weight: .medium)).foregroundStyle(c.tertiary)
            }
        }
    }
}

// MARK: - 2 Appearance

struct AppearanceSettingsPage: View {
    @ObservedObject var appearance: AppearanceController
    @ObservedObject var settings: SettingsRepository
    @ObservedObject var reveal: ThemeRevealController
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.xLocale) private var locale

    private func persist(_ field: String, _ value: JSONValue) {
        Task { _ = try? await settings.applyAppearance([field: value]) }
    }

    private func triggerReveal() {
        reveal.capture()
    }

    var body: some View {
        SettingsPageScroll {
            Text("外观保存在本机，并同步到当前节点，内置应用会跟随主题、配色与字号。")
                .font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
            SettingsGroup {
                XSelectRow(label: "主题", options: [("system", "跟随系统"), ("light", "亮色"), ("dark", "暗色")],
                           value: appearance.state.theme.rawValue) { next in
                    triggerReveal()
                    let theme = ThemeMode(rawValue: next) ?? AppearanceDefaults.theme
                    appearance.setTheme(theme)
                    persist("theme", .string(theme.rawValue))
                }
                XDivider()
                XSelectRow(label: "语言", options: [("zh", "中文"), ("en", "English")], value: appearance.state.locale) { next in
                    appearance.setLocale(next)
                    persist("locale", .string(next))
                }
                XDivider()
                HStack(spacing: 12) {
                    Text("界面字号").font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                    Spacer()
                    Button {
                        let next = appearance.state.fontSize - 1
                        appearance.setFontSize(next)
                        persist("fontSize", .number(Double(appearance.state.fontSize)))
                    } label: {
                        Image(systemName: "minus").frame(width: 44, height: 44).background(c.bgSoft).clipShape(Circle())
                    }.buttonStyle(.plain).disabled(appearance.state.fontSize <= 12)
                        .accessibilityLabel("减小界面字号")
                    Text("\(appearance.state.fontSize)").font(.system(size: 16 * scale, weight: .semibold)).foregroundStyle(c.text).frame(minWidth: 28)
                    Button {
                        let next = appearance.state.fontSize + 1
                        appearance.setFontSize(next)
                        persist("fontSize", .number(Double(appearance.state.fontSize)))
                    } label: {
                        Image(systemName: "plus").frame(width: 44, height: 44).background(c.bgSoft).clipShape(Circle())
                    }.buttonStyle(.plain).disabled(appearance.state.fontSize >= 20)
                        .accessibilityLabel("增大界面字号")
                }
                .padding(.horizontal, 14).padding(.vertical, 8)
                XDivider()
                XSelectRow(
                    label: "聊天字号",
                    hint: "调整对话正文与内置应用的文字大小。",
                    options: AppearanceDefaults.chatFontSizes.map { ("\($0)", "\($0) px") },
                    value: "\(appearance.state.chatFontSize)"
                ) { next in
                    guard let size = Int(next) else { return }
                    appearance.setChatFontSize(size)
                }
            }
            SettingsGroup {
                VStack(alignment: .leading, spacing: 10) {
                    Text("配色").font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 88), spacing: 10)], spacing: 10) {
                        ForEach(PaletteId.allCases, id: \.self) { palette in
                            let selected = appearance.state.palette == palette
                            let light = XTheme.colors(dark: false, palette: palette)
                            let dark = XTheme.colors(dark: true, palette: palette)
                            Button {
                                guard !selected else { return }
                                triggerReveal()
                                appearance.setPalette(palette)
                                persist("palette", .string(palette.rawValue))
                            } label: {
                                VStack(spacing: 6) {
                                    ZStack {
                                        RoundedRectangle(cornerRadius: UiRadius.xs)
                                            .fill(light.bg)
                                            .frame(width: 26, height: 26)
                                            .overlay(RoundedRectangle(cornerRadius: UiRadius.xs).fill(light.blue.opacity(0.85)).padding(6))
                                            .overlay(RoundedRectangle(cornerRadius: UiRadius.xs).stroke(c.border, lineWidth: 0.5))
                                        RoundedRectangle(cornerRadius: UiRadius.xs)
                                            .fill(dark.bg)
                                            .frame(width: 26, height: 26)
                                            .overlay(RoundedRectangle(cornerRadius: UiRadius.xs).fill(dark.blue.opacity(0.85)).padding(6))
                                            .overlay(RoundedRectangle(cornerRadius: UiRadius.xs).stroke(c.border, lineWidth: 0.5))
                                            .offset(x: 8, y: 4)
                                    }
                                    .frame(width: 44, height: 36)
                                    Text(locale == "en" ? palette.labelEn : palette.labelZh)
                                        .font(.system(size: 12 * scale, weight: selected ? .semibold : .regular))
                                        .foregroundStyle(selected ? c.blue : c.secondary)
                                }
                                .padding(.vertical, 8).frame(maxWidth: .infinity)
                                .background(selected ? c.blueSoft : c.bgSoft)
                                .clipShape(RoundedRectangle(cornerRadius: UiRadius.group))
                                .overlay(RoundedRectangle(cornerRadius: UiRadius.group).stroke(selected ? c.blueBorder : c.border, lineWidth: 0.5))
                            }.buttonStyle(.plain)
                              .accessibilityLabel(locale == "en" ? palette.labelEn : palette.labelZh)
                              .accessibilityAddTraits(selected ? .isSelected : [])
                        }
                    }
                }
                .padding(14)
            }

            SettingsGroup {
                VStack(alignment: .leading, spacing: 6) {
                    Text("预览").font(.system(size: 11 * scale, weight: .semibold)).foregroundStyle(c.tertiary)
                    HStack {
                        Spacer()
                        Text("示例消息随设置实时预览")
                            .font(.system(size: CGFloat(appearance.state.chatFontSize)))
                            .foregroundStyle(c.userBubbleForeground)
                            .padding(.horizontal, 15).padding(.vertical, 11)
                            .background(c.userBubble).clipShape(RoundedRectangle(cornerRadius: UiMetrics.userBubbleRadius, style: .continuous))
                    }
                    Text("Xgrass 节点回复使用正文样式，支持 Markdown 流式输出。")
                        .font(.system(size: CGFloat(appearance.state.chatFontSize)))
                        .foregroundStyle(c.text)
                        .padding(.horizontal, 15).padding(.vertical, 11)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(c.surfaceStrong)
                        .clipShape(RoundedRectangle(cornerRadius: UiRadius.bubble, style: .continuous))
                }
                .padding(14)
            }
            Text("界面字号控制顶部栏、设置与内置应用（12–20）。聊天字号只影响对话正文（12–18，默认 15）。")
                .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
        }
    }
}

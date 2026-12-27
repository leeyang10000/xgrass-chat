import SwiftUI

private enum ConnectionRoute: String {
    case home, other, auth
}

struct ConnectionScreen: View {
    @ObservedObject var connections: ConnectionController
    @ObservedObject var nodeManager: NodeSessionManager
    var onClose: (() -> Void)?

    @State private var route: ConnectionRoute = .home
    @State private var authReturn: ConnectionRoute = .home
    @State private var showManualForm = false
    @State private var editingManual: ManualNode? = nil
    @State private var showLogoutConfirm = false
    @State private var manualToDelete: ManualNode? = nil
    @State private var lanToForget: (String, String)? = nil

    @Environment(\.xColors) private var c

    var body: some View {
        ZStack {
            LoginGridBackground(dark: c.dark)
            switch route {
            case .auth:
                AuthClaimView(connections: connections, onBack: { route = authReturn }, onRequireLogin: { route = .home })
            case .other:
                OtherConnectionsView(
                    connections: connections,
                    nodeManager: nodeManager,
                    backLabel: connections.account == nil ? "返回登录" : "返回",
                    onBack: { route = .home },
                    onOpenAuth: { authReturn = .other; route = .auth },
                    onAddManual: { editingManual = nil; showManualForm = true },
                    onEditManual: { editingManual = $0; showManualForm = true },
                    onDeleteManual: { manualToDelete = $0 },
                    onForgetLan: { lanToForget = $0 }
                )
            case .home:
                homeContent
            }

            if let prompt = connections.lanPrompt {
                Color.black.opacity(0.4).ignoresSafeArea()
                LanKeyDialog(connections: connections, prompt: prompt)
                    .zIndex(21)
            }
        }
        .sheet(item: Binding(
            get: { connections.certPrompt },
            set: { if $0 == nil { connections.resolveCertPrompt(trust: false) } }
        )) { prompt in
            CertTrustSheet(prompt: prompt, connections: connections)
                .presentationDetents([.medium])
                .presentationDragIndicator(.visible)
                .interactiveDismissDisabled()
        }
        .sheet(isPresented: $showManualForm) {
            ManualNodeForm(connections: connections, editing: editingManual, onDone: { showManualForm = false })
        }
        .alert("退出 Server 账号？", isPresented: $showLogoutConfirm) {
            Button("取消", role: .cancel) {}
            Button("退出", role: .destructive) { Task { await connections.logout() } }
        } message: {
            Text("退出会注销当前会话并解绑本设备通知；账号建立的节点连接会断开，独立局域网与手填直连不受影响。")
        }
        .confirmationDialog("忘记局域网设备？", isPresented: Binding(
            get: { lanToForget != nil },
            set: { if !$0 { lanToForget = nil } }
        ), titleVisibility: .visible) {
            Button("忘记并删除本机 Key", role: .destructive) {
                if let id = lanToForget?.0 { connections.forgetLanBinding(id) }
                lanToForget = nil
            }
            Button("取消", role: .cancel) { lanToForget = nil }
        } message: {
            Text("只删除本机保存的绑定与 API Key；不会撤销节点 Key，不影响手填与账号记录。")
        }
        .confirmationDialog("删除手填节点？", isPresented: Binding(
            get: { manualToDelete != nil },
            set: { if !$0 { manualToDelete = nil } }
        ), titleVisibility: .visible) {
            Button("删除", role: .destructive) {
                if let node = manualToDelete { connections.forgetManualNode(node) }
                manualToDelete = nil
            }
            Button("取消", role: .cancel) { manualToDelete = nil }
        } message: {
            Text("只删除本机保存的手填节点记录，不会撤销远端节点 Key。")
        }
    }

    @ViewBuilder
    private var homeContent: some View {
        if connections.account == nil {
            LoginView(
                connections: connections,
                embedded: nodeManager.info != nil,
                onOther: { route = .other },
                onClose: nodeManager.info != nil ? onClose : nil
            )
        } else {
            AccountDevicesView(
                connections: connections,
                nodeManager: nodeManager,
                embedded: nodeManager.info != nil,
                onClose: nodeManager.info != nil ? onClose : nil,
                onOther: { route = .other },
                onAuth: { authReturn = .home; route = .auth },
                onLogout: { showLogoutConfirm = true }
            )
        }
    }
}

// MARK: - Login (aligned with Android LoginView)

private struct LoginView: View {
    @ObservedObject var connections: ConnectionController
    var embedded: Bool
    var onOther: () -> Void
    var onClose: (() -> Void)?

    @State private var mode = "login"
    @State private var email = ""
    @State private var password = ""
    @State private var invite = ""
    @State private var error: String? = nil
    @State private var toast: String? = nil
    @State private var showServerEdit = false
    @State private var serverDraft = ""
    @State private var serverError: String? = nil
    @State private var testBusy = false
    @State private var testOk: Bool? = nil
    @State private var testMessage: String? = nil
    @State private var draftTestBusy = false
    @State private var draftTestOk: Bool? = nil
    @State private var draftTestMessage: String? = nil
    @State private var didInitURL = false
    @FocusState private var focused: Field?

    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    private enum Field { case email, password, invite, server }
    private var busy: Bool { connections.accountBusy }

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .topTrailing) {
                ScrollView {
                    VStack(spacing: 0) {
                        BrandMark(size: 56)
                        Spacer().frame(height: 10)
                        Text("Xgrass")
                            .font(.system(size: 18 * scale, weight: .semibold))
                            .foregroundStyle(c.text)
                            .accessibilityIdentifier("login-brand-title")
                        Spacer().frame(height: 22)

                        if connections.restoring || connections.connectingText != nil {
                            HStack(spacing: 8) {
                                ProgressView().tint(c.blue).controlSize(.small)
                                Text(connections.connectingText ?? "正在连接上次的节点…")
                                    .font(.system(size: 12 * scale))
                                    .foregroundStyle(c.muted)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.bottom, 14)
                        }

                        fieldLabel("邮箱")
                        XTextField(placeholder: "name@example.com", text: $email, keyboard: .emailAddress,
                                   enabled: !busy, submitLabel: .next, onSubmit: { focused = .password },
                                   textContentType: .username)
                            .focused($focused, equals: .email)
                            .padding(.top, 4)
                            .onChange(of: email) { _, _ in error = nil }

                        Spacer().frame(height: 10)
                        fieldLabel("密码")
                        XTextField(placeholder: mode == "register" ? "至少 8 个字符" : "密码", text: $password,
                                   secure: true, enabled: !busy,
                                   submitLabel: mode == "register" ? .next : .done,
                                   onSubmit: { if mode == "register" { focused = .invite } else { submit() } },
                                   textContentType: .password)
                            .focused($focused, equals: .password)
                            .padding(.top, 4)
                            .onChange(of: password) { _, _ in error = nil }

                        if mode == "register" {
                            Spacer().frame(height: 10)
                            fieldLabel("邀请码（必填）")
                            XTextField(placeholder: "XG-XXXXXXXX", text: $invite, enabled: !busy,
                                       submitLabel: .done, onSubmit: submit)
                                .focused($focused, equals: .invite)
                                .padding(.top, 4)
                                .onChange(of: invite) { _, _ in error = nil }
                        }

                        Spacer().frame(height: 14)
                        XButton(text: busy ? (mode == "login" ? "正在登录…" : "正在注册…") : (mode == "login" ? "登录" : "注册"),
                                kind: .primary, enabled: !busy, fullWidth: true, action: submit)

                        Spacer().frame(height: 8)
                        XButton(text: testBusy ? "正在测试…" : "测试连接", kind: .secondary,
                                enabled: !busy && !testBusy, fullWidth: true) {
                            testBusy = true
                            testMessage = nil
                            Task {
                                await connections.testServer()
                                testBusy = false
                                if let health = connections.serverHealth {
                                    testOk = health.ok
                                    testMessage = health.ok ? "Server 可达（\(health.latencyMs) ms）" : "无法连接 Server：\(health.error ?? "未知错误")"
                                }
                            }
                        }
                        if let testMessage {
                            Text(testMessage)
                                .font(.system(size: 12 * scale))
                                .foregroundStyle(testOk == true ? c.muted : c.danger)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(.top, 4)
                        }

                        Spacer().frame(height: 8)
                        Button {
                            switchMode(mode == "login" ? "register" : "login")
                        } label: {
                            Text(mode == "register" ? "已有账号？返回登录" : "没有账号？注册")
                                .font(.system(size: 13 * scale))
                                .foregroundStyle(c.blue)
                                .padding(8)
                        }
                        .buttonStyle(.plain)
                        .disabled(busy)

                        if AppConfig.isDebug {
                            Spacer().frame(height: 6)
                            Button { showServerEdit.toggle() } label: {
                                Text(showServerEdit ? "收起 Server 地址" : "Server 地址")
                                    .font(.system(size: 12 * scale))
                                    .foregroundStyle(c.muted)
                                    .padding(6)
                            }
                            .buttonStyle(.plain)
                            .disabled(busy)
                            if showServerEdit { serverEditor }
                        }

                        Spacer().frame(height: 14)
                        Rectangle().fill(c.border).frame(height: 1)
                        Spacer().frame(height: 12)
                        XButton(text: "选择其他连接方式", kind: .secondary, enabled: !busy, fullWidth: true, action: onOther)
                        Spacer().frame(height: 24)
                    }
                    .padding(.horizontal, 24)
                    .padding(.vertical, 24)
                    .frame(maxWidth: .infinity, minHeight: geo.size.height)
                    .frame(maxWidth: .infinity)
                }
                .scrollDismissesKeyboard(.interactively)

                if embedded, let onClose {
                    XIconButton(systemName: "xmark", label: "关闭连接面板", size: 40, tint: c.secondary, action: onClose)
                        .padding(.trailing, 8)
                        .padding(.top, 8)
                }
            }
        }
        .onAppear {
            if !didInitURL {
                serverDraft = connections.effectiveServerURL
                didInitURL = true
            }
        }
        .onChange(of: connections.notice) { _, message in
            if let message, !message.isEmpty { showToast(message); connections.notice = nil }
        }
        .onChange(of: connections.lastError) { _, message in
            if let message, !message.isEmpty { showToast(message); connections.clearAccountError() }
        }
        .overlay(alignment: .bottom) {
            if let toast {
                Text(toast)
                    .font(.system(size: 13 * scale))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 16).padding(.vertical, 10)
                    .background(Color.black.opacity(0.78))
                    .clipShape(Capsule())
                    .padding(.bottom, 28)
                    .transition(.opacity)
            }
        }
        .animation(.easeInOut(duration: 0.15), value: toast)
    }

    private func fieldLabel(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 12 * scale))
            .foregroundStyle(c.muted)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private var serverEditor: some View {
        VStack(alignment: .leading, spacing: 6) {
            XTextField(placeholder: AppConfig.productionServerURL, text: $serverDraft, keyboard: .URL,
                       enabled: !busy, submitLabel: .done)
                .focused($focused, equals: .server)
            XButton(text: draftTestBusy ? "正在测试…" : "测试草稿地址", kind: .secondary,
                    enabled: !busy && !draftTestBusy, fullWidth: true) {
                draftTestBusy = true
                draftTestMessage = nil
                Task {
                    await connections.testServer(serverDraft)
                    draftTestBusy = false
                    if let health = connections.serverHealth {
                        draftTestOk = health.ok
                        draftTestMessage = health.ok ? "草稿地址可达（\(health.latencyMs) ms）" : "草稿地址无法连接：\(health.error ?? "未知错误")"
                    }
                }
            }
            if let draftTestMessage {
                Text(draftTestMessage)
                    .font(.system(size: 12 * scale))
                    .foregroundStyle(draftTestOk == true ? c.muted : c.danger)
            }
            XButton(text: "保存 Server 地址", kind: .secondary, enabled: !busy, fullWidth: true) {
                _ = applyDraftIfNeeded()
            }
            Text("当前：\(connections.effectiveServerURL)。Debug 可修改唯一地址（HTTPS；回环地址可用 HTTP）；修改后需要重新登录，Release 固定正式地址。")
                .font(.system(size: 11 * scale)).foregroundStyle(c.muted)
            if let serverError { XBanner(text: serverError, kind: .error) }
        }
        .padding(.top, 4)
    }

    private func switchMode(_ next: String) {
        guard !busy else { return }
        mode = next
        password = ""
        invite = ""
        error = nil
    }

    private func applyDraftIfNeeded() -> String? {
        guard AppConfig.isDebug else { return nil }
        let current = connections.effectiveServerURL
        if serverDraft.trimmingCharacters(in: .whitespacesAndNewlines).trimmingCharacters(in: CharacterSet(charactersIn: "/")) == current {
            return nil
        }
        do {
            try connections.setDebugServerOverride(serverDraft)
            serverDraft = connections.effectiveServerURL
            serverError = nil
            return nil
        } catch {
            serverError = error.localizedDescription
            return error.localizedDescription
        }
    }

    private func submit() {
        guard !busy else { return }
        if email.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            showToast("请输入邮箱"); focused = .email; return
        }
        if password.isEmpty {
            showToast("请输入密码"); focused = .password; return
        }
        if mode == "register" && invite.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            showToast("请输入邀请码"); focused = .invite; return
        }
        if let serverErr = applyDraftIfNeeded() {
            showToast(serverErr); focused = .server; return
        }
        error = nil
        focused = nil
        Task {
            let result: String?
            if mode == "register" {
                result = await connections.register(email: email, password: password, inviteCode: invite)
            } else {
                result = await connections.login(email: email, password: password)
            }
            if let result { showToast(result) }
            else {
                password = ""
            }
        }
    }

    private func showToast(_ message: String) {
        toast = message
        Task {
            try? await Task.sleep(nanoseconds: 1_800_000_000)
            if toast == message { toast = nil }
        }
    }
}

// MARK: - Account devices (aligned with Android AccountDevicesView)

private struct AccountDevicesView: View {
    @ObservedObject var connections: ConnectionController
    @ObservedObject var nodeManager: NodeSessionManager
    var embedded: Bool
    var onClose: (() -> Void)?
    var onOther: () -> Void
    var onAuth: () -> Void
    var onLogout: () -> Void

    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    private var session: SessionInfo? { nodeManager.info }
    private var keys: [ClaimedKey] { connections.claimedKeys }
    private var checking: Bool {
        connections.restoring || connections.keysLoading && keys.isEmpty || connections.connectingKeyId != nil
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                HStack(alignment: .center, spacing: 8) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("账号与设备")
                            .font(.system(size: 16 * scale, weight: .semibold))
                            .foregroundStyle(c.text)
                        if let email = connections.account?.user.email {
                            Text(email).font(.system(size: 12 * scale)).foregroundStyle(c.muted).lineLimit(1)
                        }
                    }
                    Spacer()
                    Button(action: onLogout) {
                        Text("退出登录").font(.system(size: 13 * scale)).foregroundStyle(c.danger).padding(8)
                    }.buttonStyle(.plain).disabled(connections.accountBusy)
                    if embedded, let onClose {
                        XIconButton(systemName: "xmark", label: "关闭连接面板", size: 40, tint: c.secondary, action: onClose)
                    }
                }
                .frame(minHeight: 52)

                if embedded, let session {
                    Text("当前设备：\(session.label)\(sourceSuffix(session.source))")
                        .font(.system(size: 12 * scale)).foregroundStyle(c.muted)
                    Spacer().frame(height: 6)
                }

                if checking {
                    HStack(spacing: 8) {
                        ProgressView().tint(c.blue).controlSize(.small)
                        Text(connections.connectingText ?? (connections.keysLoading ? "正在检查连接…" : "正在连接…"))
                            .font(.system(size: 12 * scale)).foregroundStyle(c.muted)
                    }
                    .padding(.vertical, 10)
                }

                if connections.lastError != nil || connections.keysError != nil, !checking {
                    VStack(spacing: 8) {
                        XButton(text: "重试", kind: .primary, fullWidth: true) {
                            Task { await connections.restoreSession() }
                        }
                        XButton(text: "前往鉴权", kind: .secondary, fullWidth: true, action: onAuth)
                        XButton(text: "选择其他连接方式", kind: .secondary, fullWidth: true, action: onOther)
                    }
                    .padding(.bottom, 10)
                }

                Spacer().frame(height: 8)
                Text("账号设备").font(.system(size: 16 * scale, weight: .semibold)).foregroundStyle(c.text)
                Spacer().frame(height: 6)

                if connections.keysLoading && keys.isEmpty {
                    Text("正在加载账号设备…").font(.system(size: 12 * scale)).foregroundStyle(c.muted).padding(.vertical, 8)
                } else if keys.isEmpty {
                    if connections.keysError != nil {
                        Text("账号设备加载失败，请点击重试。").font(.system(size: 12 * scale)).foregroundStyle(c.muted).padding(.vertical, 8)
                    } else {
                        Text("账号下暂无可用设备。请前往鉴权认领节点 Key，或选择其他连接方式。")
                            .font(.system(size: 12 * scale)).foregroundStyle(c.muted).padding(.vertical, 8)
                        XButton(text: "前往鉴权认领 Key", kind: .primary, fullWidth: true, action: onAuth)
                        Spacer().frame(height: 8)
                        XButton(text: "选择其他连接方式", kind: .secondary, fullWidth: true, action: onOther)
                    }
                } else {
                    if connections.lastError == nil, !checking, session == nil, keys.count > 1 {
                        Text("请选择要连接的设备").font(.system(size: 12 * scale)).foregroundStyle(c.muted).padding(.bottom, 6)
                    }
                    VStack(spacing: 6) {
                        ForEach(keys) { key in
                            claimedRow(key)
                        }
                    }
                }

                Spacer().frame(height: 14)
                HStack {
                    Button(action: onOther) {
                        Text("其他连接方式")
                            .font(.system(size: 13 * scale))
                            .foregroundStyle(c.muted)
                            .underline()
                            .padding(.vertical, 8).padding(.horizontal, 4)
                    }.buttonStyle(.plain)
                    Spacer()
                    Button(action: onAuth) {
                        HStack(spacing: 2) {
                            Text("设置").font(.system(size: 13 * scale)).foregroundStyle(c.secondary).underline()
                            Image(systemName: "chevron.right").font(.system(size: 11)).foregroundStyle(c.tertiary)
                            Text("鉴权").font(.system(size: 13 * scale)).foregroundStyle(c.secondary).underline()
                        }
                        .padding(.horizontal, 4).frame(minHeight: 48)
                    }.buttonStyle(.plain)
                }
                Spacer().frame(height: 28)
            }
            .padding(.horizontal, 16)
        }
        .onAppear {
            connections.startLanScan()
            Task { await connections.restoreSession() }
        }
    }

    private func claimedRow(_ key: ClaimedKey) -> some View {
        let current = session != nil && session?.harnessId == key.harnessId &&
            (session?.source == "relay" || session?.source == "claimed-relay" || session?.source == "claimed" ||
             session?.source == "account-lan" || session?.source == "account-manual")
        let connecting = connections.connectingKeyId == key.id
        return Button {
            Task { await connections.connectClaimedNode(key) }
        } label: {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(key.displayName).font(.system(size: 16 * scale)).foregroundStyle(c.text).lineLimit(1)
                    Text(claimedSubtitle(key)).font(.system(size: 12 * scale)).foregroundStyle(c.muted).lineLimit(1)
                }
                Spacer()
                if current {
                    VStack(alignment: .trailing, spacing: 1) {
                        Text("已连接").font(.system(size: 13 * scale, weight: .medium)).foregroundStyle(c.brand)
                        Text(sourceLabel(session?.source)).font(.system(size: 11 * scale)).foregroundStyle(c.muted)
                    }
                } else if connecting {
                    Text(connections.connectingText ?? "连接中").font(.system(size: 13 * scale)).foregroundStyle(c.blue)
                } else {
                    Text("连接").font(.system(size: 13 * scale)).foregroundStyle(c.blue).padding(6)
                }
            }
            .padding(.horizontal, 12).padding(.vertical, 8)
            .frame(minHeight: 56)
            .background(current ? c.blueSoft.opacity(0.45) : c.surface)
            .clipShape(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous)
                .stroke(current ? c.blue.opacity(0.35) : c.border, lineWidth: 0.5))
        }
        .buttonStyle(.plain)
        .disabled(connecting || connections.connectingKeyId != nil)
    }

    private func claimedSubtitle(_ key: ClaimedKey) -> String {
        if let endpoint = key.relayEndpoint, !endpoint.isEmpty {
            return "中继 · \(endpoint.replacingOccurrences(of: "https://", with: ""))"
        }
        switch key.relayStatus {
        case "disabled", "unsupported": return "仅局域网（远程访问未开启）"
        case "connecting": return "中继连接中"
        case "offline", "revoked": return "中继离线"
        default: return String(key.harnessId.suffix(12))
        }
    }

    private func sourceSuffix(_ source: String) -> String {
        switch source {
        case "relay", "claimed-relay": return " · 中继"
        case "account-lan", "claimed", "lan": return " · 局域网"
        case "account-manual", "manual": return " · 手填"
        default: return ""
        }
    }

    private func sourceLabel(_ source: String?) -> String {
        switch source {
        case "relay", "claimed-relay": return "中继"
        case "account-manual", "manual": return "手填"
        default: return "局域网"
        }
    }
}

// MARK: - Auth claim

private struct AuthClaimView: View {
    @ObservedObject var connections: ConnectionController
    var onBack: () -> Void
    var onRequireLogin: () -> Void
    @State private var claimInput = ""
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Button(action: onBack) {
                    HStack(spacing: 2) {
                        Image(systemName: "chevron.left").font(.system(size: 16, weight: .medium))
                        Text("返回").font(.system(size: 14 * scale, weight: .medium))
                    }.foregroundStyle(c.blue).padding(.horizontal, 4).frame(minHeight: 48)
                }.buttonStyle(.plain)
                Spacer()
                Text("鉴权").font(.system(size: 16 * scale, weight: .semibold)).foregroundStyle(c.text)
                Spacer()
                Color.clear.frame(width: 64, height: 1)
            }
            .padding(.horizontal, 12)
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    if connections.account == nil {
                        Text("认领节点 Key 需要先登录 Server 账号。").font(.system(size: 13 * scale)).foregroundStyle(c.secondary)
                        XButton(text: "前往登录", kind: .primary, fullWidth: true, action: onRequireLogin)
                    } else {
                        Text("输入节点生成的 API Key，节点会出现在账号认领列表。")
                            .font(.system(size: 13 * scale)).foregroundStyle(c.secondary)
                        XTextField(placeholder: "xg_ 开头的节点 API Key", text: $claimInput, secure: true)
                        XButton(text: connections.claiming ? "认领中…" : "认领到账号",
                                kind: .primary, enabled: !connections.claiming && !claimInput.trimmingCharacters(in: .whitespaces).isEmpty,
                                fullWidth: true) {
                            let key = claimInput
                            Task {
                                if let err = await connections.claimKey(key) {
                                    connections.lastError = err
                                } else {
                                    claimInput = ""
                                    onBack()
                                }
                            }
                        }
                        if let error = connections.keysError {
                            XBanner(text: error, kind: .error)
                        }
                    }
                }
                .padding(16)
            }
        }
    }
}

// MARK: - Other connections

private struct OtherConnectionsView: View {
    @ObservedObject var connections: ConnectionController
    @ObservedObject var nodeManager: NodeSessionManager
    var backLabel: String
    var onBack: () -> Void
    var onOpenAuth: () -> Void
    var onAddManual: () -> Void
    var onEditManual: (ManualNode) -> Void
    var onDeleteManual: (ManualNode) -> Void
    var onForgetLan: ((String, String)) -> Void

    @State private var lanInfo = false
    @State private var manualInfo = false
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                HStack {
                    Button(action: onBack) {
                        HStack(spacing: 2) {
                            Image(systemName: "chevron.left").font(.system(size: 16, weight: .medium))
                            Text(backLabel).font(.system(size: 14 * scale, weight: .medium))
                        }.foregroundStyle(c.blue).padding(.horizontal, 4).frame(minHeight: 48)
                    }.buttonStyle(.plain)
                    Spacer()
                    Text("其他连接方式").font(.system(size: 16 * scale, weight: .semibold)).foregroundStyle(c.text)
                }
                .frame(minHeight: 56)

                sectionHeader("局域网", infoOpen: lanInfo, onInfo: { lanInfo.toggle() }) {
                    HStack {
                        if connections.lanScanning {
                            Text("扫描中").font(.system(size: 12 * scale)).foregroundStyle(c.muted)
                        }
                        Button("刷新") { connections.refreshLanScan() }
                            .font(.system(size: 13 * scale)).foregroundStyle(c.blue)
                            .padding(.horizontal, 10).padding(.vertical, 12)
                    }
                }
                if lanInfo {
                    Text("节点需开启 LAN + TLS 才会出现在这里。自动发现只接收系统广播线索，不发送 API Key，也不会自动连接或切换节点。")
                        .font(.system(size: 12 * scale)).foregroundStyle(c.muted)
                        .padding(.horizontal, 8).padding(.vertical, 6)
                }
                if let error = connections.lastError {
                    XBanner(text: error, kind: .error)
                        .padding(.vertical, 6)
                }
                if let notice = connections.lanNotice {
                    Text(notice).font(.system(size: 12 * scale)).foregroundStyle(c.muted).padding(.horizontal, 8).padding(.vertical, 4)
                }
                if connections.lanCandidates.isEmpty {
                    Text("暂无设备").font(.system(size: 12 * scale)).foregroundStyle(c.muted)
                        .padding(.horizontal, 8).padding(.vertical, 8)
                } else {
                    ForEach(connections.lanCandidates) { candidate in
                        lanRow(candidate)
                    }
                }

                Spacer().frame(height: 12)
                sectionHeader("手填直连", infoOpen: manualInfo, onInfo: { manualInfo.toggle() }) {
                    XIconButton(systemName: "plus", label: "添加手填节点", size: 40, tint: c.secondary, action: onAddManual)
                }
                if manualInfo {
                    Text("主动指定 HTTPS 节点地址直连，不依赖登录或局域网发现。仅连接你信任的节点；地址或 Key 变化时可重新添加。")
                        .font(.system(size: 12 * scale)).foregroundStyle(c.muted)
                        .padding(.horizontal, 8).padding(.vertical, 6)
                }
                if connections.manualNodes.isEmpty {
                    Text("暂无设备").font(.system(size: 12 * scale)).foregroundStyle(c.muted)
                        .padding(.horizontal, 8).padding(.vertical, 8)
                } else {
                    ForEach(connections.manualNodes) { node in
                        manualRow(node)
                    }
                }

                Spacer().frame(height: 16)
                Button(action: onOpenAuth) {
                    HStack(spacing: 2) {
                        Text("设置").font(.system(size: 14 * scale, weight: .semibold))
                        Image(systemName: "chevron.right").font(.system(size: 12, weight: .semibold))
                        Text("鉴权").font(.system(size: 14 * scale, weight: .semibold))
                    }
                    .foregroundStyle(c.text)
                    .frame(maxWidth: .infinity, minHeight: 44)
                    .overlay(RoundedRectangle(cornerRadius: UiRadius.sm, style: .continuous).stroke(c.borderStrong, lineWidth: 0.5))
                }
                .buttonStyle(.plain)
                Spacer().frame(height: 28)
            }
            .padding(.horizontal, 16)
        }
        .onAppear { connections.startLanScan() }
        .onDisappear {
            if connections.connectingText == nil && connections.lanPrompt == nil && connections.certPrompt == nil {
                connections.stopLanScan()
            }
        }
    }

    private func sectionHeader<Trailing: View>(_ title: String, infoOpen: Bool, onInfo: @escaping () -> Void,
                                               @ViewBuilder trailing: () -> Trailing) -> some View {
        HStack(spacing: 4) {
            Text(title).font(.system(size: 16 * scale, weight: .semibold)).foregroundStyle(c.text)
            Button(action: onInfo) {
                Image(systemName: "info.circle").font(.system(size: 16))
                    .foregroundStyle(infoOpen ? c.blue : c.tertiary)
                    .frame(width: 36, height: 36)
            }.buttonStyle(.plain)
            Spacer()
            trailing()
        }
        .padding(.top, 8)
        .frame(minHeight: 40)
    }

    private func lanRow(_ candidate: LanCandidate) -> some View {
        let binding = connections.lanBinding(candidate.harnessId)
        let conflict = connections.lanConflicts.contains(candidate.harnessId)
        let current = nodeManager.current?.source == "lan" && nodeManager.current?.harnessId == candidate.harnessId
        let status: (String, Color) = {
            if current { return ("已连接", c.brand) }
            if conflict { return ("身份冲突（同一软件号出现在其他主机）", c.danger) }
            if binding?.needsReentry == true { return ("需重新输入 API Key", c.amber) }
            if binding?.token != nil { return ("已记住 · 可连接", c.muted) }
            return ("连接", c.blue)
        }()
        return HStack {
            Button {
                Task { await connections.selectLanCandidate(candidate) }
            } label: {
                HStack {
                    Text("\(candidate.name) · …\(candidate.harnessId.suffix(6))")
                        .font(.system(size: 16 * scale))
                        .foregroundStyle(c.text)
                        .lineLimit(1)
                    Spacer()
                    Text(status.0).font(.system(size: 13 * scale)).foregroundStyle(status.1).lineLimit(1)
                }
                .padding(.leading, 12).padding(.vertical, 6)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(conflict)
            if binding != nil {
                Button { onForgetLan((candidate.harnessId, binding?.name ?? candidate.name)) } label: {
                    Image(systemName: "ellipsis").foregroundStyle(c.tertiary).frame(width: 36, height: 36)
                }.buttonStyle(.plain).accessibilityLabel("更多操作")
            } else {
                Spacer().frame(width: 8)
            }
        }
        .frame(minHeight: 54)
        .background(current ? c.blueSoft.opacity(0.45) : Color.clear)
        .clipShape(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous)
            .stroke(current ? c.blue.opacity(0.35) : Color.clear, lineWidth: 0.5))
    }

    private func manualRow(_ node: ManualNode) -> some View {
        let connected = nodeManager.current?.source == "manual" && nodeManager.current?.origin == node.origin
        return HStack {
            Button {
                Task { _ = await connections.connectSavedManual(node) }
            } label: {
                HStack {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(node.name).font(.system(size: 16 * scale)).foregroundStyle(c.text).lineLimit(1)
                        Text(node.origin.replacingOccurrences(of: "https://", with: "").replacingOccurrences(of: "http://", with: ""))
                            .font(.system(size: 12 * scale)).foregroundStyle(c.muted).lineLimit(1)
                    }
                    Spacer()
                    if connected {
                        Text("已连接").font(.system(size: 13 * scale, weight: .medium)).foregroundStyle(c.brand)
                    } else {
                        Text("连接").font(.system(size: 13 * scale)).foregroundStyle(c.blue)
                    }
                }
                .padding(.leading, 12).padding(.vertical, 8)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            Menu {
                Button("编辑") { onEditManual(node) }
                Button("删除", role: .destructive) { onDeleteManual(node) }
            } label: {
                Image(systemName: "ellipsis").foregroundStyle(c.tertiary).frame(width: 36, height: 36)
            }
        }
        .frame(minHeight: 52)
        .background(connected ? c.blueSoft.opacity(0.45) : Color.clear)
        .clipShape(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous))
    }
}

private struct CertTrustSheet: View {
    let prompt: CertTrustPrompt
    @ObservedObject var connections: ConnectionController
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("节点证书不受信任")
                .font(.system(size: 18 * scale, weight: .semibold))
                .foregroundStyle(c.text)
            Text(prompt.origin)
                .font(.system(size: 13 * scale, weight: .medium))
                .foregroundStyle(c.text)
            Text("无法验证该节点的 TLS 证书。仅在确认下面的指纹属于你自己的节点后继续。")
                .font(.system(size: 13 * scale))
                .foregroundStyle(c.secondary)
            Text("主体：\(prompt.info.subject)")
                .font(.system(size: 12 * scale))
                .foregroundStyle(c.secondary)
            Text(prompt.info.fingerprintSHA256)
                .font(.system(size: 12 * scale, design: .monospaced))
                .foregroundStyle(c.text)
                .textSelection(.enabled)
            Spacer(minLength: 8)
            HStack(spacing: 10) {
                Spacer(minLength: 0)
                XButton(text: "取消", kind: .secondary) { connections.resolveCertPrompt(trust: false) }
                XButton(text: "信任并继续", kind: .primary) { connections.resolveCertPrompt(trust: true) }
            }
        }
        .padding(20)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(c.surface)
    }
}

private struct LanKeyDialog: View {
    @ObservedObject var connections: ConnectionController
    let prompt: LanKeyPrompt
    @State private var key = ""
    @State private var remember = true
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        XDialogShell(title: prompt.existing ? "重新输入 API Key" : "连接「\(prompt.candidate.name)」") {
            VStack(alignment: .leading, spacing: 10) {
                Text("\(prompt.candidate.host):\(prompt.candidate.port)").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                if let error = prompt.error { XBanner(text: error, kind: .error) }
                Text("API Key").font(.system(size: 12 * scale)).foregroundStyle(c.muted)
                XTextField(placeholder: "xg_…", text: $key, secure: true)
                Toggle(isOn: $remember) {
                    Text("记住此设备").font(.system(size: 13 * scale, weight: .medium)).foregroundStyle(c.text)
                }.tint(c.blue)
            }
        } actions: {
            XButton(text: prompt.busy ? "取消验证" : "取消", kind: .secondary, enabled: true) { connections.dismissLanPrompt() }
            XButton(text: prompt.busy ? "验证中…" : "连接", kind: .primary, enabled: !prompt.busy && !key.trimmingCharacters(in: .whitespaces).isEmpty) {
                let value = key
                Task {
                    await connections.submitLanKey(candidate: prompt.candidate, certPEM: prompt.certPEM,
                                                   systemTrusted: prompt.systemTrusted,
                                                   rawKey: value, remember: remember)
                }
            }
        }
    }
}

private struct ManualNodeForm: View {
    @ObservedObject var connections: ConnectionController
    let editing: ManualNode?
    let onDone: () -> Void
    @State private var name: String = ""
    @State private var origin: String = ""
    @State private var token: String = ""
    @State private var remember = true
    @State private var busy = false
    @State private var error: String? = nil
    @State private var initialized = false
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            XScreenHeader(title: editing == nil ? "手填直连" : "编辑手填节点",
                          subtitle: "仅连接经过证书与身份验证的节点",
                          onBack: { if !busy { dismiss() } })
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    if let error { XBanner(text: error, kind: .error) }
                    field("名称")
                    XTextField(placeholder: "书房电脑", text: $name)
                    field("节点地址")
                    XTextField(placeholder: "https://node.example.com", text: $origin, keyboard: .URL)
                    field("节点 Key")
                    XTextField(placeholder: "xg_…", text: $token, secure: true)
                    Text("仅连接你信任的节点。").font(.system(size: 12 * scale)).foregroundStyle(c.muted)
                    XButton(text: busy ? "验证中…" : "验证并连接", kind: .primary, enabled: !busy, fullWidth: true) {
                        busy = true
                        error = nil
                        Task {
                            let result = await connections.connectManual(name: name, origin: origin, token: token,
                                                                         remember: remember, editingId: editing?.id)
                            busy = false
                            if let result { error = result } else { onDone() }
                        }
                    }
                }
                .padding(16)
            }
        }
        .background(c.bg.ignoresSafeArea())
        .onAppear {
            guard !initialized else { return }
            initialized = true
            if let editing {
                name = editing.name
                origin = editing.origin
                token = editing.token
            }
        }
    }

    private func field(_ text: String) -> some View {
        Text(text).font(.system(size: 12 * scale)).foregroundStyle(c.muted)
    }
}

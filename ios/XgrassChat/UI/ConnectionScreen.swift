import SwiftUI

struct ConnectionScreen: View {
    @ObservedObject var connections: ConnectionController
    @ObservedObject var nodeManager: NodeSessionManager
    var onClose: (() -> Void)?

    @State private var serverURLDraft = ""
    @State private var email = ""
    @State private var password = ""
    @State private var inviteCode = ""
    @State private var registerMode = false
    @State private var showManualForm = false
    @State private var editingManual: ManualNode? = nil
    @State private var showClaimAlert = false
    @State private var claimInput = ""
    @State private var showLogoutConfirm = false
    @State private var manualToDelete: ManualNode? = nil
    @State private var lanToForget: (String, String)? = nil
    @State private var deviceToRemove: DeviceInfo? = nil
    @State private var didInitURL = false

    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        ZStack {
            VStack(spacing: 0) {
                XScreenHeader(title: onClose == nil ? "连接节点" : "连接与设备",
                              subtitle: connections.account?.user.email ?? "Xgrass Chat",
                              onBack: onClose,
                              trailing: AnyView(XIconButton(systemName: "arrow.clockwise", label: "刷新", action: {
                    Task {
                        await connections.refreshKeys()
                        await connections.refreshDevices()
                        connections.refreshLanScan()
                    }
                })))
                ScrollView {
                    VStack(alignment: .leading, spacing: 20) {
                        if let text = connections.notice {
                            XBanner(text: text, kind: .info)
                                .overlay(alignment: .topTrailing) {
                                    Button { connections.notice = nil } label: {
                                        Image(systemName: "xmark").font(.system(size: 10, weight: .bold)).foregroundStyle(c.tertiary)
                                    }.buttonStyle(.plain).padding(8)
                                }
                        }
                        if let error = connections.lastError {
                            XBanner(text: error, kind: .error)
                        }
                        if let connecting = connections.connectingText {
                            HStack(spacing: 8) {
                                ProgressView().tint(c.blue)
                                Text(connecting).font(.system(size: 13 * scale)).foregroundStyle(c.secondary)
                            }
                            .padding(.horizontal, 12).padding(.vertical, 9)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(c.blueSoft).clipShape(RoundedRectangle(cornerRadius: 12))
                        }
                        serverSection
                        if connections.account != nil {
                            claimedSection
                            devicesSection
                        }
                        lanSection
                        manualSection
                        Text("手机只操作远端节点，不在本机运行 Harness、工具、PTY 或 Apps 服务。私有证书需逐地址显式确认，证书变化后不会复用旧 Key。")
                            .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                            .padding(.horizontal, 4)
                    }
                    .padding(16)
                    .padding(.bottom, 30)
                }
            }
            .background(c.bg.ignoresSafeArea())

            if let prompt = connections.certPrompt {
                ZStack {
                    Color.black.opacity(0.4).ignoresSafeArea()
                    XDialogShell(title: "节点证书不受信任", onDismiss: nil) {
                        VStack(alignment: .leading, spacing: 8) {
                            Text(prompt.origin).font(.system(size: 13 * scale, weight: .medium)).foregroundStyle(c.text)
                            Text("主体：\(prompt.info.subject)").font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                            Text("系统信任校验与主机名/有效期检查未通过。仅在确认这是你的节点指纹后，将此证书固定信任到该地址。")
                                .font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                            Text("SHA-256").font(.system(size: 11 * scale, weight: .semibold)).foregroundStyle(c.tertiary)
                                .padding(.top, 4)
                            Text(prompt.info.fingerprintSHA256)
                                .font(.system(size: 11 * scale, design: .monospaced)).foregroundStyle(c.text)
                                .textSelection(.enabled)
                        }
                    } actions: {
                        XButton(text: "取消", kind: .secondary) { connections.resolveCertPrompt(trust: false) }
                        XButton(text: "信任并继续", kind: .primary) { connections.resolveCertPrompt(trust: true) }
                    }
                }
                .zIndex(20)
            }

            if let prompt = connections.lanPrompt {
                ZStack {
                    Color.black.opacity(0.4).ignoresSafeArea()
                    LanKeyDialog(connections: connections, prompt: prompt)
                }
                .zIndex(21)
            }
        }
        .onAppear {
            if !didInitURL {
                serverURLDraft = connections.effectiveServerURL
                didInitURL = true
            }
        }
        .sheet(isPresented: $showManualForm) {
            ManualNodeForm(connections: connections, editing: editingManual, onDone: { showManualForm = false })
        }
        .alert("添加 API Key", isPresented: $showClaimAlert) {
            TextField("xg_ 开头的节点 API Key", text: $claimInput)
            Button("取消", role: .cancel) { claimInput = "" }
            Button("认领") {
                let key = claimInput
                claimInput = ""
                Task { _ = await connections.claimKey(key) }
            }
        } message: {
            Text("输入节点生成的 API Key，节点会出现在账号认领列表。")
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
        .confirmationDialog("移除已登记设备？", isPresented: Binding(
            get: { deviceToRemove != nil },
            set: { if !$0 { deviceToRemove = nil } }
        ), titleVisibility: .visible) {
            Button("移除", role: .destructive) {
                if let device = deviceToRemove {
                    Task { await connections.removeDevice(device) }
                }
                deviceToRemove = nil
            }
            Button("取消", role: .cancel) { deviceToRemove = nil }
        } message: {
            Text("从账号移除该设备登记；若为本机将停止接收远程通知。")
        }
    }

    // MARK: Server

    private var serverSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            XGroupTitle(text: "Server 账号")
            XCard {
                if let account = connections.account {
                    VStack(alignment: .leading, spacing: 8) {
                        HStack(spacing: 8) {
                            Image(systemName: "person.crop.circle.fill").foregroundStyle(c.green)
                            VStack(alignment: .leading, spacing: 1) {
                                Text(account.user.email).font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                                Text(account.serverURL).font(.system(size: 11 * scale)).foregroundStyle(c.tertiary).lineLimit(1)
                            }
                            Spacer()
                        }
                        if let notice = connections.lanNotice, connections.account == nil { Text(notice) }
                        HStack(spacing: 8) {
                            XButton(text: connections.keysLoading ? "刷新中…" : "刷新节点", kind: .secondary, enabled: !connections.keysLoading) {
                                Task { await connections.refreshKeys() }
                            }
                            XButton(text: "退出登录", kind: .danger) { showLogoutConfirm = true }
                        }
                    }
                } else {
                    VStack(alignment: .leading, spacing: 10) {
                        XFieldLabel(text: "Server 地址", hint: AppConfig.isDebug ? "Debug 默认回环；真机请填 HTTPS 地址" : "Release 固定生产 Server")
                        XTextField(placeholder: "https://chat-server.example.com", text: $serverURLDraft, enabled: AppConfig.isDebug)
                        if AppConfig.isDebug {
                            HStack(spacing: 8) {
                                XButton(text: "保存地址", kind: .secondary) {
                                    do { try connections.setDebugServerOverride(serverURLDraft) }
                                    catch { connections.lastError = error.localizedDescription }
                                }
                                XButton(text: connections.serverTesting ? "测试中…" : "测试连接", kind: .secondary, enabled: !connections.serverTesting) {
                                    Task { await connections.testServer(serverURLDraft) }
                                }
                            }
                        }
                        if let health = connections.serverHealth {
                            XBanner(text: health.ok ? "Server 可用 · \(health.latencyMs) ms" : (health.error ?? "Server 不可用"),
                                    kind: health.ok ? .success : .error)
                        }
                        Picker("", selection: $registerMode) {
                            Text("登录").tag(false)
                            Text("邀请码注册").tag(true)
                        }.pickerStyle(.segmented)
                        XTextField(placeholder: "邮箱", text: $email, keyboard: .emailAddress)
                        XTextField(placeholder: "密码", text: $password, secure: true)
                        if registerMode {
                            XTextField(placeholder: "邀请码", text: $inviteCode)
                        }
                        XButton(text: connections.accountBusy ? "请稍候…" : (registerMode ? "注册并登录" : "登录"),
                                kind: .primary, enabled: !connections.accountBusy, fullWidth: true) {
                            Task {
                                let result: String?
                                if registerMode {
                                    result = await connections.register(email: email, password: password, inviteCode: inviteCode)
                                } else {
                                    result = await connections.login(email: email, password: password)
                                }
                                if result == nil {
                                    password = ""
                                    await connections.refreshKeys()
                                    await connections.refreshDevices()
                                }
                            }
                        }
                        if let error = connections.lastError {
                            Text(error).font(.system(size: 12 * scale)).foregroundStyle(c.red)
                        }
                        Text("账号凭据永不发送到节点；使用 client=ios 与独立 Bearer 会话，登录安装凭据单独保存并复用。")
                            .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                    }
                }
            }
        }
    }

    private var claimedSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                XGroupTitle(text: "账号认领节点")
                Spacer()
                Button("添加 API Key") { showClaimAlert = true }
                    .font(.system(size: 12 * scale, weight: .medium)).foregroundStyle(c.blue)
            }
            if connections.keysLoading && connections.claimedKeys.isEmpty {
                LoadingPane(text: "读取节点列表…")
            } else if connections.claimedKeys.isEmpty {
                XCard { Text("还没有认领的节点。先在节点生成 API Key，再添加到账号。").font(.system(size: 13 * scale)).foregroundStyle(c.secondary) }
            } else {
                VStack(spacing: 0) {
                    ForEach(Array(connections.claimedKeys.enumerated()), id: \.element.id) { index, key in
                        if index > 0 { XDivider() }
                        Button {
                            Task { await connections.connectClaimedNode(key) }
                        } label: {
                            HStack(spacing: 10) {
                                Image(systemName: "server.rack").font(.system(size: 17))
                                    .foregroundStyle(connections.connectingKeyId == key.id ? c.blue : c.secondary)
                                    .frame(width: 32, height: 32).background(c.bgSoft).clipShape(RoundedRectangle(cornerRadius: 9))
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(key.displayName).font(.system(size: 14 * scale, weight: .medium)).foregroundStyle(c.text)
                                    Text(claimedKeySubtitle(key)).font(.system(size: 11 * scale)).foregroundStyle(c.tertiary).lineLimit(1)
                                }
                                Spacer()
                                if connections.connectingKeyId == key.id {
                                    ProgressView().tint(c.blue)
                                } else if nodeManager.current?.harnessId == key.harnessId {
                                    Image(systemName: "checkmark.circle.fill").foregroundStyle(c.green)
                                } else {
                                    Image(systemName: "chevron.right").font(.system(size: 11, weight: .semibold)).foregroundStyle(c.caption)
                                }
                            }
                            .padding(.horizontal, 14).padding(.vertical, 10)
                            .frame(minHeight: 60)
                            .contentShape(Rectangle())
                        }.buttonStyle(.plain)
                    }
                }
                .background(c.surface).clipShape(RoundedRectangle(cornerRadius: 20))
                .overlay(RoundedRectangle(cornerRadius: 20).stroke(c.border, lineWidth: 0.5))
            }
            if let error = connections.keysError {
                XBanner(text: error, kind: .error)
            }
        }
    }

    private func claimedKeySubtitle(_ key: ClaimedKey) -> String {
        if let endpoint = key.relayEndpoint, !endpoint.isEmpty, key.relayStatus == "ready" { return "中继可用" }
        switch key.relayStatus {
        case "ready": return "中继可用 · 局域网优先"
        case "revoked": return "中继已撤销 · 仅局域网"
        case "disabled", nil: return "局域网优先 · 中继未启用"
        default: return "中继状态：\(key.relayStatus ?? "") · 局域网优先"
        }
    }

    private var devicesSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            XGroupTitle(text: "设备与通知")
            if connections.devices.isEmpty {
                XCard { Text("暂无已登记设备").font(.system(size: 13 * scale)).foregroundStyle(c.secondary) }
            } else {
                VStack(spacing: 0) {
                    ForEach(Array(connections.devices.enumerated()), id: \.element.id) { index, device in
                        if index > 0 { XDivider() }
                        HStack(spacing: 10) {
                            Image(systemName: device.platform == "ios" ? "iphone" : "phone")
                                .foregroundStyle(c.secondary).frame(width: 28)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(device.platform == "ios" ? "iOS 设备" : device.platform)
                                    .font(.system(size: 13 * scale, weight: .medium)).foregroundStyle(c.text)
                                Text("\(device.deviceId.prefix(24)) · 推送：\(device.pushProvider)").font(.system(size: 11 * scale)).foregroundStyle(c.tertiary).lineLimit(1)
                            }
                            Spacer()
                            Button { deviceToRemove = device } label: {
                                Image(systemName: "trash").font(.system(size: 13)).foregroundStyle(c.tertiary)
                                    .frame(width: 40, height: 40)
                            }.buttonStyle(.plain).accessibilityLabel("移除设备")
                        }
                        .padding(.horizontal, 14).padding(.vertical, 8)
                    }
                }
                .background(c.surface).clipShape(RoundedRectangle(cornerRadius: 20))
                .overlay(RoundedRectangle(cornerRadius: 20).stroke(c.border, lineWidth: 0.5))
            }
        }
    }

    // MARK: LAN

    private var lanSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                XGroupTitle(text: "局域网（Bonjour）")
                Spacer()
                Button(connections.lanScanning ? "正在扫描…" : "刷新") { connections.refreshLanScan() }
                    .font(.system(size: 12 * scale, weight: .medium)).foregroundStyle(c.blue)
                    .disabled(connections.lanScanning && connections.lanCandidates.isEmpty && false)
            }
            if connections.lanCandidates.isEmpty {
                XCard {
                    VStack(alignment: .leading, spacing: 6) {
                        HStack(spacing: 8) {
                            if connections.lanScanning { ProgressView().tint(c.blue) } else { Image(systemName: "wifi") }
                            Text(connections.lanNotice ?? (connections.lanScanning ? "正在发现局域网节点…" : "未发现局域网节点"))
                                .font(.system(size: 13 * scale)).foregroundStyle(c.secondary)
                        }
                        Text("发现服务只读取广播线索，不发送 API Key，也不会自动连接。").font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                    }
                }
            } else {
                VStack(spacing: 0) {
                    ForEach(Array(connections.lanCandidates.enumerated()), id: \.element.id) { index, candidate in
                        if index > 0 { XDivider() }
                        let binding = connections.lanBinding(candidate.harnessId)
                        let conflict = connections.lanConflicts.contains(candidate.harnessId)
                        HStack(spacing: 8) {
                            Button {
                                Task { await connections.selectLanCandidate(candidate) }
                            } label: {
                                HStack(spacing: 10) {
                                    Image(systemName: conflict ? "exclamationmark.triangle.fill" : "desktopcomputer")
                                        .foregroundStyle(conflict ? c.red : c.blue)
                                        .frame(width: 32, height: 32).background(conflict ? c.red.opacity(0.1) : c.bgSoft)
                                        .clipShape(RoundedRectangle(cornerRadius: 9))
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(candidate.name).font(.system(size: 14 * scale, weight: .medium)).foregroundStyle(c.text)
                                        Text(conflict ? "身份异常：同一 harness_id 出现在不同主机" : "\(candidate.host):\(candidate.port)\(candidate.version.isEmpty ? "" : " · v\(candidate.version)")")
                                            .font(.system(size: 11 * scale)).foregroundStyle(conflict ? c.red : c.tertiary).lineLimit(1)
                                        if !conflict {
                                            Text(lanStatus(candidate: candidate, binding: binding))
                                                .font(.system(size: 11 * scale)).foregroundStyle(lanStatusColor(binding))
                                        }
                                    }
                                    Spacer()
                                    if connections.connectingText != nil {
                                        ProgressView().tint(c.blue)
                                    } else if nodeManager.current?.harnessId == candidate.harnessId, nodeManager.current?.source == "lan" {
                                        Image(systemName: "checkmark.circle.fill").foregroundStyle(c.green)
                                    } else {
                                        Image(systemName: "chevron.right").font(.system(size: 11, weight: .semibold)).foregroundStyle(c.caption)
                                    }
                                }
                                .padding(.leading, 14).padding(.vertical, 10)
                                .contentShape(Rectangle())
                            }.buttonStyle(.plain)
                            .disabled(conflict)
                            if binding != nil {
                                Button {
                                    if let b = binding { lanToForget = (candidate.harnessId, b.name) }
                                } label: {
                                    Image(systemName: "ellipsis.circle").font(.system(size: 18)).foregroundStyle(c.tertiary)
                                        .frame(width: 44, height: 44)
                                }.buttonStyle(.plain).accessibilityLabel("更多选项")
                            } else {
                                Spacer().frame(width: 8)
                            }
                        }
                    }
                }
                .background(c.surface).clipShape(RoundedRectangle(cornerRadius: 20))
                .overlay(RoundedRectangle(cornerRadius: 20).stroke(c.border, lineWidth: 0.5))
            }
        }
    }

    private func lanStatus(candidate: LanCandidate, binding: LanBinding?) -> String {
        guard let binding else { return "未记住 · 需要输入 API Key" }
        if binding.needsReentry || (binding.token ?? "").isEmpty { return "需重新输入 API Key" }
        return "已记住 · 已保存 Key"
    }

    private func lanStatusColor(_ binding: LanBinding?) -> Color {
        guard let binding else { return c.tertiary }
        if binding.needsReentry || (binding.token ?? "").isEmpty { return c.amber }
        return c.green
    }

    // MARK: Manual

    private var manualSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                XGroupTitle(text: "手填直连")
                Spacer()
                Button("添加节点") {
                    editingManual = nil
                    showManualForm = true
                }.font(.system(size: 12 * scale, weight: .medium)).foregroundStyle(c.blue)
            }
            if connections.manualNodes.isEmpty {
                XCard { Text("手填节点名称、HTTPS 地址与 API Key；仅连接经过证书与节点身份验证的节点。").font(.system(size: 13 * scale)).foregroundStyle(c.secondary) }
            } else {
                VStack(spacing: 0) {
                    ForEach(Array(connections.manualNodes.enumerated()), id: \.element.id) { index, node in
                        if index > 0 { XDivider() }
                        HStack(spacing: 6) {
                            Button {
                                Task { _ = await connections.connectSavedManual(node) }
                            } label: {
                                HStack(spacing: 10) {
                                    Image(systemName: "link").foregroundStyle(c.blue)
                                        .frame(width: 32, height: 32).background(c.bgSoft).clipShape(RoundedRectangle(cornerRadius: 9))
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(node.name).font(.system(size: 14 * scale, weight: .medium)).foregroundStyle(c.text)
                                        Text(node.origin).font(.system(size: 11 * scale)).foregroundStyle(c.tertiary).lineLimit(1)
                                    }
                                    Spacer()
                                    if isCurrentManual(node) {
                                        Image(systemName: "checkmark.circle.fill").foregroundStyle(c.green)
                                    } else {
                                        Image(systemName: "chevron.right").font(.system(size: 11, weight: .semibold)).foregroundStyle(c.caption)
                                    }
                                }
                                .padding(.leading, 14).padding(.vertical, 10)
                                .contentShape(Rectangle())
                            }.buttonStyle(.plain)
                            Menu {
                                Button("编辑") {
                                    editingManual = node
                                    showManualForm = true
                                }
                                Button("删除", role: .destructive) { manualToDelete = node }
                            } label: {
                                Image(systemName: "ellipsis.circle").font(.system(size: 18)).foregroundStyle(c.tertiary)
                                    .frame(width: 44, height: 44)
                            }
                        }
                    }
                }
                .background(c.surface).clipShape(RoundedRectangle(cornerRadius: 20))
                .overlay(RoundedRectangle(cornerRadius: 20).stroke(c.border, lineWidth: 0.5))
            }
        }
    }

    private func isCurrentManual(_ node: ManualNode) -> Bool {
        guard let current = nodeManager.current, current.source == "manual" else { return false }
        return current.origin == node.origin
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
                if let error = prompt.error {
                    XBanner(text: error, kind: .error)
                }
                XTextField(placeholder: "xg_ 节点 API Key", text: $key, secure: true)
                Toggle(isOn: $remember) {
                    VStack(alignment: .leading, spacing: 1) {
                        Text("记住此设备").font(.system(size: 13 * scale, weight: .medium)).foregroundStyle(c.text)
                        Text("绑定 harness_id、地址与证书信任；Key 加密保存在 Keychain")
                            .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                    }
                }.tint(c.blue)
                Text("先校验 TLS 与节点身份，验证成功后才替换当前连接；取消或失败保留旧连接。")
                    .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
            }
        } actions: {
            XButton(text: "取消", kind: .secondary, enabled: !prompt.busy) { connections.dismissLanPrompt() }
            XButton(text: prompt.busy ? "验证中…" : "连接", kind: .primary, enabled: !prompt.busy) {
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
            XScreenHeader(title: editing == nil ? "手填直连" : "编辑手填节点", subtitle: "仅连接经过证书与身份验证的节点",
                          onBack: { if !busy { dismiss() } })
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    if let error { XBanner(text: error, kind: .error) }
                    XFieldLabel(text: "名称")
                    XTextField(placeholder: "例如：办公室主机", text: $name)
                    XFieldLabel(text: "节点地址", hint: AppConfig.isDebug ? "HTTPS 地址（Debug 允许 127.0.0.1 明文）" : "必须是 HTTPS 地址")
                    XTextField(placeholder: "https://192.168.1.10:3000", text: $origin)
                    XFieldLabel(text: "节点 API Key", hint: editing == nil ? "验证成功前不会保存" : "更换 Key 时验证成功前保留原有效记录")
                    XTextField(placeholder: "xg_…", text: $token, secure: true)
                    Toggle(isOn: $remember) {
                        Text("记住此节点").font(.system(size: 13 * scale)).foregroundStyle(c.text)
                    }.tint(c.blue)
                    XButton(text: busy ? "正在验证连接…" : "验证并连接", kind: .primary, enabled: !busy, fullWidth: true) {
                        busy = true
                        error = nil
                        Task {
                            let result = await connections.connectManual(name: name, origin: origin, token: token,
                                                                         remember: remember, editingId: editing?.id)
                            busy = false
                            if let result {
                                error = result
                            } else {
                                onDone()
                            }
                        }
                    }
                    if bindingText != nil {
                        XBanner(text: "当前节点：\(bindingText!)", kind: .info)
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

    private var bindingText: String? {
        guard let current = connections.nodeManager.current else { return nil }
        return "\(current.label)"
    }
}

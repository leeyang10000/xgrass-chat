import SwiftUI
import UIKit

struct ChatScreen: View {
    @ObservedObject var chat: ChatController
    @ObservedObject var appearance: AppearanceController
    @ObservedObject var settings: SettingsRepository
    @ObservedObject var apps: AppsController
    @ObservedObject var connections: ConnectionController
    let session: SessionInfo
    @Binding var drawerOpen: Bool
    var onOpenConnection: () -> Void
    var onOpenSettings: () -> Void
    var onOpenApps: () -> Void
    var onOpenTask: (Int) -> Void
    var onOpenNodePreview: (String, String, String) -> Void
    var onPreviewLocal: (PendingAttachment) -> Void
    var onPreviewInline: (String, String) -> Void

    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        GeometryReader { geo in
            let windowInsets = windowSafeAreaInsets()
            let insets = resolvedInsets(geo.safeAreaInsets, window: windowInsets)
            let size = geo.size
            let drawerW = UiMetrics.drawerWidth(windowWidth: size.width, leftInset: insets.leading)
            let cardScale = drawerOpen ? UiMetrics.drawerCardScale : 1
            let cardOffset = UiMetrics.drawerCardOffsetX(drawerWidth: drawerW, open: drawerOpen)
            let cardRadius = drawerOpen ? UiMetrics.drawerCardRadius : 0
            let bottomInset = UiMetrics.drawerChatBottomPadding(
                safeBottom: windowInsets.bottom,
                heightGap: max(0, windowBounds().height - size.height)
            )
            ZStack(alignment: .leading) {
                c.bg
                // Drawer sits behind the scaled chat card and fills the screen,
                // including the status-bar and home-indicator regions.
                DrawerView(connections: connections, session: session,
                           safeInsets: insets,
                           onClose: { closeDrawer() },
                           onOpenConnection: { closeDrawer(); onOpenConnection() },
                           onOpenSettings: { closeDrawer(); onOpenSettings() },
                           onOpenApps: { closeDrawer(); onOpenApps() })
                    .frame(width: drawerW, height: size.height)
                    .offset(x: drawerOpen ? 0 : -drawerW)
                    .allowsHitTesting(drawerOpen)
                chatColumn(topInset: UiMetrics.drawerChatTopPadding(safeTop: insets.top),
                           bottomInset: bottomInset,
                           leadingInset: insets.leading,
                           trailingInset: insets.trailing)
                    .frame(width: size.width, height: size.height)
                    .background(c.bg)
                    .clipShape(RoundedRectangle(cornerRadius: cardRadius, style: .continuous))
                    .geometryGroup()
                    .compositingGroup()
                    .shadow(color: Color.black.opacity(drawerOpen ? 0.18 : 0), radius: drawerOpen ? 24 : 0, x: -8, y: 0)
                    .scaleEffect(cardScale, anchor: .leading)
                    .offset(x: cardOffset)
                    .allowsHitTesting(!drawerOpen)
                if drawerOpen {
                    HStack(spacing: 0) {
                        Color.clear
                            .frame(width: drawerW)
                            .allowsHitTesting(false)
                        Color.clear
                            .contentShape(Rectangle())
                            .onTapGesture { closeDrawer() }
                            .gesture(
                                DragGesture(minimumDistance: 20)
                                    .onEnded { value in
                                        if value.translation.width < -64 { closeDrawer() }
                                    }
                            )
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    Color.clear
                        .frame(width: 16)
                        .padding(.top, insets.top + UiMetrics.headerHeight)
                        .frame(maxHeight: .infinity, alignment: .topLeading)
                        .contentShape(Rectangle())
                        .gesture(
                            DragGesture(minimumDistance: 16)
                                .onEnded { value in
                                    if value.translation.width > 56 { setDrawer(true) }
                                }
                        )
                }
            }
            .frame(width: size.width, height: size.height)
            .clipped()
            .animation(.spring(response: 0.34, dampingFraction: 0.9), value: drawerOpen)
        }
        .ignoresSafeArea(.container)
        .background(c.bg.ignoresSafeArea(.container))
        .onChange(of: session.generation) { _, _ in
            if drawerOpen { drawerOpen = false }
        }
    }

    private func resolvedInsets(_ reported: EdgeInsets, window: EdgeInsets) -> EdgeInsets {
        EdgeInsets(
            top: max(reported.top, window.top),
            leading: max(reported.leading, window.leading),
            bottom: max(reported.bottom, window.bottom),
            trailing: max(reported.trailing, window.trailing)
        )
    }

    private func keyWindow() -> UIWindow? {
        UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .flatMap(\.windows)
            .first(where: \.isKeyWindow)
    }

    private func windowSafeAreaInsets() -> EdgeInsets {
        let inset = keyWindow()?.safeAreaInsets ?? .zero
        return EdgeInsets(top: inset.top, leading: inset.left, bottom: inset.bottom, trailing: inset.right)
    }

    private func windowBounds() -> CGSize {
        keyWindow()?.bounds.size ?? .zero
    }

    private func chatColumn(topInset: CGFloat, bottomInset: CGFloat, leadingInset: CGFloat, trailingInset: CGFloat) -> some View {
        VStack(spacing: 0) {
            header
            ChatTimelineView(state: chat.state, codeCollapsed: settings.codeBlockCollapsed,
                             streamStatus: chat.state.streamStatus,
                             onOpenTask: onOpenTask,
                             onOpenPreview: onOpenNodePreview,
                             onPreviewFence: { name, code in onPreviewInline(name, code) },
                             onRetryHistory: { chat.retryHistory() },
                             onLoadOlder: { chat.loadOlder() },
                             loadImage: { path in await chat.fetchAttachmentBytes(path: path) })
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .transaction { $0.animation = nil }
            if let notice = chat.state.notice {
                HStack(spacing: 8) {
                    Text(notice).font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                    Spacer()
                    Button { chat.setNotice(nil) } label: { Image(systemName: "xmark").font(.system(size: 11)).foregroundStyle(c.tertiary) }
                        .buttonStyle(.plain)
                }
                .padding(.horizontal, 14).padding(.vertical, 8)
                .background(c.bgSoft).padding(.horizontal, 12)
            }
            promptOrComposer
        }
        .padding(.top, topInset)
        .padding(.bottom, bottomInset)
        .padding(.leading, leadingInset)
        .padding(.trailing, trailingInset)
    }

    private func setDrawer(_ open: Bool) {
        withAnimation(.spring(response: 0.34, dampingFraction: 0.9)) { drawerOpen = open }
    }

    private func closeDrawer() { setDrawer(false) }


    private var header: some View {
        HStack(spacing: 10) {
            Button {
                setDrawer(!drawerOpen)
            } label: {
                Image(systemName: "line.3.horizontal")
                    .font(.system(size: 19, weight: .medium))
                    .foregroundStyle(c.text)
                    .frame(width: 44, height: 44)
                    .background(c.surface)
                    .clipShape(Circle())
                    .overlay(Circle().stroke(c.border, lineWidth: 0.5))
            }.buttonStyle(.plain).accessibilityLabel("菜单")
            Button(action: onOpenConnection) {
                HStack(spacing: 9) {
                    BrandMark(size: 26)
                    VStack(alignment: .leading, spacing: 0) {
                        Text("Xgrass").font(.system(size: 15 * scale, weight: .semibold)).foregroundStyle(c.text).lineLimit(1)
                        HStack(spacing: 5) {
                            Circle().fill(statusDotColor).frame(width: 6, height: 6)
                            Text("\(session.label) · \(statusText)").font(.system(size: 11 * scale)).foregroundStyle(c.secondary).lineLimit(1)
                        }
                    }
                    Image(systemName: "chevron.down").font(.system(size: 10, weight: .semibold)).foregroundStyle(c.tertiary)
                }
                .padding(.horizontal, 12)
                .frame(minHeight: 44)
                .background(c.surface)
                .clipShape(Capsule())
                .overlay(Capsule().stroke(c.border, lineWidth: 0.5))
            }.buttonStyle(.plain)
            Spacer(minLength: 4)
            if chat.state.contextWindow > 0 {
                Text("\(chat.state.contextPercent)%")
                    .font(.system(size: 11 * scale, weight: .medium, design: .monospaced))
                    .foregroundStyle(chat.state.contextPercent > 85 ? c.amber : c.tertiary)
                    .padding(.horizontal, 8).frame(minHeight: 32)
                    .background(c.surface)
                    .clipShape(Capsule())
                    .overlay(Capsule().stroke(c.border, lineWidth: 0.5))
                    .accessibilityLabel("上下文占用 \(chat.state.contextPercent)%")
            }
        }
        .padding(.horizontal, 12)
        .frame(minHeight: 56)
    }

    private var statusText: String {
        switch chat.state.streamStatus {
        case "open": return "已连接"
        case "connecting": return "连接中"
        case "reconnecting": return "重连中"
        case "unauthorized": return "鉴权失效"
        case "forbidden": return "权限不足"
        default: return "已断开"
        }
    }
    private var statusDotColor: Color {
        switch chat.state.streamStatus {
        case "open": return c.green
        case "connecting", "reconnecting": return c.amber
        case "unauthorized", "forbidden": return c.red
        default: return c.caption
        }
    }

    @ViewBuilder
    private var promptOrComposer: some View {
        if let approval = chat.state.approvals.first {
            ApprovalPromptView(approval: approval) { allowed, always in
                chat.answerApproval(requestId: approval.requestId, allowed: allowed, always: always)
            }
        } else if let question = chat.state.questions.first {
            QuestionPromptView(question: question,
                               onSubmit: { answers in chat.answerQuestion(requestId: question.requestId, answers: answers) },
                               onCancel: { chat.cancelQuestion(requestId: question.requestId) })
        } else if let review = chat.state.planReviews.first {
            PlanReviewPromptView(review: review) { approved, feedback in
                chat.answerPlanReview(requestId: review.requestId, approved: approved, feedback: feedback)
            }
        } else {
            ChatComposerView(chat: chat, appearance: appearance, onPreviewAttachment: onPreviewLocal)
        }
    }
}

struct ApprovalPromptView: View {
    let approval: ApprovalAsk
    let onAnswer: (Bool, Bool) -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: "hand.raised.fill").foregroundStyle(c.amber)
                Text("等待审批 · \(approval.toolName.isEmpty ? "工具" : approval.toolName)")
                    .font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                Spacer()
            }
            if !approval.permissions.isEmpty {
                Text("权限：\(approval.permissions)").font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
            }
            if !approval.justification.isEmpty {
                Text(approval.justification).font(.system(size: 13 * scale)).foregroundStyle(c.text)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let command = approval.command, !command.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    Text(command).font(.system(size: 12 * scale, design: .monospaced)).foregroundStyle(c.text)
                        .padding(8)
                }
                .background(c.codeBg).clipShape(RoundedRectangle(cornerRadius: 8))
            }
            HStack(spacing: 8) {
                Spacer()
                XButton(text: "拒绝", kind: .secondary) { onAnswer(false, false) }
                if approval.rememberable {
                    XButton(text: "总是允许", kind: .secondary) { onAnswer(true, true) }
                }
                XButton(text: "允许", kind: .primary) { onAnswer(true, false) }
            }
        }
        .padding(14)
        .background(c.surface)
        .clipShape(RoundedRectangle(cornerRadius: 20))
        .overlay(RoundedRectangle(cornerRadius: 20).stroke(c.amber.opacity(0.4), lineWidth: 0.5))
        .padding(.horizontal, 12).padding(.bottom, 8)
    }
}

struct QuestionPromptView: View {
    let question: QuestionAsk
    let onSubmit: ([QuestionAnswer]) -> Void
    let onCancel: () -> Void
    @State private var selections: [String: Set<String>] = [:]
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Label("等待回答", systemImage: "questionmark.bubble.fill").font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.blue)
                    Spacer()
                }
                ForEach(question.questions) { spec in
                    VStack(alignment: .leading, spacing: 6) {
                        if let header = spec.header, !header.isEmpty {
                            Text(header).font(.system(size: 11 * scale, weight: .semibold)).foregroundStyle(c.tertiary)
                        }
                        Text(spec.question).font(.system(size: 13 * scale, weight: .medium)).foregroundStyle(c.text)
                        ForEach(spec.options, id: \.label) { option in
                            let selected = selections[spec.id]?.contains(option.label) == true
                            Button {
                                if spec.multiSelect {
                                    var set = selections[spec.id] ?? []
                                    if selected { set.remove(option.label) } else { set.insert(option.label) }
                                    selections[spec.id] = set
                                } else {
                                    selections[spec.id] = [option.label]
                                }
                            } label: {
                                HStack(alignment: .top, spacing: 8) {
                                    Image(systemName: selected ? (spec.multiSelect ? "checkmark.square.fill" : "largecircle.fill.circle") : (spec.multiSelect ? "square" : "circle"))
                                        .foregroundStyle(selected ? c.blue : c.tertiary)
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(option.label).font(.system(size: 13 * scale)).foregroundStyle(c.text)
                                        if let description = option.description, !description.isEmpty {
                                            Text(description).font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                                        }
                                    }
                                    Spacer()
                                }
                                .padding(10)
                                .background(selected ? c.blueSoft : c.bgSoft)
                                .clipShape(RoundedRectangle(cornerRadius: 10))
                            }.buttonStyle(.plain)
                        }
                    }
                    .padding(10).background(c.surface).clipShape(RoundedRectangle(cornerRadius: 14))
                }
                HStack {
                    XButton(text: "取消", kind: .secondary, action: onCancel)
                    Spacer()
                    XButton(text: "提交", kind: .primary, enabled: question.questions.allSatisfy { !(selections[$0.id] ?? []).isEmpty }) {
                        let answers = question.questions.map { spec in
                            QuestionAnswer(id: spec.id, selected: Array(selections[spec.id] ?? []))
                        }
                        onSubmit(answers)
                    }
                }
            }
            .padding(12)
        }
        .frame(maxHeight: 320)
        .background(c.surface)
        .clipShape(RoundedRectangle(cornerRadius: 20))
        .overlay(RoundedRectangle(cornerRadius: 20).stroke(c.blueBorder, lineWidth: 0.5))
        .padding(.horizontal, 12).padding(.bottom, 8)
    }
}

struct PlanReviewPromptView: View {
    let review: PlanReviewAsk
    let onAnswer: (Bool, String?) -> Void
    @State private var feedback = ""
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Label("计划审核 · \(review.title.isEmpty ? "计划" : review.title)", systemImage: "map.fill")
                .font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
            ScrollView {
                ChatMarkdownView(text: review.plan, defaultCollapseCode: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(10)
            }
            .frame(maxHeight: 200)
            .background(c.bgSoft).clipShape(RoundedRectangle(cornerRadius: 12))
            XTextField(placeholder: "反馈（可选）", text: $feedback, axis: .vertical, lineLimit: 1...3)
            HStack {
                Spacer()
                XButton(text: "拒绝", kind: .secondary) { onAnswer(false, feedback.isEmpty ? nil : feedback) }
                XButton(text: "批准", kind: .primary) { onAnswer(true, feedback.isEmpty ? nil : feedback) }
            }
        }
        .padding(14)
        .background(c.surface)
        .clipShape(RoundedRectangle(cornerRadius: 20))
        .overlay(RoundedRectangle(cornerRadius: 20).stroke(c.borderStrong, lineWidth: 0.5))
        .padding(.horizontal, 12).padding(.bottom, 8)
    }
}

struct DrawerView: View {
    @ObservedObject var connections: ConnectionController
    let session: SessionInfo
    var safeInsets: EdgeInsets = EdgeInsets()
    var onClose: () -> Void
    var onOpenConnection: () -> Void
    var onOpenSettings: () -> Void
    var onOpenApps: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.xLocale) private var locale

    private var en: Bool { locale == "en" }

    var body: some View {
        VStack(spacing: 0) {
            HStack(alignment: .center) {
                Text("Xgrass")
                    .font(.system(size: 26 * scale, weight: .semibold))
                    .foregroundStyle(c.text)
                Spacer(minLength: 8)
            }
            .padding(.horizontal, 20)
            .padding(.top, safeInsets.top + 6)
            .padding(.bottom, 18)

            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    DrawerNavRow(brand: true, title: en ? "Chat" : "当前对话", selected: true, action: onClose)
                    DrawerNavRow(systemName: "wifi", title: en ? "Connection" : "连接与设备", action: onOpenConnection)
                    DrawerNavRow(systemName: "square.grid.2x2", title: en ? "Apps" : "应用中心", action: onOpenApps)
                }
                .padding(.horizontal, 10)
            }

            HStack(spacing: 2) {
                Button(action: onOpenConnection) {
                    HStack(spacing: 8) {
                        drawerAvatar
                        Text(connections.account?.user.email ?? session.label)
                            .font(.system(size: 13 * scale, weight: .medium))
                            .foregroundStyle(c.text)
                            .lineLimit(1)
                        Spacer(minLength: 0)
                    }
                    .padding(.leading, 4)
                    .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(en ? "Account and node" : "账号与节点")

                drawerIconButton("square.grid.2x2", en ? "Apps" : "应用中心", onOpenApps)
                drawerIconButton("gearshape", en ? "Settings" : "设置", onOpenSettings)
            }
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .padding(.bottom, safeInsets.bottom + 8)
        }
        .padding(.leading, safeInsets.leading)
        .frame(maxHeight: .infinity, alignment: .top)
        .background(c.bg)
    }

    private var drawerAvatar: some View {
        ZStack {
            Circle().fill(c.blueSoft)
            if connections.account != nil {
                Text(String((connections.account?.user.email ?? "U").prefix(1)).uppercased())
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(c.blue)
            } else {
                BrandMark(size: 22)
            }
        }
        .frame(width: 32, height: 32)
    }

    private func drawerIconButton(_ systemName: String, _ label: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: systemName)
                .font(.system(size: 18, weight: .medium))
                .foregroundStyle(c.text)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }
}

private struct DrawerNavRow: View {
    var systemName: String? = nil
    var brand: Bool = false
    let title: String
    var selected: Bool = false
    let action: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        Button(action: action) {
            HStack(spacing: 12) {
                if brand {
                    BrandMark(size: 26)
                        .frame(width: 28, height: 28)
                } else if let systemName {
                    Image(systemName: systemName)
                        .font(.system(size: 18, weight: .medium))
                        .foregroundStyle(c.text)
                        .frame(width: 28, height: 28)
                }
                Text(title)
                    .font(.system(size: 16 * scale, weight: selected ? .medium : .regular))
                    .foregroundStyle(c.text)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 12)
            .frame(minHeight: 48)
            .background(selected ? c.bgSoft : Color.clear)
            .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
            .contentShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
        .buttonStyle(.plain)
    }
}

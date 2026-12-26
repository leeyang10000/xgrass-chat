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
        ZStack {
            VStack(spacing: 0) {
                header
                ChatTimelineView(state: chat.state, codeCollapsed: settings.codeBlockCollapsed,
                                 streamStatus: chat.state.streamStatus,
                                 onOpenTask: onOpenTask,
                                 onOpenPreview: onOpenNodePreview,
                                 onPreviewFence: { name, code in onPreviewInline(name, code) },
                                 onRetryHistory: { chat.retryHistory() },
                                 onLoadOlder: { chat.loadOlder() })
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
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
            .background(c.bg.ignoresSafeArea())

            if drawerOpen {
                GeometryReader { geo in
                    ZStack(alignment: .leading) {
                        Color.black.opacity(0.35).ignoresSafeArea()
                            .onTapGesture { closeDrawer() }
                            .transition(.opacity)
                        DrawerView(connections: connections, apps: apps, appearance: appearance, session: session,
                                   onClose: { closeDrawer() },
                                   onOpenConnection: { closeDrawer(); onOpenConnection() },
                                   onOpenSettings: { closeDrawer(); onOpenSettings() },
                                   onOpenApps: { closeDrawer(); onOpenApps() })
                            .frame(width: UiMetrics.drawerWidth(windowWidth: geo.size.width))
                            .transition(.move(edge: .leading))
                    }
                }
                .zIndex(10)
            }
        }
        .onChange(of: session.generation) { _, _ in
            if drawerOpen { drawerOpen = false }
        }
    }

    private func closeDrawer() {
        withAnimation(.easeInOut(duration: 0.2)) { drawerOpen = false }
    }

    private var header: some View {
        HStack(spacing: 10) {
            Button {
                withAnimation(.easeInOut(duration: 0.2)) { drawerOpen = true }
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
    @ObservedObject var apps: AppsController
    @ObservedObject var appearance: AppearanceController
    let session: SessionInfo
    var onClose: () -> Void
    var onOpenConnection: () -> Void
    var onOpenSettings: () -> Void
    var onOpenApps: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    private var sourceLabel: String {
        switch session.source {
        case "lan": return "局域网"
        case "manual": return "手填直连"
        case "claimed": return "账号节点 · 局域网"
        case "claimed-relay": return "账号节点 · 中继"
        default: return session.source
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                BrandMark(size: 34)
                VStack(alignment: .leading, spacing: 1) {
                    Text("Xgrass").font(.system(size: 17 * scale, weight: .semibold)).foregroundStyle(c.text)
                    Text(session.label).font(.system(size: 12 * scale)).foregroundStyle(c.secondary).lineLimit(1)
                }
                Spacer()
                XIconButton(systemName: "xmark", label: "关闭抽屉", action: onClose)
            }
            .padding(.horizontal, 14).padding(.top, 8).padding(.bottom, 10)
            Divider().overlay(c.border)
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("当前节点").font(.system(size: 11 * scale, weight: .semibold)).foregroundStyle(c.tertiary)
                        Text(session.label).font(.system(size: 15 * scale, weight: .semibold)).foregroundStyle(c.text)
                        Text("\(sourceLabel) · 协议 v\(1)").font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                        if !session.model.isEmpty {
                            Text("\(session.provider)/\(session.model)").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary).lineLimit(1)
                        }
                        if !session.workdir.isEmpty {
                            Text(session.workdir).font(.system(size: 11 * scale, design: .monospaced)).foregroundStyle(c.tertiary).lineLimit(2)
                        }
                    }
                    .padding(12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(c.bgSoft).clipShape(RoundedRectangle(cornerRadius: 14))

                    if let account = connections.account {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("账号").font(.system(size: 11 * scale, weight: .semibold)).foregroundStyle(c.tertiary)
                            Text(account.user.email).font(.system(size: 13 * scale, weight: .medium)).foregroundStyle(c.text)
                            Text("已登录 · \(connections.devices.count) 台已登记设备")
                                .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                        }
                        .padding(12).frame(maxWidth: .infinity, alignment: .leading)
                        .background(c.bgSoft).clipShape(RoundedRectangle(cornerRadius: 14))
                    }

                    VStack(spacing: 0) {
                        XSettingRowSimple(title: "连接与设备", icon: "wifi", chevron: true, action: onOpenConnection)
                        XDivider()
                        XSettingRowSimple(title: "应用中心", icon: "square.grid.2x2", value: "\(apps.listState.apps.count)", chevron: true, action: onOpenApps)
                        XDivider()
                        XSettingRowSimple(title: "设置", icon: "gearshape", chevron: true, action: onOpenSettings)
                    }
                    .background(c.surface).clipShape(RoundedRectangle(cornerRadius: 16))
                    .overlay(RoundedRectangle(cornerRadius: 16).stroke(c.border, lineWidth: 0.5))
                }
                .padding(14)
            }
            Spacer(minLength: 0)
            Divider().overlay(c.border)
            HStack(spacing: 10) {
                Button(action: onOpenConnection) {
                    HStack(spacing: 8) {
                        Image(systemName: "server.rack").font(.system(size: 14))
                        Text(session.label).font(.system(size: 13 * scale, weight: .medium)).lineLimit(1)
                        Spacer(minLength: 0)
                    }
                    .foregroundStyle(c.text)
                    .padding(.horizontal, 12)
                    .frame(maxWidth: .infinity, minHeight: 44)
                    .background(c.bgSoft)
                    .clipShape(Capsule())
                }.buttonStyle(.plain).accessibilityLabel("节点与连接")
                Button(action: onOpenApps) {
                    Image(systemName: "square.grid.2x2").font(.system(size: 17, weight: .medium))
                        .foregroundStyle(c.text).frame(width: 44, height: 44)
                        .background(c.bgSoft).clipShape(Circle())
                }.buttonStyle(.plain).accessibilityLabel("应用中心")
                Button(action: onOpenSettings) {
                    Image(systemName: "gearshape").font(.system(size: 17, weight: .medium))
                        .foregroundStyle(c.text).frame(width: 44, height: 44)
                        .background(c.bgSoft).clipShape(Circle())
                }.buttonStyle(.plain).accessibilityLabel("设置")
            }
            .padding(.horizontal, 10).padding(.top, 9).padding(.bottom, 13)
        }
        .background(c.bg.ignoresSafeArea())
        .overlay(alignment: .trailing) { Rectangle().fill(c.border).frame(width: 0.5).ignoresSafeArea() }
    }
}

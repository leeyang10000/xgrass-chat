import SwiftUI
import UIKit

struct ChatScreen: View {
    @ObservedObject var chat: ChatController
    @ObservedObject var appearance: AppearanceController
    @ObservedObject var settings: SettingsRepository
    @ObservedObject var apps: AppsController
    @ObservedObject var connections: ConnectionController
    let session: SessionInfo
    @ObservedObject var taskRepository: TaskRepository
    @Binding var drawerOpen: Bool
    @State private var drawerProgress: CGFloat = 0
    @State private var drawerDragging = false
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
            let progress = drawerProgress
            let cardScale = 1 - (1 - UiMetrics.drawerCardScale) * progress
            let cardOffset = max(0, drawerW) * progress
            let cardRadius = UiMetrics.drawerCardRadius * progress
            let bottomInset = UiMetrics.drawerChatBottomPadding(
                safeBottom: windowInsets.bottom,
                heightGap: max(0, windowBounds().height - size.height)
            )
            ZStack(alignment: .leading) {
                c.bg
                // Drawer sits behind the scaled chat card and fills the screen,
                // including the status-bar and home-indicator regions.
                DrawerView(connections: connections, session: session, state: chat.state,
                           repository: taskRepository,
                           safeInsets: insets,
                           onClose: { closeDrawer() },
                           onOpenConnection: { closeDrawer(); onOpenConnection() },
                           onOpenSettings: { closeDrawer(); onOpenSettings() },
                           onOpenApps: { closeDrawer(); onOpenApps() },
                           onOpenTask: { id in closeDrawer(); onOpenTask(id) },
                           onLoadOlder: { chat.loadOlder() })
                    .frame(width: drawerW, height: size.height)
                    .offset(x: (progress - 1) * drawerW)
                    .allowsHitTesting(progress > 0.02)
                    .accessibilityHidden(progress < 0.02)
                    .accessibilityAction(.escape) { closeDrawer() }
                chatColumn(topInset: UiMetrics.drawerChatTopPadding(safeTop: insets.top),
                           bottomInset: bottomInset,
                           leadingInset: insets.leading,
                           trailingInset: insets.trailing)
                    .frame(width: size.width, height: size.height)
                    .background(c.bg)
                    .clipShape(RoundedRectangle(cornerRadius: cardRadius, style: .continuous))
                    .geometryGroup()
                    .compositingGroup()
                    .shadow(color: Color.black.opacity(0.18 * progress), radius: 24 * progress, x: -8, y: 0)
                    .scaleEffect(cardScale, anchor: .leading)
                    .offset(x: cardOffset)
                    .allowsHitTesting(!drawerOpen)
                    .accessibilityHidden(drawerOpen)
                if drawerOpen {
                    HStack(spacing: 0) {
                        Color.clear
                            .frame(width: drawerW)
                            .allowsHitTesting(false)
                        Color.clear
                            .contentShape(Rectangle())
                            .onTapGesture { closeDrawer() }
                            .gesture(drawerDragGesture(width: drawerW))
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    Color.clear
                        .frame(width: 28)
                        .frame(maxHeight: .infinity, alignment: .topLeading)
                        .contentShape(Rectangle())
                        .gesture(drawerDragGesture(width: drawerW))
                        .padding(.top, insets.top + UiMetrics.headerHeight)
                }
            }
            .frame(width: size.width, height: size.height)
            .clipped()
        }
        .ignoresSafeArea(.container)
        .background(c.bg.ignoresSafeArea(.container))
        .onAppear {
            drawerProgress = drawerOpen ? 1 : 0
        }
        .onChange(of: drawerOpen) { _, open in
            let target: CGFloat = open ? 1 : 0
            guard !drawerDragging, abs(drawerProgress - target) > 0.001 else { return }
            withAnimation(.spring(response: 0.34, dampingFraction: 0.9)) {
                drawerProgress = target
            }
        }
        .onChange(of: session.generation) { _, _ in
            if drawerOpen { setDrawer(false) }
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
            ChatHeader(nodeName: session.label, streamStatus: chat.state.streamStatus, stats: chat.state.stats,
                       onOpenDrawer: { setDrawer(true) })
                .id(session.generation)
            ChatTimelineView(state: chat.state, codeCollapsed: settings.codeBlockCollapsed,
                             streamStatus: chat.state.streamStatus,
                             onOpenTask: onOpenTask,
                             onOpenPreview: onOpenNodePreview,
                             onPreviewFence: { name, code in onPreviewInline(name, code) },
                             onQuote: { chat.addQuote($0) },
                             onRetryHistory: { chat.retryHistory() },
                             onLoadOlder: { chat.loadOlder() },
                             loadImage: { path in await chat.fetchAttachmentBytes(path: path) },
                             loadKbPage: { docId, pageNo in
                                 try await taskRepository.loadKbPage(docId: docId, pageNo: pageNo)
                             })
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
        drawerDragging = false
        withAnimation(.spring(response: 0.34, dampingFraction: 0.9)) {
            drawerProgress = open ? 1 : 0
            drawerOpen = open
        }
    }

    private func drawerDragGesture(width: CGFloat) -> some Gesture {
        DragGesture(minimumDistance: 8, coordinateSpace: .local)
            .onChanged { value in
                if abs(value.translation.height) > abs(value.translation.width) + 8 { return }
                drawerDragging = true
                drawerProgress = UiMetrics.drawerProgress(
                    open: drawerOpen,
                    translation: value.translation.width,
                    width: width
                )
            }
            .onEnded { value in
                let projected = UiMetrics.drawerProgress(
                    open: drawerOpen,
                    translation: value.predictedEndTranslation.width,
                    width: width
                )
                let velocity = value.predictedEndTranslation.width - value.translation.width
                setDrawer(UiMetrics.drawerShouldOpen(progress: projected, velocity: velocity))
            }
    }

    private func closeDrawer() { setDrawer(false) }

    @ViewBuilder
    private var promptOrComposer: some View {
        if chat.state.awaitingSessionData {
            EmptyView()
        } else if let approval = chat.state.approvals.first {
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

private struct ChatHeader: View {
    let nodeName: String
    let streamStatus: String
    let stats: SessionStats
    @State private var showUsage = false
    let onOpenDrawer: () -> Void

    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.xLocale) private var locale
    @ScaledMetric(relativeTo: .headline) private var titleSize: CGFloat = 17
    @ScaledMetric(relativeTo: .caption) private var detailSize: CGFloat = 12

    private var en: Bool { locale == "en" }
    private var title: String { nodeName.isEmpty ? "Xgrass" : nodeName }
    private var status: (symbol: String, color: Color, label: String) {
        switch streamStatus {
        case "open": return ("link", c.green, en ? "Connected" : "已连接")
        case "connecting": return ("ellipsis.circle", c.amber, en ? "Connecting" : "连接中")
        case "reconnecting": return ("arrow.triangle.2.circlepath", c.amber, en ? "Reconnecting" : "重连中")
        case "unauthorized": return ("lock", c.red, en ? "Auth expired" : "鉴权失效")
        case "forbidden": return ("nosign", c.red, en ? "Access denied" : "权限不足")
        default: return ("wifi.slash", c.secondary, en ? "Disconnected" : "已断开")
        }
    }

    var body: some View {
        // Equal side slots keep the node centered even before usage data arrives.
        let sideWidth: CGFloat = 64
        HStack(spacing: UiSpace.md) {
            Button(action: onOpenDrawer) {
                Image(systemName: "sidebar.left")
                    .font(.system(size: 18, weight: .medium))
                    .foregroundStyle(c.text)
                    .frame(width: UiMetrics.touchTarget, height: UiMetrics.touchTarget)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel(en ? "Menu" : "菜单")
            .frame(width: sideWidth, alignment: .leading)

            HStack(spacing: UiSpace.sm) {
                Image(systemName: status.symbol)
                    .font(.system(size: 16, weight: .medium))
                    .foregroundStyle(status.color)
                    .frame(width: 21)
                Text(title)
                    .font(.system(size: min(titleSize * scale, 28), weight: .medium))
                    .foregroundStyle(c.text)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            .frame(maxWidth: .infinity)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(title)
            .accessibilityValue(status.label)
            .accessibilityAddTraits(.isHeader)

            ZStack {
                if stats.hasData {
                    Button { showUsage = true } label: {
                        Group {
                            if let percent = stats.contextPercent {
                                contextUsage(percent)
                            } else {
                                Image(systemName: "chart.bar")
                                    .font(.system(size: 18, weight: .medium))
                                    .foregroundStyle(c.text)
                                    .frame(width: UiMetrics.touchTarget)
                            }
                        }
                        .frame(width: sideWidth, height: UiMetrics.touchTarget, alignment: .trailing)
                        .contentShape(Rectangle())
                    }
                    .accessibilityLabel(en ? "Session usage" : "会话用量")
                    .accessibilityValue(stats.contextPercent.map { en ? "\($0)% of context used" : "上下文占用 \($0)%" } ?? "")
                }
            }
            .frame(width: sideWidth)
            .sheet(isPresented: $showUsage) { UsageSheet(session: stats) }
        }
        .buttonStyle(.plain)
        .padding(.horizontal, UiSpace.lg)
        .padding(.vertical, UiSpace.xs)
        .frame(minHeight: UiMetrics.headerHeight)
        .overlay(alignment: .bottom) { c.border.frame(height: 0.5) }
    }

    private func contextUsage(_ percent: Int) -> some View {
        HStack(spacing: UiSpace.sm) {
            Circle().stroke(c.borderStrong, lineWidth: 2)
                .overlay {
                    Circle().trim(from: 0, to: CGFloat(percent) / 100)
                        .stroke(percent > 85 ? c.amber : c.blue, style: StrokeStyle(lineWidth: 2, lineCap: .round))
                        .rotationEffect(.degrees(-90))
                }
                .frame(width: 15, height: 15)
            Text("\(percent)%")
                .font(.system(size: min(detailSize * scale, 18), weight: .medium))
                .monospacedDigit()
                .foregroundStyle(c.secondary)
                .lineLimit(1)
                .minimumScaleFactor(0.65)
        }
        .padding(.trailing, UiSpace.xs)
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
    let state: ChatState
    @ObservedObject var repository: TaskRepository
    var safeInsets: EdgeInsets = EdgeInsets()
    var onClose: () -> Void
    var onOpenConnection: () -> Void
    var onOpenSettings: () -> Void
    var onOpenApps: () -> Void
    var onOpenTask: (Int) -> Void
    var onLoadOlder: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.xLocale) private var locale
    @State private var taskQuery = ""
    @State private var taskItems: [TaskCard] = []
    @State private var taskHasMore = false
    @State private var taskBeforeId: Int? = nil
    @State private var taskTotal = 0
    @State private var taskLoading = false

    private var en: Bool { locale == "en" }

    private var baseTasks: [TaskCard] { taskItems.isEmpty ? state.recentTasks : taskItems }

    private var visibleTasks: [TaskCard] {
        let needle = taskQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if needle.isEmpty { return baseTasks }
        return baseTasks.filter { task in
            [task.title, task.task, task.subAgentName, task.className, "#\(task.taskId)", task.status,
             statusLabel(task.status, locale: locale)]
                .joined(separator: "\n").lowercased().contains(needle)
        }
    }

    @MainActor
    private func loadFirstTasks() async {
        taskLoading = true
        if let page = try? await repository.listTasks(beforeId: nil) {
            taskItems = page.tasks
            taskHasMore = page.hasMore
            taskBeforeId = page.beforeId
            taskTotal = page.total
        }
        taskLoading = false
    }

    @MainActor
    private func loadOlderTasks() async {
        guard taskHasMore, let before = taskBeforeId, !taskLoading else { return }
        taskLoading = true
        if let page = try? await repository.listTasks(beforeId: before) {
            let known = Set(taskItems.map(\.taskId))
            taskItems += page.tasks.filter { !known.contains($0.taskId) }
            taskHasMore = page.hasMore
            taskBeforeId = page.beforeId
            taskTotal = page.total
        }
        taskLoading = false
    }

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

            VStack(alignment: .leading, spacing: 2) {
                DrawerNavRow(brand: true, title: en ? "Chat" : "当前对话", selected: true, action: onClose)
                DrawerNavRow(systemName: "wifi", title: en ? "Connection" : "连接与设备", action: onOpenConnection)
                DrawerNavRow(systemName: "square.grid.2x2", title: en ? "Apps" : "应用中心", action: onOpenApps)
            }
            .padding(.horizontal, 10)

            taskListChrome

            ScrollView {
                LazyVStack(alignment: .leading, spacing: 2) {
                    taskRows
                }
                .padding(.horizontal, 10)
                .padding(.bottom, UiSpace.huge)
            }
            .scrollBounceBehavior(.basedOnSize)
            .overlay(alignment: .bottom) {
                LinearGradient(colors: [c.bg.opacity(0), c.bg], startPoint: .top, endPoint: .bottom)
                    .overlay(alignment: .bottom) {
                        LinearGradient(colors: [c.overlay.opacity(0), c.overlay.opacity(c.dark ? 0.2 : 0.09)],
                                       startPoint: .top, endPoint: .bottom)
                            .frame(height: UiSpace.lg)
                    }
                    .frame(height: UiSpace.huge)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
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
        .task(id: session.generation) { await loadFirstTasks() }
    }

    @ViewBuilder
    private var taskListChrome: some View {
        let running = baseTasks.filter { ["pending", "running", "waiting_user", "sleeping"].contains($0.status) }.count
        let total = max(taskTotal, baseTasks.count)
        HStack {
            Text(en ? "Tasks" : "任务")
                .font(.system(size: 13 * scale, weight: .medium))
                .foregroundStyle(c.secondary)
                .accessibilityAddTraits(.isHeader)
            Spacer()
            Text(en ? "\(running) running · \(total) total" : "运行中 \(running) · 共 \(total)")
                .font(.system(size: 11 * scale))
                .foregroundStyle(c.tertiary)
        }
        .padding(.horizontal, 22)
        .padding(.top, UiSpace.xxl)
        .padding(.bottom, UiSpace.sm)

        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").font(.system(size: 13)).foregroundStyle(c.tertiary)
            TextField(en ? "Search tasks" : "搜索任务", text: $taskQuery)
                .font(.system(size: 12 * scale)).foregroundStyle(c.text)
            if !taskQuery.isEmpty {
                Button { taskQuery = "" } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(c.tertiary)
                        .frame(width: 32, height: 44).contentShape(Rectangle())
                }.buttonStyle(.plain).accessibilityLabel(en ? "Clear search" : "清空搜索")
            }
        }
        .padding(.horizontal, 9)
        .frame(height: 44)
        .background(c.surface)
        .clipShape(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous)
                .stroke(c.borderStrong, lineWidth: 1)
        )
        .padding(.horizontal, 10)
        .padding(.bottom, 4)
    }

    @ViewBuilder
    private var taskRows: some View {
        let tasks = visibleTasks
        let needle = taskQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        ForEach(tasks) { task in
            Button { onOpenTask(task.taskId) } label: {
                VStack(alignment: .leading, spacing: UiSpace.xs) {
                    Text((task.title.isEmpty ? task.task : task.title).isEmpty
                         ? (en ? "Task #\(task.taskId)" : "任务 #\(task.taskId)")
                         : (task.title.isEmpty ? task.task : task.title))
                        .font(.system(size: 15 * scale))
                        .foregroundStyle(c.text)
                        .lineLimit(1)
                    HStack(spacing: UiSpace.sm) {
                        Circle().fill(statusColor(task.status, c)).frame(width: 6, height: 6)
                        Text(statusLabel(task.status, locale: locale)).fixedSize()
                        Text("#\(task.taskId)").monospacedDigit()
                        if !task.subAgentName.isEmpty { Text("· \(task.subAgentName)") }
                    }
                    .font(.system(size: 12 * scale))
                    .foregroundStyle(c.secondary)
                    .lineLimit(1)
                }
                .padding(.horizontal, UiSpace.lg)
                .padding(.vertical, UiSpace.md)
                .frame(maxWidth: .infinity, minHeight: UiMetrics.touchTarget, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }

        if taskHasMore && taskBeforeId != nil {
            Color.clear
                .frame(height: 1)
                .accessibilityHidden(true)
                .onAppear { Task { await loadOlderTasks() } }
                .id(taskBeforeId)
        }
        if taskLoading {
            ProgressView()
                .frame(maxWidth: .infinity, minHeight: UiMetrics.touchTarget)
                .accessibilityLabel(en ? "Loading more tasks" : "正在加载任务")
        } else if tasks.isEmpty {
            Text(needle.isEmpty
                 ? (en ? "No tasks yet" : "暂无任务")
                 : (en ? "No matching tasks" : "没有匹配的任务"))
                .font(.system(size: 14 * scale))
                .foregroundStyle(c.secondary)
                .padding(.horizontal, UiSpace.lg)
                .padding(.vertical, UiSpace.md)
        }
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

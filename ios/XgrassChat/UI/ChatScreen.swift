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
    var drawerSwipeEnabled: Bool = true
    var onOpenConnection: () -> Void
    var onOpenSettings: () -> Void
    var onOpenApps: () -> Void
    var onOpenTask: (Int) -> Void
    var onOpenNodePreview: (String, String, String) -> Void
    var onPreviewLocal: (PendingAttachment) -> Void
    var onPreviewInline: (String, String) -> Void

    @Environment(\.xColors) private var c
    @Environment(\.xLocale) private var locale
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var composerOverlayHeight: CGFloat = 0
    @State private var headerOverlayHeight: CGFloat = 0
    @State private var showBackToBottom = false
    @State private var jumpEpoch = 0
    @State private var selectingMessage = false
    @State private var holdSpeak = HoldSpeakChrome()

    var body: some View {
        GeometryReader { geo in
            let safeArea = ChatSafeArea(geo)
            let insets = safeArea.insets
            let size = geo.size
            let drawerW = UiMetrics.drawerWidth(windowWidth: size.width, leftInset: insets.leading)
            let topInset = UiMetrics.drawerChatTopPadding(safeTop: insets.top)
            let bottomInset = safeArea.bottom
            DrawerStage(
                open: $drawerOpen,
                generation: session.generation,
                size: size,
                drawerWidth: drawerW,
                swipeEnabled: drawerSwipeEnabled && !selectingMessage,
                drawerContent: IsolatedStageContent(
                    key: DrawerPanelKey(
                        generation: session.generation,
                        label: session.label,
                        insets: insets,
                        isPresented: drawerOpen,
                        streamStatus: chat.state.streamStatus,
                        appearance: appearance.state,
                        dark: c.dark
                    ),
                    content: DrawerView(
                        connections: connections,
                        session: session,
                        tasks: chat.taskProjection,
                        repository: taskRepository,
                        safeInsets: insets,
                        isPresented: drawerOpen,
                        streamStatus: chat.state.streamStatus,
                        onClose: { closeDrawer() },
                        onOpenConnection: { closeDrawer(); onOpenConnection() },
                        onOpenSettings: { closeDrawer(); onOpenSettings() },
                        onOpenApps: { closeDrawer(); onOpenApps() },
                        onOpenTask: { id in closeDrawer(); onOpenTask(id) }
                    )
                ),
                chatContent: chatColumn(topInset: topInset, bottomInset: bottomInset,
                                       leadingInset: insets.leading, trailingInset: insets.trailing)
            )
        }
        .onPreferenceChange(MessageSelectionActive.self) { selectingMessage = $0 }
        .ignoresSafeArea(.container)
        .ignoresSafeArea(.keyboard, edges: drawerOpen ? .bottom : [])
        .background(c.bg.ignoresSafeArea(.container))
    }

    private func chatColumn(topInset: CGFloat, bottomInset: CGFloat, leadingInset: CGFloat, trailingInset: CGFloat) -> some View {
        ChatTimelineView(state: chat.state, codeCollapsed: settings.codeBlockCollapsed,
                         streamStatus: chat.state.streamStatus,
                         onOpenTask: onOpenTask,
                         onOpenPreview: onOpenNodePreview,
                         onPreviewFence: { name, code in onPreviewInline(name, code) },
                         onQuote: { chat.addQuote($0) },
                         onSpeak: { chat.speakReply($0, key: $1) },
                         onRetryHistory: { chat.retryHistory() },
                         onLoadOlder: { retry in chat.loadOlder(retryAfterFailure: retry) },
                         loadImage: { path in await chat.fetchAttachmentBytes(path: path) },
                         loadKbPage: { docId, pageNo in
                             try await taskRepository.loadKbPage(docId: docId, pageNo: pageNo)
                         },
                         topReserve: headerOverlayHeight,
                         bottomReserve: composerOverlayHeight,
                         jumpEpoch: jumpEpoch,
                         showBackToBottom: $showBackToBottom)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .transaction { $0.animation = nil }
            .overlay(alignment: .top) {
                ChatHeader(accountEmail: connections.account?.user.email,
                           deviceLabel: session.label,
                           source: session.source, streamStatus: chat.state.streamStatus,
                           stats: chat.state.stats, onOpenDrawer: { setDrawer(true) })
                    .id(session.generation)
                    .padding(.top, topInset)
                    .frame(maxWidth: .infinity)
                    .background { ChatOverlayVeil(edge: .top) }
                    .background {
                        GeometryReader { geo in
                            Color.clear.preference(key: HeaderOverlayHeightKey.self, value: geo.size.height)
                        }
                    }
                    .fixedSize(horizontal: false, vertical: true)
            }
            .overlay(alignment: .bottom) {
                ZStack(alignment: .bottom) {
                    ChatOverlayVeil(edge: .bottom)
                    VStack(spacing: 0) {
                        Color.clear.frame(height: UiMetrics.headerVeilPad)
                        promptOrComposer
                    }
                    .padding(.bottom, bottomInset)
                    .frame(maxWidth: .infinity)
                    .background {
                        GeometryReader { geo in
                            Color.clear.preference(key: ComposerOverlayHeightKey.self, value: geo.size.height)
                        }
                    }
                }
                .fixedSize(horizontal: false, vertical: true)
            }
            .overlay(alignment: .bottom) {
                if holdSpeak.active {
                    HoldSpeakOverlay(
                        cancelling: holdSpeak.cancelling,
                        level: holdSpeak.level,
                        locale: locale,
                        reduceMotion: reduceMotion,
                        bottomBleed: bottomInset
                    )
                    .frame(maxWidth: .infinity)
                    .frame(height: CGFloat(HoldSpeak.overlayHeight) + bottomInset)
                    .allowsHitTesting(false)
                    .transition(reduceMotion ? .opacity : .opacity)
                }
            }
            .overlay(alignment: .bottomTrailing) {
                if showBackToBottom {
                    BackToBottomButton { jumpEpoch += 1 }
                        .padding(.trailing, UiMetrics.readingGutter)
                        .padding(.bottom, composerOverlayHeight + UiMetrics.transcriptBottomGap)
                        .zIndex(20)
                }
            }
            .onPreferenceChange(HeaderOverlayHeightKey.self) { headerOverlayHeight = $0 }
            .onPreferenceChange(ComposerOverlayHeightKey.self) { composerOverlayHeight = $0 }
            .onPreferenceChange(HoldSpeakChromeKey.self) { holdSpeak = $0 }
            .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: holdSpeak.active)
            .padding(.leading, leadingInset)
            .padding(.trailing, trailingInset)
    }

    private func setDrawer(_ open: Bool) {
        if drawerOpen != open { dismissKeyboard() }
        drawerOpen = open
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
            ChatComposerView(chat: chat, appearance: appearance, settings: settings, onPreviewAttachment: onPreviewLocal)
        }
    }
}

private struct DrawerPanelKey: Equatable {
    let generation: Int64
    let label: String
    let insets: EdgeInsets
    let isPresented: Bool
    let streamStatus: String
    let appearance: AppearanceState
    let dark: Bool
}

private struct IsolatedStageContent<Content: View, Key: Equatable>: View, Equatable {
    let key: Key
    let content: Content

    var body: some View { content }

    static func == (lhs: IsolatedStageContent, rhs: IsolatedStageContent) -> Bool {
        lhs.key == rhs.key
    }
}

private final class DrawerMotionModel: NSObject, ObservableObject {
    @Published private(set) var progress: CGFloat = 0
    private var spring = DrawerSpring.settled(0)
    private var link: CADisplayLink?
    private var lastTimestamp: CFTimeInterval = 0

    var isAnimating: Bool { link != nil }

    deinit {
        link?.invalidate()
    }

    func setProgress(_ value: CGFloat) {
        stopAnimation()
        let value = min(1, max(0, value))
        spring = DrawerSpring.settled(value)
        if progress != value { progress = value }
    }

    func setDragProgress(_ value: CGFloat) {
        stopAnimation()
        let value = min(1, max(0, value))
        if spring.value != value {
            spring.value = value
            spring.velocity = 0
            spring.target = value
        }
        if progress != value { progress = value }
    }

    func animate(to target: CGFloat, animated: Bool) {
        let target = min(1, max(0, target))
        if !animated || abs(progress - target) < 0.0005 {
            setProgress(target)
            return
        }
        if link != nil && abs(spring.target - target) < 0.0005 { return }
        stopAnimation()
        spring = DrawerSpring(value: progress, velocity: 0, target: target, elapsed: 0)
        lastTimestamp = 0
        let display = CADisplayLink(target: self, selector: #selector(tick(_:)))
        display.add(to: .main, forMode: .common)
        link = display
    }

    private func stopAnimation() {
        link?.invalidate()
        link = nil
        lastTimestamp = 0
    }

    @objc private func tick(_ display: CADisplayLink) {
        guard lastTimestamp > 0 else {
            lastTimestamp = display.timestamp
            return
        }
        let dt = CGFloat(display.timestamp - lastTimestamp)
        lastTimestamp = display.timestamp
        let active = spring.step(dt: dt)
        let value = min(1, max(0, spring.value))
        if progress != value { progress = value }
        if !active {
            stopAnimation()
            let final = min(1, max(0, spring.target))
            if progress != final { progress = final }
        }
    }
}

private struct DrawerStage<DrawerContent: View & Equatable, ChatContent: View>: View {
    @Binding var open: Bool
    let generation: Int64
    let size: CGSize
    let drawerWidth: CGFloat
    var swipeEnabled: Bool = true
    let drawerContent: DrawerContent
    let chatContent: ChatContent

    @StateObject private var motion = DrawerMotionModel()
    @State private var dragState = DrawerDragPolicy()
    @Environment(\.xColors) private var c
    @Environment(\.xLocale) private var locale
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let progress = motion.progress
        let cardOffset = max(0, drawerWidth) * progress
        let cardRadius = UiMetrics.drawerCardRadius * progress
        ZStack(alignment: .leading) {
            c.bg
            // Drawer sits behind the sliding chat card and fills the screen,
            // including the status-bar and home-indicator regions.
            EquatableView(content: drawerContent)
                .frame(width: drawerWidth, height: size.height)
                .offset(x: (progress - 1) * drawerWidth)
                .allowsHitTesting(progress > 0.02)
                .accessibilityHidden(progress < 0.02)
                .accessibilityAction(.escape) { closeDrawer() }
            chatContent
                .frame(width: size.width, height: size.height)
                .background(c.bg)
                .clipShape(RoundedRectangle(cornerRadius: cardRadius, style: .continuous))
                .geometryGroup()
                .compositingGroup()
                .shadow(color: Color.black.opacity(0.18 * progress), radius: 24 * progress, x: -8, y: 0)
                .offset(x: cardOffset)
                .allowsHitTesting(!open)
                .accessibilityHidden(open)
            if open {
                HStack(spacing: 0) {
                    Color.clear
                        .frame(width: drawerWidth)
                        .allowsHitTesting(false)
                    DrawerChatScrim(
                        accessibilityLabel: locale == "en" ? "Close menu" : "关闭菜单"
                    ) { keyboardVisible in
                        if DrawerSwipePolicy.chatScrimClosesDrawer(keyboardVisible: keyboardVisible) {
                            closeDrawer()
                        } else {
                            dismissKeyboard()
                        }
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .background {
            DrawerSwipeCatcher(
                width: drawerWidth,
                size: size,
                enabled: swipeEnabled,
                onChanged: { translation in handleDrawerDragChanged(translation, width: drawerWidth) },
                onEnded: { translation, predicted in handleDrawerDragEnded(translation: translation, predicted: predicted, width: drawerWidth) },
                onCancel: { cancelDrawerDrag() }
            )
        }
        .frame(width: size.width, height: size.height)
        .clipped()
        .onAppear {
            motion.setProgress(open ? 1 : 0)
        }
        .onChange(of: open) { _, next in
            guard !dragState.dragging else { return }
            motion.animate(to: next ? 1 : 0, animated: !reduceMotion)
        }
        .onChange(of: swipeEnabled) { _, enabled in
            if !enabled { cancelDrawerDrag() }
        }
        .onChange(of: generation) { _, _ in
            dragState.reset()
            if open {
                closeDrawer()
            } else {
                motion.setProgress(0)
            }
        }
        .onDisappear {
            dragState.reset()
            motion.setProgress(0)
        }
    }

    private func setDrawer(_ open: Bool) {
        if self.open != open { dismissKeyboard() }
        dragState.reset()
        self.open = open
        motion.animate(to: open ? 1 : 0, animated: !reduceMotion)
    }

    private func closeDrawer() { setDrawer(false) }

    private func cancelDrawerDrag() {
        if let open = dragState.cancel() {
            setDrawer(open)
        } else {
            dragState.reset()
        }
    }

    private func handleDrawerDragChanged(_ translation: CGSize, width: CGFloat) {
        if !dragState.isActive { dragState.begin() }
        let changed = dragState.update(translation: translation, width: width,
                                       visibleProgress: motion.progress)
        if dragState.dragging {
            if motion.isAnimating {
                motion.setDragProgress(dragState.progress)
            } else if changed {
                motion.setDragProgress(dragState.progress)
            }
        }
    }

    private func handleDrawerDragEnded(translation: CGSize, predicted: CGSize, width: CGFloat) {
        if let open = dragState.settle(translation: translation,
                                       predictedEndTranslation: predicted,
                                       width: width) {
            setDrawer(open)
        } else {
            dragState.reset()
        }
    }
}

struct ConnectionChromeIdentity: Equatable {
    let primary: String
    let secondary: String
    let secondaryIsStatus: Bool
}

func connectionChromeIdentity(email: String?, deviceLabel: String, route: String, connected: Bool) -> ConnectionChromeIdentity {
    let mail = email?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    let device = deviceLabel.trimmingCharacters(in: .whitespacesAndNewlines)
    let method = route.trimmingCharacters(in: .whitespacesAndNewlines)
    if !device.isEmpty {
        return ConnectionChromeIdentity(primary: device, secondary: method, secondaryIsStatus: !method.isEmpty)
    }
    if !mail.isEmpty {
        return ConnectionChromeIdentity(primary: mail, secondary: method, secondaryIsStatus: !method.isEmpty)
    }
    return ConnectionChromeIdentity(primary: method, secondary: "", secondaryIsStatus: false)
}

func connectionRouteLabel(source: String, locale: String) -> String {
    let en = locale == "en"
    switch source {
    case "embedded", "sidecar": return en ? "Local" : "本机"
    case "relay", "claimed-relay": return en ? "Relay" : "中继"
    case "manual", "account-manual": return en ? "Direct" : "手填"
    default: return en ? "LAN" : "局域网"
    }
}

func connectionStreamCopy(streamStatus: String, locale: String) -> String {
    let en = locale == "en"
    switch streamStatus {
    case "open": return en ? "Connected" : "已连接"
    case "connecting", "reconnecting": return en ? "Connecting" : "连接中"
    default: return en ? "Disconnected" : "已断开"
    }
}

func connectionChipColors(streamStatus: String, c: XColors) -> (background: Color, content: Color, border: Color) {
    switch streamStatus {
    case "open": return (c.green, c.primaryForeground, .clear)
    case "connecting": return (c.blue, c.primaryForeground, .clear)
    case "reconnecting", "unauthorized", "forbidden": return (c.red, c.onDanger, .clear)
    default: return (c.bgSoft, c.secondary, c.border)
    }
}

private struct ChatHeader: View {
    var accountEmail: String? = nil
    var deviceLabel: String = ""
    let source: String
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
    private var route: String { connectionRouteLabel(source: source, locale: locale) }
    private var connected: Bool { true }
    private var identity: ConnectionChromeIdentity {
        connectionChromeIdentity(
            email: accountEmail,
            deviceLabel: deviceLabel,
            route: route,
            connected: connected
        )
    }
    private var chip: (background: Color, content: Color, border: Color) {
        connectionChipColors(streamStatus: streamStatus, c: c)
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

            VStack(spacing: 3) {
                Text(identity.primary)
                    .font(.system(size: min(titleSize * scale, 28), weight: .medium))
                    .foregroundStyle(c.text)
                    .lineLimit(1)
                    .truncationMode(.middle)
                if !identity.secondary.isEmpty {
                    Text(identity.secondary)
                        .font(.system(size: min(11 * scale, 16), weight: identity.secondaryIsStatus ? .medium : .regular))
                        .foregroundStyle(identity.secondaryIsStatus ? chip.content : c.tertiary)
                        .lineLimit(1)
                        .padding(.horizontal, identity.secondaryIsStatus ? 7 : 0)
                        .padding(.vertical, identity.secondaryIsStatus ? 2 : 0)
                        .background {
                            if identity.secondaryIsStatus {
                                Capsule().fill(chip.background)
                            }
                        }
                        .overlay {
                            if identity.secondaryIsStatus {
                                Capsule().stroke(chip.border, lineWidth: 0.5)
                            }
                        }
                        .fixedSize()
                }
            }
            .frame(maxWidth: .infinity)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(identity.primary)
            .accessibilityValue([identity.secondary, connectionStreamCopy(streamStatus: streamStatus, locale: locale)]
                .filter { !$0.isEmpty }.joined(separator: ", "))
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
        .padding(.top, UiSpace.md)
        .padding(.bottom, UiSpace.md)
        .frame(minHeight: UiMetrics.headerHeight)
        .padding(.bottom, UiMetrics.headerVeilPad)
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
    @ObservedObject var tasks: ChatTaskProjection
    @ObservedObject var repository: TaskRepository
    var safeInsets: EdgeInsets = EdgeInsets()
    let isPresented: Bool
    var streamStatus: String = "open"
    var onClose: () -> Void
    var onOpenConnection: () -> Void
    var onOpenSettings: () -> Void
    var onOpenApps: () -> Void
    var onOpenTask: (Int) -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.xLocale) private var locale
    @State private var taskQuery = ""
    @State private var taskCache = DrawerTaskDerivationCache()

    private var en: Bool { locale == "en" }
    private var taskList: TaskListState { repository.listState(for: session.generation) }

    private var derivedTasks: DrawerTaskDerivation {
        let list = taskList
        return taskCache.derivation(pageTasks: list.tasks, recentTasks: tasks.recentTasks,
                                    pageTotal: list.total, query: taskQuery, locale: locale)
    }

    private func createTask() {
        let generation = session.generation
        let locale = locale
        guard !taskList.creating else { return }
        Task { @MainActor in
            switch await repository.createTask(locale: locale, generation: generation) {
            case .created(let task):
                guard repository.isCurrent(generation) else { return }
                taskQuery = ""
                onOpenTask(task.taskId)
            case .failed:
                guard repository.isCurrent(generation) else { return }
                AppToastCenter.shared.error(TaskDraft.createFailed(locale: locale))
            case .ignored:
                break
            }
        }
    }

    var body: some View {
        let derived = derivedTasks
        let searching = !taskQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return VStack(spacing: 0) {
            DrawerMainAgentCard(running: derived.runningCount, total: derived.totalCount, action: onClose)
                .padding(.horizontal, 10)
                .padding(.top, safeInsets.top + UiSpace.md)

            VStack(spacing: UiSpace.xxs) {
                DrawerNavRow(systemName: "square.grid.2x2", title: en ? "Apps" : "应用中心", action: onOpenApps)
                DrawerNavRow(systemName: "plus", title: TaskDraft.buttonLabel(locale: locale),
                             busy: taskList.creating,
                             busyLabel: en ? "Creating task" : "正在新建任务",
                             action: createTask)
                    .accessibilityIdentifier("drawer-new-task")
            }
            .padding(.horizontal, 10)
            .padding(.top, UiSpace.md)

            if derived.totalCount > 0 || searching {
                searchField
                    .padding(.horizontal, 10)
                    .padding(.top, UiSpace.md)
                    .padding(.bottom, UiSpace.xs)
            }

            GeometryReader { geo in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        taskRows(derived, searching: searching, minEmptyHeight: max(0, geo.size.height - 12))
                    }
                    .padding(UiSpace.sm)
                }
                .scrollBounceBehavior(.basedOnSize)
                .scrollDismissesKeyboard(.interactively)
            }
            .accessibilityLabel(en ? "Tasks" : "任务")

            footer
        }
        .padding(.leading, safeInsets.leading)
        .frame(maxHeight: .infinity, alignment: .top)
        .background(c.bg)
        .ignoresSafeArea(.keyboard)
        .task(id: session.generation) {
            await repository.loadFirstPage(generation: session.generation)
        }
        .onChange(of: isPresented) { _, presented in
            if presented { repository.refreshIfTrackingDrafts() }
        }
    }

    private var searchField: some View {
        HStack(spacing: UiSpace.sm) {
            Image(systemName: "magnifyingglass").font(.system(size: 14)).foregroundStyle(c.tertiary)
                .accessibilityHidden(true)
            TextField(en ? "Search tasks…" : "搜索任务…", text: $taskQuery)
                .font(.system(size: 14 * scale)).foregroundStyle(c.text)
                .autocorrectionDisabled()
                .accessibilityLabel(en ? "Search tasks" : "搜索任务")
            if !taskQuery.isEmpty {
                Button { taskQuery = "" } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(c.tertiary)
                        .frame(width: 32, height: 44).contentShape(Rectangle())
                }.buttonStyle(.plain).accessibilityLabel(en ? "Clear search" : "清空搜索")
            }
        }
        .padding(.horizontal, 10)
        .frame(minHeight: UiMetrics.touchTarget)
        .background(c.surface)
        .clipShape(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous)
                .strokeBorder(c.borderStrong, lineWidth: 1)
        )
    }

    @ViewBuilder
    private func taskRows(_ derived: DrawerTaskDerivation, searching: Bool, minEmptyHeight: CGFloat) -> some View {
        let tasks = derived.visibleTasks
        ForEach(tasks) { task in
            Button { onOpenTask(task.taskId) } label: {
                HStack(alignment: .top, spacing: 10) {
                    DrawerTaskMark(mark: DrawerTaskRow.mark(task.status), animated: isPresented)
                        .frame(width: 20, height: 20 * scale)
                    VStack(alignment: .leading, spacing: UiSpace.xxs) {
                        Text(DrawerTaskRow.title(task))
                            .font(.system(size: 15 * scale))
                            .foregroundStyle(c.text)
                        Text(DrawerTaskRow.meta(task, locale: locale))
                            .font(.system(size: 12 * scale))
                            .foregroundStyle(c.secondary)
                    }
                    .lineLimit(1)
                }
                .padding(.horizontal, UiSpace.lg + 2)
                .padding(.vertical, 9)
                .frame(maxWidth: .infinity, minHeight: UiMetrics.touchTarget, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(DrawerPressStyle())
        }

        let list = taskList
        let paging = list.hasMore && list.beforeId != nil
        if isPresented && paging {
            Color.clear
                .frame(height: 1)
                .accessibilityHidden(true)
                .onAppear {
                    guard isPresented else { return }
                    let generation = session.generation
                    Task { await repository.loadOlderPage(generation: generation) }
                }
                .id(list.beforeId)
        }
        if list.loading {
            ProgressView()
                .frame(maxWidth: .infinity, minHeight: UiMetrics.touchTarget)
                .accessibilityLabel(en ? "Loading more tasks" : "正在加载任务")
        } else if tasks.isEmpty {
            VStack(spacing: UiSpace.md) {
                Image(systemName: searching ? "magnifyingglass" : "checklist")
                    .font(.system(size: 22, weight: .light))
                    .foregroundStyle(c.tertiary)
                    .accessibilityHidden(true)
                Text(searching
                     ? (en ? "No matching tasks" : "没有匹配的任务")
                     : (en ? "No tasks yet" : "暂无任务"))
                    .font(.system(size: 14 * scale, weight: .semibold))
                    .foregroundStyle(c.secondary)
                if !searching {
                    Text(en ? "Tasks you create or the main agent dispatches appear here."
                            : "你新建的任务和主智能体派发的子任务会显示在这里。")
                        .font(.system(size: 13 * scale))
                        .foregroundStyle(c.secondary)
                        .multilineTextAlignment(.center)
                        .frame(maxWidth: 220 * scale)
                }
            }
            .padding(.horizontal, UiSpace.xl)
            .padding(.vertical, UiSpace.xxxl)
            .frame(maxWidth: .infinity, minHeight: minEmptyHeight)
            .accessibilityElement(children: .combine)
        }
    }

    private var footer: some View {
        let identity = connectionChromeIdentity(
            email: connections.account?.user.email,
            deviceLabel: session.label,
            route: connectionRouteLabel(source: session.source, locale: locale),
            connected: true
        )
        let chip = connectionChipColors(streamStatus: streamStatus, c: c)
        return HStack(spacing: UiSpace.xxs) {
            Button(action: onOpenConnection) {
                HStack(spacing: UiSpace.sm) {
                    if !identity.secondary.isEmpty {
                        Text(identity.secondary)
                            .font(.system(size: min(11 * scale, 16), weight: .medium))
                            .foregroundStyle(chip.content)
                            .lineLimit(1)
                            .padding(.horizontal, 9)
                            .padding(.vertical, 2)
                            .background(Capsule().fill(chip.background))
                            .overlay(Capsule().strokeBorder(chip.border, lineWidth: 0.5))
                            .fixedSize()
                    }
                    Text(identity.primary)
                        .font(.system(size: 13 * scale))
                        .foregroundStyle(c.text)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                .padding(.horizontal, UiSpace.md)
                .frame(maxWidth: .infinity, minHeight: UiMetrics.touchTarget, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(DrawerPressStyle())
            .accessibilityLabel(en ? "Account and device" : "账号与设备")
            .accessibilityValue([identity.primary, identity.secondary,
                                 connectionStreamCopy(streamStatus: streamStatus, locale: locale)]
                .filter { !$0.isEmpty }.joined(separator: ", "))

            drawerIconButton("gearshape", en ? "Settings" : "设置", onOpenSettings)
        }
        .padding(.horizontal, UiSpace.sm)
        .padding(.top, UiSpace.sm)
        .padding(.bottom, safeInsets.bottom + UiSpace.md)
        .background(c.bgSoft.opacity(0.45))
        .overlay(alignment: .top) { Rectangle().fill(c.border).frame(height: 0.5) }
    }

    private func drawerIconButton(_ systemName: String, _ label: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: systemName)
                .font(.system(size: 17))
                .foregroundStyle(c.secondary)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(DrawerPressStyle())
        .accessibilityLabel(label)
    }
}

/// Brand card for the main-agent conversation, with the task count pill.
private struct DrawerMainAgentCard: View {
    let running: Int
    let total: Int
    let action: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.xLocale) private var locale

    var body: some View {
        let en = locale == "en"
        let summary = DrawerTaskRow.summary(running: running, total: total, locale: locale)
        Button(action: action) {
            HStack(spacing: 10) {
                BrandMark(size: 36).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: UiSpace.xxs) {
                    Text("Xgrass")
                        .font(.system(size: 16 * scale, weight: .semibold))
                        .foregroundStyle(c.text)
                    Text(en ? "Main agent" : "主智能体")
                        .font(.system(size: 13 * scale))
                        .foregroundStyle(c.secondary)
                }
                .lineLimit(1)
                .layoutPriority(1)
                Spacer(minLength: 0)
                if total > 0 {
                    ViewThatFits(in: .horizontal) {
                        pill(summary)
                        pill("\(running > 0 ? running : total)")
                    }
                }
            }
            .padding(10)
            .frame(maxWidth: .infinity, minHeight: 60, alignment: .leading)
            .contentShape(Rectangle())
        }
        // The drawer only opens over the main conversation, so this card is always current.
        .buttonStyle(DrawerPressStyle(fill: c.blueSoft, border: c.blueBorder, radius: UiRadius.lg))
        .accessibilityLabel(en ? "Xgrass · Show main-agent conversation" : "Xgrass · 显示主智能体对话")
        .accessibilityValue(total > 0 ? summary : "")
        .accessibilityAddTraits(.isSelected)
    }

    private func pill(_ text: String) -> some View {
        HStack(spacing: 5) {
            Image(systemName: running > 0 ? "waveform.path.ecg" : "checklist")
                .font(.system(size: 12))
            Text(text)
                .font(.system(size: 12 * scale))
                .monospacedDigit()
                .lineLimit(1)
        }
        .foregroundStyle(running > 0 ? c.primaryForeground : c.blueStrong)
        .padding(.horizontal, UiSpace.md)
        .padding(.vertical, 3)
        .background(Capsule().fill(running > 0 ? c.blueStrong : c.surface))
        .fixedSize()
    }
}

/// Peer drawer entries (app center, new task) share this row.
private struct DrawerNavRow: View {
    let systemName: String
    let title: String
    var busy = false
    var busyLabel = ""
    let action: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                ZStack {
                    if busy {
                        ProgressView().controlSize(.small).tint(c.secondary)
                    } else {
                        Image(systemName: systemName)
                            .font(.system(size: 16, weight: .medium))
                    }
                }
                .frame(width: 20, height: 20)
                .accessibilityHidden(true)
                Text(title)
                    .font(.system(size: 15 * scale, weight: .medium))
                    .lineLimit(1)
            }
            .foregroundStyle(busy ? c.secondary : c.text)
            .padding(.horizontal, 10)
            .padding(.vertical, UiSpace.sm)
            .frame(maxWidth: .infinity, minHeight: UiMetrics.touchTarget, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(DrawerPressStyle())
        .disabled(busy)
        .accessibilityLabel(title)
        .accessibilityValue(busy ? busyLabel : "")
    }
}

private struct DrawerPressStyle: ButtonStyle {
    var fill: Color = .clear
    var border: Color? = nil
    var radius: CGFloat = UiRadius.md
    @Environment(\.xColors) private var c
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        return configuration.label
            .background {
                shape.fill(fill)
                    .overlay(shape.fill(c.text.opacity(configuration.isPressed ? 0.1 : 0)))
            }
            .overlay {
                if let border { shape.strokeBorder(border, lineWidth: 1) }
            }
            .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: configuration.isPressed)
    }
}

private struct DrawerTaskMark: View {
    let mark: DrawerTaskRow.Mark
    let animated: Bool
    @Environment(\.xColors) private var c
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Group {
            switch mark {
            case .done: Circle().fill(c.green).frame(width: 7, height: 7)
            case .idle: Circle().fill(c.tertiary).frame(width: 7, height: 7)
            case .cancelled:
                Image(systemName: "xmark").font(.system(size: 11, weight: .medium)).foregroundStyle(c.tertiary)
            case .running:
                TimelineView(.animation(paused: !animated || reduceMotion)) { context in
                    let turn = context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1.5) / 1.5
                    ZStack {
                        Circle().stroke(c.tertiary.opacity(0.25), lineWidth: 1.4)
                        Circle().trim(from: 0, to: 0.35)
                            .stroke(c.tertiary, style: StrokeStyle(lineWidth: 1.4, lineCap: .round))
                            .rotationEffect(.degrees(reduceMotion ? -90 : turn * 360))
                    }
                    .frame(width: 12, height: 12)
                }
            }
        }
        .accessibilityHidden(true)
    }
}

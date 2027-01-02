import SwiftUI

struct TaskDetailScreen: View {
    @StateObject private var controller: TaskDetailController
    @ObservedObject var settings: SettingsRepository
    @ObservedObject var appearance: AppearanceController
    @ObservedObject var chat: ChatController
    let taskId: Int
    var onBack: () -> Void
    var onOpenTask: (Int) -> Void = { _ in }
    var onOpenPreview: (String, String, String) -> Void
    var onPreviewFence: (String, String) -> Void

    @Environment(\.xColors) private var c
    @Environment(\.xLocale) private var locale
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @State private var composerOverlayHeight: CGFloat = 0
    @State private var headerOverlayHeight: CGFloat = 0
    @State private var showBackToBottom = false
    @State private var jumpEpoch = 0
    @State private var holdSpeak = HoldSpeakChrome()

    init(repository: TaskRepository, chat: ChatController, nodeManager: NodeSessionManager,
         store: SecureStore, settings: SettingsRepository, appearance: AppearanceController,
         taskId: Int, onBack: @escaping () -> Void,
         onOpenTask: @escaping (Int) -> Void = { _ in },
         onOpenPreview: @escaping (String, String, String) -> Void,
         onPreviewFence: @escaping (String, String) -> Void) {
        _controller = StateObject(wrappedValue: TaskDetailController(
            taskId: taskId, chat: chat, repository: repository, nodeManager: nodeManager, store: store))
        self.settings = settings
        self.appearance = appearance
        self.chat = chat
        self.taskId = taskId
        self.onBack = onBack
        self.onOpenTask = onOpenTask
        self.onOpenPreview = onOpenPreview
        self.onPreviewFence = onPreviewFence
    }

    private var state: TaskDetailController.State { controller.state }
    private var payload: TaskPreviewPayload? { state.payload }
    private var en: Bool { locale == "en" }
    private var chatUi: ChatState { state.asChatState() }

    @ViewBuilder
    private var screenHeader: some View {
        XScreenHeader(title: state.headerTitle(locale: locale), subtitle: state.headerSubtitle(locale: locale),
                      onBack: onBack,
                      trailing: state.canInterrupt
                      ? AnyView(XIconButton(
                          systemName: "stop.circle",
                          label: en ? "Interrupt sub-agent" : "中断子代理",
                          tint: c.red,
                          action: { controller.interruptSubAgent() }))
                      : nil,
                      fillBackground: false,
                      titleLineLimit: 1)
    }

    var body: some View {
        VStack(spacing: 0) {
            if state.loading && payload == nil {
                screenHeader
                LoadingPane(text: en ? "Loading task…" : "加载任务详情…")
                Spacer()
            } else if let error = state.error, payload == nil {
                screenHeader
                ContentUnavailableViewSimple(icon: "exclamationmark.triangle", title: en ? "Failed to load" : "加载失败",
                                             subtitle: error)
                if !state.notFound && !state.forbidden {
                    XButton(text: en ? "Retry" : "重试", kind: .secondary) { controller.retry() }
                }
                XButton(text: en ? "Back" : "返回", kind: .secondary, action: onBack)
                Spacer()
            } else {
                taskTimeline
            }
        }
        .background(c.bg.ignoresSafeArea())
        .onAppear { controller.start() }
        .onDisappear { controller.close() }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { controller.calibrate() }
        }
    }

    private var taskTimeline: some View {
        GeometryReader { geo in
            let safeArea = ChatSafeArea(geo)
            Group {
                ChatTimelineView(
                    state: chatUi,
                    codeCollapsed: settings.codeBlockCollapsed,
                    streamStatus: chatUi.streamStatus,
                    onOpenTask: onOpenTask,
                    onOpenPreview: onOpenPreview,
                    onPreviewFence: onPreviewFence,
                    onQuote: { _ in },
                    onSpeak: { chat.speakReply($0, key: $1) },
                    onRetryHistory: { controller.retry() },
                    onLoadOlder: { _ in false },
                    loadImage: { path in await chat.fetchAttachmentBytes(path: path) },
                    loadingProcess: state.loadingProcess,
                    processErrors: state.processErrors,
                    onRevealProcess: { controller.revealProcess($0) },
                    onRetryProcess: { assistant, seq in controller.retryProcess(assistant, seq: seq) },
                    loadKbPage: { docId, pageNo in
                        try await controller.loadKbPage(docId: docId, pageNo: pageNo)
                    },
                    topReserve: headerOverlayHeight,
                    bottomReserve: composerOverlayHeight,
                    jumpEpoch: jumpEpoch,
                    emptyHint: state.showsDraftHint ? TaskDraft.emptyHint(locale: locale) : nil,
                    showBackToBottom: $showBackToBottom
                )
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .transaction { $0.animation = nil }
                .overlay(alignment: .top) {
                    screenHeader
                        .padding(.top, safeArea.insets.top)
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
                            if !chatUi.awaitingSessionData {
                                if let question = chatUi.questions.first {
                                    QuestionPromptView(
                                        question: question,
                                        onSubmit: { answers in chat.answerQuestion(requestId: question.requestId, answers: answers) },
                                        onCancel: { chat.cancelQuestion(requestId: question.requestId) }
                                    )
                                } else {
                                    ChatComposerView(
                                        chat: chat,
                                        appearance: appearance,
                                        settings: settings,
                                        onPreviewAttachment: { _ in },
                                        enableSkills: true,
                                        skills: payload?.skills ?? [],
                                        hostedState: chatUi,
                                        onHostedDraft: { controller.updateDraft($0) },
                                        onHostedSend: { controller.sendDraft() },
                                        onHostedCompact: { controller.compactTask() },
                                        onHostedSetMode: { active in
                                            if active != state.planModeActive { controller.togglePlanMode() }
                                        },
                                        onHostedAbort: { controller.interruptSubAgent() },
                                        onHostedSkill: { skill in
                                            controller.updateDraft("/\(skill.name)")
                                            controller.sendDraft()
                                        }
                                    )
                                }
                            }
                        }
                        .padding(.bottom, safeArea.bottom)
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
                            bottomBleed: safeArea.bottom
                        )
                        .frame(maxWidth: .infinity)
                        .frame(height: CGFloat(HoldSpeak.overlayHeight) + safeArea.bottom)
                        .allowsHitTesting(false)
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
            }
            .onPreferenceChange(HeaderOverlayHeightKey.self) { headerOverlayHeight = $0 }
            .onPreferenceChange(ComposerOverlayHeightKey.self) { composerOverlayHeight = $0 }
            .onPreferenceChange(HoldSpeakChromeKey.self) { holdSpeak = $0 }
        }
        .ignoresSafeArea(.container, edges: .vertical)
    }
}

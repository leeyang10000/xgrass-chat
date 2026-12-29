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
    @Environment(\.xFontScale) private var scale
    @Environment(\.xLocale) private var locale
    @Environment(\.scenePhase) private var scenePhase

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

    var body: some View {
        VStack(spacing: 0) {
            XScreenHeader(title: "任务 #\(taskId)", subtitle: statusLabel(state.status, locale: locale),
                          onBack: onBack,
                          trailing: AnyView(Menu {
                              Button { controller.togglePlanMode() } label: {
                                  Label(state.planModeActive ? (en ? "Exit Plan mode" : "退出 Plan 模式") : (en ? "Enter Plan mode" : "进入 Plan 模式"),
                                        systemImage: "list.bullet.clipboard")
                              }
                              Button { controller.compactTask() } label: {
                                  Label(en ? "Compact context" : "压缩上下文", systemImage: "archivebox")
                              }
                              if (payload?.subAgentId ?? 0) > 0 {
                                  Button(role: .destructive) { controller.interruptSubAgent() } label: {
                                      Label(en ? "Interrupt sub-agent" : "中断子代理", systemImage: "stop.circle")
                                  }
                              }
                          } label: {
                              Image(systemName: "ellipsis.circle")
                                  .font(.system(size: 18, weight: .medium))
                                  .frame(width: 44, height: 44)
                                  .contentShape(Rectangle())
                          }
                          .accessibilityLabel(en ? "Task actions" : "任务操作")))
            if state.loading && payload == nil {
                LoadingPane(text: en ? "Loading task…" : "加载任务详情…")
                Spacer()
            } else if let error = state.error, payload == nil {
                ContentUnavailableViewSimple(icon: "exclamationmark.triangle", title: en ? "Failed to load" : "加载失败",
                                             subtitle: error)
                if !state.notFound && !state.forbidden {
                    XButton(text: en ? "Retry" : "重试", kind: .secondary) { controller.retry() }
                }
                XButton(text: en ? "Back" : "返回", kind: .secondary, action: onBack)
                Spacer()
            } else {
                ChatTimelineView(
                    state: chatUi,
                    codeCollapsed: settings.codeBlockCollapsed,
                    streamStatus: chatUi.streamStatus,
                    onOpenTask: onOpenTask,
                    onOpenPreview: onOpenPreview,
                    onPreviewFence: onPreviewFence,
                    onQuote: { _ in },
                    onRetryHistory: { controller.retry() },
                    onLoadOlder: {},
                    loadImage: { path in await chat.fetchAttachmentBytes(path: path) },
                    loadingProcess: state.loadingProcess,
                    processErrors: state.processErrors,
                    onRevealProcess: { controller.revealProcess($0) },
                    onRetryProcess: { assistant, seq in controller.retryProcess(assistant, seq: seq) }
                )
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .transaction { $0.animation = nil }
                if let notice = chatUi.notice {
                    Text(notice)
                        .font(.system(size: 12 * scale))
                        .foregroundStyle(c.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 14).padding(.vertical, 8)
                        .background(c.bgSoft)
                }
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
                            onPreviewAttachment: { _ in },
                            enableSkills: true,
                            skills: payload?.skills ?? [],
                            hostedState: chatUi,
                            onHostedDraft: { controller.updateDraft($0) },
                            onHostedSend: { controller.sendDraft(); return true },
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
        }
        .background(c.bg.ignoresSafeArea())
        .onAppear { controller.start() }
        .onDisappear { controller.close() }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { controller.calibrate() }
        }
    }
}

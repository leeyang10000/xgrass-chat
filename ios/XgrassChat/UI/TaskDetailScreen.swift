import SwiftUI

struct TaskDetailScreen: View {
    @StateObject private var controller: TaskDetailController
    @ObservedObject var settings: SettingsRepository
    let taskId: Int
    var onBack: () -> Void
    var onOpenPreview: (String, String, String) -> Void
    var onPreviewFence: (String, String) -> Void
    var onOpenLibrary: (Int) -> Void

    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.xLocale) private var locale
    @Environment(\.scenePhase) private var scenePhase

    init(repository: TaskRepository, chat: ChatController, nodeManager: NodeSessionManager,
         settings: SettingsRepository, taskId: Int, onBack: @escaping () -> Void,
         onOpenPreview: @escaping (String, String, String) -> Void,
         onPreviewFence: @escaping (String, String) -> Void,
         onOpenLibrary: @escaping (Int) -> Void) {
        _controller = StateObject(wrappedValue: TaskDetailController(
            taskId: taskId, chat: chat, repository: repository, nodeManager: nodeManager))
        self.settings = settings
        self.taskId = taskId
        self.onBack = onBack
        self.onOpenPreview = onOpenPreview
        self.onPreviewFence = onPreviewFence
        self.onOpenLibrary = onOpenLibrary
    }

    private var state: TaskDetailController.State { controller.state }
    private var payload: TaskPreviewPayload? { state.payload }
    private var en: Bool { locale == "en" }

    var body: some View {
        VStack(spacing: 0) {
            XScreenHeader(title: "任务 #\(taskId)", subtitle: statusLabel(state.status, locale: locale),
                          onBack: onBack)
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
            } else if let payload {
                ScrollView {
                    VStack(alignment: .leading, spacing: 14) {
                        if let error = state.error {
                            XBanner(text: error, kind: .error)
                            if !state.notFound && !state.forbidden {
                                XButton(text: en ? "Reload outline" : "重试加载大纲", kind: .secondary,
                                        enabled: !state.loading) { controller.retry() }
                            }
                        }
                        metaCard(payload)
                        taskCard(payload)
                        if state.status == "waiting_user" { waitingBanner }
                        currentStep
                        todoSection
                        processSection(payload)
                    }
                    .padding(16).padding(.bottom, 30)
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

    private func metaCard(_ payload: TaskPreviewPayload) -> some View {
        XCard {
            VStack(alignment: .leading, spacing: 6) {
                metaRow(en ? "ID" : "编号", "#\(payload.taskId == 0 ? taskId : payload.taskId)")
                metaRow(en ? "Sub-agent" : "子智能体", metaAgent(payload))
                metaRow(en ? "Class" : "类型", metaClass(payload))
                metaRow(en ? "Status" : "状态", statusLabel(state.status.isEmpty ? payload.status : state.status, locale: locale))
                if !payload.createdAt.isEmpty || !payload.updatedAt.isEmpty {
                    metaRow(en ? "Time" : "时间", formatTime(payload.createdAt) + " → " + formatTime(payload.updatedAt))
                }
            }
        }
    }

    private func taskCard(_ payload: TaskPreviewPayload) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(en ? "Task" : "任务").font(.system(size: 11 * scale, weight: .semibold)).foregroundStyle(c.tertiary)
            Text(payload.taskText.isEmpty ? (en ? "(No task text)" : "（无任务原文）") : payload.taskText)
                .font(.system(size: 15 * scale)).foregroundStyle(c.text)
                .textSelection(.enabled)
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
        .background(c.surface).clipShape(RoundedRectangle(cornerRadius: 16))
        .overlay(RoundedRectangle(cornerRadius: 16).stroke(c.border, lineWidth: 0.5))
    }

    private var waitingBanner: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(en ? "Waiting for you" : "需要你回复")
                .font(.system(size: 13 * scale, weight: .semibold)).foregroundStyle(c.amber)
            if let pending = state.pendingQuestion, !pending.questions.isEmpty {
                ForEach(pending.questions) { question in
                    HStack(alignment: .top, spacing: 4) {
                        if let header = question.header, !header.isEmpty {
                            Text("\(header):")
                                .font(.system(size: 12 * scale, weight: .semibold)).foregroundStyle(c.text)
                        }
                        Text(question.question)
                            .font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                    }
                }
            } else {
                Text(en ? "This task is waiting for an answer in the main chat." : "任务正在等待你在主对话中回答提问。")
                    .font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
            }
        }
        .padding(12).frame(maxWidth: .infinity, alignment: .leading)
        .background(c.surface).clipShape(RoundedRectangle(cornerRadius: 14))
        .overlay(RoundedRectangle(cornerRadius: 14).stroke(c.amber.opacity(0.45), lineWidth: 0.5))
    }

    @ViewBuilder
    private var currentStep: some View {
        let todos = state.latestTodos
        let current = todos.first { $0.status == "in_progress" }
        if (state.status == "running" || state.status == "retrying"), let current {
            HStack(alignment: .top, spacing: 8) {
                Text(en ? "Current step" : "当前步骤")
                    .font(.system(size: 12 * scale, weight: .medium)).foregroundStyle(c.tertiary)
                Text(current.content).font(.system(size: 13 * scale)).foregroundStyle(c.blue)
            }
        }
    }

    @ViewBuilder
    private var todoSection: some View {
        let todos = state.latestTodos
        if !todos.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                let completed = todos.filter { $0.status == "completed" }.count
                let valid = todos.filter { ["completed", "pending", "in_progress"].contains($0.status) }.count
                HStack {
                    Text(en ? "Checklist" : "任务清单")
                        .font(.system(size: 15 * scale, weight: .semibold)).foregroundStyle(c.text)
                    Spacer()
                    if valid > 0 {
                        Text(en ? "\(completed)/\(valid) done" : "已完成 \(completed)/\(valid)")
                            .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                    }
                }
                ForEach(todos) { todo in
                    HStack(alignment: .top, spacing: 8) {
                        Image(systemName: todo.status == "completed" ? "checkmark.square.fill"
                              : (todo.status == "in_progress" ? "square.lefthalf.filled" : "square"))
                            .font(.system(size: 14)).foregroundStyle(todo.status == "completed" ? c.green : c.tertiary)
                        Text(todo.content)
                            .font(.system(size: 13 * scale))
                            .foregroundStyle(todo.status == "completed" ? c.tertiary : c.text)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var resultSection: some View {
        let worker = state.latestWorkerSummary
        let settled = ["completed", "failed", "interrupted", "waiting_user"].contains(state.status)
        if settled, let worker, !worker.summary.isEmpty || !worker.files.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                Text(en ? "Result" : "总结")
                    .font(.system(size: 15 * scale, weight: .semibold)).foregroundStyle(c.text)
                if let title = worker.title, !title.isEmpty {
                    Text(title).font(.system(size: 13 * scale, weight: .medium)).foregroundStyle(c.secondary)
                }
                if !worker.summary.isEmpty {
                    CollapsibleMarkdownView(text: worker.summary, defaultCollapseCode: settings.codeBlockCollapsed,
                                            onPreviewFence: onPreviewFence)
                }
                if !worker.files.isEmpty {
                    PresentedFilesRow(files: worker.files, onOpenPreview: onOpenPreview)
                }
            }
            .padding(14).frame(maxWidth: .infinity, alignment: .leading)
            .background(c.surface).clipShape(RoundedRectangle(cornerRadius: 16))
            .overlay(RoundedRectangle(cornerRadius: 16).stroke(c.border, lineWidth: 0.5))
        }
    }

    private var libraryButton: some View {
        Button { onOpenLibrary(taskId) } label: {
            Text(en ? "View delivered files" : "查看交付文件")
                .font(.system(size: 13 * scale, weight: .medium)).foregroundStyle(c.blue)
                .frame(maxWidth: .infinity, minHeight: 40)
                .background(c.blueSoft).clipShape(RoundedRectangle(cornerRadius: 12))
        }
        .buttonStyle(.plain)
    }

    private func processSection(_ payload: TaskPreviewPayload) -> some View {
        let transcript = TaskDetailController.skipDuplicateTaskUser(state.entries, taskText: payload.taskText)
        return VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(en ? "Execution" : "执行流程")
                    .font(.system(size: 15 * scale, weight: .semibold)).foregroundStyle(c.text)
                Spacer()
                if state.live {
                    Text(en ? "Live" : "实时更新中")
                        .font(.system(size: 11 * scale)).foregroundStyle(c.blue)
                }
            }
            if let retry = state.retryText {
                Text(retry).font(.system(size: 12 * scale)).foregroundStyle(c.amber)
            }
            if !state.full {
                if state.error == nil {
                    Text(en ? "Loading transcript…" : "正在加载执行记录…")
                        .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                }
            } else if transcript.isEmpty {
                Text(en ? "No transcript yet" : "暂无执行记录")
                    .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
            } else {
                ForEach(transcript, id: \.id) { entry in
                    taskEntry(entry)
                }
            }
            if let pending = state.pendingQuestion {
                pendingQuestionCard(pending)
            }
            if let failure = state.latestFailure,
               state.status == "failed" || state.status == "interrupted" {
                VStack(alignment: .leading, spacing: 4) {
                    Text(en ? "Failure" : "失败原因")
                        .font(.system(size: 12 * scale, weight: .semibold)).foregroundStyle(c.tertiary)
                    Text(failure).font(.system(size: 13 * scale)).foregroundStyle(c.red)
                }
                .padding(12).frame(maxWidth: .infinity, alignment: .leading)
                .background(c.red.opacity(0.08)).clipShape(RoundedRectangle(cornerRadius: 14))
            }
            // Result + library belong at the end of the child transcript, not
            // above the process rows (Tauri AssistantView workerSummary).
            resultSection
            libraryButton
        }
    }

    @ViewBuilder
    private func taskEntry(_ entry: ChatEntry) -> some View {
        switch entry {
        case .user(let user):
            HStack {
                Spacer(minLength: 30)
                VStack(alignment: .leading, spacing: 4) {
                    if !user.attachments.isEmpty {
                        Text(user.attachments.map(\.name).joined(separator: "、"))
                            .font(.system(size: 11 * scale)).foregroundStyle(c.blue)
                    }
                    if !user.text.isEmpty {
                        Text(user.text).font(.system(size: 14 * scale)).foregroundStyle(c.text)
                            .textSelection(.enabled)
                    }
                }
                .padding(.horizontal, 14).padding(.vertical, 8)
                .background(c.bubble).clipShape(RoundedRectangle(cornerRadius: 18))
            }
        case .compact(let compact):
            Text(en ? "Folded \(compact.count) messages" : "已折叠 \(compact.count) 条历史消息")
                .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                .frame(maxWidth: .infinity)
        case .assistant(let assistant):
            if isSummaryOnly(assistant) {
                EmptyView()
            } else {
                AssistantRow(assistant: assistant, footer: nil, isLastEntry: false,
                             codeCollapsed: settings.codeBlockCollapsed,
                             onOpenTask: { _ in },
                             onOpenPreview: onOpenPreview,
                             onPreviewFence: onPreviewFence,
                             onUsage: { _ in },
                             autoExpandProcess: false,
                             showWorkerSummary: false,
                             loadingProcess: state.loadingProcess,
                             processErrors: state.processErrors,
                             onRevealProcess: { controller.revealProcess(assistant) },
                             onRetryProcess: { seq in controller.retryProcess(assistant, seq: seq) })
            }
        default:
            EmptyView()
        }
    }

    private func isSummaryOnly(_ assistant: AssistantEntry) -> Bool {
        assistant.workerSummary != nil
            && assistant.text.isEmpty
            && assistant.thinking.isEmpty
            && assistant.tools.isEmpty
            && !assistant.processPending
            && assistant.processSeqs.isEmpty
            && assistant.presented.isEmpty
            && assistant.taskReports.isEmpty
    }

    private func pendingQuestionCard(_ question: QuestionAsk) -> some View {
        XCard(padding: 14) {
            VStack(alignment: .leading, spacing: 8) {
                Label(en ? "Waiting for an answer" : "等待用户回答", systemImage: "questionmark.bubble")
                    .font(.system(size: 13 * scale, weight: .semibold)).foregroundStyle(c.amber)
                ForEach(question.questions) { q in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(q.question).font(.system(size: 13 * scale)).foregroundStyle(c.text)
                        ForEach(q.options, id: \.label) { option in
                            Text("· \(option.label)").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                        }
                    }
                }
                XButton(text: en ? "Back to chat" : "返回对话", kind: .secondary, action: onBack)
                Text(en ? "Task detail is read-only. Answer in the main chat." : "任务详情为只读；请在主对话中处理等待中的提问。")
                    .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
            }
        }
    }

    private func metaAgent(_ payload: TaskPreviewPayload) -> String {
        let name = payload.subAgentName.isEmpty ? (en ? "Sub-agent" : "子智能体") : payload.subAgentName
        var parts: [String] = []
        if payload.subAgentId > 0 { parts.append("#\(payload.subAgentId)") }
        parts.append(name)
        if !payload.subAgentStatus.isEmpty { parts.append(payload.subAgentStatus) }
        return parts.joined(separator: " · ")
    }

    private func metaClass(_ payload: TaskPreviewPayload) -> String {
        var parts: [String] = []
        if payload.classId > 0 { parts.append("#\(payload.classId)") }
        parts.append(payload.className.isEmpty ? "—" : payload.className)
        if !payload.classDescription.isEmpty { parts.append(payload.classDescription) }
        return parts.joined(separator: " · ")
    }

    private func metaRow(_ label: String, _ value: String) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Text(label).font(.system(size: 12 * scale)).foregroundStyle(c.tertiary).frame(width: 72, alignment: .leading)
            Text(value).font(.system(size: 13 * scale)).foregroundStyle(c.text).fixedSize(horizontal: false, vertical: true)
        }
    }

    private func formatTime(_ raw: String) -> String {
        guard !raw.isEmpty else { return "—" }
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        let date = formatter.date(from: raw) ?? { formatter.formatOptions = [.withInternetDateTime]; return formatter.date(from: raw) }()
        guard let date else { return raw }
        return date.formatted(date: .abbreviated, time: .shortened)
    }
}

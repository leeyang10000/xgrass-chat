import SwiftUI

struct TaskDetailScreen: View {
    @ObservedObject var repository: TaskRepository
    @ObservedObject var chat: ChatController
    @ObservedObject var settings: SettingsRepository
    let taskId: Int
    var onBack: () -> Void
    var onOpenPreview: (String, String, String) -> Void
    var onOpenLibrary: (Int) -> Void

    @State private var payload = TaskPreviewPayload()
    @State private var loading = true
    @State private var error: String? = nil
    @State private var expanded: Set<Int> = []
    @State private var turns: [Int: TaskPreviewTurnPayload] = [:]
    @State private var loadingSeqs: Set<Int> = []
    @State private var processErrors: [Int: String] = [:]
    @State private var listenerId: UUID? = nil
    @State private var reloadTask: Task<Void, Never>? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.xLocale) private var locale

    var body: some View {
        VStack(spacing: 0) {
            XScreenHeader(title: "任务 #\(taskId)", subtitle: statusLabel(payload.status),
                          onBack: onBack)
            if loading && payload.taskId == 0 {
                LoadingPane(text: "加载任务详情…")
                Spacer()
            } else if let error {
                ContentUnavailableViewSimple(icon: "exclamationmark.triangle", title: "加载失败", subtitle: error)
                XButton(text: "重试", kind: .secondary) { Task { await load(silent: false) } }
                Spacer()
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 14) {
                        metaCard
                        taskCard
                        if !payload.messages.isEmpty { processSection }
                        if let review = payload.pendingQuestion {
                            pendingQuestionCard(review)
                        }
                        summaryCard
                    }
                    .padding(16).padding(.bottom, 30)
                }
            }
        }
        .background(c.bg.ignoresSafeArea())
        .onAppear { startListening(); Task { await load(silent: false) } }
        .onDisappear {
            if let listenerId { chat.removeEventListener(listenerId) }
            listenerId = nil
            reloadTask?.cancel()
        }
    }

    private var metaCard: some View {
        XCard {
            VStack(alignment: .leading, spacing: 6) {
                metaRow("状态", statusLabel(payload.status))
                metaRow("子智能体", payload.subAgentName.isEmpty ? "子智能体" : payload.subAgentName)
                metaRow("类型", payload.className.isEmpty ? "—" : "\(payload.className)\(payload.classDescription.isEmpty ? "" : " · \(payload.classDescription)")")
                metaRow("创建", formatTime(payload.createdAt) + "    更新 " + formatTime(payload.updatedAt))
            }
        }
    }

    private var taskCard: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("任务").font(.system(size: 11 * scale, weight: .semibold)).foregroundStyle(c.tertiary)
            Text(payload.taskText.isEmpty ? "（无任务原文）" : payload.taskText)
                .font(.system(size: 15 * scale)).foregroundStyle(c.text)
                .textSelection(.enabled)
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
        .background(c.surface).clipShape(RoundedRectangle(cornerRadius: 16))
        .overlay(RoundedRectangle(cornerRadius: 16).stroke(c.border, lineWidth: 0.5))
    }

    private var processSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("执行流程").font(.system(size: 15 * scale, weight: .semibold)).foregroundStyle(c.text)
            ForEach(Array(payload.messages.enumerated()), id: \.offset) { _, msg in
                messageView(msg)
            }
        }
    }

    @ViewBuilder
    private func messageView(_ msg: JSONValue) -> some View {
        let role = msg.str("role")
        switch role {
        case "user":
            HStack {
                Spacer(minLength: 30)
                VStack(alignment: .leading, spacing: 4) {
                    if msg.arr("attachments").count > 0 {
                        Text("附件：\(msg.objects("attachments").map { $0.str("name") }.joined(separator: "、"))")
                            .font(.system(size: 11 * scale)).foregroundStyle(c.blue)
                    }
                    if !msg.str("text").isEmpty {
                        Text(msg.str("text")).font(.system(size: 14 * scale)).foregroundStyle(c.text)
                            .textSelection(.enabled)
                    }
                }
                .padding(.horizontal, 14).padding(.vertical, 8)
                .background(c.bubble).clipShape(RoundedRectangle(cornerRadius: 18))
            }
        case "compact":
            Text("已折叠 \(msg.int("count")) 条历史消息").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                .frame(maxWidth: .infinity)
        case "assistant":
            let seq = msg.intOrNull("seq")
            let process = msg.obj("process")
            let processPending = process?.bool("pending") == true
            let thinking = msg.str("thinking")
            let tools = msg.objects("tools")
            let hasProcess = !thinking.isEmpty || !tools.isEmpty || processPending || seq != nil
            VStack(alignment: .leading, spacing: 6) {
                if hasProcess {
                    let key = seq ?? -1
                    let isExpanded = expanded.contains(key)
                    Button {
                        guard let seq else { return }
                        if isExpanded { expanded.remove(seq) } else {
                            expanded.insert(seq)
                            if processPending || tools.isEmpty {
                                Task { await loadTurn(seq) }
                            }
                        }
                    } label: {
                        HStack(spacing: 8) {
                            Image(systemName: isExpanded ? "chevron.down" : "chevron.right")
                                .font(.system(size: 10, weight: .semibold)).foregroundStyle(c.tertiary)
                            Text(processHeader(msg))
                                .font(.system(size: 13 * scale, weight: .medium)).foregroundStyle(c.secondary)
                            Spacer()
                        }
                        .frame(minHeight: 32)
                        .contentShape(Rectangle())
                    }.buttonStyle(.plain)
                    if isExpanded, let seq {
                        let loading = loadingSeqs.contains(seq)
                        let failure = processErrors[seq]
                        if loading { Text("正在加载过程…").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary) }
                        else if let failure {
                            HStack {
                                Text("过程加载失败：\(failure)").font(.system(size: 12 * scale)).foregroundStyle(c.red)
                                Button("重试") { Task { await loadTurn(seq) } }.font(.system(size: 12 * scale)).foregroundStyle(c.blue)
                            }
                        } else if let turn = turns[seq] {
                            if !turn.thinking.isEmpty {
                                Text(turn.thinking).font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                                    .textSelection(.enabled)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .padding(10).background(c.bgSoft).clipShape(RoundedRectangle(cornerRadius: 10))
                            }
                            ForEach(Array(turn.tools.enumerated()), id: \.offset) { _, tool in
                                ToolDetailRow(tool: tool)
                            }
                        } else if !processPending {
                            ForEach(Array(tools.enumerated()), id: \.offset) { _, tool in
                                ToolDetailRow(tool: tool)
                            }
                        }
                    }
                }
                if !msg.str("text").isEmpty {
                    ChatMarkdownView(text: msg.str("text"), defaultCollapseCode: settings.codeBlockCollapsed,
                                     onPreviewFence: { name, code in onOpenPreview("", name, "inline:" + code) })
                }
                if let report = msg.obj("taskReport") {
                    taskReportCard(report)
                }
            }
        default:
            EmptyView()
        }
    }

    private func processHeader(_ msg: JSONValue) -> String {
        var parts: [String] = []
        if !msg.str("thinking").isEmpty { parts.append("已思考") }
        let tools = msg.objects("tools").count
        if tools > 0 { parts.append("已查看 \(tools) 个步骤") }
        let process = msg.obj("process")
        if let process {
            let thoughts = process.int("thoughts"), commands = process.int("commands"), edits = process.int("edits"), reads = process.int("reads")
            if thoughts > 0 { parts.append("思考 \(thoughts)") }
            if reads > 0 { parts.append("读取 \(reads)") }
            if edits > 0 { parts.append("编辑 \(edits)") }
            if commands > 0 { parts.append("命令 \(commands)") }
        }
        if parts.isEmpty { parts.append("工作步骤") }
        return parts.joined(separator: " · ")
    }

    private func taskReportCard(_ report: JSONValue) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack {
                Text(report.str("title", report.str("subAgentName", "任务报告"))).font(.system(size: 13 * scale, weight: .semibold)).foregroundStyle(c.text)
                Spacer()
                Text(statusLabel(report.str("status", "completed"))).font(.system(size: 11 * scale)).foregroundStyle(statusColor(report.str("status", "completed"), c))
            }
            if !report.str("summary").isEmpty {
                ChatMarkdownView(text: report.str("summary"), defaultCollapseCode: settings.codeBlockCollapsed)
            }
        }
        .padding(12).background(c.surface).clipShape(RoundedRectangle(cornerRadius: 14))
        .overlay(RoundedRectangle(cornerRadius: 14).stroke(c.border, lineWidth: 0.5))
    }

    private func pendingQuestionCard(_ question: QuestionAsk) -> some View {
        XCard(padding: 14) {
            VStack(alignment: .leading, spacing: 8) {
                Label("需要你回复", systemImage: "questionmark.bubble").font(.system(size: 13 * scale, weight: .semibold)).foregroundStyle(c.amber)
                Text("任务正在等待你在主对话中回答提问。").font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                ForEach(question.questions) { q in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(q.question).font(.system(size: 13 * scale)).foregroundStyle(c.text)
                        ForEach(q.options, id: \.label) { option in
                            Text("· \(option.label)").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                        }
                    }
                }
                XButton(text: "返回对话", kind: .secondary, action: onBack)
                Text("任务详情为只读；请在主对话中处理等待中的提问。").font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
            }
        }
    }

    private var summaryCard: some View {
        let summary = payload.summary ?? ""
        return VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("总结").font(.system(size: 15 * scale, weight: .semibold)).foregroundStyle(c.text)
                Spacer()
                Button("查看交付文件") { onOpenLibrary(taskId) }
                    .font(.system(size: 12 * scale, weight: .medium)).foregroundStyle(c.blue)
            }
            if !summary.isEmpty || !payload.summaryFiles.isEmpty {
                if let title = payload.summaryTitle, !title.isEmpty {
                    Text(title).font(.system(size: 13 * scale, weight: .medium)).foregroundStyle(c.secondary)
                }
                if !summary.isEmpty {
                    ChatMarkdownView(text: summary, defaultCollapseCode: settings.codeBlockCollapsed)
                }
                ForEach(payload.summaryFiles) { file in
                    Button {
                        onOpenPreview(file.path, (file.path as NSString).lastPathComponent, "")
                    } label: {
                        Label((file.path as NSString).lastPathComponent, systemImage: "doc")
                            .font(.system(size: 13 * scale)).foregroundStyle(c.blue)
                    }.buttonStyle(.plain)
                }
            } else if !["running", "retrying", "pending", "waiting_user"].contains(payload.status) {
                Text("该任务没有记录总结或交付文件。").font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
            }
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
        .background(c.surface).clipShape(RoundedRectangle(cornerRadius: 16))
        .overlay(RoundedRectangle(cornerRadius: 16).stroke(c.border, lineWidth: 0.5))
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

    private func startListening() {
        guard listenerId == nil else { return }
        let generation = chat.state.streamGeneration
        listenerId = chat.addEventListener { gen, event in
            guard gen == generation, chat.state.streamGeneration == gen else { return }
            if matches(event) {
                reloadTask?.cancel()
                reloadTask = Task {
                    try? await Task.sleep(nanoseconds: 150_000_000)
                    guard !Task.isCancelled else { return }
                    await load(silent: true)
                }
            }
        }
    }

    private func matches(_ event: ChatEvent) -> Bool {
        if event.taskId == taskId { return true }
        if event.taskReport?.taskId == taskId { return true }
        if let agent = event.agent {
            let id = agent.has("taskId") ? agent.intOrNull("taskId") : agent.intOrNull("task_id")
            if id == taskId { return true }
        }
        if let messageTask = event.raw.intOrNull("task_id"), messageTask == taskId { return true }
        return false
    }

    private func load(silent: Bool) async {
        if !silent { loading = true }
        error = nil
        defer { loading = false }
        do {
            var outline = try await repository.loadOutline(taskId: taskId)
            if outline.taskId == 0 && outline.taskText.isEmpty && outline.messages.isEmpty {
                // Servers without outline support may answer with metadata only;
                // fall back to meta/full before showing an empty task.
                outline = try await repository.loadMeta(taskId: taskId)
            }
            if outline.taskId == 0 { outline.taskId = taskId }
            payload = outline
        } catch {
            if !silent { self.error = friendlyError(error) }
        }
    }

    private func loadTurn(_ seq: Int) async {
        guard !loadingSeqs.contains(seq) else { return }
        loadingSeqs.insert(seq)
        processErrors.removeValue(forKey: seq)
        defer { loadingSeqs.remove(seq) }
        do {
            turns[seq] = try await repository.loadTurn(taskId: taskId, seq: seq)
        } catch {
            processErrors[seq] = friendlyError(error)
        }
    }
}

struct ToolDetailRow: View {
    let tool: JSONValue
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Image(systemName: tool.bool("isError") || tool.bool("is_error") ? "xmark.circle" : "wrench.and.screwdriver")
                    .font(.system(size: 11)).foregroundStyle(tool.bool("isError") || tool.bool("is_error") ? c.red : c.secondary)
                Text(tool.str("name", "工具")).font(.system(size: 12 * scale, weight: .medium)).foregroundStyle(c.text)
                if let id = tool.strOrNull("id"), !id.isEmpty {
                    Text(id).font(.system(size: 10 * scale, design: .monospaced)).foregroundStyle(c.tertiary).lineLimit(1)
                }
                Spacer()
            }
            let content = tool.str("content")
            if !content.isEmpty {
                ScrollView {
                    Text(content).font(.system(size: 11 * scale, design: .monospaced))
                        .foregroundStyle(tool.bool("isError") || tool.bool("is_error") ? c.red : c.secondary)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 220)
                .padding(8).background(c.codeBg).clipShape(RoundedRectangle(cornerRadius: 8))
            }
        }
        .padding(10).background(c.surface).clipShape(RoundedRectangle(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(c.border, lineWidth: 0.5))
    }
}

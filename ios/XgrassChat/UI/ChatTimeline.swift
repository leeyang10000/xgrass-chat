import SwiftUI
import UIKit

private struct TimelineMetrics: Equatable {
    var minY: CGFloat = 0
    var height: CGFloat = 0
}

private struct TimelineMetricsKey: PreferenceKey {
    static var defaultValue = TimelineMetrics()
    static func reduce(value: inout TimelineMetrics, nextValue: () -> TimelineMetrics) {
        let next = nextValue()
        if next.height > 0 { value = next }
    }
}

struct ChatTimelineView: View {
    let state: ChatState
    let codeCollapsed: Bool
    let streamStatus: String
    var onOpenTask: (Int) -> Void
    var onOpenPreview: (String, String, String) -> Void
    var onPreviewFence: (String, String) -> Void
    var onRetryHistory: () -> Void
    var onLoadOlder: () -> Void

    @State private var following = true
    @State private var viewportHeight: CGFloat = 0
    @State private var contentHeight: CGFloat = 0
    @State private var contentMinY: CGFloat = 0
    @State private var lastFirstId: String? = nil
    @State private var lastEntryId: String? = nil
    @State private var lastEntryCount = 0
    @State private var metrics: [String: AssistantMetrics] = [:]
    @State private var usageMetrics: AssistantMetrics? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    private let bottomId = "xgrass-timeline-bottom"
    private var turnFooters: [String: TurnFooterTarget] { TurnActions.deriveTurnFooters(state.entries) }

    private var distanceToBottom: CGFloat {
        max(0, contentMinY + contentHeight - viewportHeight)
    }

    var body: some View {
        GeometryReader { outer in
            ScrollViewReader { reader in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        if state.loadingOlder {
                            HStack { Spacer(); ProgressView().tint(c.blue); Spacer() }.padding(.vertical, 8)
                        } else if state.hasMore {
                            Button { onLoadOlder() } label: {
                                Text("加载更早的消息").font(.system(size: 12 * scale)).foregroundStyle(c.blue)
                                    .frame(maxWidth: .infinity, minHeight: 36)
                            }.buttonStyle(.plain)
                        }
                        if let error = state.historyError {
                            XBanner(text: error, kind: .error)
                                .overlay(alignment: .trailing) {
                                    Button("重试") { onRetryHistory() }
                                        .font(.system(size: 12 * scale, weight: .medium)).foregroundStyle(c.blue)
                                        .padding(.trailing, 10)
                                }
                                .padding(.horizontal, 16).padding(.vertical, 6)
                        }
                        if state.entries.isEmpty && !state.loadingHistory {
                            emptyState
                        }
                        ForEach(Array(state.entries.enumerated()), id: \.element.id) { index, entry in
                            entryRow(entry, index: index, width: outer.size.width)
                                .id(entry.id)
                        }
                        Color.clear.frame(height: 1).id(bottomId)
                    }
                    .padding(.top, 8)
                    .padding(.bottom, 12)
                    .background(
                        GeometryReader { geo in
                            Color.clear.preference(key: TimelineMetricsKey.self,
                                                   value: TimelineMetrics(minY: geo.frame(in: .named("timeline")).minY,
                                                                          height: geo.size.height))
                        }
                    )
                }
                .coordinateSpace(name: "timeline")
                .scrollDismissesKeyboard(.interactively)
                .onPreferenceChange(TimelineMetricsKey.self) { value in
                    guard value.height > 0 else { return }
                    contentHeight = value.height
                    contentMinY = value.minY
                    let distance = max(0, value.minY + value.height - viewportHeight)
                    if distance < 80 {
                        following = true
                    } else if distance > 180 {
                        following = false
                    }
                }
                .onAppear { viewportHeight = outer.size.height }
                .onChange(of: outer.size.height) { _, newValue in viewportHeight = newValue }
                .onChange(of: state.entries.first?.id) { oldValue, newValue in
                    if let oldValue, oldValue != newValue, state.entries.contains(where: { $0.id == oldValue }),
                       state.loadingOlder == false, state.entries.count > lastEntryCount {
                        // History prepended: keep the previously visible row anchored.
                        let newCount = state.entries.count
                        let oldCount = lastEntryCount
                        if newCount > oldCount, lastFirstId == oldValue {
                            reader.scrollTo(oldValue, anchor: .top)
                        }
                    }
                    lastFirstId = newValue
                }
                .onChange(of: state.entries.count) { _, newCount in
                    if newCount < lastEntryCount {
                        following = true
                    }
                    lastEntryCount = newCount
                }
                .onChange(of: state.entries.last?.id) { _, newValue in
                    lastEntryId = newValue
                    if following { scrollToBottom(reader, animated: false) }
                }
                .onChange(of: state.entries.last?.assistant?.text) { _, _ in
                    if following { scrollToBottom(reader, animated: false) }
                }
                .onChange(of: state.entries.last?.assistant?.tools.count) { _, _ in
                    if following { scrollToBottom(reader, animated: false) }
                }
                .onChange(of: state.streamGeneration) { _, _ in
                    following = true
                    lastFirstId = state.entries.first?.id
                    lastEntryCount = state.entries.count
                }
                .onAppear {
                    lastFirstId = state.entries.first?.id
                    lastEntryId = state.entries.last?.id
                    lastEntryCount = state.entries.count
                    if following { scrollToBottom(reader, animated: false) }
                }
                .overlay(alignment: .bottomTrailing) {
                    if !following && distanceToBottom > 140 {
                        Button {
                            following = true
                            scrollToBottom(reader, animated: true)
                        } label: {
                            Image(systemName: "arrow.down")
                                .font(.system(size: 16, weight: .semibold))
                                .foregroundStyle(c.text)
                                .frame(width: 44, height: 44)
                                .background(c.surface)
                                .clipShape(Circle())
                                .overlay(Circle().stroke(c.borderStrong, lineWidth: 0.5))
                                .shadow(color: .black.opacity(0.12), radius: 8, y: 2)
                        }
                        .buttonStyle(.plain)
                        .padding(.trailing, 14).padding(.bottom, 10)
                        .accessibilityLabel("回到底部")
                    }
                }
                .sheet(item: Binding(
                    get: { usageMetrics.map { UsageBox(metrics: $0) } },
                    set: { if $0 == nil { usageMetrics = nil } }
                )) { box in
                    UsageSheet(metrics: box.metrics)
                }
            }
        }
    }

    private var emptyState: some View {
        VStack(spacing: 8) {
            BrandMark(size: 40)
            Text("开始一段对话").font(.system(size: 16 * scale, weight: .semibold)).foregroundStyle(c.text)
            Text("例如：看看工作区里有什么 / 帮我整理本周进展 / 检查项目测试是否通过")
                .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary).multilineTextAlignment(.center)
                .padding(.horizontal, 24)
        }
        .padding(.top, 48).padding(.bottom, 24)
        .frame(maxWidth: .infinity)
    }

    private func scrollToBottom(_ reader: ScrollViewProxy, animated: Bool) {
        if animated {
            withAnimation(.easeOut(duration: 0.2)) { reader.scrollTo(bottomId, anchor: .bottom) }
        } else {
            reader.scrollTo(bottomId, anchor: .bottom)
        }
    }

    @ViewBuilder
    private func entryRow(_ entry: ChatEntry, index: Int, width: CGFloat) -> some View {
        let previous: TimelineRowKind? = index > 0 ? kindOf(state.entries[index - 1]) : nil
        let current = kindOf(entry)
        let gap = timelineGapBefore(previous: previous, current: current)
        Group {
            switch entry {
            case .user(let user):
                userRow(user, width: width)
            case .assistant(let assistant):
                AssistantRow(assistant: assistant,
                             footer: turnFooters[assistant.id],
                             isLastEntry: index == state.entries.count - 1,
                             codeCollapsed: codeCollapsed,
                             onOpenTask: onOpenTask,
                             onOpenPreview: onOpenPreview,
                             onPreviewFence: onPreviewFence,
                             onUsage: { usageMetrics = $0 })
            case .compact(let compact):
                compactRow(compact)
            case .reminder(let reminder):
                reminderRow(reminder)
            case .job(let job):
                jobRow(job)
            }
        }
        .padding(.top, gap)
        .padding(.horizontal, UiMetrics.readingGutter)
        .frame(maxWidth: min(UiMetrics.readingMaxWidth, max(0, width - 0)), alignment: .center)
        .frame(maxWidth: .infinity)
    }

    private func kindOf(_ entry: ChatEntry) -> TimelineRowKind {
        switch entry {
        case .user: return .user
        case .compact: return .compact
        case .reminder: return .reminder
        case .job: return .assistantProcess
        case .assistant(let a):
            if !a.text.isEmpty { return .assistantBody }
            if !a.taskCards.isEmpty || !a.taskReports.isEmpty { return .taskOrReport }
            if !a.planCards.isEmpty || !a.presented.isEmpty || !a.workspaceChanges.isEmpty { return .assistantCard }
            return .assistantProcess
        }
    }

    private func userRow(_ user: UserEntry, width: CGFloat) -> some View {
        let maxBubble = min(UiMetrics.readingMaxWidth * 0.82, max(120, (min(width, UiMetrics.readingMaxWidth) - UiMetrics.readingGutter * 2) * UiMetrics.userBubbleMaxFraction))
        return HStack {
            Spacer(minLength: 24)
            VStack(alignment: .trailing, spacing: 8) {
                if !user.attachments.isEmpty {
                    VStack(alignment: .trailing, spacing: 6) {
                        ForEach(user.attachments) { attachment in
                            Button {
                                let ext = PreviewKindClassifier.extensionOf(attachment.name)
                                let mime = PreviewKindClassifier.mimeForExtension(attachment.name)
                                if !attachment.path.isEmpty {
                                    onOpenPreview(attachment.path, attachment.name, mime)
                                } else if !extensionOrEmpty(ext).isEmpty {
                                    // Pending attachment preview handled by composer chip.
                                }
                            } label: {
                                HStack(spacing: 8) {
                                    Image(systemName: "paperclip").font(.system(size: 12))
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(attachment.name.isEmpty ? attachment.path : attachment.name)
                                            .font(.system(size: 13 * scale, weight: .medium)).lineLimit(1)
                                        if let size = attachment.size {
                                            Text(ByteCountFormatter.string(fromByteCount: size, countStyle: .file))
                                                .font(.system(size: 10 * scale)).foregroundStyle(c.tertiary)
                                        }
                                    }
                                    Image(systemName: "chevron.right").font(.system(size: 10, weight: .semibold)).foregroundStyle(c.tertiary)
                                }
                                .foregroundStyle(c.text)
                                .padding(.horizontal, 12).padding(.vertical, 8)
                                .background(c.surface)
                                .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                                .overlay(RoundedRectangle(cornerRadius: 12).stroke(c.border, lineWidth: 0.5))
                            }.buttonStyle(.plain)
                        }
                    }
                }
                if !user.text.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        if user.plan {
                            Label("计划模式", systemImage: "map").font(.system(size: 10 * scale, weight: .semibold)).foregroundStyle(c.blue)
                        }
                        Text(user.text)
                            .font(.system(size: 15 * scale))
                            .foregroundStyle(c.text)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .padding(.horizontal, 16).padding(.vertical, 9)
                    .background(c.bubble)
                    .clipShape(RoundedRectangle(cornerRadius: 20, style: .continuous))
                    .frame(maxWidth: maxBubble, alignment: .trailing)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
    }

    private func extensionOrEmpty(_ value: String) -> String { value }

    private func compactRow(_ compact: CompactEntry) -> some View {
        VStack(spacing: 4) {
            HStack(spacing: 6) {
                Image(systemName: compact.live ? "arrow.triangle.2.circlepath" : "archivebox")
                Text(compact.live ? "正在压缩上下文…" : "已压缩 \(compact.count) 条上下文").font(.system(size: 12 * scale, weight: .medium))
            }
            .foregroundStyle(c.tertiary)
            if !compact.summary.isEmpty {
                Text(compact.summary).font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                    .multilineTextAlignment(.center).lineLimit(6)
            }
        }
        .padding(.horizontal, 14).padding(.vertical, 8)
        .frame(maxWidth: .infinity)
        .background(c.bgSoft).clipShape(RoundedRectangle(cornerRadius: 14))
    }

    private func reminderRow(_ reminder: ReminderEntry) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: "clock").foregroundStyle(c.amber).font(.system(size: 16))
            VStack(alignment: .leading, spacing: 3) {
                Text(reminder.schedule.title.isEmpty ? "自动提醒" : reminder.schedule.title)
                    .font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                if !reminder.prompt.isEmpty {
                    Text(reminder.prompt).font(.system(size: 13 * scale)).foregroundStyle(c.secondary)
                }
                if let at = reminder.occurrenceAt {
                    Text(Date(timeIntervalSince1970: Double(at) / 1000).formatted(date: .abbreviated, time: .shortened))
                        .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                }
            }
            Spacer()
        }
        .padding(14)
        .background(c.surface)
        .clipShape(RoundedRectangle(cornerRadius: 16))
        .overlay(RoundedRectangle(cornerRadius: 16).stroke(c.border, lineWidth: 0.5))
    }

    private func jobRow(_ job: JobEntry) -> some View {
        HStack(spacing: 8) {
            Image(systemName: "gearshape.2").font(.system(size: 13)).foregroundStyle(c.tertiary)
            Text(job.label).font(.system(size: 13 * scale, weight: .medium)).foregroundStyle(c.text)
            Text(job.status).font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
        }
        .padding(.horizontal, 12).padding(.vertical, 8)
        .background(c.surface).clipShape(RoundedRectangle(cornerRadius: 12))
    }
}

private struct UsageBox: Identifiable {
    let id = UUID()
    let metrics: AssistantMetrics
}

struct AssistantRow: View {
    let assistant: AssistantEntry
    let footer: TurnFooterTarget?
    let isLastEntry: Bool
    let codeCollapsed: Bool
    var onOpenTask: (Int) -> Void
    var onOpenPreview: (String, String, String) -> Void
    var onPreviewFence: (String, String) -> Void
    var onUsage: (AssistantMetrics) -> Void

    @State private var processExpanded = false
    @State private var copied = false
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale

    private var hasProcess: Bool {
        !assistant.thinking.isEmpty || !assistant.tools.isEmpty
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if hasProcess {
                processArea
            }
            if let retry = assistant.retryText {
                Label(retry, systemImage: "arrow.clockwise").font(.system(size: 12 * scale))
                    .foregroundStyle(c.amber)
                    .padding(.leading, UiMetrics.processLead + UiMetrics.processGap)
            }
            if !assistant.text.isEmpty {
                ChatMarkdownView(text: assistant.text, defaultCollapseCode: codeCollapsed,
                                 onPreviewFence: onPreviewFence)
            }
            if let error = assistant.error {
                XBanner(text: error, kind: .error)
            }
            if !assistant.planCards.isEmpty {
                ForEach(assistant.planCards) { card in
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Label(card.title.isEmpty ? "计划" : card.title, systemImage: "map").font(.system(size: 13 * scale, weight: .semibold))
                            Spacer()
                            if let path = card.path, !path.isEmpty {
                                Text(path).font(.system(size: 11 * scale)).foregroundStyle(c.tertiary).lineLimit(1)
                            }
                        }
                        if let plan = card.plan, !plan.isEmpty {
                            ChatMarkdownView(text: plan, defaultCollapseCode: codeCollapsed, onPreviewFence: onPreviewFence)
                                .padding(10)
                                .background(c.bgSoft)
                                .clipShape(RoundedRectangle(cornerRadius: 12))
                        }
                    }
                    .padding(12)
                    .background(c.surface)
                    .clipShape(RoundedRectangle(cornerRadius: 16))
                    .overlay(RoundedRectangle(cornerRadius: 16).stroke(c.border, lineWidth: 0.5))
                    .padding(.leading, UiMetrics.processLead + UiMetrics.processGap)
                }
            }
            if !assistant.taskCards.isEmpty {
                VStack(spacing: 8) {
                    ForEach(assistant.taskCards) { card in
                        Button { onOpenTask(card.taskId) } label: {
                            TaskCardRow(card: card)
                        }.buttonStyle(.plain)
                    }
                }
            }
            if !assistant.taskReports.isEmpty {
                ForEach(assistant.taskReports, id: \.taskId) { report in
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Label(report.title?.isEmpty == false ? report.title! : (report.subAgentName.isEmpty ? "任务报告" : report.subAgentName),
                                  systemImage: "doc.text")
                                .font(.system(size: 13 * scale, weight: .semibold))
                            Spacer()
                            Text(statusLabel(report.status)).font(.system(size: 11 * scale)).foregroundStyle(statusColor(report.status, c))
                        }
                        if !report.task.isEmpty { Text(report.task).font(.system(size: 12 * scale)).foregroundStyle(c.tertiary) }
                        if !report.summary.isEmpty {
                            ChatMarkdownView(text: report.summary, defaultCollapseCode: codeCollapsed, onPreviewFence: onPreviewFence)
                        }
                    }
                    .padding(12)
                    .background(c.surface)
                    .clipShape(RoundedRectangle(cornerRadius: 16))
                    .overlay(RoundedRectangle(cornerRadius: 16).stroke(c.border, lineWidth: 0.5))
                    .contentShape(Rectangle())
                    .onTapGesture { onOpenTask(report.taskId) }
                }
            }
            if !assistant.presented.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(assistant.presented) { file in
                        Button {
                            onOpenPreview(file.path, (file.path as NSString).lastPathComponent,
                                          PreviewKindClassifier.mimeForExtension(file.path))
                        } label: {
                            HStack(spacing: 8) {
                                Image(systemName: "doc")

                                VStack(alignment: .leading, spacing: 1) {
                                    Text((file.path as NSString).lastPathComponent).font(.system(size: 13 * scale, weight: .medium))
                                        .lineLimit(1)
                                    if let description = file.description, !description.isEmpty {
                                        Text(description).font(.system(size: 11 * scale)).foregroundStyle(c.tertiary).lineLimit(2)
                                    }
                                }
                                Spacer()
                                Image(systemName: "chevron.right").font(.system(size: 11)).foregroundStyle(c.tertiary)
                            }
                            .foregroundStyle(c.text)
                            .padding(.horizontal, 12).padding(.vertical, 9)
                            .background(c.surface)
                            .clipShape(RoundedRectangle(cornerRadius: 12))
                            .overlay(RoundedRectangle(cornerRadius: 12).stroke(c.border, lineWidth: 0.5))
                        }.buttonStyle(.plain)
                    }
                }
            }
            if let worker = assistant.workerSummary {
                VStack(alignment: .leading, spacing: 6) {
                    Label(worker.title ?? "子任务摘要", systemImage: "square.stack.3d.up")
                        .font(.system(size: 12 * scale, weight: .semibold)).foregroundStyle(c.secondary)
                    if !worker.summary.isEmpty { ChatMarkdownView(text: worker.summary, defaultCollapseCode: codeCollapsed, onPreviewFence: onPreviewFence) }
                    ForEach(worker.files) { file in
                        Button { onOpenPreview(file.path, (file.path as NSString).lastPathComponent, PreviewKindClassifier.mimeForExtension(file.path)) } label: {
                            Label((file.path as NSString).lastPathComponent, systemImage: "doc").font(.system(size: 12 * scale)).foregroundStyle(c.blue)
                        }.buttonStyle(.plain)
                    }
                }
                .padding(12)
                .background(c.bgSoft).clipShape(RoundedRectangle(cornerRadius: 14))
            }
            ForEach(Array(assistant.appMessages.enumerated()), id: \.offset) { _, message in
                VStack(alignment: .leading, spacing: 4) {
                    Label(message.appName.isEmpty ? "应用消息" : message.appName, systemImage: "app")
                        .font(.system(size: 11 * scale, weight: .semibold)).foregroundStyle(c.tertiary)
                    ChatMarkdownView(text: message.markdown?.isEmpty == false ? message.markdown! : message.text,
                                     defaultCollapseCode: codeCollapsed, onPreviewFence: onPreviewFence)
                }
                .padding(12).background(c.bgSoft).clipShape(RoundedRectangle(cornerRadius: 14))
            }
            if !assistant.workspaceChanges.isEmpty {
                ForEach(Array(assistant.workspaceChanges.enumerated()), id: \.offset) { _, change in
                    VStack(alignment: .leading, spacing: 4) {
                        Text("工作区变更 · +\(change.added) −\(change.deleted) · \(change.total) 个文件")
                            .font(.system(size: 12 * scale, weight: .semibold)).foregroundStyle(c.secondary)
                        ForEach(change.files.prefix(8)) { file in
                            Button {
                                onOpenPreview(file.path, (file.path as NSString).lastPathComponent, "")
                            } label: {
                                HStack {
                                    Text(file.display).font(.system(size: 12 * scale)).foregroundStyle(c.text).lineLimit(1)
                                    Spacer()
                                    Text("+\(file.added) −\(file.deleted)").font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                                }
                            }.buttonStyle(.plain)
                        }
                    }
                    .padding(12).background(c.bgSoft).clipShape(RoundedRectangle(cornerRadius: 14))
                }
            }
            if let footer {
                HStack(spacing: 4) {
                    Button {
                        UIPasteboard.general.string = footer.text
                        copied = true
                        DispatchQueue.main.asyncAfter(deadline: .now() + 1.4) { copied = false }
                    } label: {
                        Label(copied ? "已复制" : "复制回复", systemImage: copied ? "checkmark" : "doc.on.doc")
                            .font(.system(size: 12 * scale, weight: .medium))
                            .foregroundStyle(copyColor)
                            .frame(minHeight: 36)
                            .padding(.horizontal, 8)
                    }.buttonStyle(.plain)
                    Spacer()
                    if let metrics = footer.metrics ?? assistant.metrics, TurnMetrics.hasMetrics(metrics) {
                        Button { onUsage(metrics) } label: {
                            HStack(spacing: 4) {
                                Image(systemName: "cylinder.split.1x2").font(.system(size: 11))
                                Text(TurnMetrics.compactTokens(TurnMetrics.totalTokens(metrics)))
                                    .font(.system(size: 11 * scale, weight: .medium))
                            }
                            .foregroundStyle(c.tertiary)
                            .padding(.horizontal, 8).frame(minHeight: 36)
                        }.buttonStyle(.plain).accessibilityLabel("本轮用量")
                    }
                }
                .padding(.top, 2)
            }
        }
    }

    private var copyColor: Color { copied ? c.green : c.tertiary }

    private var processArea: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button { withAnimation(.easeInOut(duration: 0.15)) { processExpanded.toggle() } } label: {
                HStack(spacing: 8) {
                    ZStack {
                        Circle().stroke(assistant.live && (assistant.thinkingRunning || assistant.tools.contains { $0.running }) ? c.blue : c.borderStrong, lineWidth: 1.2)
                            Image(systemName: assistant.error != nil ? "exclamationmark" : "sparkles")
                                .font(.system(size: 10, weight: .semibold))
                                .foregroundStyle(assistant.runningTint(c))
                        }
                    .frame(width: 22, height: 22)
                    Text(processTitle).font(.system(size: 12 * scale, weight: .medium)).foregroundStyle(c.secondary)
                    if !assistant.processSummary.isEmpty {
                        Text(assistant.processSummary).font(.system(size: 11 * scale)).foregroundStyle(c.tertiary).lineLimit(1)
                    }
                    Spacer(minLength: 4)
                    Image(systemName: processExpanded ? "chevron.up" : "chevron.down")
                        .font(.system(size: 10, weight: .semibold)).foregroundStyle(c.tertiary)
                }
                .frame(minHeight: UiMetrics.processMinHeight)
                .contentShape(Rectangle())
            }.buttonStyle(.plain)
            if processExpanded {
                VStack(alignment: .leading, spacing: 8) {
                    if !assistant.thinking.isEmpty {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("思考").font(.system(size: 11 * scale, weight: .semibold)).foregroundStyle(c.tertiary)
                            Text(assistant.thinking).font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
                                .textSelection(.enabled)
                                .frame(maxHeight: 280, alignment: .top)
                                .clipped()
                        }
                        .padding(10).frame(maxWidth: .infinity, alignment: .leading)
                        .background(c.bgSoft).clipShape(RoundedRectangle(cornerRadius: 12))
                    }
                    ForEach(assistant.tools) { tool in
                        VStack(alignment: .leading, spacing: 4) {
                            HStack(spacing: 6) {
                                if tool.running { ProgressView().scaleEffect(0.6).frame(width: 12, height: 12) }
                                else { Image(systemName: tool.isError ? "xmark.circle" : "checkmark.circle").font(.system(size: 11)).foregroundStyle(tool.isError ? c.red : c.green) }
                                Text(tool.title?.isEmpty == false ? tool.title! : (tool.name.isEmpty ? "工具" : tool.name))
                                    .font(.system(size: 12 * scale, weight: .medium)).foregroundStyle(c.text)
                                if let title = tool.title, !title.isEmpty, !tool.name.isEmpty {
                                    Text(tool.name).font(.system(size: 10 * scale, design: .monospaced)).foregroundStyle(c.tertiary)
                                }
                                Spacer()
                            }
                            if !tool.todos.isEmpty {
                                ForEach(tool.todos) { todo in
                                    HStack(alignment: .top, spacing: 5) {
                                        Image(systemName: todo.status == "completed" ? "checkmark.square.fill" : (todo.status == "in_progress" ? "square.lefthalf.filled" : "square"))
                                            .font(.system(size: 11)).foregroundStyle(todo.status == "completed" ? c.green : c.tertiary)
                                        Text(todo.content).font(.system(size: 12 * scale)).foregroundStyle(todo.status == "completed" ? c.tertiary : c.text)
                                    }
                                }
                            }
                            if !tool.content.isEmpty {
                                ScrollView {
                                    Text(tool.content).font(.system(size: 11 * scale, design: .monospaced))
                                        .foregroundStyle(tool.isError ? c.red : c.secondary)
                                        .textSelection(.enabled)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                }
                                .frame(maxHeight: 280)
                                .padding(8).background(c.codeBg).clipShape(RoundedRectangle(cornerRadius: 8))
                            }
                        }
                        .padding(10)
                        .background(c.surface)
                        .clipShape(RoundedRectangle(cornerRadius: 12))
                        .overlay(RoundedRectangle(cornerRadius: 12).stroke(c.border, lineWidth: 0.5))
                    }
                }
                .padding(.leading, UiMetrics.processIndent)
                .padding(.top, 4)
                .padding(.bottom, 4)
            }
        }
    }

    private var processTitle: String {
        if assistant.live {
            if assistant.tools.contains(where: { $0.running }) { return "正在执行工具…" }
            if assistant.thinkingRunning { return "思考中…" }
            return "执行过程"
        }
        let count = assistant.tools.count
        if assistant.error != nil { return "执行过程出错" }
        return count > 0 ? "执行过程 · \(count) 步" : "思考过程"
    }
}

private extension AssistantEntry {
    func runningTint(_ c: XColors) -> Color {
        if error != nil { return c.red }
        if live && (thinkingRunning || tools.contains { $0.running }) { return c.blue }
        return c.secondary
    }
}

struct TaskCardRow: View {
    let card: TaskCard
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: card.status == "completed" ? "checkmark.circle.fill" : (card.status == "failed" ? "xmark.octagon.fill" : "circle.dotted"))
                .font(.system(size: 18))
                .foregroundStyle(statusColor(card.status))
            VStack(alignment: .leading, spacing: 2) {
                Text(card.task.isEmpty ? "任务 #\(card.taskId)" : card.task)
                    .font(.system(size: 13 * scale, weight: .medium)).foregroundStyle(c.text).lineLimit(2)
                Text("\(card.subAgentName.isEmpty ? "子智能体" : card.subAgentName) · 任务 #\(card.taskId) · \(statusLabel(card.status))")
                    .font(.system(size: 11 * scale)).foregroundStyle(c.tertiary).lineLimit(1)
            }
            Spacer(minLength: 4)
            Image(systemName: "chevron.right").font(.system(size: 11, weight: .semibold)).foregroundStyle(c.caption)
        }
        .padding(.horizontal, 12).padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(c.surface)
        .clipShape(RoundedRectangle(cornerRadius: 14))
        .overlay(RoundedRectangle(cornerRadius: 14).stroke(c.border, lineWidth: 0.5))
    }

    private func statusColor(_ status: String) -> Color {
        switch status {
        case "completed": return c.green
        case "failed": return c.red
        case "running", "pending": return c.blue
        case "waiting_user": return c.amber
        default: return c.tertiary
        }
    }
}

func statusLabel(_ status: String) -> String {
    switch status {
    case "completed": return "已完成"
    case "failed": return "失败"
    case "interrupted": return "已中断"
    case "running": return "运行中"
    case "pending": return "等待中"
    case "waiting_user": return "等待用户"
    case "sleeping": return "休眠"
    default: return status
    }
}

func statusColor(_ status: String, _ c: XColors) -> Color {
    switch status {
    case "completed": return c.green
    case "failed": return c.red
    case "running", "pending": return c.blue
    case "waiting_user": return c.amber
    default: return c.tertiary
    }
}

struct UsageSheet: View {
    let metrics: AssistantMetrics
    @Environment(\.xColors) private var c
    @Environment(\.xFontScale) private var scale
    @Environment(\.dismiss) private var dismiss

    private var billed: Int64 { TurnMetrics.billedInputTokens(metrics) }
    private var total: Int64 { TurnMetrics.totalTokens(metrics) }
    private var tokensPerSecond: Double {
        guard let decode = metrics.decodeMs, decode > 0 else { return 0 }
        return Double(metrics.outputTokens) / (Double(decode) / 1000.0)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("本轮性能").font(.system(size: 18 * scale, weight: .semibold)).foregroundStyle(c.text)
                Spacer()
                XIconButton(systemName: "xmark", label: "关闭") { dismiss() }
            }
            XCard {
                VStack(spacing: 9) {
                    metricRow("总 Token", TurnMetrics.exactTokens(total))
                    metricRow("输入 Token", TurnMetrics.exactTokens(billed))
                    metricRow("  · 未命中缓存", TurnMetrics.exactTokens(metrics.inputTokens))
                    metricRow("  · 缓存读取", TurnMetrics.exactTokens(metrics.cacheReadTokens))
                    metricRow("  · 缓存写入", TurnMetrics.exactTokens(metrics.cacheWriteTokens))
                    metricRow("输出 Token", TurnMetrics.exactTokens(metrics.outputTokens))
                    if let provider = metrics.provider, !provider.isEmpty { metricRow("提供商", provider) }
                    if let model = metrics.model, !model.isEmpty { metricRow("模型", model) }
                    if let first = metrics.firstTokenMs { metricRow("首字延迟", TurnMetrics.duration(first)) }
                    if let decode = metrics.decodeMs, decode > 0 {
                        metricRow("解码耗时", TurnMetrics.duration(decode))
                        metricRow("速度", "\(TurnMetrics.tokensPerSecond(tokensPerSecond)) tok/s")
                    }
                    if let hit = TurnMetrics.cacheHitPercent(cacheRead: metrics.cacheReadTokens, prompt: billed) {
                        metricRow("缓存命中", "\(hit)%")
                    }
                }
            }
            Spacer(minLength: 0)
        }
        .padding(18)
        .background(c.bg)
        .presentationDetents([.medium, .large])
        .presentationBackground(c.bg)
    }

    private func metricRow(_ label: String, _ value: String) -> some View {
        HStack {
            Text(label).font(.system(size: 13 * scale)).foregroundStyle(c.secondary)
            Spacer()
            Text(value).font(.system(size: 13 * scale, weight: .medium, design: .monospaced)).foregroundStyle(c.text)
        }
    }
}

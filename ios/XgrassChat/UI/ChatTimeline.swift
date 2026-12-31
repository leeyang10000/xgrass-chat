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

private struct LastTurnFrameKey: PreferenceKey {
    static var defaultValue = TurnActions.LastTurnBounds()
    static func reduce(value: inout TurnActions.LastTurnBounds, nextValue: () -> TurnActions.LastTurnBounds) {
        let next = nextValue()
        guard next.present else { return }
        value.present = true
        value.minY = min(value.minY, next.minY)
        value.maxY = max(value.maxY, next.maxY)
    }
}

/// UIKit offset is the only reliable way to cancel an in-flight pan and pin
/// a LazyVStack chat to the last row. ScrollViewReader.scrollTo often no-ops
/// while the view is decelerating.
private final class TimelineScroller {
    weak var scrollView: UIScrollView?

    func bind(from view: UIView) {
        var current: UIView? = view
        while let node = current {
            if let scroll = node as? UIScrollView {
                scrollView = scroll
                // Parent VStack already shrinks for the keyboard. If this
                // UIScrollView also pads for IME, pinning to bottom overscrolls
                // and LazyVStack unloads every chat row (blank history).
                scroll.contentInsetAdjustmentBehavior = .never
                scroll.automaticallyAdjustsScrollIndicatorInsets = false
                scroll.keyboardDismissMode = .none
                return
            }
            current = node.superview
        }
    }

    func stop() {
        guard let scroll = scrollView else { return }
        guard scroll.isDecelerating || scroll.isDragging || scroll.isTracking else { return }
        scroll.setContentOffset(scroll.contentOffset, animated: false)
        scroll.panGestureRecognizer.isEnabled = false
        scroll.panGestureRecognizer.isEnabled = true
    }

    var userScrolling: Bool {
        guard let scroll = scrollView else { return false }
        return scroll.isDragging || scroll.isTracking || scroll.isDecelerating
    }

    func toBottom(animated: Bool) {
        guard let scroll = scrollView else { return }
        scroll.layoutIfNeeded()
        let boundsH = scroll.bounds.height
        guard boundsH > 1 else { return }
        let y = timelineBottomOffset(contentHeight: scroll.contentSize.height,
                                     boundsHeight: boundsH,
                                     topInset: scroll.adjustedContentInset.top)
        if abs(scroll.contentOffset.y - y) < 1 { return }
        scroll.setContentOffset(CGPoint(x: 0, y: y), animated: animated)
    }
}

private struct ScrollViewLocator: UIViewRepresentable {
    let scroller: TimelineScroller
    func makeUIView(context: Context) -> UIView {
        let view = UIView(frame: .zero)
        view.isUserInteractionEnabled = false
        view.backgroundColor = .clear
        return view
    }
    func updateUIView(_ uiView: UIView, context: Context) {
        DispatchQueue.main.async { scroller.bind(from: uiView) }
    }
}

struct ChatTimelineView: View {
    let state: ChatState
    let codeCollapsed: Bool
    let streamStatus: String
    var onOpenTask: (Int) -> Void
    var onOpenPreview: (String, String, String) -> Void
    var onPreviewFence: (String, String) -> Void
    var onQuote: (String) -> Void = { _ in }
    var onRetryHistory: () -> Void
    var onLoadOlder: () -> Void
    var loadImage: ((String) async -> Data?)? = nil
    var loadingProcess: Set<Int> = []
    var processErrors: [Int: String] = [:]
    var onRevealProcess: ((AssistantEntry) -> Void)? = nil
    var onRetryProcess: ((AssistantEntry, Int) -> Void)? = nil
    var loadKbPage: ((String, Int) async throws -> KbPage)? = nil

    @State private var following = true
    @State private var pinningBottom = false
    @State private var scroller = TimelineScroller()
    @State private var viewportHeight: CGFloat = 0
    @State private var contentHeight: CGFloat = 0
    @State private var contentMinY: CGFloat = 0
    @State private var lastTurnBounds = TurnActions.LastTurnBounds()
    @State private var lastFirstId: String? = nil
    @State private var lastEntryId: String? = nil
    @State private var lastEntryCount = 0
    @State private var metrics: [String: AssistantMetrics] = [:]
    @State private var usageMetrics: UsageBox? = nil
    @State private var citationRequest: CitationSheetRequest? = nil
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xLocale) private var locale
    private let bottomId = "xgrass-timeline-bottom"
    private var turnFooters: [String: TurnFooterTarget] { TurnActions.deriveTurnFooters(state.entries) }
    private var latestAssistantId: String? { state.entries.last(where: { $0.assistant != nil })?.id }
    private var lastToolFingerprint: Int {
        guard let tools = state.entries.last?.assistant?.tools else { return 0 }
        var hasher = Hasher()
        hasher.combine(tools.count)
        for tool in tools {
            hasher.combine(tool.id)
            hasher.combine(tool.running)
            hasher.combine(tool.content.count)
            hasher.combine(tool.todos.count)
        }
        return hasher.finalize()
    }

    private var distanceToBottom: CGFloat {
        max(0, contentMinY + contentHeight - viewportHeight)
    }

    private var lastTurnOffscreen: Bool {
        TurnActions.lastTurnOffscreen(viewportHeight: viewportHeight, bounds: lastTurnBounds)
    }

    var body: some View {
        GeometryReader { outer in
            ScrollViewReader { reader in
                ZStack(alignment: .bottom) {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        let turnStart = TurnActions.lastTurnStartIndex(state.entries)
                        if let error = state.historyError {
                            XBanner(text: error, kind: .error)
                                .overlay(alignment: .trailing) {
                                    Button("重试") { onRetryHistory() }
                                        .font(.system(size: 12 * scale, weight: .medium)).foregroundStyle(c.blue)
                                        .padding(.trailing, 10)
                                }
                                .padding(.horizontal, 16).padding(.vertical, 6)
                        }
                        if state.awaitingSessionData {
                            loadingState
                                .frame(minHeight: max(180, outer.size.height - 24))
                        } else if state.entries.isEmpty && !state.loadingHistory {
                            emptyState
                        }
                        ForEach(Array(state.entries.enumerated()), id: \.element.id) { index, entry in
                            entryRow(entry, index: index, width: outer.size.width)
                                .id(entry.id)
                                .background {
                                    if index >= turnStart {
                                        GeometryReader { geo in
                                            let frame = geo.frame(in: .named("timeline"))
                                            Color.clear.preference(
                                                key: LastTurnFrameKey.self,
                                                value: TurnActions.LastTurnBounds(
                                                    minY: frame.minY,
                                                    maxY: frame.maxY,
                                                    present: true
                                                )
                                            )
                                        }
                                    }
                                }
                        }
                        Color.clear.frame(height: 1).id(bottomId)
                    }
                    .padding(.top, 8)
                    .padding(.bottom, UiMetrics.transcriptBottomFade)
                    .contentShape(Rectangle())
                    .simultaneousGesture(TapGesture().onEnded { dismissKeyboard() })
                    .background(
                        GeometryReader { geo in
                            Color.clear.preference(key: TimelineMetricsKey.self,
                                                   value: TimelineMetrics(minY: geo.frame(in: .named("timeline")).minY,
                                                                          height: geo.size.height))
                        }
                    )
                    .background(ScrollViewLocator(scroller: scroller).frame(width: 0, height: 0))
                }
                .coordinateSpace(name: "timeline")
                .scrollDismissesKeyboard(.never)
                .onPreferenceChange(LastTurnFrameKey.self) { lastTurnBounds = $0 }
                .onPreferenceChange(TimelineMetricsKey.self) { value in
                    guard viewportHeight > 1, value.height > 0 else { return }
                    let grew = value.height > contentHeight + 1
                    contentHeight = value.height
                    contentMinY = value.minY
                    maybeLoadOlder()
                    let distance = max(0, value.minY + value.height - viewportHeight)
                    if scroller.userScrolling {
                        following = distance < 80
                        return
                    }
                    if following {
                        // Only pin when content actually grew. Distance jitter
                        // during keyboard animation is not growth and used to
                        // overscroll the timeline into a blank frame.
                        if !pinningBottom, grew {
                            pinToBottom(reader, animated: false)
                        }
                    } else if distance < 80 {
                        following = true
                    }
                }
                .onChange(of: outer.size.height) { _, newValue in
                    let previous = viewportHeight
                    viewportHeight = newValue
                    if following, newValue > 1, abs(newValue - previous) > 1 {
                        pinToBottom(reader, animated: false, settle: false)
                    }
                }
                .onChange(of: state.loadingHistory) { _, loading in
                    if !loading {
                        following = true
                        pinToBottom(reader, animated: false)
                        maybeLoadOlder()
                    }
                }
                .onChange(of: state.entries.first?.id) { oldValue, newValue in
                    if !following, let oldValue, oldValue != newValue,
                       state.entries.contains(where: { $0.id == oldValue }),
                       state.entries.count > lastEntryCount, lastFirstId == oldValue {
                        // History prepended while reading older turns: keep
                        // the previously visible row where it was.
                        reader.scrollTo(oldValue, anchor: .top)
                    }
                    lastFirstId = newValue
                    maybeLoadOlder()
                }
                .onChange(of: state.loadingOlder) { _, loading in
                    if !loading { maybeLoadOlder() }
                }
                .onChange(of: state.entries.count) { _, newCount in
                    if newCount < lastEntryCount {
                        following = true
                    }
                    if following, lastEntryCount == 0, newCount > 0 {
                        pinToBottom(reader, animated: false)
                    }
                    lastEntryCount = newCount
                }
                .onChange(of: state.entries.last?.id) { _, newValue in
                    lastEntryId = newValue
                    if following { pinToBottom(reader, animated: false) }
                }
                .onChange(of: state.busy) { _, busy in
                    if busy {
                        following = true
                        pinToBottom(reader, animated: false)
                    }
                }
                .onChange(of: state.entries.last?.assistant?.text) { _, _ in
                    if following { pinToBottom(reader, animated: false) }
                }
                .onChange(of: state.entries.last?.assistant?.thinking) { _, _ in
                    if following { pinToBottom(reader, animated: false) }
                }
                .onChange(of: state.entries.last?.assistant?.tools.count) { _, _ in
                    if following { pinToBottom(reader, animated: false) }
                }
                .onChange(of: lastToolFingerprint) { _, _ in
                    if following { pinToBottom(reader, animated: false) }
                }
                .onChange(of: state.streamGeneration) { _, _ in
                    following = true
                    lastFirstId = state.entries.first?.id
                    lastEntryCount = state.entries.count
                }
                .onAppear {
                    following = true
                    viewportHeight = outer.size.height
                    lastFirstId = state.entries.first?.id
                    lastEntryId = state.entries.last?.id
                    lastEntryCount = state.entries.count
                    pinToBottom(reader, animated: false)
                    maybeLoadOlder()
                }
                .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardDidShowNotification)) { _ in
                    if following { pinToBottom(reader, animated: false, settle: false) }
                }
                .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardDidHideNotification)) { _ in
                    if following { pinToBottom(reader, animated: false, settle: false) }
                }
                .sheet(item: $usageMetrics) { box in
                    UsageSheet(metrics: box.metrics, durationMs: box.durationMs)
                }
                if !state.awaitingSessionData && !state.entries.isEmpty {
                    LinearGradient(
                        colors: [c.bg.opacity(0), c.bg.opacity(0.55), c.bg],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                    .frame(maxWidth: UiMetrics.composerMaxWidth)
                    .frame(height: UiMetrics.transcriptBottomFade)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
                }
                HStack(spacing: 10) {
                    if !following && lastTurnOffscreen {
                        Button {
                            pinToBottom(reader, animated: true)
                        } label: {
                            Image(systemName: "chevron.down")
                                .font(.system(size: 15, weight: .semibold))
                                .foregroundStyle(c.text)
                                .frame(width: 44, height: 44)
                                .background(c.surface)
                                .clipShape(Circle())
                                .overlay(Circle().stroke(c.borderStrong, lineWidth: 0.5))
                                .shadow(color: .black.opacity(0.12), radius: 8, y: 2)
                        }
                        .buttonStyle(.plain)
                        .contentShape(Circle())
                        .accessibilityLabel("回到底部")
                    }
                }
                .padding(.bottom, UiMetrics.transcriptBottomFade)
                .zIndex(20)
                }
                .frame(width: outer.size.width, height: outer.size.height)
                .clipped()
                .onChange(of: state.entries.map(\.id)) { _, ids in
                    if let request = citationRequest, !ids.contains(request.answerId) {
                        citationRequest = nil
                    }
                }
                .sheet(item: $citationRequest) { request in
                    CitationBottomSheet(request: request, loadKbPage: loadKbPage)
                }
            }
        }
    }

    private func maybeLoadOlder() {
        guard state.hasMore, !state.loadingOlder, !state.loadingHistory, state.beforeSeq != nil else { return }
        guard viewportHeight > 1 else { return }
        if needsOlderHistoryBuffer(contentMinY: contentMinY, viewportHeight: viewportHeight) {
            onLoadOlder()
        }
    }

    private var loadingState: some View {
        let en = locale == "en"
        let title = en ? "Loading conversation" : "正在加载对话"
        return VStack(spacing: 12) {
            ProgressView().tint(c.blue).controlSize(.regular)
            Text(title)
                .font(.system(size: 16 * scale, weight: .semibold))
                .foregroundStyle(c.text)
            Text(en ? "Fetching data from the node…" : "正在从节点获取数据…")
                .font(.system(size: 12 * scale))
                .foregroundStyle(c.tertiary)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 24)
        }
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(title)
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

    private func pinToBottom(_ reader: ScrollViewProxy, animated: Bool, settle: Bool = true) {
        following = true
        pinningBottom = true
        if scroller.userScrolling { scroller.stop() }
        let lastId = state.entries.last?.id
        let apply: () -> Void = {
            if let lastId { reader.scrollTo(lastId, anchor: .bottom) }
            reader.scrollTo(bottomId, anchor: .bottom)
            scroller.toBottom(animated: animated)
        }
        apply()
        DispatchQueue.main.async {
            apply()
            guard settle else {
                pinningBottom = false
                return
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { apply() }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) {
                apply()
                pinningBottom = false
            }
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
                AssistantRow(assistant: settledAssistant(assistant, index: index),
                             footer: turnFooters[assistant.id],
                             isLatest: assistant.id == latestAssistantId,
                             codeCollapsed: codeCollapsed,
                             onOpenTask: onOpenTask,
                             onOpenPreview: onOpenPreview,
                             onPreviewFence: onPreviewFence,
                             onQuote: onQuote,
                             onUsage: { usageMetrics = UsageBox(metrics: $0, durationMs: $1) },
                             loadingProcess: loadingProcess,
                             processErrors: processErrors,
                             onRevealProcess: { onRevealProcess?(assistant) },
                             onRetryProcess: { seq in onRetryProcess?(assistant, seq) },
                             onOpenCitation: { request in citationRequest = request })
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

    private func settledAssistant(_ assistant: AssistantEntry, index: Int) -> AssistantEntry {
        var display = assistant
        if state.entries.dropFirst(index + 1).contains(where: { $0.isUser }) {
            display.live = false
            display.finalized = true
            display.thinkingRunning = false
        }
        return display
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
        let column = min(width, UiMetrics.readingMaxWidth) - UiMetrics.readingGutter * 2
        let maxBubble = min(525, max(96, column * UiMetrics.userBubbleMaxFraction))
        return HStack {
            Spacer(minLength: 24)
            VStack(alignment: .trailing, spacing: 8) {
                if !user.attachments.isEmpty {
                    FlowAttachments(attachments: user.attachments, maxWidth: maxBubble,
                                    loadImage: loadImage, onOpenPreview: onOpenPreview)
                }
                if !user.text.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        if user.plan {
                            Label("计划模式", systemImage: "list.bullet.clipboard")
                                .font(.system(size: 10 * scale, weight: .semibold)).foregroundStyle(c.blue)
                        }
                        Text(user.text)
                            .font(.system(size: UiMetrics.chatTextSize * scale, weight: .regular))
                            .tracking(0)
                            .lineSpacing(UiMetrics.chatLineSpacing(for: UiMetrics.chatTextSize * scale))
                            .foregroundStyle(c.text)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                            .contextMenu {
                                Button {
                                    UIPasteboard.general.string = user.text
                                } label: { Label("复制", systemImage: "doc.on.doc") }
                                Button { onQuote(user.text) } label: { Label("引用", systemImage: "quote.opening") }
                            }
                    }
                    .padding(.horizontal, 12).padding(.vertical, 8)
                    .background(c.bubble)
                    .clipShape(RoundedRectangle(cornerRadius: UiMetrics.userBubbleRadius, style: .continuous))
                    .frame(maxWidth: maxBubble, alignment: .trailing)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
    }

    private func compactRow(_ compact: CompactEntry) -> some View {
        CompactSummaryRow(entry: compact)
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

private struct FlowAttachments: View {
    let attachments: [AttachmentRef]
    let maxWidth: CGFloat
    var loadImage: ((String) async -> Data?)?
    var onOpenPreview: (String, String, String) -> Void

    var body: some View {
        VStack(alignment: .trailing, spacing: 8) {
            ForEach(attachments) { attachment in
                let name = attachment.name.isEmpty ? attachment.path : attachment.name
                let mime = PreviewKindClassifier.mimeForExtension(name)
                let isImage = PreviewKindClassifier.hasImageExtension(name) && !attachment.path.isEmpty
                if isImage, let loadImage {
                    NodeImageThumb(path: attachment.path, name: name, load: loadImage) {
                        onOpenPreview(attachment.path, name, mime)
                    }
                } else {
                    UserFileChip(name: name, size: attachment.size) {
                        if !attachment.path.isEmpty {
                            onOpenPreview(attachment.path, name, mime)
                        }
                    }
                }
            }
        }
        .frame(maxWidth: maxWidth, alignment: .trailing)
    }
}

private struct UsageBox: Identifiable {
    let id = UUID()
    let metrics: AssistantMetrics
    let durationMs: Int64
}

struct AssistantRow: View {
    let assistant: AssistantEntry
    let footer: TurnFooterTarget?
    let isLatest: Bool
    let codeCollapsed: Bool
    var onOpenTask: (Int) -> Void
    var onOpenPreview: (String, String, String) -> Void
    var onPreviewFence: (String, String) -> Void
    var onQuote: (String) -> Void = { _ in }
    var onUsage: (AssistantMetrics, Int64) -> Void
    var showWorkerSummary: Bool = true
    var loadingProcess: Set<Int> = []
    var processErrors: [Int: String] = [:]
    var onRevealProcess: (() -> Void)? = nil
    var onRetryProcess: ((Int) -> Void)? = nil
    var onOpenCitation: (CitationSheetRequest) -> Void = { _ in }

    @State private var processToggled: Bool? = nil
    @State private var copied = false
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xLocale) private var locale
    @Environment(\.xPresentationPolicy) private var policy

    private var processExpanded: Bool {
        processToggled ?? Presentation.defaultProcessExpanded(policy, live: assistant.live, isLatest: isLatest)
    }

    private var hasProcess: Bool { assistant.hasProcessBar }

    private var visibleText: String {
        Presentation.visibleReplyText(assistant, policy: policy, processExpanded: processExpanded)
    }

    private var mainCitationScope: CitationAnswerScope {
        answerScopeForEntry(assistant)
    }

    private var summaryCitationScope: CitationAnswerScope {
        guard let worker = assistant.workerSummary else { return CitationAnswerScope() }
        return answerScopeForWorkerSummary(assistant, summary: worker)
    }

    private var displayedCitationNumbers: [Int] {
        var numbers = Set<Int>()
        if !visibleText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            numbers.formUnion(visibleCitationNumbers(visibleText, scope: mainCitationScope))
        }
        if showWorkerSummary, let worker = assistant.workerSummary,
           !worker.summary.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            numbers.formUnion(visibleCitationNumbers(worker.summary, scope: summaryCitationScope))
        }
        return numbers.sorted()
    }

    private var entryCitationScope: CitationAnswerScope {
        let hasBody = !visibleText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        if hasBody || assistant.workerSummary == nil || !showWorkerSummary {
            return mainCitationScope
        }
        return summaryCitationScope
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(headerTasks, id: \.taskId) { task in
                TurnTaskHeader(task: task, onOpen: { onOpenTask(task.taskId) })
                    .padding(.vertical, 8)
            }
            if hasProcess {
                processArea
            }
            if let retry = assistant.retryText {
                Label(retry, systemImage: "arrow.clockwise").font(.system(size: 12 * scale))
                    .foregroundStyle(c.amber)
            }
            if !visibleText.isEmpty {
                AssistantMarkdownBubble(text: visibleText, defaultCollapseCode: codeCollapsed,
                                        onPreviewFence: onPreviewFence, tasks: mentions, onOpenTask: onOpenTask,
                                        citationScope: mainCitationScope,
                                        onOpenCitation: { number in
                                            onOpenCitation(.single(answerId: assistant.id, number: number,
                                                                   scope: mainCitationScope))
                                        })
                    .contextMenu {
                        Button { onQuote(assistant.text) } label: { Label("引用", systemImage: "quote.opening") }
                    }
            } else if !leftoverMentions.isEmpty {
                ForEach(leftoverMentions, id: \.taskId) { task in
                    TaskMentionChip(task: task, onOpen: { onOpenTask(task.taskId) })
                }
            }
            if let error = assistant.error {
                XBanner(text: error, kind: .error)
                    .textSelection(.enabled)
            }
            if !assistant.planCards.isEmpty {
                VStack(spacing: 8) {
                    ForEach(assistant.planCards) { card in
                        ChatFileCardRow(
                            systemName: "doc.text",
                            iconTint: c.blue,
                            iconBackground: c.blueSoft,
                            title: card.title.isEmpty ? "计划" : card.title,
                            meta: locale == "en" ? "Plan · Markdown" : "计划 · Markdown"
                        ) {
                            if let path = card.path, !path.isEmpty {
                                onOpenPreview(path, (card.title.isEmpty ? "计划" : card.title) + ".md", "text/markdown")
                            } else if let plan = card.plan, !plan.isEmpty {
                                onPreviewFence((card.title.isEmpty ? "计划" : card.title) + ".md", plan)
                            }
                        }
                    }
                }
            }
            if !assistant.cards.isEmpty {
                VStack(spacing: 8) {
                    ForEach(assistant.cards) { schedule in
                        ScheduleCardRow(schedule: schedule)
                    }
                }
            }
            if showWorkerSummary, let worker = assistant.workerSummary {
                WorkerSummaryCardView(worker: worker, codeCollapsed: codeCollapsed,
                                      onPreviewFence: onPreviewFence, onOpenPreview: onOpenPreview,
                                      citationScope: summaryCitationScope,
                                      onOpenCitation: { number in
                                          onOpenCitation(.single(answerId: assistant.id, number: number,
                                                                 scope: summaryCitationScope))
                                      })
            }
            if !assistant.presented.isEmpty {
                PresentedFilesRow(files: assistant.presented, onOpenPreview: onOpenPreview)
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
            ForEach(Array(assistant.appMessages.enumerated()), id: \.offset) { _, message in
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 6) {
                        AppMessageIcon(appKey: message.appKey, icon: message.appIcon, size: 18)
                        Text(message.appName.isEmpty ? "应用消息" : message.appName)
                            .font(.system(size: 11 * scale, weight: .semibold)).foregroundStyle(c.tertiary)
                    }
                    ChatMarkdownView(text: message.markdown?.isEmpty == false ? message.markdown! : message.text,
                                     defaultCollapseCode: codeCollapsed, onPreviewFence: onPreviewFence)
                }
                .padding(12).background(c.bgSoft).clipShape(RoundedRectangle(cornerRadius: 14))
            }
            if !assistant.live && (assistant.stopReason == "aborted" || assistant.stopReason == "interrupted") {
                Text(assistant.stopReason == "interrupted" ? "已暂停" : "已停止")
                    .font(.system(size: 11 * scale, weight: .medium))
                    .foregroundStyle(c.amber)
                    .padding(.horizontal, 8)
                    .frame(height: 20)
                    .background(c.amber.opacity(0.12))
                    .clipShape(Capsule())
                    .overlay(Capsule().stroke(c.amber.opacity(0.3), lineWidth: 0.5))
            }
            if assistant.live {
                RunningStatusView(assistant: assistant)
            }
            if !assistant.live && !displayedCitationNumbers.isEmpty {
                CitationSourcesRow(visibleNumbers: displayedCitationNumbers,
                                   scope: entryCitationScope,
                                   answerId: assistant.id,
                                   onOpen: onOpenCitation)
            }
            if let footer {
                HStack(spacing: 4) {
                    if !footer.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        Button {
                            UIPasteboard.general.string = footer.text
                            copied = true
                            DispatchQueue.main.asyncAfter(deadline: .now() + 1.4) { copied = false }
                        } label: {
                            Image(systemName: copied ? "checkmark" : "square.on.square")
                                .font(.system(size: 16, weight: .medium))
                                .foregroundStyle(copyColor)
                                .frame(width: 36, height: 36)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(copied ? "已复制" : "复制回复")
                    }
                    if footer.timestamp > 0 {
                        TimestampToggle(milliseconds: footer.timestamp, locale: locale)
                    }
                    Spacer()
                    if let metrics = footer.metrics ?? assistant.metrics, TurnMetrics.hasMetrics(metrics) {
                        Button { onUsage(metrics, footer.durationMs > 0 ? footer.durationMs : assistant.durationMs) } label: {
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

    private var mentions: [TaskMentionRef] {
        TaskMentions.from(cards: assistant.taskCards, reports: assistant.taskReports)
    }

    private var headerTasks: [TaskMentionRef] {
        TaskMentions.from(cards: [], reports: assistant.taskReports)
    }

    private var headerIds: Set<Int> {
        Set(headerTasks.map(\.taskId))
    }

    private var leftoverMentions: [TaskMentionRef] {
        mentions.filter { !headerIds.contains($0.taskId) }
    }

    private var processArea: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button { withAnimation(.easeInOut(duration: 0.15)) { processToggled = !processExpanded } } label: {
                HStack(spacing: 6) {
                    Text(processTitle)
                        .font(.system(size: 14 * scale))
                        .foregroundStyle(processStatusColor)
                        .lineLimit(1)
                    if !processCounts.isEmpty {
                        Text(processCounts)
                            .font(.system(size: 13 * scale))
                            .foregroundStyle(c.tertiary)
                            .lineLimit(1)
                    }
                    Image(systemName: "chevron.down")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(processStatusColor)
                        .rotationEffect(.degrees(processExpanded ? 180 : 0))
                }
                .frame(minHeight: 32, alignment: .leading)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(processExpanded
                                ? (locale == "en" ? "Collapse process" : "折叠过程")
                                : (locale == "en" ? "Expand process" : "展开过程"))
            if processExpanded {
                VStack(alignment: .leading, spacing: 0) {
                    if !assistant.thinking.isEmpty {
                        ProcessDisclosureRow(
                            symbol: ProcessPresentation.thinkingSymbol(),
                            title: ProcessPresentation.thinkingTitle(running: assistant.thinkingRunning, locale: locale),
                            summary: (assistant.thinkingRunning || policy.settledReasoningPreview)
                                ? ProcessPresentation.thinkingPreview(assistant.thinking, running: assistant.thinkingRunning)
                                : "",
                            running: assistant.thinkingRunning,
                            isError: false,
                            defaultOpen: policy.programCallsOpen
                        ) {
                            ChatMarkdownView(text: assistant.thinking, defaultCollapseCode: true,
                                             compact: true, onPreviewFence: onPreviewFence)
                        }
                    }
                    ForEach(assistant.tools) { tool in
                        ProcessDisclosureRow(
                            symbol: ProcessPresentation.toolSymbol(tool.name),
                            title: ProcessPresentation.toolTitle(tool, locale: locale),
                            summary: (!tool.running || policy.liveProcessDetail) ? ProcessPresentation.toolSummary(tool) : "",
                            running: tool.running,
                            isError: tool.isError,
                            expandable: !tool.content.isEmpty || !tool.todos.isEmpty,
                            defaultOpen: policy.programCallsOpen
                        ) {
                            VStack(alignment: .leading, spacing: 8) {
                                if !tool.todos.isEmpty {
                                    ForEach(tool.todos) { todo in
                                        HStack(alignment: .top, spacing: 5) {
                                            Image(systemName: todo.status == "completed" ? "checkmark.square.fill" : (todo.status == "in_progress" ? "square.lefthalf.filled" : "square"))
                                                .font(.system(size: 11)).foregroundStyle(todo.status == "completed" ? c.green : c.tertiary)
                                            Text(inlineMarkdown(todo.content))
                                                .font(.system(size: 12 * scale))
                                                .foregroundStyle(todo.status == "completed" ? c.tertiary : c.text)
                                        }
                                    }
                                }
                                if !tool.content.isEmpty {
                                    Text(tool.content)
                                        .font(.system(size: 12 * scale, design: .monospaced))
                                        .foregroundStyle(tool.isError ? c.red : c.secondary)
                                        .textSelection(.enabled)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                }
                            }
                            .padding(10)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(c.codeBg)
                            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                        }
                    }
                    ForEach(assistant.processSeqs, id: \.self) { seq in
                        if loadingProcess.contains(seq) {
                            Text(locale == "en" ? "Loading process…" : "正在加载过程…")
                                .font(.system(size: 12 * scale)).foregroundStyle(c.tertiary)
                                .padding(.leading, 14).padding(.vertical, 4)
                        } else if let failure = processErrors[seq] {
                            HStack {
                                Text((locale == "en" ? "Process failed: " : "过程加载失败：") + failure)
                                    .font(.system(size: 12 * scale)).foregroundStyle(c.red)
                                Spacer()
                                if let onRetryProcess {
                                    Button(locale == "en" ? "Retry" : "重试") { onRetryProcess(seq) }
                                        .font(.system(size: 12 * scale)).foregroundStyle(c.blue)
                                }
                            }
                            .padding(.leading, 14).padding(.vertical, 4)
                        }
                    }
                }
                .padding(.top, 4)
                .padding(.bottom, 4)
            }
        }
        .onAppear {
            if assistant.processPending, !assistant.processSeqs.isEmpty,
               processExpanded || assistant.live {
                onRevealProcess?()
            }
        }
        .onChange(of: assistant.live) { _, _ in processToggled = nil }
        .onChange(of: isLatest) { _, _ in processToggled = nil }
        .onChange(of: policy) { _, _ in processToggled = nil }
        .onChange(of: processExpanded) { _, expanded in
            if expanded, assistant.processPending, !assistant.processSeqs.isEmpty {
                onRevealProcess?()
            }
        }
    }

    private var processTitle: String {
        TurnActions.processStatus(
            live: assistant.live,
            thinkingRunning: assistant.thinkingRunning,
            toolsRunning: assistant.tools.contains { $0.running },
            stopReason: assistant.stopReason,
            hasError: assistant.error != nil && assistant.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
            durationMs: assistant.durationMs,
            locale: locale
        )
    }

    private var processCounts: String {
        if !assistant.processCounts.isEmpty {
            return assistant.processCounts.formatted(locale: locale)
        }
        return ProcessPresentation.counts(thinking: assistant.thinking, tools: assistant.tools, locale: locale)
    }

    private var processStatusColor: Color {
        if assistant.live { return c.secondary }
        if assistant.stopReason == "aborted" || assistant.stopReason == "interrupted" { return c.amber }
        if assistant.stopReason == "error" || (assistant.error != nil && assistant.text.isEmpty) { return c.red }
        return c.tertiary
    }
}

/// One process step: 16pt leading glyph, title, 2pt dot, one-line summary.
/// Expanded body is flush with the row — no extra indent.
private struct ProcessDisclosureRow<Detail: View>: View {
    let symbol: String
    let title: String
    let summary: String
    let running: Bool
    let isError: Bool
    var expandable: Bool = true
    var defaultOpen: Bool = false
    @ViewBuilder var detail: () -> Detail

    @State private var open = false
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button {
                guard expandable else { return }
                withAnimation(.easeInOut(duration: 0.12)) { open.toggle() }
            } label: {
                header
            }
            .buttonStyle(.plain)
            if open && expandable {
                detail()
                    .padding(.top, 4)
                    .padding(.bottom, 6)
            }
        }
        .onAppear { if defaultOpen { open = true } }
    }

    private var header: some View {
        HStack(spacing: 0) {
            Image(systemName: open && expandable ? "chevron.down" : symbol)
                .font(.system(size: 12, weight: .medium))
                .frame(width: 16, height: 16)
                .padding(.trailing, 6)
                .opacity(running && !open ? 0.55 : 1)
            Text(title)
                .font(.system(size: 13 * scale))
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
            if !summary.isEmpty {
                Circle()
                    .fill(c.caption)
                    .frame(width: 2, height: 2)
                    .padding(.horizontal, 8)
                Text(inlineMarkdown(summary))
                    .font(.system(size: 13 * scale))
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                Spacer(minLength: 0)
            }
        }
        .foregroundStyle(rowColor)
        .frame(minHeight: 28)
        .contentShape(Rectangle())
    }

    private var rowColor: Color {
        if isError { return c.red }
        if running { return c.secondary }
        return c.tertiary
    }
}

struct ChatFileCardRow: View {
    let systemName: String
    let iconTint: Color
    let iconBackground: Color
    let title: String
    let meta: String
    var actionLabel: String = "打开"
    var chrome: Bool = true
    var onClick: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale

    var body: some View {
        Button(action: onClick) {
            HStack(spacing: 10) {
                ZStack {
                    RoundedRectangle(cornerRadius: UiRadius.sm, style: .continuous)
                        .fill(iconBackground)
                        .overlay(RoundedRectangle(cornerRadius: UiRadius.sm, style: .continuous)
                            .stroke(iconTint.opacity(0.16), lineWidth: 0.5))
                    Image(systemName: systemName)
                        .font(.system(size: 18, weight: .medium))
                        .foregroundStyle(iconTint)
                }
                .frame(width: 40, height: 40)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.system(size: 13.5 * scale, weight: .medium))
                        .foregroundStyle(c.text)
                        .lineLimit(1)
                    if !meta.isEmpty {
                        Text(meta)
                            .font(.system(size: 11.5 * scale))
                            .foregroundStyle(c.tertiary)
                            .lineLimit(1)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Text(actionLabel)
                    .font(.system(size: 11.5 * scale, weight: .medium))
                    .foregroundStyle(c.secondary)
                    .padding(.horizontal, 11)
                    .frame(minHeight: 27)
                    .overlay(Capsule().stroke(c.borderStrong, lineWidth: 0.5))
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity, minHeight: 60, alignment: .leading)
            .background(chrome ? c.surface : Color.clear)
            .clipShape(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous))
            .overlay {
                if chrome {
                    RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous).stroke(c.border, lineWidth: 0.5)
                }
            }
        }
        .buttonStyle(.plain)
    }
}

struct TaskCardRow: View {
    let card: TaskCard
    var onOpen: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xLocale) private var locale

    var body: some View {
        let tint = taskTint(card.status, c)
        ChatFileCardRow(
            systemName: "cpu",
            iconTint: tint,
            iconBackground: taskIconBackground(card.status, c),
            title: card.task.isEmpty ? "#\(card.taskId)" : "#\(card.taskId) \(card.task)",
            meta: [card.subAgentName.isEmpty ? (locale == "en" ? "Sub-agent" : "子智能体") : card.subAgentName,
                   statusLabel(card.status, locale: locale)].filter { !$0.isEmpty }.joined(separator: " · "),
            actionLabel: locale == "en" ? "Open" : "打开",
            onClick: onOpen
        )
    }
}

struct TaskReportCardView: View {
    let report: TaskReportCard
    var onOpen: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xLocale) private var locale

    var body: some View {
        let tint = taskTint(report.status, c)
        let short = (report.shortTitle ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let label = short.isEmpty ? report.task : short
        ChatFileCardRow(
            systemName: "cpu",
            iconTint: tint,
            iconBackground: taskIconBackground(report.status, c),
            title: label.isEmpty ? "#\(report.taskId)" : "#\(report.taskId) \(label)",
            meta: [report.subAgentName.isEmpty ? (locale == "en" ? "Sub-agent" : "子智能体") : report.subAgentName,
                   statusLabel(report.status, locale: locale)].filter { !$0.isEmpty }.joined(separator: " · "),
            actionLabel: locale == "en" ? "Open" : "打开",
            chrome: false,
            onClick: onOpen
        )
        .background(c.surface)
        .clipShape(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous).stroke(c.border, lineWidth: 0.5))
    }
}

struct PresentedFilesRow: View {
    let files: [PresentedFile]
    var onOpenPreview: (String, String, String) -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xLocale) private var locale
    @State private var expanded = false

    var body: some View {
        let unique = mergePresentedFiles(files, [])
        let collapsible = unique.count > 4
        let visible = (collapsible && !expanded) ? Array(unique.prefix(4)) : unique
        VStack(spacing: 8) {
            ForEach(visible) { file in
                let name = (file.path as NSString).lastPathComponent
                ChatFileCardRow(
                    systemName: "doc.text",
                    iconTint: c.blue,
                    iconBackground: c.blueSoft,
                    title: name.isEmpty ? file.path : name,
                    meta: {
                        let trimmed = file.description?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                        if !trimmed.isEmpty { return trimmed }
                        return locale == "en" ? "File" : "文件"
                    }(),
                    actionLabel: locale == "en" ? "Open" : "打开"
                ) {
                    onOpenPreview(file.path, name.isEmpty ? file.path : name,
                                  PreviewKindClassifier.mimeForExtension(file.path))
                }
            }
            if collapsible {
                Button { expanded.toggle() } label: {
                    Text(expanded
                         ? (locale == "en" ? "Collapse" : "收起")
                         : (locale == "en" ? "All \(unique.count) files" : "全部 \(unique.count) 个文件"))
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(c.tertiary)
                }
                .buttonStyle(.plain)
            }
        }
    }
}

struct WorkerSummaryCardView: View {
    let worker: WorkerSummaryCard
    let codeCollapsed: Bool
    var onPreviewFence: (String, String) -> Void
    var onOpenPreview: (String, String, String) -> Void
    var citationScope: CitationAnswerScope? = nil
    var onOpenCitation: ((Int) -> Void)? = nil
    @Environment(\.xColors) private var c

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            CollapsibleMarkdownView(
                text: worker.summary,
                title: worker.title,
                defaultCollapseCode: codeCollapsed,
                onPreviewFence: onPreviewFence,
                citationScope: citationScope,
                onOpenCitation: onOpenCitation
            )
        }
        .padding(.horizontal, 14)
        .padding(.top, 12)
        .padding(.bottom, 14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(c.surface)
        .clipShape(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous).stroke(c.border, lineWidth: 0.5))
    }
}

func taskTint(_ status: String, _ c: XColors) -> Color {
    switch status {
    case "failed", "interrupted": return c.red
    case "completed": return c.green
    default: return c.blue
    }
}

func taskIconBackground(_ status: String, _ c: XColors) -> Color {
    switch status {
    case "failed", "interrupted": return c.red.opacity(c.dark ? 0.16 : 0.10)
    case "completed": return c.green.opacity(c.dark ? 0.16 : 0.10)
    default: return c.blueSoft
    }
}

func statusLabel(_ status: String, locale: String = "zh") -> String {
    let en = locale == "en"
    let key = status == "aborted" ? "interrupted" : status
    switch key {
    case "completed": return en ? "Completed" : "已完成"
    case "failed": return en ? "Failed" : "失败"
    case "interrupted": return en ? "Interrupted" : "已中断"
    case "running": return en ? "Running" : "运行中"
    case "pending": return en ? "Pending" : "等待中"
    case "waiting_user": return en ? "Waiting" : "等待用户"
    case "sleeping": return en ? "Sleeping" : "休眠"
    default: return status
    }
}

func statusColor(_ status: String, _ c: XColors) -> Color {
    switch status {
    case "completed": return c.green
    case "failed": return c.red
    case "interrupted", "aborted": return c.amber
    case "running", "pending": return c.blue
    case "waiting_user": return c.amber
    default: return c.tertiary
    }
}

struct UsageSheet: View {
    private let metrics: AssistantMetrics
    private let session: SessionStats?
    private let durationMs: Int64

    init(metrics: AssistantMetrics, durationMs: Int64 = 0) {
        self.metrics = metrics
        self.durationMs = max(0, durationMs)
        session = nil
    }

    init(session: SessionStats) {
        metrics = session.metrics
        self.session = session
        durationMs = 0
    }

    @Environment(\.xLocale) private var locale
    private var en: Bool { locale == "en" }
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.dismiss) private var dismiss

    private var billed: Int64 { TurnMetrics.billedInputTokens(metrics) }
    private var total: Int64 { TurnMetrics.totalTokens(metrics) }
    @State private var contentHeight: CGFloat = 440

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                header
                if let session {
                    if let percent = session.contextPercent, let pressure = session.pressureTokens {
                        contextSummary(session: session, percent: percent, pressure: pressure, window: session.contextWindow)
                    }
                    sessionDetails(session)
                } else {
                    timingSummary
                    turnDetails
                }
                if total > 0 { tokenSummary }
                if let hit = TurnMetrics.cacheHitPercent(cacheRead: metrics.cacheReadTokens, prompt: billed) {
                    Divider()
                    inputDetails(hit: hit)
                }
                if let session { if total > 0 || metrics.outputTokens > 0 { sessionUsageDetails(session) } }
            }
            .foregroundStyle(c.text)
            .padding(.horizontal, 22)
            .padding(.top, 20)
            .padding(.bottom, 24)
            .onGeometryChange(for: CGFloat.self) { ceil($0.size.height) } action: { contentHeight = $0 }
        }
        .scrollBounceBehavior(.basedOnSize)
        .presentationDetents([.height(contentHeight), .large])
        .presentationDragIndicator(.visible)
        .presentationBackground(c.bg)
    }

    private var subtitle: [String] {
        guard let session else { return [metrics.model, metrics.provider].compactMap { $0 }.filter { !$0.isEmpty } }
        guard session.steps > 0 else { return [] }
        var parts = [en ? "\(session.turns) turns, \(session.steps) steps" : "\(session.turns) 轮 \(session.steps) 步"]
        if let speed = session.tokensPerSecond { parts.append("\(TurnMetrics.tokensPerSecond(speed)) tok/s") }
        return parts
    }

    private var header: some View {
        HStack(alignment: .top, spacing: 8) {
            VStack(alignment: .leading, spacing: 5) {
                Text(session == nil ? (en ? "Turn performance" : "本轮性能") : (en ? "Session usage" : "会话用量"))
                    .font(.system(size: 20 * scale, weight: .semibold))
                    .accessibilityAddTraits(.isHeader)
                if !subtitle.isEmpty {
                    ViewThatFits(in: .horizontal) {
                        Text(subtitle.joined(separator: " · ")).fixedSize()
                        Text(subtitle.joined(separator: "\n")).fixedSize(horizontal: false, vertical: true)
                    }
                    .font(.system(size: 13 * scale)).foregroundStyle(c.secondary)
                }
            }
            .frame(maxWidth: .infinity, minHeight: UiMetrics.touchTarget, alignment: .leading)
            Button { dismiss() } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(c.secondary)
                    .frame(width: 30, height: 30)
                    .background(c.surfaceStrong, in: Circle())
                    .frame(width: UiMetrics.touchTarget, height: UiMetrics.touchTarget)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(en ? "Close" : "关闭")
            .padding(.trailing, -7)
        }
    }

    private func contextSummary(session: SessionStats, percent: Int, pressure: Int64, window: Int64) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .firstTextBaseline) {
                Text(en ? "Context used" : "上下文已用")
                    .font(.system(size: 14 * scale, weight: .medium))
                Text("\(percent)%")
                    .font(.system(size: 18 * scale, weight: .semibold, design: .rounded))
                Spacer(minLength: 4)
                Text("~\(TurnMetrics.compactTokens(pressure)) / \(TurnMetrics.compactTokens(window))")
                    .font(.system(size: 13 * scale)).foregroundStyle(c.secondary)
            }
            .lineLimit(1)
            .minimumScaleFactor(0.75)
            let segments = session.contextSegments(occupancy: percent)
            GeometryReader { geo in
                HStack(spacing: 0) {
                    ForEach(Array(segments.enumerated()), id: \.offset) { _, segment in
                        Rectangle()
                            .fill(segmentColor(segment.key))
                            .frame(width: geo.size.width * CGFloat(segment.width) / 100)
                    }
                }
            }
            .frame(height: 7)
            .background(c.caption.opacity(0.18))
            .clipShape(Capsule())
            .accessibilityHidden(true)
            let rows = session.contextRows()
            if !rows.isEmpty {
                VStack(spacing: 6) {
                    ForEach(rows, id: \.key) { row in
                        HStack(spacing: 8) {
                            Circle().fill(segmentColor(row.key)).frame(width: 8, height: 8)
                            Text(contextRowLabel(row.key)).foregroundStyle(c.secondary)
                            Spacer()
                            Text("~\(TurnMetrics.compactTokens(row.tokens))").fontWeight(.medium).monospacedDigit()
                        }
                        .font(.system(size: 13 * scale))
                    }
                }
            }
        }
        .padding(16)
        .background(c.bgSoft, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .accessibilityElement(children: .combine)
    }

    private func segmentColor(_ key: String) -> Color {
        switch key {
        case "system": return c.tertiary
        case "tools": return c.blue
        case "skills": return c.amber
        case "mcp": return c.green
        case "subagent": return c.blueStrong
        case "messages": return c.red
        default: return c.caption
        }
    }

    private func contextRowLabel(_ key: String) -> String {
        switch key {
        case "system": return en ? "System" : "系统"
        case "tools": return en ? "Tools" : "工具"
        case "skills": return en ? "Skills" : "技能"
        case "mcp": return "MCP"
        case "subagent": return en ? "Subagents" : "子智能体"
        case "messages": return en ? "Messages" : "消息"
        default: return key
        }
    }

    private func detailRows(_ rows: [(String, String)]) -> some View {
        VStack(spacing: 8) {
            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                HStack(spacing: 8) {
                    Text(row.0).foregroundStyle(c.secondary)
                    Spacer()
                    Text(row.1).fontWeight(.medium).monospacedDigit()
                }
                .font(.system(size: 14 * scale))
                .accessibilityElement(children: .combine)
            }
        }
        .padding(16)
        .background(c.bgSoft, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
    }

    private var turnDetails: some View {
        var rows: [(String, String)] = []
        if let provider = metrics.provider, !provider.trimmingCharacters(in: .whitespaces).isEmpty {
            rows.append((en ? "Provider" : "提供方", provider))
        }
        if let model = metrics.model, !model.trimmingCharacters(in: .whitespaces).isEmpty {
            rows.append((en ? "Model" : "模型", model))
        }
        rows.append((en ? "Total time" : "总耗时",
                     durationMs > 0 ? TurnMetrics.wallDuration(durationMs) : "—"))
        rows.append((en ? "First token" : "首字延迟",
                     metrics.firstTokenMs.map { TurnMetrics.duration($0) } ?? "—"))
        rows.append((en ? "Decode time" : "解码耗时",
                     metrics.decodeMs.map { TurnMetrics.duration($0) } ?? "—"))
        let rate: Double? = {
            if let decode = metrics.decodeMs, decode > 0 { return Double(metrics.outputTokens) * 1000 / Double(decode) }
            if durationMs > 0 { return Double(metrics.outputTokens) * 1000 / Double(durationMs) }
            return nil
        }()
        rows.append((en ? "Speed" : "生成速度", rate.map { "\(TurnMetrics.tokensPerSecond($0)) tok/s" } ?? "—"))
        return detailRows(rows)
    }

    private func sessionDetails(_ session: SessionStats) -> some View {
        var rows: [(String, String)] = []
        rows.append((en ? "Turns / steps" : "轮 / 步", "\(session.turns) / \(session.steps)"))
        if session.llmMs > 0 { rows.append((en ? "LLM time" : "LLM 耗时", TurnMetrics.wallDuration(session.llmMs))) }
        if let first = session.firstTokenMs { rows.append((en ? "First token" : "首字延迟", TurnMetrics.duration(Int64(first)))) }
        if let speed = session.tokensPerSecond {
            rows.append((en ? "Speed" : "生成速度", "\(TurnMetrics.tokensPerSecond(speed)) tok/s"))
        }
        if let hit = TurnMetrics.cacheHitPercent(cacheRead: metrics.cacheReadTokens, prompt: billed) {
            rows.append((en ? "Cache hit" : "缓存命中", "\(hit)%"))
        }
        rows.append((en ? "Uncached input" : "未命中缓存", TurnMetrics.exactTokens(metrics.inputTokens)))
        rows.append((en ? "Cache read" : "缓存读取", TurnMetrics.exactTokens(metrics.cacheReadTokens)))
        if metrics.cacheWriteTokens > 0 {
            rows.append((en ? "Cache write" : "缓存写入", TurnMetrics.exactTokens(metrics.cacheWriteTokens)))
        }
        rows.append((en ? "Output" : "输出", TurnMetrics.exactTokens(metrics.outputTokens)))
        return detailRows(rows)
    }

    private func sessionUsageDetails(_ session: SessionStats) -> some View {
        let rows: [(String, String)] = [
            (en ? "Input" : "输入", TurnMetrics.exactTokens(billed)),
            (en ? "Output" : "输出", TurnMetrics.exactTokens(metrics.outputTokens)),
            (en ? "Total" : "总计", TurnMetrics.exactTokens(total)),
        ]
        return detailRows(rows)
    }

    @ViewBuilder
    private var timingSummary: some View {
        let decode = metrics.decodeMs ?? 0
        if metrics.firstTokenMs != nil || decode > 0 {
            HStack(spacing: 0) {
                if let first = metrics.firstTokenMs {
                    timing(en ? "First token" : "首字延迟", TurnMetrics.duration(first))
                    if decode > 0 { Divider() }
                }
                if decode > 0 {
                    timing(en ? "Decode time" : "解码耗时", TurnMetrics.duration(decode))
                    Divider()
                    let rate = Double(metrics.outputTokens) * 1000 / Double(decode)
                    timing(en ? "Speed" : "生成速度", "\(TurnMetrics.tokensPerSecond(rate)) tok/s")
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            .padding(.vertical, 16)
            .background(c.bgSoft, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
    }

    private func timing(_ label: String, _ value: String) -> some View {
        VStack(spacing: 6) {
            Text(label).font(.system(size: 12 * scale)).foregroundStyle(c.secondary)
            Text(value).font(.system(size: 17 * scale, weight: .semibold, design: .rounded)).monospacedDigit()
        }
        .lineLimit(1)
        .minimumScaleFactor(0.65)
        .padding(.horizontal, 4)
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
    }

    private var tokenSummary: some View {
        let showSplit = billed + metrics.outputTokens == total
        return VStack(spacing: 12) {
            HStack(alignment: .firstTextBaseline) {
                Text(en ? "Token usage" : "Token 用量").font(.system(size: 16 * scale, weight: .semibold))
                Spacer()
                Text(session == nil ? TurnMetrics.exactTokens(total) : "\(TurnMetrics.compactTokens(total)) tok")
                    .font(.system(size: 20 * scale, weight: .semibold, design: .rounded))
                    .accessibilityLabel("\(TurnMetrics.exactTokens(total)) tokens")
            }
            .accessibilityElement(children: .combine)
            if showSplit {
                GeometryReader { geo in
                    c.blue.frame(width: geo.size.width * CGFloat(billed) / CGFloat(total))
                }
                .frame(height: 7)
                .background(c.green)
                .clipShape(Capsule())
                .accessibilityHidden(true)
            }
            if billed > 0 || metrics.outputTokens > 0 {
                HStack(spacing: 12) {
                    tokenLabel(en ? "Input" : "输入", billed, color: showSplit ? c.blue : nil)
                    Spacer(minLength: 0)
                    tokenLabel(en ? "Output" : "输出", metrics.outputTokens, color: showSplit ? c.green : nil)
                }
            }
        }
    }

    private func inputDetails(hit: String) -> some View {
        VStack(spacing: 12) {
            HStack {
                Text(en ? "Input details" : "输入明细").font(.system(size: 16 * scale, weight: .semibold))
                Spacer()
                Text(en ? "Cache hit \(hit)%" : "缓存命中 \(hit)%")
                    .font(.system(size: 12 * scale, weight: .medium))
                    .foregroundStyle(c.blueStrong)
                    .padding(.horizontal, 10).padding(.vertical, 5)
                    .background(c.blueSoft, in: Capsule())
            }
            tokenLabel(en ? "Cache read" : "缓存读取", metrics.cacheReadTokens)
            tokenLabel(en ? "Cache write" : "缓存写入", metrics.cacheWriteTokens)
            tokenLabel(en ? "Uncached input" : "未命中缓存", metrics.inputTokens)
        }
    }

    private func tokenLabel(_ label: String, _ count: Int64, color: Color? = nil) -> some View {
        HStack(spacing: 6) {
            if let color { Circle().fill(color).frame(width: 8, height: 8) }
            Text(label).foregroundStyle(c.secondary)
            if color == nil { Spacer() }
            Text(TurnMetrics.exactTokens(count)).fontWeight(.medium).monospacedDigit()
        }
        .font(.system(size: 14 * scale))
        .lineLimit(1)
        .minimumScaleFactor(0.75)
        .accessibilityElement(children: .combine)
    }
}

struct ScheduleCardRow: View {
    let schedule: ScheduleRecord
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xLocale) private var locale

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: "clock").foregroundStyle(c.amber).font(.system(size: 16))
            VStack(alignment: .leading, spacing: 3) {
                Text(schedule.title.isEmpty ? (locale == "en" ? "Reminder" : "自动提醒") : schedule.title)
                    .font(.system(size: 14 * scale, weight: .semibold)).foregroundStyle(c.text)
                if !schedule.prompt.isEmpty {
                    Text(schedule.prompt).font(.system(size: 13 * scale)).foregroundStyle(c.secondary)
                }
                let meta = [schedule.frequency, schedule.timeZone].filter { !$0.isEmpty }.joined(separator: " · ")
                if !meta.isEmpty {
                    Text(meta).font(.system(size: 11 * scale)).foregroundStyle(c.tertiary)
                }
            }
            Spacer()
        }
        .padding(14)
        .background(c.surface)
        .clipShape(RoundedRectangle(cornerRadius: 16))
        .overlay(RoundedRectangle(cornerRadius: 16).stroke(c.border, lineWidth: 0.5))
    }
}

private struct CompactSummaryRow: View {
    let entry: CompactEntry
    @State private var expanded = false
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xLocale) private var locale

    private var label: String {
        let en = locale == "en"
        if entry.count > 0 { return en ? "Compacted \(entry.count) messages" : "已压缩 \(entry.count) 条历史" }
        if entry.live { return en ? "Background compaction submitted; you can keep chatting." : "已提交后台压缩，可继续聊天。" }
        return en ? "Compacted history" : "已压缩历史"
    }

    var body: some View {
        let body = entry.summary.trimmingCharacters(in: .whitespacesAndNewlines)
        VStack(spacing: 0) {
            Button {
                guard !body.isEmpty else { return }
                withAnimation(.easeInOut(duration: 0.15)) { expanded.toggle() }
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: entry.live ? "arrow.triangle.2.circlepath" : "archivebox")
                        .font(.system(size: 12))
                    Text(label).font(.system(size: 12 * scale))
                    if entry.live {
                        Text(locale == "en" ? "Compacting context…" : "正在压缩上下文")
                            .font(.system(size: 12 * scale))
                            .foregroundStyle(c.blue)
                    }
                    if !body.isEmpty {
                        Image(systemName: "chevron.down")
                            .font(.system(size: 11, weight: .semibold))
                            .rotationEffect(.degrees(expanded ? 180 : 0))
                    }
                }
                .foregroundStyle(c.caption)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(expanded
                                ? (locale == "en" ? "Collapse compacted history" : "折叠压缩摘要")
                                : (locale == "en" ? "Expand compacted history" : "展开压缩摘要"))
            if expanded, !body.isEmpty {
                ScrollView {
                    ChatMarkdownView(text: body, compact: true)
                        .padding(.horizontal, 12).padding(.vertical, 10)
                }
                .frame(maxHeight: 320)
                .background(c.surface)
                .clipShape(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: UiRadius.md, style: .continuous).stroke(c.border, lineWidth: 0.5))
                .padding(.top, 6)
            }
        }
        .frame(maxWidth: .infinity)
    }
}

struct TaskMentionChip: View {
    let task: TaskMentionRef
    var onOpen: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xLocale) private var locale

    var body: some View {
        let label = TaskMentions.label(task, locale: locale)
        Button(action: onOpen) {
            Text(label)
                .font(.system(size: UiMetrics.chatTextSize * scale, weight: .semibold))
                .foregroundStyle(c.blue)
                .padding(.horizontal, 6)
                .padding(.vertical, 1)
                .background(c.blueSoft)
                .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(locale == "en" ? "Open \(label)" : "打开\(label)")
    }
}

private struct TurnTaskHeader: View {
    let task: TaskMentionRef
    var onOpen: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xLocale) private var locale

    var body: some View {
        let status = task.status == "aborted" ? "interrupted" : (task.status.isEmpty ? "completed" : task.status)
        let tone = statusColor(status, c)
        let label = TaskMentions.label(task, locale: locale)
        HStack(alignment: .center, spacing: 8) {
            Text(statusLabel(status, locale: locale))
                .font(.system(size: 12 * scale, weight: .medium))
                .foregroundStyle(tone)
                .padding(.horizontal, 8)
                .padding(.vertical, 3)
                .background(tone.opacity(0.12))
                .clipShape(Capsule())
            Button(action: onOpen) {
                HStack(spacing: 6) {
                    Text(locale == "en" ? "Task #\(task.taskId)" : "任务 #\(task.taskId)")
                        .font(.system(size: 13 * scale, weight: .semibold))
                        .foregroundStyle(c.text)
                    if !task.subAgentName.isEmpty {
                        Text("·")
                            .font(.system(size: 13 * scale))
                            .foregroundStyle(c.tertiary)
                        Text(task.subAgentName)
                            .font(.system(size: 13 * scale, weight: .medium))
                            .foregroundStyle(c.secondary)
                            .lineLimit(1)
                    }
                }
                .padding(.horizontal, 6)
                .padding(.vertical, 4)
                .frame(minHeight: 32)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(locale == "en" ? "Open \(label)" : "打开\(label)")
        }
        .fixedSize(horizontal: true, vertical: false)
    }
}

private struct RunningStatusView: View {
    let assistant: AssistantEntry
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xLocale) private var locale
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { context in
            let now = Int64(context.date.timeIntervalSince1970 * 1000)
            let label = ProcessPresentation.runningStatusLabel(assistant, now: now, locale: locale)
            HStack(spacing: 7) {
                RunningGlyph(reduceMotion: reduceMotion, color: c.blue)
                RunningShimmerText(
                    text: label,
                    color: c.blue,
                    highlight: c.dark ? c.blueStrong : c.blue,
                    fontSize: 12.5 * scale,
                    reduceMotion: reduceMotion
                )
            }
            .frame(minHeight: 28, alignment: .leading)
            .padding(.top, 8)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(label)
            .accessibilityAddTraits(.updatesFrequently)
        }
    }
}

private struct RunningGlyph: View {
    let reduceMotion: Bool
    let color: Color
    @State private var spinning = false

    var body: some View {
        Circle()
            .trim(from: 0, to: 0.25)
            .stroke(color, style: StrokeStyle(lineWidth: 1.4, lineCap: .round))
            .background(
                Circle().stroke(color.opacity(0.26), lineWidth: 1.4)
            )
            .frame(width: 13, height: 13)
            .rotationEffect(.degrees(-90 + (reduceMotion ? 0 : (spinning ? 360 : 0))))
            .onAppear {
                guard !reduceMotion else { return }
                withAnimation(.linear(duration: 0.76).repeatForever(autoreverses: false)) {
                    spinning = true
                }
            }
    }
}

private struct RunningShimmerText: View {
    let text: String
    let color: Color
    let highlight: Color
    let fontSize: CGFloat
    let reduceMotion: Bool
    @State private var startedAt = Date()

    var body: some View {
        let label = Text(text)
            .font(.system(size: fontSize))
            .monospacedDigit()
        if reduceMotion {
            label.foregroundStyle(color)
        } else {
            TimelineView(.animation(minimumInterval: 1.0 / 48.0, paused: false)) { context in
                let elapsed = context.date.timeIntervalSince(startedAt)
                let progress = shimmerProgress(elapsed)
                label
                    .foregroundStyle(color)
                    .overlay {
                        label
                            .foregroundStyle(highlight)
                            .mask {
                                GeometryReader { geo in
                                    let width = max(geo.size.width, 1)
                                    LinearGradient(
                                        stops: [
                                            .init(color: .clear, location: 0),
                                            .init(color: .white, location: 0.4),
                                            .init(color: .white, location: 0.6),
                                            .init(color: .clear, location: 1),
                                        ],
                                        startPoint: UnitPoint(x: 0, y: 1),
                                        endPoint: UnitPoint(x: 1, y: 0)
                                    )
                                    .frame(width: width, height: geo.size.height)
                                    .offset(x: -width + CGFloat(progress) * 2 * width)
                                }
                            }
                    }
            }
        }
    }

    private func shimmerProgress(_ elapsed: TimeInterval) -> Double {
        if elapsed < 0.3 { return 0 }
        let cycle = (elapsed - 0.3).truncatingRemainder(dividingBy: 1.5)
        if cycle >= 1 { return 1 }
        return cycle / 1.0
    }
}

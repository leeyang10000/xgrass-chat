import SwiftUI
import UIKit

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

    func bottomTargetOffset() -> CGFloat? {
        guard let scroll = scrollView else { return nil }
        let boundsH = scroll.bounds.height
        guard boundsH > 1 else { return nil }
        return timelineBottomOffset(contentHeight: scroll.contentSize.height,
                                    boundsHeight: boundsH,
                                    topInset: scroll.adjustedContentInset.top)
    }

    func bottomDelta() -> CGFloat? {
        guard let scroll = scrollView, let target = bottomTargetOffset() else { return nil }
        return target - scroll.contentOffset.y
    }

    @discardableResult
    func toBottom(animated: Bool) -> Bool {
        guard let scroll = scrollView else { return false }
        scroll.layoutIfNeeded()
        guard let y = bottomTargetOffset() else { return false }
        if abs(scroll.contentOffset.y - y) < 1 { return false }
        scroll.setContentOffset(CGPoint(x: scroll.contentOffset.x, y: y), animated: animated)
        return true
    }
}

/// Owns all high-frequency scroll observation (UIScrollView KVO, pan target,
/// row frame registry) and publishes only coarse state changes to SwiftUI:
/// follow/read-history, prefetch zone and last-turn visibility.
private final class TimelineCoordinator: NSObject, ObservableObject, UIGestureRecognizerDelegate {
    private let pressObserver = UITapGestureRecognizer()
    private(set) var pressPoint: CGPoint?

    // The subsequent tap on the context menu is outside the transcript scroll view.
    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        pressPoint = touch.location(in: nil)
        return false
    }

    @Published private(set) var following = true
    @Published private(set) var inPrefetchZone = false
    @Published private(set) var farFromBottom = false
    @Published private(set) var showBackToBottom = false

    let scroller = TimelineScroller()
    var alignmentHandler: ((TimelineAlignmentRequest, Bool) -> Void)?

    private(set) var lastEntryId: String?
    private var lastTurnStartId: String?
    private var policy = ChatFollowPolicy()
    private var generation: Int64 = 0
    private var hasStarted = false
    private var initialAttempts = 0

    private var workItem: DispatchWorkItem?
    private var refreshScheduled = false
    private var anchorCheckScheduled = false
    private var lastContentHeight: CGFloat = 0
    private var lastViewportHeight: CGFloat = 0
    private var lastKnownDistance: CGFloat = 0

    private weak var observedScrollView: UIScrollView?
    private var offsetObservation: NSKeyValueObservation?
    private var sizeObservation: NSKeyValueObservation?
    private var boundsObservation: NSKeyValueObservation?
    private var panObserverInstalled = false
    private var interactionLink: CADisplayLink?

    private struct WeakRowView {
        weak var view: TimelineRowMarkerView?
    }
    private var rowViews: [String: WeakRowView] = [:]
    private var anchorTracking = false
    private var visibleAnchor: TimelineAnchor?
    private var anchorGeneration: Int64 = 0

    private struct PendingAnchor {
        let anchor: TimelineAnchor
        let generation: Int64
        let epoch: UInt64
        var checksRemaining: Int
    }
    private var pendingAnchor: PendingAnchor?

    override init() {
        super.init()
    }

    deinit {
        offsetObservation?.invalidate()
        sizeObservation?.invalidate()
        boundsObservation?.invalidate()
        if panObserverInstalled {
            observedScrollView?.panGestureRecognizer.removeTarget(self, action: #selector(handlePan(_:)))
        }
        interactionLink?.invalidate()
    }

    // MARK: UIScrollView binding

    func bind(from view: UIView) {
        scroller.bind(from: view)
        guard let scroll = scroller.scrollView else { return }
        if observedScrollView === scroll { return }
        teardownScrollObservers()
        observedScrollView = scroll
        pressObserver.delegate = self
        scroll.addGestureRecognizer(pressObserver)
        scroll.panGestureRecognizer.addTarget(self, action: #selector(handlePan(_:)))
        panObserverInstalled = true
        offsetObservation = scroll.observe(\.contentOffset, options: [.new]) { [weak self] _, _ in
            self?.handleScrollChanged()
        }
        sizeObservation = scroll.observe(\.contentSize, options: [.new]) { [weak self] _, _ in
            self?.handleLayoutMetrics(contentChanged: true)
        }
        boundsObservation = scroll.observe(\.frame, options: [.new]) { [weak self] _, _ in
            self?.handleLayoutMetrics(contentChanged: false)
        }
        lastContentHeight = scroll.contentSize.height
        lastViewportHeight = scroll.bounds.height
        lastKnownDistance = currentDistance()
        handleScrollChanged()
        handleLayoutMetrics(contentChanged: true)
    }

    private func teardownScrollObservers() {
        offsetObservation?.invalidate()
        offsetObservation = nil
        sizeObservation?.invalidate()
        sizeObservation = nil
        boundsObservation?.invalidate()
        boundsObservation = nil
        if panObserverInstalled {
            observedScrollView?.panGestureRecognizer.removeTarget(self, action: #selector(handlePan(_:)))
        }
        panObserverInstalled = false
        observedScrollView?.removeGestureRecognizer(pressObserver)
        stopInteractionWatch()
        observedScrollView = nil
    }

    // MARK: Row registry / last-turn visibility

    func registerRow(_ view: TimelineRowMarkerView, id: String) {
        if let existing = rowViews[id]?.view, existing === view { return }
        rowViews[id] = WeakRowView(view: view)
        scheduleRefresh()
    }

    func unregisterRow(_ view: TimelineRowMarkerView, id: String) {
        guard rowViews[id]?.view === view else { return }
        rowViews.removeValue(forKey: id)
        scheduleRefresh()
    }

    func setEntryIds(firstOfLastTurn: String?, last: String?) {
        if lastTurnStartId != firstOfLastTurn || lastEntryId != last {
            lastTurnStartId = firstOfLastTurn
            lastEntryId = last
            scheduleRefresh()
        }
    }

    private func scheduleRefresh() {
        guard !refreshScheduled else { return }
        refreshScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.refreshScheduled = false
            self.refreshDerivedState()
            if self.anchorTracking { self.captureVisibleAnchor() }
            if self.pendingAnchor != nil { self.scheduleAnchorCheck() }
        }
    }

    private func refreshDerivedState() {
        guard let scroll = scroller.scrollView else { return }
        let viewport = ChatFollowPolicy.visibleViewportHeight(
            boundsHeight: scroll.bounds.height,
            topInset: overlays.top,
            bottomInset: overlays.bottom
        )
        let scrollTop = max(0, scroll.contentOffset.y)
        let zone = needsOlderHistoryBuffer(contentMinY: -scrollTop, viewportHeight: viewport)
        if zone != inPrefetchZone { inPrefetchZone = zone }
        let distance = currentDistance()
        let far = ChatFollowPolicy.shouldShowBack(distance: distance, viewportHeight: viewport)
        if far != farFromBottom { farFromBottom = far }
        let nextShow = ChatFollowPolicy.nextShowBack(
            following: policy.following,
            atBottom: distance <= ChatFollowPolicy.atBottomThreshold,
            farFromBottom: far,
            currentlyShown: showBackToBottom
        )
        if nextShow != showBackToBottom { showBackToBottom = nextShow }
    }

    private var overlays = EdgeInsets()

    func updateOverlays(_ insets: EdgeInsets) {
        let changed = abs(overlays.top - insets.top) > 0.5 || abs(overlays.bottom - insets.bottom) > 0.5
        overlays = insets
        scheduleRefresh()
        if changed, policy.following, !scroller.userScrolling {
            requestAlignment(.autoFollow)
        }
    }

    // MARK: Scroll observation

    private func currentDistance() -> CGFloat {
        guard let delta = scroller.bottomDelta() else { return 0 }
        return max(0, delta)
    }

    private func publishFollowing() {
        if following != policy.following { following = policy.following }
    }

    private func handleScrollChanged() {
        guard scroller.scrollView != nil else { return }
        let scrolling = scroller.userScrolling
        if scrolling, !policy.userScrolling {
            policy.userGestureBegan(distance: lastKnownDistance)
            cancelAlignmentWork()
            cancelAnchorCompensation()
            startInteractionWatch()
        }
        if scrolling, interactionLink == nil {
            startInteractionWatch()
        }
        let distance = currentDistance()
        lastKnownDistance = distance
        policy.noteScroll(distance: distance, userScrolling: scrolling)
        publishFollowing()
        if anchorTracking { captureVisibleAnchor() }
        refreshDerivedState()
        if !scrolling, policy.userScrolling {
            finishUserScroll()
        }
    }

    private func handleLayoutMetrics(contentChanged: Bool) {
        guard let scroll = scroller.scrollView else { return }
        let height = scroll.contentSize.height
        let viewport = scroll.bounds.height
        let grew = contentChanged && height > lastContentHeight + 0.5
        let viewportChanged = abs(viewport - lastViewportHeight) > 0.5
        lastContentHeight = height
        lastViewportHeight = viewport
        let distance = currentDistance()
        lastKnownDistance = distance
        if scroller.userScrolling {
            if !policy.userScrolling {
                policy.userGestureBegan(distance: distance)
                cancelAlignmentWork()
                cancelAnchorCompensation()
                startInteractionWatch()
            }
            policy.noteScroll(distance: distance, userScrolling: true)
            if anchorTracking { captureVisibleAnchor() }
        } else {
            policy.noteScroll(distance: distance, userScrolling: false)
        }
        publishFollowing()
        refreshDerivedState()
        if (grew || viewportChanged), !scroller.userScrolling, policy.following {
            requestAlignment(.autoFollow)
        }
        if pendingAnchor != nil { scheduleAnchorCheck() }
    }

    @objc private func handlePan(_ recognizer: UIPanGestureRecognizer) {
        switch recognizer.state {
        case .began:
            let distance = currentDistance()
            lastKnownDistance = distance
            policy.userGestureBegan(distance: distance)
            cancelAlignmentWork()
            cancelAnchorCompensation()
            publishFollowing()
            startInteractionWatch()
        case .ended, .cancelled, .failed:
            if !scroller.userScrolling {
                if policy.userScrolling { finishUserScroll() }
            } else {
                startInteractionWatch()
            }
        default:
            break
        }
    }

    private func finishUserScroll() {
        stopInteractionWatch()
        let distance = currentDistance()
        lastKnownDistance = distance
        policy.endUserScroll(distance: distance)
        publishFollowing()
        if anchorTracking { captureVisibleAnchor() }
        refreshDerivedState()
        if pendingAnchor != nil { scheduleAnchorCheck() }
    }

    private func startInteractionWatch() {
        guard interactionLink == nil else { return }
        let link = CADisplayLink(target: self, selector: #selector(interactionTick(_:)))
        link.add(to: .main, forMode: .common)
        interactionLink = link
    }

    private func stopInteractionWatch() {
        interactionLink?.invalidate()
        interactionLink = nil
    }

    @objc private func interactionTick(_ link: CADisplayLink) {
        guard let scroll = scroller.scrollView else {
            stopInteractionWatch()
            return
        }
        if scroll.isTracking || scroll.isDragging || scroll.isDecelerating {
            refreshDerivedState()
            if anchorTracking { captureVisibleAnchor() }
            return
        }
        if policy.userScrolling {
            finishUserScroll()
        } else {
            stopInteractionWatch()
        }
        if pendingAnchor != nil { scheduleAnchorCheck() }
    }

    // MARK: Follow scheduling

    func start(generation: Int64) {
        hasStarted = true
        self.generation = generation
        policy.reset(generation: generation)
        cancelAlignmentWork()
        policy.cancelPending()
        initialAttempts = 0
        pendingAnchor = nil
        visibleAnchor = nil
        anchorGeneration = generation
        anchorTracking = false
        publishFollowing()
        scheduleRefresh()
    }

    func updateGeneration(_ generation: Int64) {
        guard !hasStarted || self.generation != generation else { return }
        start(generation: generation)
    }

    func pause() {
        cancelAlignmentWork()
        policy.cancelPending()
        pendingAnchor = nil
        anchorTracking = false
        stopInteractionWatch()
    }

    func requestInitialAlignment() {
        initialAttempts = 0
        requestAlignment(.initial)
    }

    func requestAutoFollow() {
        requestAlignment(.autoFollow)
    }

    func requestExplicitBackToBottom() {
        cancelAnchorCompensation()
        initialAttempts = 0
        requestAlignment(.explicit)
        publishFollowing()
        refreshDerivedState()
    }

    func handleLocalSend() {
        policy.followForLocalSend()
        publishFollowing()
        requestAlignment(.autoFollow)
    }

    private func requestAlignment(_ kind: TimelineAlignmentKind) {
        guard let request = policy.request(kind, generation: generation,
                                           scrollViewScrolling: scroller.userScrolling) else { return }
        schedule(request)
    }

    private func schedule(_ request: TimelineAlignmentRequest) {
        workItem?.cancel()
        let item = DispatchWorkItem { [weak self] in self?.execute(request) }
        workItem = item
        DispatchQueue.main.async(execute: item)
    }

    private func cancelAlignmentWork() {
        workItem?.cancel()
        workItem = nil
    }

    private func execute(_ request: TimelineAlignmentRequest) {
        workItem = nil
        guard policy.take(request, scrollViewScrolling: scroller.userScrolling) else { return }
        let animated = request.kind == .explicit
        if request.kind == .explicit { scroller.stop() }
        alignmentHandler?(request, animated)
        if request.kind == .initial, policy.epoch == request.epoch {
            scheduleInitialRetryCheck(request)
        }
    }

    private func scheduleInitialRetryCheck(_ request: TimelineAlignmentRequest) {
        let delay: TimeInterval
        switch initialAttempts {
        case 0: delay = 0.08
        case 1: delay = 0.24
        case 2: delay = 0.5
        case 3: delay = 1.0
        default: return
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
            guard let self else { return }
            guard self.policy.generation == request.generation,
                  self.policy.epoch == request.epoch,
                  self.policy.following,
                  !self.policy.userScrolling,
                  !self.scroller.userScrolling else { return }
            guard self.scroller.scrollView != nil else {
                self.initialAttempts += 1
                self.scheduleInitialRetryCheck(request)
                return
            }
            guard let delta = self.scroller.bottomDelta(), abs(delta) > 1 else { return }
            self.initialAttempts += 1
            guard let next = self.policy.request(.initial, generation: request.generation,
                                                 scrollViewScrolling: false) else { return }
            self.schedule(next)
        }
    }

    // MARK: Visible-row anchor and prepend compensation

    func beginPagingAnchorCapture() {
        anchorTracking = true
        captureVisibleAnchor()
    }

    func setLoadingOlder(_ loading: Bool) {
        anchorTracking = loading
        if loading { captureVisibleAnchor() }
    }

    private func captureVisibleAnchor() {
        guard let scroll = scroller.scrollView else { return }
        let viewportTop = scroll.bounds.minY + overlays.top
        let viewportBottom = scroll.bounds.maxY - overlays.bottom
        var rows: [TimelineAnchorPolicy.RowFrame] = []
        rows.reserveCapacity(rowViews.count)
        for (id, box) in rowViews {
            guard let view = box.view, view.window != nil, !view.isHidden else { continue }
            let frame = view.convert(view.bounds, to: scroll)
            guard frame.height > 0.5 else { continue }
            rows.append(TimelineAnchorPolicy.RowFrame(id: id, minY: frame.minY, maxY: frame.maxY))
        }
        if let anchor = TimelineAnchorPolicy.selectVisibleAnchor(rows: rows, viewportTop: viewportTop,
                                                                 viewportBottom: viewportBottom) {
            visibleAnchor = anchor
            anchorGeneration = generation
        }
    }

    func armAnchorCompensation(oldFirstId: String?, newIndexById: [String: Int],
                               previousCount: Int, newCount: Int, generation: Int64) {
        guard generation == self.generation, anchorGeneration == generation,
              let anchor = visibleAnchor,
              TimelineAnchorPolicy.isRealPrepend(oldFirstId: oldFirstId, newIndexById: newIndexById,
                                                  previousCount: previousCount, newCount: newCount,
                                                  sameGeneration: true),
              newIndexById[anchor.id] != nil,
              scroller.scrollView != nil else {
            pendingAnchor = nil
            return
        }
        pendingAnchor = PendingAnchor(anchor: anchor, generation: generation, epoch: policy.epoch,
                                      checksRemaining: 2)
        scheduleAnchorCheck()
    }

    func cancelAnchorCompensation() {
        pendingAnchor = nil
    }

    private func scheduleAnchorCheck() {
        guard pendingAnchor != nil, !anchorCheckScheduled else { return }
        anchorCheckScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.anchorCheckScheduled = false
            self.attemptAnchorCorrection()
        }
    }

    private func attemptAnchorCorrection() {
        guard let pending = pendingAnchor else { return }
        guard pending.generation == generation, pending.epoch == policy.epoch else {
            pendingAnchor = nil
            return
        }
        guard let scroll = scroller.scrollView,
              let view = rowViews[pending.anchor.id]?.view,
              view.window != nil else {
            if (pendingAnchor?.checksRemaining ?? 0) > 1 {
                pendingAnchor?.checksRemaining -= 1
                scheduleAnchorCheck()
            } else {
                pendingAnchor = nil
            }
            return
        }
        if scroller.userScrolling {
            // Do not interrupt drag/deceleration; retry after it ends.
            return
        }
        let frame = view.convert(view.bounds, to: scroll)
        let currentOffset = frame.minY - scroll.bounds.minY - overlays.top
        if let delta = TimelineAnchorPolicy.correctionDelta(currentOffset: currentOffset,
                                                            desiredOffset: pending.anchor.offset) {
            scroll.setContentOffset(CGPoint(x: scroll.contentOffset.x,
                                            y: scroll.contentOffset.y + delta), animated: false)
            pendingAnchor = nil
        } else if (pendingAnchor?.checksRemaining ?? 0) > 1 {
            pendingAnchor?.checksRemaining -= 1
            scheduleAnchorCheck()
        } else {
            pendingAnchor = nil
        }
    }
}

private final class TimelineRowMarkerView: UIView {
    weak var coordinator: TimelineCoordinator?
    var rowId = ""

    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard let coordinator, !rowId.isEmpty else { return }
        if window == nil {
            coordinator.unregisterRow(self, id: rowId)
        } else {
            coordinator.registerRow(self, id: rowId)
        }
    }
}

private struct TimelineRowAnchor: UIViewRepresentable {
    let id: String
    let coordinator: TimelineCoordinator

    func makeUIView(context: Context) -> TimelineRowMarkerView {
        let view = TimelineRowMarkerView()
        view.backgroundColor = .clear
        view.isUserInteractionEnabled = false
        view.isAccessibilityElement = false
        view.rowId = id
        view.coordinator = coordinator
        coordinator.registerRow(view, id: id)
        return view
    }

    func updateUIView(_ uiView: TimelineRowMarkerView, context: Context) {
        if uiView.rowId != id || uiView.coordinator !== coordinator {
            if let old = uiView.coordinator, !uiView.rowId.isEmpty {
                old.unregisterRow(uiView, id: uiView.rowId)
            }
            uiView.rowId = id
            uiView.coordinator = coordinator
            coordinator.registerRow(uiView, id: id)
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: TimelineRowMarkerView,
                      context: Context) -> CGSize? {
        guard let width = proposal.width, let height = proposal.height else { return nil }
        return CGSize(width: width, height: height)
    }

    static func dismantleUIView(_ uiView: TimelineRowMarkerView, coordinator: Void) {
        if let owner = uiView.coordinator, !uiView.rowId.isEmpty {
            owner.unregisterRow(uiView, id: uiView.rowId)
        }
        uiView.coordinator = nil
    }
}

private struct ScrollViewLocator: UIViewRepresentable {
    let coordinator: TimelineCoordinator

    func makeUIView(context: Context) -> UIView {
        let view = UIView(frame: .zero)
        view.isUserInteractionEnabled = false
        view.backgroundColor = .clear
        return view
    }

    func updateUIView(_ uiView: UIView, context: Context) {
        coordinator.bind(from: uiView)
        if coordinator.scroller.scrollView == nil {
            DispatchQueue.main.async { coordinator.bind(from: uiView) }
        }
    }
}

private struct TimelineStructureKey: Equatable {
    let firstId: String?
    let lastId: String?
    let count: Int
    let generation: Int64
    let lastTurnStartId: String?
}

/// Per-snapshot derived timeline data. Computed once in the view body and
/// passed down so rows never rescan entries or recompute turn footers.
private struct TimelineSnapshot {
    let entries: [ChatEntry]
    let indexById: [String: Int]
    let kinds: [TimelineRowKind]
    let turnFooters: [String: TurnFooterTarget]
    let latestAssistantId: String?
    let lastUserIndex: Int?
    let lastTurnStart: Int
    let lastTurnStartId: String?
    let lastEntryId: String?
    let lastToolFingerprint: Int

    init(entries: [ChatEntry]) {
        self.entries = entries
        var indexById: [String: Int] = [:]
        var kinds: [TimelineRowKind] = []
        indexById.reserveCapacity(entries.count)
        kinds.reserveCapacity(entries.count)
        var latestAssistant: String?
        var lastUser: Int?
        var hasAssistant = false
        for (index, entry) in entries.enumerated() {
            indexById[entry.id] = index
            kinds.append(Self.kind(of: entry))
            if entry.assistant != nil {
                latestAssistant = entry.id
                hasAssistant = true
            }
            if entry.isUser { lastUser = index }
        }
        self.indexById = indexById
        self.kinds = kinds
        latestAssistantId = latestAssistant
        lastUserIndex = lastUser
        let start = TurnActions.lastTurnStartIndex(entries)
        lastTurnStart = start
        lastTurnStartId = entries.indices.contains(start) ? entries[start].id : nil
        lastEntryId = entries.last?.id
        turnFooters = hasAssistant ? TurnActions.deriveTurnFooters(entries) : [:]
        lastToolFingerprint = Self.toolFingerprint(entries.last?.assistant?.tools)
    }

    static func kind(of entry: ChatEntry) -> TimelineRowKind {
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

    static func toolFingerprint(_ tools: [ToolUI]?) -> Int {
        guard let tools else { return 0 }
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
}

struct ChatTimelineView: View {
    let state: ChatState
    let codeCollapsed: Bool
    let streamStatus: String
    var onOpenTask: (Int) -> Void
    var onOpenPreview: (String, String, String) -> Void
    var onPreviewFence: (String, String) -> Void
    var onQuote: (String) -> Void = { _ in }
    var onSpeak: (String, String) -> Void = { _, _ in }
    var onRetryHistory: () -> Void
    var onLoadOlder: (Bool) -> Bool
    var loadImage: ((String) async -> Data?)? = nil
    var loadingProcess: Set<Int> = []
    var processErrors: [Int: String] = [:]
    var onRevealProcess: ((AssistantEntry) -> Void)? = nil
    var onRetryProcess: ((AssistantEntry, Int) -> Void)? = nil
    var loadKbPage: ((String, Int) async throws -> KbPage)? = nil
    var topReserve: CGFloat = 0
    var bottomReserve: CGFloat = 0
    var jumpEpoch: Int = 0
    var emptyHint: String? = nil
    @Binding var showBackToBottom: Bool

    @StateObject private var coordinator = TimelineCoordinator()
    @State private var metrics: [String: AssistantMetrics] = [:]
    @State private var usageMetrics: UsageBox? = nil
    @State private var citationRequest: CitationSheetRequest? = nil
    @State private var selection: MessageSelectionRequest?
    @State private var pagination = OlderPaginationGuard()
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale
    @Environment(\.xLocale) private var locale
    private let bottomId = "xgrass-timeline-bottom"

    var body: some View {
        let snapshot = TimelineSnapshot(entries: state.entries)
        let structureKey = TimelineStructureKey(
            firstId: snapshot.entries.first?.id,
            lastId: snapshot.lastEntryId,
            count: snapshot.entries.count,
            generation: state.streamGeneration,
            lastTurnStartId: snapshot.lastTurnStartId
        )
        let citationMissing = citationRequest.map { snapshot.indexById[$0.answerId] == nil } ?? false
        GeometryReader { outer in
            ScrollViewReader { reader in
                timelineStack(snapshot: snapshot, outer: outer, reader: reader)
                    .onChange(of: structureKey) { old, new in
                        if old.generation != new.generation { MarkdownBlocks.clearCache() }
                        handleStructureChange(old: old, new: new, snapshot: snapshot)
                    }
                    .onChange(of: state.loadingHistory) { _, loading in
                        handleLoadingHistoryChange(loading)
                    }
                    .onChange(of: state.loadingOlder) { _, loading in
                        handleLoadingOlderChange(loading)
                    }
                    .onChange(of: state.localSendTick) { _, _ in
                        coordinator.handleLocalSend()
                    }
                    .onChange(of: snapshot.lastToolFingerprint) { _, _ in
                        coordinator.requestAutoFollow()
                    }
                    .onChange(of: coordinator.inPrefetchZone) { _, inside in
                        handlePrefetchZoneChange(inside)
                    }
                    .onChange(of: citationMissing) { _, missing in
                        if missing { citationRequest = nil }
                    }
                    .onChange(of: outer.size.height) { _, _ in
                        coordinator.requestAutoFollow()
                    }
                    .onChange(of: EdgeInsets(top: topReserve, leading: 0, bottom: bottomReserve, trailing: 0), initial: true) { _, insets in
                        coordinator.updateOverlays(insets)
                    }
                    .onChange(of: jumpEpoch) { _, epoch in
                        guard epoch > 0 else { return }
                        coordinator.requestExplicitBackToBottom()
                    }
                    .onChange(of: coordinator.showBackToBottom, initial: true) { _, show in
                        let next = show && !state.entries.isEmpty
                        if showBackToBottom != next { showBackToBottom = next }
                    }
                    .onChange(of: state.entries.isEmpty, initial: true) { _, empty in
                        let next = coordinator.showBackToBottom && !empty
                        if showBackToBottom != next { showBackToBottom = next }
                    }
                    .onAppear {
                        configureOnAppear(reader: reader, snapshot: snapshot)
                    }
                    .onDisappear {
                        coordinator.pause()
                    }
                    .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardDidShowNotification)) { _ in
                        coordinator.requestAutoFollow()
                    }
                    .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardDidHideNotification)) { _ in
                        coordinator.requestAutoFollow()
                    }
                    .sheet(item: $usageMetrics) { box in
                        UsageSheet(metrics: box.metrics, durationMs: box.durationMs)
                    }
                    .sheet(item: $citationRequest) { request in
                        CitationBottomSheet(request: request, loadKbPage: loadKbPage)
                    }
            }
        }
    }

    private func configureOnAppear(reader: ScrollViewProxy, snapshot: TimelineSnapshot) {
        let coordinator = self.coordinator
        let bottomId = self.bottomId
        coordinator.alignmentHandler = { [weak coordinator] request, _ in
            guard let coordinator else { return }
            let scroller = coordinator.scroller
            // SwiftUI `scrollTo(..., .bottom)` pins the last row to the visible
            // fold, which is behind the composer overlay. All pins must use the
            // UIKit max offset so padding below the last row is consumed.
            func pin() {
                if scroller.scrollView != nil {
                    _ = scroller.toBottom(animated: false)
                    return
                }
                reader.scrollTo(bottomId, anchor: .bottom)
            }
            if request.kind == .explicit { scroller.stop() }
            if request.kind != .initial, request.kind != .explicit {
                guard let delta = scroller.bottomDelta(), abs(delta) > 1 else { return }
            }
            pin()
            DispatchQueue.main.async { pin() }
            if request.kind == .explicit || request.kind == .initial {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) { pin() }
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.24) { pin() }
            }
        }
        coordinator.start(generation: state.streamGeneration)
        coordinator.setEntryIds(firstOfLastTurn: snapshot.lastTurnStartId, last: snapshot.lastEntryId)
        coordinator.setLoadingOlder(state.loadingOlder)
        pagination.reset()
        if state.loadingOlder, let cursor = state.beforeSeq {
            pagination.noteInFlight(cursor: cursor)
        }
        pagination.updateZone(coordinator.inPrefetchZone)
        coordinator.requestInitialAlignment()
        maybeLoadOlder()
    }

    private func handleLoadingHistoryChange(_ loading: Bool) {
        guard !loading else { return }
        coordinator.requestAutoFollow()
        maybeLoadOlder()
    }

    private func handlePrefetchZoneChange(_ inside: Bool) {
        updatePaginationZone(inside)
        if inside { maybeLoadOlder() }
    }

    private func timelineStack(snapshot: TimelineSnapshot, outer: GeometryProxy,
                              reader: ScrollViewProxy) -> some View {
        let reserve = bottomReserve + UiMetrics.transcriptBottomGap
        return ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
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
                            .frame(
                                minHeight: UiMetrics.overlaySafeMinHeight(
                                    outerHeight: outer.size.height,
                                    topReserve: topReserve,
                                    bottomReserve: bottomReserve
                                ),
                                alignment: .center
                            )
                    } else if state.entries.isEmpty && !state.loadingHistory {
                        emptyState
                            .frame(
                                minHeight: UiMetrics.overlaySafeMinHeight(
                                    outerHeight: outer.size.height,
                                    topReserve: topReserve,
                                    bottomReserve: bottomReserve
                                ),
                                alignment: .center
                            )
                    }
                    ForEach(snapshot.entries, id: \.id) { entry in
                        let index = snapshot.indexById[entry.id] ?? 0
                        entryRow(entry, index: index, width: outer.size.width, snapshot: snapshot)
                            .id(entry.id)
                            .background(TimelineRowAnchor(id: entry.id, coordinator: coordinator))
                    }
                    Color.clear.frame(height: 1).id(bottomId)
                }
                .padding(.top, topReserve + UiMetrics.transcriptTopGap)
                .padding(.bottom, reserve)
                .contentShape(Rectangle())
                .simultaneousGesture(TapGesture().onEnded {
                    selection = nil
                    dismissKeyboard()
                })
                .background(ScrollViewLocator(coordinator: coordinator).frame(width: 0, height: 0))
            }
            .coordinateSpace(name: "timeline")
            .scrollDismissesKeyboard(.never)
            .frame(width: outer.size.width, height: outer.size.height)
        .preference(key: MessageSelectionActive.self, value: selection != nil)
        .preference(key: ShowBackToBottomKey.self, value: coordinator.showBackToBottom && !state.entries.isEmpty)
        .overlayPreferenceValue(Text.LayoutKey.self) { layouts in
            if let selection {
                GeometryReader { proxy in
                    let viewport = CGRect(x: 0, y: topReserve, width: proxy.size.width,
                                          height: max(0, proxy.size.height - topReserve - bottomReserve))
                    let origin = proxy.frame(in: .global).origin
                    MessageSelectionOverlay(request: selection, origin: origin,
                                            layout: MessageSelectionLayout(layouts, in: proxy),
                                            viewport: viewport, dismiss: { self.selection = nil })
                        .id(selection.id)
                }
            }
        }
        .clipped()
    }

    private func handleStructureChange(old: TimelineStructureKey, new: TimelineStructureKey,
                                       snapshot: TimelineSnapshot) {
        if old.generation != new.generation {
            coordinator.updateGeneration(new.generation)
            pagination.reset()
            coordinator.setEntryIds(firstOfLastTurn: new.lastTurnStartId, last: new.lastId)
            coordinator.requestInitialAlignment()
            return
        }
        coordinator.setEntryIds(firstOfLastTurn: new.lastTurnStartId, last: new.lastId)
        if new.count == 0, old.count > 0 {
            coordinator.cancelAnchorCompensation()
            return
        }
        if old.count == 0, new.count > 0 {
            coordinator.requestInitialAlignment()
            maybeLoadOlder()
            return
        }
        if !coordinator.following, old.firstId != nil, old.firstId != new.firstId,
           let oldFirst = old.firstId, snapshot.indexById[oldFirst] != nil, new.count > old.count {
            coordinator.armAnchorCompensation(oldFirstId: oldFirst, newIndexById: snapshot.indexById,
                                              previousCount: old.count, newCount: new.count,
                                              generation: new.generation)
        } else if old.firstId != new.firstId || new.count < old.count || coordinator.following {
            coordinator.cancelAnchorCompensation()
        }
        if old.lastId != new.lastId {
            coordinator.requestAutoFollow()
        }
        maybeLoadOlder()
    }

    private func handleLoadingOlderChange(_ loading: Bool) {
        coordinator.setLoadingOlder(loading)
        var next = pagination
        if loading {
            if let cursor = state.beforeSeq { next.noteInFlight(cursor: cursor) }
        } else {
            next.finishAttempt(currentCursor: state.beforeSeq)
        }
        pagination = next
        if !loading, coordinator.inPrefetchZone {
            maybeLoadOlder()
        }
    }

    private func updatePaginationZone(_ inside: Bool) {
        var next = pagination
        next.updateZone(inside)
        pagination = next
    }

    private func maybeLoadOlder() {
        guard state.hasMore, !state.loadingOlder, !state.loadingHistory,
              let cursor = state.beforeSeq else { return }
        guard coordinator.inPrefetchZone else { return }
        var next = pagination
        let decision = next.beginAttempt(cursor: cursor)
        guard decision.allowed else {
            pagination = next
            return
        }
        coordinator.beginPagingAnchorCapture()
        if !onLoadOlder(decision.retryAfterFailure) {
            next.cancelAttempt()
        }
        pagination = next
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

    @ViewBuilder
    private var emptyState: some View {
        if let emptyHint {
            VStack(spacing: UiSpace.lg) {
                Image(systemName: "text.bubble")
                    .font(.system(size: 28))
                    .foregroundStyle(c.tertiary)
                    .accessibilityHidden(true)
                Text(emptyHint)
                    .font(.system(size: 15 * scale))
                    .foregroundStyle(c.secondary)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, UiSpace.xxxl)
            }
            .frame(maxWidth: .infinity)
            .accessibilityIdentifier("task-draft-hint")
        } else {
            defaultEmptyState
        }
    }

    private var defaultEmptyState: some View {
        let en = locale == "en"
        return VStack(spacing: 8) {
            BrandMark(size: 40)
            Text(en ? "Start a conversation" : "开始一段对话")
                .font(.system(size: 16 * scale, weight: .semibold))
                .foregroundStyle(c.text)
            Text(en
                 ? "For example: Explore the workspace / Summarize this week's progress / Check whether project tests pass"
                 : "例如：看看工作区里有什么 / 帮我整理本周进展 / 检查项目测试是否通过")
                .font(.system(size: 12 * scale))
                .foregroundStyle(c.tertiary)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 24)
        }
        .frame(maxWidth: .infinity)
    }

    @ViewBuilder
    private func entryRow(_ entry: ChatEntry, index: Int, width: CGFloat,
                          snapshot: TimelineSnapshot) -> some View {
        let previous: TimelineRowKind? = index > 0 ? snapshot.kinds[index - 1] : nil
        let current = snapshot.kinds[index]
        let gap = timelineGapBefore(previous: previous, current: current)
        Group {
            switch entry {
            case .user(let user):
                userRow(user, width: width)
            case .assistant(let assistant):
                AssistantRow(assistant: settledAssistant(assistant, index: index, snapshot: snapshot),
                             footer: snapshot.turnFooters[assistant.id],
                             isLatest: assistant.id == snapshot.latestAssistantId,
                             codeCollapsed: codeCollapsed,
                             onOpenTask: onOpenTask,
                             onOpenPreview: onOpenPreview,
                             onPreviewFence: onPreviewFence,
                             onQuote: onQuote,
                             onSpeak: onSpeak,
                             onUsage: { usageMetrics = UsageBox(metrics: $0, durationMs: $1) },
                             loadingProcess: loadingProcess,
                             processErrors: processErrors,
                             onRevealProcess: { onRevealProcess?(assistant) },
                             onRetryProcess: { seq in onRetryProcess?(assistant, seq) },
                             onOpenCitation: { request in citationRequest = request },
                             selectingText: selection?.messageID == assistant.id,
                             onSelectText: {
                                 selection = MessageSelectionRequest(messageID: assistant.id, point: coordinator.pressPoint)
                             })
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
        .frame(maxWidth: UiMetrics.columnMaxWidth, alignment: .center)
        .frame(maxWidth: .infinity)
    }

    private func settledAssistant(_ assistant: AssistantEntry, index: Int,
                                  snapshot: TimelineSnapshot) -> AssistantEntry {
        var display = assistant
        if let lastUser = snapshot.lastUserIndex, index < lastUser {
            display.live = false
            display.finalized = true
            display.thinkingRunning = false
        }
        return display
    }

    private func userRow(_ user: UserEntry, width: CGFloat) -> some View {
        let column = UiMetrics.readingContentWidth(viewportWidth: width)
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
                                .font(.system(size: 10 * scale, weight: .semibold)).foregroundStyle(c.userBubbleForeground)
                        }
                        Text.message(AttributedString(user.text), selecting: selection?.messageID == user.id)
                            .font(.system(size: UiMetrics.chatTextSize * scale, weight: .regular))
                            .tracking(0)
                            .lineSpacing(UiMetrics.chatLineSpacing(for: UiMetrics.chatTextSize * scale))
                            .foregroundStyle(c.userBubbleForeground)
                            .fixedSize(horizontal: false, vertical: true)
                            .contextMenu {
                                messageTextActions(copyText: user.text, quoteText: user.text,
                                                   locale: locale, onQuote: onQuote) {
                                    selection = MessageSelectionRequest(messageID: user.id, point: coordinator.pressPoint, user: true)
                                }
                            }
                    }
                    .padding(.horizontal, 12).padding(.vertical, 8)
                    .background(c.userBubble)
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

private struct ReplyCopyButton: View {
    let text: String
    var locale: String = "zh"
    @State private var copied = false
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale

    var body: some View {
        let en = locale == "en"
        let label = copied ? (en ? "Copied" : "已复制") : (en ? "Copy" : "复制")
        Button {
            UIPasteboard.general.string = text
            copied = true
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.4) { copied = false }
        } label: {
            Image(systemName: copied ? "checkmark" : "doc.on.doc")
                .font(.system(size: 13 * scale, weight: .medium))
                .foregroundStyle(c.tertiary)
                .frame(width: 28, height: 44, alignment: .center)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }
}

@ViewBuilder
private func messageTextActions(copyText: String, quoteText: String, locale: String,
                                onQuote: @escaping (String) -> Void,
                                onSpeak: ((String, String) -> Void)? = nil,
                                onSelect: @escaping () -> Void) -> some View {
    let en = locale == "en"
    Button(action: onSelect) {
        Label(en ? "Select text" : "选择", systemImage: "character.cursor.ibeam")
    }
    Button {
        UIPasteboard.general.string = copyText
    } label: {
        Label(en ? "Copy" : "复制", systemImage: "doc.on.doc")
    }
    if let onSpeak, !copyText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
        Button { onSpeak(copyText, copyText) } label: {
            Label(en ? "Speak" : "朗读", systemImage: "speaker.wave.2")
        }
    }
    Button { onQuote(quoteText) } label: {
        Label(en ? "Quote" : "引用", systemImage: "quote.opening")
    }
}

private struct ReplySpeakButton: View {
    let text: String
    var speakKey: String = ""
    var locale: String = "zh"
    var onSpeak: (String, String) -> Void
    @ObservedObject private var player = TtsPlayer.shared
    @Environment(\.xColors) private var c
    @Environment(\.xChatFontScale) private var scale

    private var key: String { TtsSpeak.key(entryId: speakKey, text: text) }
    private var speaking: Bool { player.activeKey == key }

    var body: some View {
        let en = locale == "en"
        let label = speaking
            ? (player.busy ? (en ? "Speaking" : "正在朗读") : (en ? "Stop speaking" : "停止朗读"))
            : (en ? "Speak" : "朗读")
        Button {
            if speaking {
                TtsPlayer.shared.stop()
            } else {
                onSpeak(text, speakKey)
            }
        } label: {
            Image(systemName: speaking ? "stop.fill" : "speaker.wave.2")
                .font(.system(size: 13 * scale, weight: .medium))
                .foregroundStyle(speaking ? c.red : c.tertiary)
                .frame(width: 28, height: 44, alignment: .center)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .accessibilityAddTraits(speaking ? .isSelected : [])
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
    var onSpeak: (String, String) -> Void = { _, _ in }
    var onUsage: (AssistantMetrics, Int64) -> Void
    var showWorkerSummary: Bool = true
    var loadingProcess: Set<Int> = []
    var processErrors: [Int: String] = [:]
    var onRevealProcess: (() -> Void)? = nil
    var onRetryProcess: ((Int) -> Void)? = nil
    var onOpenCitation: (CitationSheetRequest) -> Void = { _ in }

    var selectingText: Bool
    var onSelectText: () -> Void

    @State private var processToggled: Bool? = nil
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
                let payload = TurnActions.copyText(of: assistant)
                AssistantMarkdownBubble(text: visibleText, defaultCollapseCode: codeCollapsed,
                                        cacheable: !assistant.live,
                                        onPreviewFence: onPreviewFence, tasks: mentions, onOpenTask: onOpenTask,
                                        citationScope: mainCitationScope,
                                        onOpenCitation: { number in
                                            onOpenCitation(.single(answerId: assistant.id, number: number,
                                                                   scope: mainCitationScope))
                                        })
                    .environment(\.selectingMessage, selectingText)
                    .contextMenu {
                        messageTextActions(copyText: payload.isEmpty ? assistant.text : payload,
                                           quoteText: assistant.text, locale: locale, onQuote: onQuote,
                                           onSpeak: { text, _ in onSpeak(text, assistant.id) },
                                           onSelect: onSelectText)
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
                HStack(spacing: 8) {
                    if !footer.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        ReplyCopyButton(text: footer.text, locale: locale)
                        ReplySpeakButton(text: footer.text, speakKey: footer.entryId, locale: locale, onSpeak: onSpeak)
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
        .frame(maxWidth: .infinity, alignment: .leading)
    }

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
                                             compact: true,
                                             cacheable: !assistant.live && !assistant.thinkingRunning,
                                             onPreviewFence: onPreviewFence)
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
            title: (card.task.isEmpty ? card.title : card.task).isEmpty
                ? "#\(card.taskId)" : "#\(card.taskId) \(card.task.isEmpty ? card.title : card.task)",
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
    case "draft": return c.secondary
    default: return c.blue
    }
}

func taskIconBackground(_ status: String, _ c: XColors) -> Color {
    switch status {
    case "failed", "interrupted": return c.red.opacity(c.dark ? 0.16 : 0.10)
    case "completed": return c.green.opacity(c.dark ? 0.16 : 0.10)
    case "draft": return c.bgSoft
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
    case "draft": return en ? "Not started" : "未开始"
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
    case "draft": return c.secondary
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
        HStack(spacing: 7) {
            RunningGlyph(reduceMotion: reduceMotion, color: c.blue)
            TimelineView(.periodic(from: .now, by: 1)) { context in
                let now = Int64(context.date.timeIntervalSince1970 * 1000)
                let label = ProcessPresentation.runningStatusLabel(assistant, now: now, locale: locale)
                RunningShimmerText(
                    text: label,
                    color: c.blue,
                    highlight: c.dark ? c.blueStrong : c.blue,
                    fontSize: 12.5 * scale,
                    reduceMotion: reduceMotion
                )
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(label)
                .accessibilityAddTraits(.updatesFrequently)
            }
        }
        .frame(maxWidth: .infinity, minHeight: 28, alignment: .leading)
        .padding(.top, 8)
    }
}

private struct RunningGlyph: View {
    let reduceMotion: Bool
    let color: Color

    var body: some View {
        Group {
            if reduceMotion {
                ring(angle: -90)
            } else {
                TimelineView(.animation(minimumInterval: 1.0 / 60.0, paused: false)) { context in
                    let period = 0.76
                    let turns = context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: period) / period
                    ring(angle: -90 + turns * 360)
                }
            }
        }
        .accessibilityHidden(true)
    }

    private func ring(angle: Double) -> some View {
        Circle()
            .trim(from: 0, to: 0.25)
            .stroke(color, style: StrokeStyle(lineWidth: 1.4, lineCap: .round))
            .background(
                Circle().stroke(color.opacity(0.26), lineWidth: 1.4)
            )
            .frame(width: 13, height: 13)
            .rotationEffect(.degrees(angle))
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

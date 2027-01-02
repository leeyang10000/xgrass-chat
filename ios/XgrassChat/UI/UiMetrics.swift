import SwiftUI
import UIKit

enum UiSpace {
    static let xxs: CGFloat = 2
    static let xs: CGFloat = 4
    static let sm: CGFloat = 6
    static let md: CGFloat = 8
    static let lg: CGFloat = 12
    static let xl: CGFloat = 16
    static let xxl: CGFloat = 20
    static let xxxl: CGFloat = 24
    static let huge: CGFloat = 32
    static let gutter: CGFloat = 16
    static let floatInset: CGFloat = 12
    static let betweenTurns: CGFloat = 32
    static let inTurn: CGFloat = 8
    static let cardPadding: CGFloat = 14
}

enum UiRadius {
    static let xs: CGFloat = 4
    static let sm: CGFloat = 6
    static let md: CGFloat = 8
    static let lg: CGFloat = 10
    static let xl: CGFloat = 14
    /// Setting groups (12).
    static let group: CGFloat = 12
    /// User bubbles and approval cards (12).
    static let bubble: CGFloat = 12
    static let composer = UiMetrics.composerRadius
}

enum UiMetrics {
    static let headerHeight: CGFloat = 72
    static let touchTarget: CGFloat = 44
    static let touchHeight: CGFloat = 48
    static let readingMaxWidth: CGFloat = 780
    static let readingGutter: CGFloat = 14
    static let columnMaxWidth = readingMaxWidth + 2 * readingGutter
    static let transcriptTopGap: CGFloat = 18
    static let transcriptBottomGap: CGFloat = 16
    static let veilOpacity = 0.90
    static let headerVeilStop: CGFloat = 0.78
    static let headerVeilPad: CGFloat = 16
    static let footerVeilHeight: CGFloat = 80
    static let drawerWidth: CGFloat = 320
    static let drawerMinResidual: CGFloat = 56
    /// Chat stays full size while the drawer is open; only translation + radius.
    static let drawerCardScale: CGFloat = 1
    static let drawerCardRadius: CGFloat = 16
    static let userBubbleMaxFraction: CGFloat = 0.70
    static let userBubbleRadius: CGFloat = 8
    static let userImageThumb: CGFloat = 132
    static let composerImageThumb: CGFloat = 64
    static let processLead: CGFloat = 24
    static let processGap: CGFloat = 8
    static let processIndent: CGFloat = 32
    static let processMinHeight: CGFloat = 32
    static let composerMaxWidth = columnMaxWidth
    static let composerInset = readingGutter
    static let composerRadius: CGFloat = 12
    static let composerMultilineRadius = composerRadius
    static let composerActionSize: CGFloat = 34
    static let composerFieldMinHeight: CGFloat = 48
    static let composerVerticalInset: CGFloat = 12
    static let composerExpandAfterLines = 2
    /// Doubao-like chat body: 16pt / 1.5 line, PingFang SC via `.system`.
    static let chatTextSize: CGFloat = 16
    static let chatLineRatio: CGFloat = 1.5

    static func chatLineSpacing(for size: CGFloat) -> CGFloat {
        max(0, size * chatLineRatio - UIFont.systemFont(ofSize: size).lineHeight)
    }
    static let composerMaxLinesMin = 2
    static let composerMaxLinesMax = 6
    static let composerShadow: CGFloat = 3
    static let composerShadowAlphaLight: CGFloat = 0.08
    static let composerShadowAlphaDark: CGFloat = 0.22
    static let composerPadBottom: CGFloat = 8
    /// `color-mix(composer-bg 72%, transparent)` on the Tauri overlay composer.
    static let composerFillOpacity: CGFloat = 0.72
    static let footerVeilOpacity: CGFloat = 0.48
    /// `--chat-canvas-mix` / `--chat-composer-mix`.
    static let chatCanvasMixLight: CGFloat = 0
    static let chatCanvasMixDark: CGFloat = 0.05
    static let composerMixLight: CGFloat = 0
    static let composerMixDark: CGFloat = 0.08
    /// `color-mix(green 32%, composer-border)` while the field is focused.
    static let composerFocusGreenMix: CGFloat = 0.32
    static let composerFocusRingAlpha: CGFloat = 0.14
    static let composerFocusGlowAlpha: CGFloat = 0.18
    static let composerFocusGlowRadius: CGFloat = 10

    static func overlaySafeMinHeight(
        outerHeight: CGFloat,
        topReserve: CGFloat,
        bottomReserve: CGFloat,
        floor: CGFloat = 180
    ) -> CGFloat {
        max(floor, outerHeight - topReserve - bottomReserve - transcriptTopGap - transcriptBottomGap)
    }

    static func composerShadowAlpha(dark: Bool) -> CGFloat {
        dark ? composerShadowAlphaDark : composerShadowAlphaLight
    }

    static func composerBorderAlpha(dark: Bool) -> CGFloat {
        dark ? 0.15 : 0.14
    }

    static func chatCanvasMix(dark: Bool) -> CGFloat {
        dark ? chatCanvasMixDark : chatCanvasMixLight
    }

    static func composerMix(dark: Bool) -> CGFloat {
        dark ? composerMixDark : composerMixLight
    }
    static let settingsInset: CGFloat = 16
    static let settingsGroupGap: CGFloat = 24
    static let settingsRowMinHeight: CGFloat = 52
    static let settingsRowTwoLine: CGFloat = 64
    static let settingsIcon: CGFloat = 32

    static func readingContentWidth(viewportWidth: CGFloat) -> CGFloat {
        guard viewportWidth > 0 else { return 0 }
        return min(readingMaxWidth, max(0, viewportWidth - readingGutter * 2))
    }

    static func drawerWidth(windowWidth: CGFloat, leftInset: CGFloat = 0) -> CGFloat {
        guard windowWidth > 0 else { return 0 }
        return min(drawerWidth + max(0, leftInset), max(0, windowWidth - drawerMinResidual))
    }

    /// Shift the chat right by the drawer width so the panel slides as a full-size page.
    static func drawerCardOffsetX(drawerWidth: CGFloat, open: Bool) -> CGFloat {
        open ? max(0, drawerWidth) : 0
    }

    static let drawerSettleVelocity: CGFloat = 700

    /// Interactive drawer progress 0...1 from a horizontal drag.
    static func drawerProgress(open: Bool, translation: CGFloat, width: CGFloat) -> CGFloat {
        drawerProgress(base: open ? 1 : 0, translation: translation, width: width)
    }

    /// Drag progress from the currently visible progress, so reversing or
    /// cancelling mid-gesture never jumps back to the open/closed endpoint.
    static func drawerProgress(base: CGFloat, translation: CGFloat, width: CGFloat) -> CGFloat {
        let base = min(1, max(0, base))
        guard width > 0 else { return base }
        return min(1, max(0, base + translation / width))
    }

    /// Fling follows velocity; otherwise snap at the midpoint.
    static func drawerShouldOpen(progress: CGFloat, velocity: CGFloat) -> Bool {
        if abs(velocity) >= drawerSettleVelocity { return velocity > 0 }
        return progress >= 0.5
    }

    /// Chat chrome padding is independent of the drawer so the timeline does not reflow.
    static func drawerChatTopPadding(safeTop: CGFloat) -> CGFloat {
        max(0, safeTop)
    }

    /// Skip the home-indicator pad when the container already shrank for the keyboard.
    static func drawerChatBottomPadding(safeBottom: CGFloat, heightGap: CGFloat) -> CGFloat {
        heightGap > max(0, safeBottom) + 20 ? 0 : max(0, safeBottom)
    }

    static func composerMaxLines(availableHeight: CGFloat, lineHeight: CGFloat) -> Int {
        guard lineHeight > 0, availableHeight > 0 else { return composerMaxLinesMin }
        let lines = Int((availableHeight * 0.4) / lineHeight)
        return min(composerMaxLinesMax, max(composerMaxLinesMin, lines))
    }
}

enum DrawerDragAxis: Equatable {
    case undecided
    case horizontal
    case vertical
}

/// Picks the chat-stage host for the drawer pan.
///
/// The catcher is a `.background` sibling of the timeline, so attaching to it
/// (or the nearest same-size wrapper) never sees chat swipes. Use the
/// outermost same-size ancestor below the window. Preview pages share that
/// root, so the recognizer is disabled while an overlay covers chat.
enum DrawerSwipeHost {
    static func matches(_ bounds: CGSize, stage: CGSize) -> Bool {
        stage.width > 1 && stage.height > 1
            && abs(bounds.width - stage.width) < 2
            && abs(bounds.height - stage.height) < 2
    }

    static func lastMatchingIndex(sizes: [CGSize], stage: CGSize) -> Int? {
        sizes.lastIndex { matches($0, stage: stage) }
    }

    static func preferredHost(from start: UIView, size: CGSize) -> UIView? {
        var match: UIView?
        var current: UIView? = start
        while let view = current {
            if view is UIWindow { break }
            if view !== start, matches(view.bounds.size, stage: size) {
                match = view
            }
            current = view.superview
        }
        return match ?? start.superview
    }
}

/// Full-screen drawer swipe: claim horizontal pans except inside a view that
/// can actually scroll horizontally (overflowing content, not a vertical list).
enum DrawerSwipePolicy {
    static func isHorizontalIntent(translation: CGSize, velocity: CGSize = .zero) -> Bool {
        let translationMag = abs(translation.width) + abs(translation.height)
        let velocityMag = abs(velocity.width) + abs(velocity.height)
        let dx: CGFloat
        let dy: CGFloat
        if velocityMag > translationMag {
            dx = velocity.width
            dy = velocity.height
        } else {
            dx = translation.width
            dy = translation.height
        }
        return abs(dx) >= abs(dy)
    }

    static func scrollViewBlocksDrawerSwipe(
        contentWidth: CGFloat,
        boundsWidth: CGFloat,
        isScrollEnabled: Bool
    ) -> Bool {
        guard isScrollEnabled, boundsWidth > 0 else { return false }
        return contentWidth > boundsWidth + 1
    }

    static func scrollViewBlocksDrawerSwipe(_ scroll: UIScrollView) -> Bool {
        scrollViewBlocksDrawerSwipe(
            contentWidth: scroll.contentSize.width,
            boundsWidth: scroll.bounds.width,
            isScrollEnabled: scroll.isScrollEnabled
        )
    }

    /// Tapping the visible chat card while the drawer is open. A live keyboard
    /// is dismissed first; the next tap closes the drawer.
    static func chatScrimClosesDrawer(keyboardVisible: Bool) -> Bool {
        !keyboardVisible
    }
}

/// Pure drawer drag state machine. Horizontal intent must be confirmed before
/// moving the panel; a vertical gesture never settles the drawer. Progress is
/// always derived from the visible progress at confirmation time.
struct DrawerDragPolicy: Equatable {
    private(set) var axis: DrawerDragAxis = .undecided
    private(set) var isActive = false
    private(set) var dragging = false
    private(set) var baseProgress: CGFloat = 0
    private(set) var progress: CGFloat = 0

    mutating func begin() {
        axis = .undecided
        isActive = true
        dragging = false
        baseProgress = 0
        progress = 0
    }

    mutating func begin(at progress: CGFloat) {
        begin()
        let clamped = min(1, max(0, progress))
        baseProgress = clamped
        self.progress = clamped
    }

    /// Returns true when visible progress changed.
    @discardableResult
    mutating func update(translation: CGSize, width: CGFloat,
                         visibleProgress: CGFloat? = nil) -> Bool {
        guard isActive else { return false }
        if axis == .undecided {
            let dx = abs(translation.width)
            let dy = abs(translation.height)
            if max(dx, dy) < 8 { return false }
            if dx >= dy {
                axis = .horizontal
                dragging = true
                let base = min(1, max(0, visibleProgress ?? progress))
                baseProgress = base
                progress = base
            } else {
                axis = .vertical
                dragging = false
                return false
            }
        }
        guard axis == .horizontal else { return false }
        let next = UiMetrics.drawerProgress(base: baseProgress, translation: translation.width, width: width)
        guard abs(next - progress) > 0.0001 else { return false }
        progress = next
        return true
    }

    /// Returns the settled open state, or nil when the gesture was vertical or
    /// never confirmed a horizontal intent.
    mutating func settle(translation: CGSize, predictedEndTranslation: CGSize,
                         width: CGFloat) -> Bool? {
        guard isActive else { return nil }
        defer { reset() }
        guard axis == .horizontal else { return nil }
        let projected = UiMetrics.drawerProgress(base: baseProgress,
                                                 translation: predictedEndTranslation.width,
                                                 width: width)
        let velocity = predictedEndTranslation.width - translation.width
        return UiMetrics.drawerShouldOpen(progress: projected, velocity: velocity)
    }

    /// Cancellation settles from the current visible progress without fling.
    mutating func cancel() -> Bool? {
        guard isActive else { return nil }
        defer { reset() }
        guard axis == .horizontal else { return nil }
        return UiMetrics.drawerShouldOpen(progress: progress, velocity: 0)
    }

    mutating func reset() {
        axis = .undecided
        isActive = false
        dragging = false
        baseProgress = 0
        progress = 0
    }
}

/// Analytic target spring matching the drawer's prior response/damping.
struct DrawerSpring: Equatable {
    static let response: CGFloat = 0.34
    static let dampingFraction: CGFloat = 0.9

    var value: CGFloat
    var velocity: CGFloat = 0
    var target: CGFloat
    var elapsed: CGFloat = 0

    static func settled(_ value: CGFloat) -> DrawerSpring {
        DrawerSpring(value: value, velocity: 0, target: value)
    }

    var isSettled: Bool {
        abs(value - target) < 0.001 && abs(velocity) < 0.01
    }

    /// Advances one display-frame step. Returns false when settled.
    mutating func step(dt: CGFloat) -> Bool {
        guard dt > 0 else { return !isSettled }
        let total = min(dt, 1.0 / 30.0)
        let h: CGFloat = 1.0 / 240.0
        let k = pow(2 * .pi / Self.response, 2)
        let c = 2 * Self.dampingFraction * sqrt(k)
        var remaining = total
        while remaining > 0 {
            let step = min(h, remaining)
            let accel = -k * (value - target) - c * velocity
            velocity += accel * step
            value += velocity * step
            remaining -= step
        }
        elapsed += total
        if isSettled || elapsed > 2.0 {
            value = target
            velocity = 0
            return false
        }
        return true
    }
}

/// Shared derived task list for the drawer. Counts, filtering and row display
/// are computed from one snapshot and reused until inputs actually change.
struct DrawerTaskDerivation: Equatable {
    let baseTasks: [TaskCard]
    let visibleTasks: [TaskCard]
    let runningCount: Int
    let totalCount: Int

    static func derive(pageTasks: [TaskCard], recentTasks: [TaskCard], pageTotal: Int,
                       query: String, locale: String) -> DrawerTaskDerivation {
        let base = pageTasks.isEmpty ? recentTasks : pageTasks
        let running = base.reduce(0) { count, task in
            DrawerTaskRow.isRunning(task.status) ? count + 1 : count
        }
        let total = max(pageTotal, base.count)
        let needle = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let visible: [TaskCard]
        if needle.isEmpty {
            visible = base
        } else {
            visible = base.filter { task in
                [task.title, task.task, task.subAgentName, task.className, "#\(task.taskId)", task.status,
                 statusLabel(task.status, locale: locale),
                 DrawerTaskRow.statusLabel(task.status, locale: locale)]
                    .joined(separator: "\n").lowercased().contains(needle)
            }
        }
        return DrawerTaskDerivation(baseTasks: base, visibleTasks: visible,
                                    runningCount: running, totalCount: total)
    }
}

/// Drawer task copy and glyphs, matching the desktop task sidebar.
enum DrawerTaskRow {
    enum Mark: Equatable { case idle, running, done, cancelled }

    static func isRunning(_ status: String) -> Bool {
        switch status {
        case "running", "working", "retrying", "waiting_user": return true
        default: return false
        }
    }

    static func mark(_ status: String) -> Mark {
        switch status {
        case "completed": return .done
        case "failed", "interrupted", "aborted": return .cancelled
        default: return isRunning(status) ? .running : .idle
        }
    }

    static func statusLabel(_ status: String, locale: String) -> String {
        let en = locale == "en"
        switch status {
        case "draft": return en ? "Not started" : "未开始"
        case "pending": return en ? "Queued" : "排队中"
        case "running", "working": return en ? "Working" : "运行中"
        case "retrying": return en ? "Retrying…" : "正在重试…"
        case "waiting_user": return en ? "Waiting for you" : "等待用户"
        case "interrupted", "aborted": return en ? "Interrupted" : "已中断"
        case "sleeping": return en ? "Sleeping" : "空闲"
        case "completed": return en ? "Completed" : "已完成"
        case "failed": return en ? "Failed" : "失败"
        default: return status
        }
    }

    /// `#id` plus the short title, else the first line of the instruction.
    static func title(_ task: TaskCard) -> String {
        var label = task.title.trimmingCharacters(in: .whitespacesAndNewlines)
        if label.isEmpty {
            label = task.task.split(whereSeparator: \.isNewline)
                .lazy.map { $0.trimmingCharacters(in: .whitespaces) }
                .first { !$0.isEmpty } ?? ""
        }
        return label.isEmpty ? "#\(task.taskId)" : "#\(task.taskId) \(label)"
    }

    static func meta(_ task: TaskCard, locale: String, timeZone: TimeZone = .current) -> String {
        [task.subAgentName, statusLabel(task.status, locale: locale),
         timestamp(task.createdAt, timeZone: timeZone) ?? ""]
            .filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// `M/d HH:mm`, the desktop sidebar's stamp.
    static func timestamp(_ raw: String?, timeZone: TimeZone = .current) -> String? {
        guard let raw = raw?.trimmingCharacters(in: .whitespaces), !raw.isEmpty else { return nil }
        let date: Date
        if let millis = Double(raw) {
            guard millis > 0 else { return nil }
            date = Date(timeIntervalSince1970: millis / 1000)
        } else {
            // Minute precision is enough; drop fractional seconds of any length.
            let whole = raw.replacingOccurrences(of: #"\.\d+"#, with: "", options: .regularExpression)
            guard let parsed = isoFormatter.date(from: whole) else { return nil }
            date = parsed
        }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = timeZone
        let parts = calendar.dateComponents([.month, .day, .hour, .minute], from: date)
        return String(format: "%d/%d %02d:%02d", parts.month ?? 0, parts.day ?? 0, parts.hour ?? 0, parts.minute ?? 0)
    }

    private static let isoFormatter = ISO8601DateFormatter()

    static func summary(running: Int, total: Int, locale: String) -> String {
        let en = locale == "en"
        if running > 0 { return en ? "\(running) in progress" : "\(running) 进行中" }
        return en ? "\(total) tasks" : "\(total) 项"
    }
}

final class DrawerTaskDerivationCache {
    private struct Key: Equatable {
        let pageTasks: [TaskCard]
        let recentTasks: [TaskCard]
        let pageTotal: Int
        let query: String
        let locale: String
    }

    private var key: Key?
    private var cached = DrawerTaskDerivation.derive(pageTasks: [], recentTasks: [], pageTotal: 0,
                                                     query: "", locale: "zh")
    private(set) var computeCount = 0

    func derivation(pageTasks: [TaskCard], recentTasks: [TaskCard], pageTotal: Int,
                    query: String, locale: String) -> DrawerTaskDerivation {
        let next = Key(pageTasks: pageTasks, recentTasks: recentTasks, pageTotal: pageTotal,
                       query: query, locale: locale)
        if next == key { return cached }
        key = next
        computeCount += 1
        cached = DrawerTaskDerivation.derive(pageTasks: pageTasks, recentTasks: recentTasks,
                                             pageTotal: pageTotal, query: query, locale: locale)
        return cached
    }
}

enum ComposerAction { case stop, voice, send }

/// Desktop seats: idle empty = mic; idle draft = send; running empty =
/// secondary mic + stop; running draft = secondary mic + send (queue/now).
struct ComposerSeats: Equatable {
    var showMic: Bool
    var micPrimary: Bool
    var showSend: Bool
    var sendIsStop: Bool
}

func composerSeats(busy: Bool, canSend: Bool, speechAvailable: Bool, recording: Bool) -> ComposerSeats {
    if recording {
        return ComposerSeats(showMic: true, micPrimary: true, showSend: false, sendIsStop: false)
    }
    return ComposerSeats(
        showMic: speechAvailable && (!canSend || busy),
        micPrimary: !busy && !canSend,
        showSend: canSend || busy,
        sendIsStop: busy && !canSend
    )
}

func composerAction(busy: Bool, canSend: Bool, speechAvailable: Bool, recording: Bool = false) -> ComposerAction {
    let seats = composerSeats(busy: busy, canSend: canSend, speechAvailable: speechAvailable, recording: recording)
    if seats.sendIsStop { return .stop }
    if seats.showSend { return .send }
    return .voice
}

func composerSendEnabled(canSend: Bool, submitting: Bool) -> Bool { canSend && !submitting }

func composerShowsExpand(lineCount: Int, expanded: Bool) -> Bool {
    expanded || lineCount > UiMetrics.composerExpandAfterLines
}

enum ComposerOverlayHeightKey: PreferenceKey {
    static var defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = max(value, nextValue())
    }
}

enum HeaderOverlayHeightKey: PreferenceKey {
    static var defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = max(value, nextValue())
    }
}

enum ShowBackToBottomKey: PreferenceKey {
    static var defaultValue = false
    static func reduce(value: inout Bool, nextValue: () -> Bool) {
        value = value || nextValue()
    }
}

enum HoldSpeakChromeKey: PreferenceKey {
    static var defaultValue = HoldSpeakChrome()
    static func reduce(value: inout HoldSpeakChrome, nextValue: () -> HoldSpeakChrome) {
        let next = nextValue()
        if next.active { value = next }
        else if !value.active { value = next }
    }
}

private struct ChatBottomInsetKey: EnvironmentKey {
    static let defaultValue: CGFloat = 0
}

extension EnvironmentValues {
    var chatBottomInset: CGFloat {
        get { self[ChatBottomInsetKey.self] }
        set { self[ChatBottomInsetKey.self] = newValue }
    }
}

@MainActor
struct ChatSafeArea {
    let insets: EdgeInsets
    let bottom: CGFloat

    init(_ geo: GeometryProxy) {
        let window = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .flatMap(\.windows)
            .first(where: \.isKeyWindow)
        let safe = window?.safeAreaInsets ?? .zero
        let reported = geo.safeAreaInsets
        insets = EdgeInsets(top: max(reported.top, safe.top), leading: max(reported.leading, safe.left),
                            bottom: max(reported.bottom, safe.bottom), trailing: max(reported.trailing, safe.right))
        bottom = UiMetrics.drawerChatBottomPadding(
            safeBottom: safe.bottom,
            heightGap: max(0, (window?.bounds.height ?? geo.size.height) - geo.size.height)
        )
    }
}

/// Backdrop blur without the system material tint, matching CSS `backdrop-filter: blur(6px)`.
private struct ComposerBackdrop: UIViewRepresentable {
    var dark: Bool

    func makeUIView(context: Context) -> UIVisualEffectView {
        let view = UIVisualEffectView(effect: blur)
        view.backgroundColor = .clear
        view.clipsToBounds = true
        return view
    }

    func updateUIView(_ view: UIVisualEffectView, context: Context) {
        view.effect = blur
        Self.stripTint(view)
        DispatchQueue.main.async { Self.stripTint(view) }
    }

    private var blur: UIBlurEffect {
        UIBlurEffect(style: dark ? .systemUltraThinMaterialDark : .systemUltraThinMaterialLight)
    }

    static func stripTint(_ view: UIVisualEffectView) {
        for sub in view.subviews {
            sub.backgroundColor = .clear
            sub.layer.backgroundColor = UIColor.clear.cgColor
            for child in sub.subviews {
                child.backgroundColor = .clear
                child.layer.backgroundColor = UIColor.clear.cgColor
            }
        }
    }
}

/// Tauri overlay composer: blur + 72% `--composer-bg` + 1px text-mix border.
struct ComposerGlassBackground: View {
    let radius: CGFloat
    let focused: Bool
    var reduceMotion: Bool = false
    @Environment(\.xColors) private var c

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        let border = focused ? c.composerFocusBorder : c.composerBorder
        ZStack {
            ComposerBackdrop(dark: c.dark)
            shape.fill(c.composerBg.opacity(UiMetrics.composerFillOpacity))
        }
        .clipShape(shape)
        .overlay { shape.strokeBorder(border, lineWidth: 1) }
        .shadow(
            color: Color.black.opacity(UiMetrics.composerShadowAlpha(dark: c.dark)),
            radius: 1.5,
            y: 1
        )
        .shadow(
            color: (focused && !reduceMotion) ? c.green.opacity(UiMetrics.composerFocusGlowAlpha) : .clear,
            radius: focused ? UiMetrics.composerFocusGlowRadius : 0
        )
        .overlay {
            if focused && !reduceMotion {
                shape.stroke(c.green.opacity(UiMetrics.composerFocusRingAlpha), lineWidth: 2)
            }
        }
    }
}

extension View {
    /// iOS 26+ uses system Liquid Glass; earlier versions keep a CSS-like fallback.
    @ViewBuilder
    func composerGlass(radius: CGFloat, focused: Bool, reduceMotion: Bool) -> some View {
        if #available(iOS 26.0, *) {
            self.glassEffect(
                reduceMotion ? .regular : .regular.interactive(),
                in: RoundedRectangle(cornerRadius: radius, style: .continuous)
            )
        } else {
            self.background { ComposerGlassBackground(radius: radius, focused: focused, reduceMotion: reduceMotion) }
        }
    }

}

struct ChatOverlayVeil: View {
    let edge: VerticalEdge
    @Environment(\.xColors) private var c

    var body: some View {
        let footer = edge == .bottom
        return Rectangle()
            .fill(.ultraThinMaterial)
            .overlay(c.bg.opacity(footer ? UiMetrics.footerVeilOpacity : UiMetrics.veilOpacity))
            .mask {
                LinearGradient(
                    stops: [
                        .init(color: .black, location: UiMetrics.headerVeilStop),
                        .init(color: .clear, location: 1),
                    ],
                    startPoint: footer ? .bottom : .top,
                    endPoint: footer ? .top : .bottom
                )
            }
            .frame(maxHeight: footer ? UiMetrics.footerVeilHeight : .infinity)
            .frame(maxWidth: .infinity)
            .allowsHitTesting(false)
    }
}

struct BackToBottomButton: View {
    var action: () -> Void
    @Environment(\.xColors) private var c
    @Environment(\.xLocale) private var locale

    var body: some View {
        Button(action: action) {
            Image(systemName: "chevron.down")
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(c.secondary)
                .frame(width: 44, height: 44)
                .background(c.surfaceStrong)
                .clipShape(Circle())
                .overlay(Circle().stroke(c.border, lineWidth: 0.5))
                .shadow(color: .black.opacity(UiMetrics.composerShadowAlpha(dark: c.dark)),
                        radius: UiMetrics.composerShadow, y: 1)
        }
        .buttonStyle(.plain)
        .contentShape(Circle())
        .accessibilityLabel(locale == "en" ? "Back to bottom" : "回到底部")
    }
}

func dismissKeyboard() {
    UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
}

/// Window taps dismiss the keyboard unless they landed in a text field.
/// Do not treat first-responder *ancestors* as inputs: SwiftUI hosting views
/// can be first responder while a settings form is focused, which would
/// swallow every outside tap.
enum KeyboardDismissPolicy {
    static func shouldDismiss(from view: UIView?) -> Bool {
        var current = view
        while let node = current {
            if isTextInput(node) { return false }
            current = node.superview
        }
        return true
    }

    static func isTextInput(_ view: UIView) -> Bool {
        view is UITextField || view is UITextView
    }
}

/// Tracks IME visibility from keyboard notifications. `willHide` is ignored so
/// a tap that resigns first-responder still sees the keyboard as present.
enum KeyboardPresence {
    private(set) static var isVisible = false
    private static var installed = false

    static func install() {
        guard !installed else { return }
        installed = true
        let center = NotificationCenter.default
        center.addObserver(forName: UIResponder.keyboardWillShowNotification, object: nil, queue: .main) { _ in
            isVisible = true
        }
        center.addObserver(forName: UIResponder.keyboardDidShowNotification, object: nil, queue: .main) { _ in
            isVisible = true
        }
        center.addObserver(forName: UIResponder.keyboardDidHideNotification, object: nil, queue: .main) { _ in
            isVisible = false
        }
    }
}

/// Window-level tap that resigns the keyboard without eating button or field hits.
struct WindowKeyboardDismissTap: UIViewRepresentable {
    func makeUIView(context: Context) -> KeyboardDismissInstaller {
        KeyboardPresence.install()
        return KeyboardDismissInstaller()
    }
    func updateUIView(_ uiView: KeyboardDismissInstaller, context: Context) {}
}

/// Chat-card overlay while the drawer is open. Snapshots keyboard visibility
/// at touch-down so a simultaneous window tap that resigns first-responder
/// cannot also close the drawer.
struct DrawerChatScrim: UIViewRepresentable {
    var accessibilityLabel: String
    var onTap: (Bool) -> Void

    func makeUIView(context: Context) -> DrawerChatScrimView {
        KeyboardPresence.install()
        let view = DrawerChatScrimView()
        view.accessibilityLabel = accessibilityLabel
        view.onTap = onTap
        return view
    }

    func updateUIView(_ uiView: DrawerChatScrimView, context: Context) {
        uiView.accessibilityLabel = accessibilityLabel
        uiView.onTap = onTap
    }
}

final class DrawerChatScrimView: UIView, UIGestureRecognizerDelegate {
    var onTap: ((Bool) -> Void)?
    private var tap: UITapGestureRecognizer?
    private var keyboardAtTouchDown = false

    override init(frame: CGRect) {
        super.init(frame: frame)
        isAccessibilityElement = true
        accessibilityTraits = .button
        backgroundColor = .clear
        let recognizer = UITapGestureRecognizer(target: self, action: #selector(handleTap))
        recognizer.cancelsTouchesInView = false
        recognizer.delegate = self
        addGestureRecognizer(recognizer)
        tap = recognizer
    }

    required init?(coder: NSCoder) { nil }

    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        keyboardAtTouchDown = KeyboardPresence.isVisible
        return true
    }

    func gestureRecognizer(
        _ gestureRecognizer: UIGestureRecognizer,
        shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer
    ) -> Bool {
        true
    }

    @objc private func handleTap() {
        onTap?(keyboardAtTouchDown)
    }
}

/// Installs a pan on the chat stage so a right swipe anywhere can open the
/// drawer, except when the touch starts on a horizontally overflowing scroller.
struct DrawerSwipeCatcher: UIViewRepresentable {
    var width: CGFloat
    var size: CGSize
    var enabled: Bool = true
    var onChanged: (CGSize) -> Void
    var onEnded: (CGSize, CGSize) -> Void
    var onCancel: () -> Void

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> DrawerSwipeInstaller {
        let view = DrawerSwipeInstaller()
        view.coordinator = context.coordinator
        updateCoordinator(context.coordinator)
        return view
    }

    func updateUIView(_ uiView: DrawerSwipeInstaller, context: Context) {
        uiView.coordinator = context.coordinator
        updateCoordinator(context.coordinator)
        uiView.panEnabled = enabled
        uiView.reattachIfNeeded()
    }

    private func updateCoordinator(_ coordinator: Coordinator) {
        coordinator.width = width
        coordinator.size = size
        coordinator.enabled = enabled
        coordinator.onChanged = onChanged
        coordinator.onEnded = onEnded
        coordinator.onCancel = onCancel
    }

    final class Coordinator {
        var width: CGFloat = 0
        var size: CGSize = .zero
        var enabled = true
        var onChanged: (CGSize) -> Void = { _ in }
        var onEnded: (CGSize, CGSize) -> Void = { _, _ in }
        var onCancel: () -> Void = {}
    }
}

final class DrawerSwipeInstaller: UIView, UIGestureRecognizerDelegate {
    var coordinator: DrawerSwipeCatcher.Coordinator?
    private var pan: UIPanGestureRecognizer?
    private weak var host: UIView?
    var panEnabled = true {
        didSet { pan?.isEnabled = panEnabled }
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        backgroundColor = .clear
        isAccessibilityElement = false
    }

    required init?(coder: NSCoder) { nil }

    override func didMoveToSuperview() {
        super.didMoveToSuperview()
        detach()
        attach()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil && pan == nil { attach() }
    }

    override func willMove(toWindow newWindow: UIWindow?) {
        if newWindow == nil { detach() }
        super.willMove(toWindow: newWindow)
    }

    private func stageHost() -> UIView? {
        DrawerSwipeHost.preferredHost(from: self, size: coordinator?.size ?? bounds.size)
    }

    func reattachIfNeeded() {
        let next = stageHost()
        if next !== host {
            detach()
            attach()
        }
    }

    private func attach() {
        guard pan == nil, let host = stageHost() else { return }
        let recognizer = UIPanGestureRecognizer(target: self, action: #selector(handlePan))
        recognizer.delegate = self
        recognizer.cancelsTouchesInView = true
        recognizer.maximumNumberOfTouches = 1
        recognizer.isEnabled = coordinator?.enabled ?? panEnabled
        host.addGestureRecognizer(recognizer)
        pan = recognizer
        self.host = host
    }

    private func detach() {
        if let pan {
            pan.view?.removeGestureRecognizer(pan)
            self.pan = nil
        }
    }

    @objc private func handlePan(_ pan: UIPanGestureRecognizer) {
        guard let coordinator, let view = pan.view else { return }
        let translation = Self.size(pan.translation(in: view))
        switch pan.state {
        case .began, .changed:
            coordinator.onChanged(translation)
        case .ended:
            let velocity = pan.velocity(in: view)
            let predicted = CGSize(
                width: translation.width + velocity.x * 0.25,
                height: translation.height + velocity.y * 0.25
            )
            coordinator.onEnded(translation, predicted)
        case .cancelled, .failed:
            coordinator.onCancel()
        default:
            break
        }
    }

    private static func size(_ point: CGPoint) -> CGSize {
        CGSize(width: point.x, height: point.y)
    }

    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        guard coordinator?.enabled == true, let host else { return false }
        var view: UIView? = touch.view
        var insideHost = false
        while let current = view {
            if current === host { insideHost = true }
            if let scroll = current as? UIScrollView,
               DrawerSwipePolicy.scrollViewBlocksDrawerSwipe(scroll) {
                return false
            }
            view = current.superview
        }
        return insideHost
    }

    override func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
        guard coordinator?.enabled == true else { return false }
        guard let pan = gestureRecognizer as? UIPanGestureRecognizer, let view = pan.view else { return false }
        return DrawerSwipePolicy.isHorizontalIntent(
            translation: Self.size(pan.translation(in: view)),
            velocity: Self.size(pan.velocity(in: view))
        )
    }

    func gestureRecognizer(
        _ gestureRecognizer: UIGestureRecognizer,
        shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer
    ) -> Bool {
        if let pan = otherGestureRecognizer as? UIPanGestureRecognizer,
           let scroll = pan.view as? UIScrollView,
           DrawerSwipePolicy.scrollViewBlocksDrawerSwipe(scroll) {
            return false
        }
        return true
    }
}

final class KeyboardDismissInstaller: UIView, UIGestureRecognizerDelegate {
    private var tap: UITapGestureRecognizer?

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        isAccessibilityElement = false
        backgroundColor = .clear
    }

    required init?(coder: NSCoder) { nil }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        attach()
    }

    override func willMove(toWindow newWindow: UIWindow?) {
        if newWindow == nil { detach() }
        super.willMove(toWindow: newWindow)
    }

    private func attach() {
        detach()
        guard let window else { return }
        let recognizer = UITapGestureRecognizer(target: self, action: #selector(handleTap))
        recognizer.cancelsTouchesInView = false
        recognizer.delegate = self
        window.addGestureRecognizer(recognizer)
        tap = recognizer
    }

    private func detach() {
        if let tap {
            tap.view?.removeGestureRecognizer(tap)
            self.tap = nil
        }
    }

    @objc private func handleTap() { dismissKeyboard() }

    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        KeyboardDismissPolicy.shouldDismiss(from: touch.view)
    }

    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        true
    }
}

enum TimelineRowKind {
    case historyEdge, user, assistantBody, assistantProcess, assistantCard, turnActions, reminder, compact, taskOrReport
}

/// Two viewports of already-rendered history above the fold, matching Tauri
/// `needsOlderBuffer`: `scrollTop < clientHeight * 2`.
func needsOlderHistoryBuffer(contentMinY: CGFloat, viewportHeight: CGFloat) -> Bool {
    guard viewportHeight > 0 else { return false }
    let scrollTop = max(0, -contentMinY)
    return scrollTop < viewportHeight * 2
}

/// Pin a chat ScrollView to the last row using the **already-resized** bounds.
/// Extra bottom inset (keyboard / home indicator) must not be added: the parent
/// column already shrank the timeline, so including it overscrolls into empty
/// space and LazyVStack unloads every row (blank history).
func timelineBottomOffset(contentHeight: CGFloat, boundsHeight: CGFloat, topInset: CGFloat = 0) -> CGFloat {
    guard boundsHeight > 1 else { return -topInset }
    return max(-topInset, contentHeight - boundsHeight)
}

func timelineGapBefore(previous: TimelineRowKind?, current: TimelineRowKind) -> CGFloat {
    guard let previous else { return 0 }
    if previous == .historyEdge { return 8 }
    switch current {
    case .historyEdge: return 8
    case .turnActions: return 4
    case .user: return UiSpace.betweenTurns
    case .reminder, .compact: return 16
    case .taskOrReport: return previous == .taskOrReport ? 8 : 12
    case .assistantProcess: return previous == .assistantProcess ? 0 : 8
    case .assistantBody:
        return previous == .assistantBody || previous == .turnActions ? UiSpace.betweenTurns : 8
    case .assistantCard: return previous == .assistantCard ? 8 : 12
    }
}

extension Color {
    init(hex: String) { self = XTheme.color(hex) }
}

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
    /// Composer card (16).
    static let composer: CGFloat = 16
}

enum UiMetrics {
    static let headerHeight: CGFloat = 56
    static let touchTarget: CGFloat = 44
    static let touchHeight: CGFloat = 48
    static let readingMaxWidth: CGFloat = 720
    static let readingGutter: CGFloat = 16
    /// Bottom inset so the last transcript row sits above the composer fade.
    static let transcriptBottomFade: CGFloat = 16
    static let drawerWidth: CGFloat = 320
    static let drawerMinResidual: CGFloat = 56
    /// Chat card scale while the drawer is open (Doubao-style stacked page).
    static let drawerCardScale: CGFloat = 0.88
    static let drawerCardRadius: CGFloat = 16
    static let userBubbleMaxFraction: CGFloat = 0.70
    static let userBubbleRadius: CGFloat = 12
    static let userImageThumb: CGFloat = 132
    static let composerImageThumb: CGFloat = 64
    static let processLead: CGFloat = 24
    static let processGap: CGFloat = 8
    static let processIndent: CGFloat = 32
    static let processMinHeight: CGFloat = 32
    static let composerMaxWidth: CGFloat = 696
    static let composerInset: CGFloat = readingGutter
    static let composerRadius: CGFloat = 16
    static let composerMultilineRadius: CGFloat = 16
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
    /// Doubao-like floating pill: large soft halo, not a tight drop.
    static let composerShadow: CGFloat = 22
    static let composerShadowY: CGFloat = 6
    static let composerShadowAlphaLight: CGFloat = 0.22
    static let composerShadowAlphaDark: CGFloat = 0.42
    static let composerPadTop: CGFloat = 12
    static let composerPadBottom: CGFloat = 20

    static func composerShadowAlpha(dark: Bool) -> CGFloat {
        dark ? composerShadowAlphaDark : composerShadowAlphaLight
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

    /// After leading-edge scale, shift the card right by the drawer width so the pages stack.
    static func drawerCardOffsetX(drawerWidth: CGFloat, open: Bool) -> CGFloat {
        open ? max(0, drawerWidth) : 0
    }

    static let drawerSettleVelocity: CGFloat = 700

    /// Interactive drawer progress 0...1 from a horizontal drag.
    static func drawerProgress(open: Bool, translation: CGFloat, width: CGFloat) -> CGFloat {
        guard width > 0 else { return open ? 1 : 0 }
        let base: CGFloat = open ? 1 : 0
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

func dismissKeyboard() {
    UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
}

/// Window-level tap that resigns the keyboard without eating button or field hits.
struct WindowKeyboardDismissTap: UIViewRepresentable {
    func makeUIView(context: Context) -> KeyboardDismissInstaller { KeyboardDismissInstaller() }
    func updateUIView(_ uiView: KeyboardDismissInstaller, context: Context) {}
}

final class KeyboardDismissInstaller: UIView, UIGestureRecognizerDelegate {
    private var tap: UITapGestureRecognizer?

    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard tap == nil, let window else { return }
        let recognizer = UITapGestureRecognizer(target: self, action: #selector(handleTap))
        recognizer.cancelsTouchesInView = false
        recognizer.delegate = self
        window.addGestureRecognizer(recognizer)
        tap = recognizer
    }

    override func willMove(toWindow newWindow: UIWindow?) {
        if newWindow == nil {
            if let tap {
                tap.view?.removeGestureRecognizer(tap)
                self.tap = nil
            }
        }
        super.willMove(toWindow: newWindow)
    }

    @objc private func handleTap() { dismissKeyboard() }

    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        var view: UIView? = touch.view
        while let current = view {
            if current is UITextField || current is UITextView { return false }
            view = current.superview
        }
        return true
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
    guard let previous, previous != .historyEdge else { return 8 }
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

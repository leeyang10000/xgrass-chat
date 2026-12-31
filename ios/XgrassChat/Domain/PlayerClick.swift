import Foundation

enum PlayerClick {
    static let delayMs: UInt64 = 250
}

final class PlayerClickGate: @unchecked Sendable {
    private let onClick: () -> Void
    private let onDblClick: () -> Void
    private let delayMs: UInt64
    private let schedule: (UInt64, @escaping () -> Void) -> Any
    private let cancel: (Any) -> Void
    private var timer: Any?

    init(
        onClick: @escaping () -> Void,
        onDblClick: @escaping () -> Void,
        delayMs: UInt64 = PlayerClick.delayMs,
        schedule: @escaping (UInt64, @escaping () -> Void) -> Any,
        cancel: @escaping (Any) -> Void
    ) {
        self.onClick = onClick
        self.onDblClick = onDblClick
        self.delayMs = delayMs
        self.schedule = schedule
        self.cancel = cancel
    }

    func handleClick(detail: Int = 1) {
        if detail > 1 { return }
        clear()
        timer = schedule(delayMs) { [weak self] in
            self?.timer = nil
            self?.onClick()
        }
    }

    func handleDblClick() {
        clear()
        onDblClick()
    }

    func dispose() { clear() }

    private func clear() {
        guard let timer else { return }
        cancel(timer)
        self.timer = nil
    }
}

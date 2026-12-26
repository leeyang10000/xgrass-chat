import Foundation

/// Per-turn trailing metadata derived in the presentation layer. Domain
/// entries stay untouched; this only decides which assistant row owns the
/// single copy/usage footer.
struct TurnFooterTarget: Equatable, Sendable {
    let entryId: String
    let text: String
    let durationMs: Int64
    let toolSteps: Int
    let hasProcess: Bool
    let metrics: AssistantMetrics?
    let stopReason: String
    let error: String?
}

enum TurnActions {
    /// One footer per turn, keyed by the assistant entry that owns the actions.
    ///
    /// - A user/reminder/compact entry starts a new turn so later report cards
    ///   never steal the body.
    /// - The target is the last assistant entry of that turn with non-blank
    ///   text and no task-report payload. Pure cards/tools/errors/reports never
    ///   become targets.
    /// - A turn that still contains a live assistant shows no actions.
    static func deriveTurnFooters(_ entries: [ChatEntry]) -> [String: TurnFooterTarget] {
        var targets: [String: TurnFooterTarget] = [:]
        var turn: [AssistantEntry] = []

        func flush() {
            guard !turn.isEmpty else { return }
            let generating = turn.contains { $0.live }
            if !generating {
                if let candidate = turn.last(where: { !$0.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && $0.taskReports.isEmpty }) {
                    targets[candidate.id] = TurnFooterTarget(
                        entryId: candidate.id,
                        text: candidate.text,
                        durationMs: max(0, candidate.durationMs),
                        toolSteps: candidate.tools.filter { !$0.name.isEmpty && $0.name != "job" }.count,
                        hasProcess: !candidate.thinking.isEmpty || !candidate.tools.isEmpty || !candidate.processSeqs.isEmpty,
                        metrics: candidate.metrics,
                        stopReason: candidate.stopReason,
                        error: candidate.error
                    )
                }
            }
            turn.removeAll()
        }

        for entry in entries {
            switch entry {
            case .assistant(let assistant):
                turn.append(assistant)
            case .user, .reminder, .compact:
                flush()
            case .job:
                break
            }
        }
        flush()
        return targets
    }

    static func formatDuration(_ ms: Int64, locale: String = "zh") -> String {
        if ms <= 0 { return "" }
        let en = locale == "en"
        if ms < 1000 { return en ? "\(ms)ms" : "\(ms) 毫秒" }
        if ms < 60_000 {
            let seconds = Double(ms) / 1000.0
            var text = seconds >= 10 ? String(format: "%.0f", seconds) : String(format: "%.1f", seconds)
            if seconds < 10 {
                while text.hasSuffix("0") { text.removeLast() }
                if text.hasSuffix(".") { text.removeLast() }
            }
            return en ? "\(text)s" : "\(text) 秒"
        }
        let totalSeconds = ms / 1000
        let minutes = totalSeconds / 60
        let seconds = totalSeconds % 60
        return en ? "\(minutes)m \(seconds)s" : "\(minutes) 分 \(seconds) 秒"
    }
}

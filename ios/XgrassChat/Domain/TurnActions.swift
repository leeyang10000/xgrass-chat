import CoreGraphics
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
    let timestamp: Int64
}

struct TurnJumpItem: Equatable, Identifiable, Sendable {
    let id: String
    let index: Int
    let preview: String
}

enum TurnJump {
    /// User turns as a pick list, replacing desktop TurnRail hover.
    static func items(_ entries: [ChatEntry]) -> [TurnJumpItem] {
        var out: [TurnJumpItem] = []
        var n = 0
        for entry in entries {
            guard let user = entry.user else { continue }
            n += 1
            let trimmed = user.text.trimmingCharacters(in: .whitespacesAndNewlines)
            let preview: String
            if trimmed.isEmpty {
                preview = user.attachments.isEmpty ? "" : "（附件）"
            } else {
                preview = String(trimmed.prefix(80))
            }
            out.append(TurnJumpItem(id: user.id, index: n, preview: preview))
        }
        return out
    }
}

enum TurnActions {
    /// Copy payload matching Tauri `AssistantView` `copyText`: reply, then each
    /// task-report title+summary, then the worker summary.
    static func copyText(of assistant: AssistantEntry) -> String {
        var parts: [String] = []
        let body = assistant.text.trimmingCharacters(in: .whitespacesAndNewlines)
        if !body.isEmpty { parts.append(stripCitationsForCopy(assistant.text)) }
        for report in assistant.taskReports {
            let chunk = [report.title?.trimmingCharacters(in: .whitespacesAndNewlines),
                         report.summary.trimmingCharacters(in: .whitespacesAndNewlines)]
                .compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: "\n\n")
            if !chunk.isEmpty { parts.append(stripCitationsForCopy(chunk)) }
        }
        if let worker = assistant.workerSummary {
            let chunk = [worker.title?.trimmingCharacters(in: .whitespacesAndNewlines),
                         worker.summary.trimmingCharacters(in: .whitespacesAndNewlines)]
                .compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: "\n\n")
            if !chunk.isEmpty { parts.append(stripCitationsForCopy(chunk)) }
        }
        return parts.joined(separator: "\n\n")
    }

    /// One footer per turn, keyed by the assistant entry that owns the actions.
    ///
    /// - A user/reminder/compact entry starts a new turn so later report cards
    ///   never steal the body.
    /// - Prefer the last settled body with non-blank text and no task-report
    ///   payload. If the turn is only a worker report / summary, attach there
    ///   so the current turn still gets copy + timestamp (Tauri MessageActions).
    /// - Live rows themselves never own actions; a leftover live sibling must
    ///   not hide a settled body's footer.
    static func deriveTurnFooters(_ entries: [ChatEntry]) -> [String: TurnFooterTarget] {
        var targets: [String: TurnFooterTarget] = [:]
        var turn: [AssistantEntry] = []

        func makeTarget(_ candidate: AssistantEntry) -> TurnFooterTarget {
            TurnFooterTarget(
                entryId: candidate.id,
                text: copyText(of: candidate),
                durationMs: max(0, candidate.durationMs),
                toolSteps: candidate.tools.filter { !$0.name.isEmpty && $0.name != "job" }.count,
                hasProcess: !candidate.thinking.isEmpty || !candidate.tools.isEmpty || !candidate.processSeqs.isEmpty,
                metrics: candidate.metrics,
                stopReason: candidate.stopReason,
                error: candidate.error,
                timestamp: candidate.timestamp
            )
        }

        func flush() {
            guard !turn.isEmpty else { return }
            let settled = turn.filter { !$0.live }
            let body = settled.last(where: {
                !$0.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && $0.taskReports.isEmpty
            })
            let fallback = settled.last(where: { !copyText(of: $0).trimmingCharacters(in: .whitespacesAndNewlines).isEmpty })
            if let candidate = body ?? fallback {
                targets[candidate.id] = makeTarget(candidate)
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

    /// First row of the latest conversation round (last user prompt, else after
    /// a trailing compact/reminder). Back-to-bottom waits until this round is gone.
    static func lastTurnStartIndex(_ entries: [ChatEntry]) -> Int {
        guard !entries.isEmpty else { return 0 }
        for i in stride(from: entries.count - 1, through: 0, by: -1) {
            switch entries[i] {
            case .user:
                return i
            case .reminder, .compact:
                return i == entries.count - 1 ? i : min(i + 1, entries.count - 1)
            default:
                break
            }
        }
        return 0
    }

    struct LastTurnBounds: Equatable {
        var minY: CGFloat = .greatestFiniteMagnitude
        var maxY: CGFloat = -.greatestFiniteMagnitude
        var present: Bool = false
    }

    /// True when the last round reports no frame, or that frame misses the viewport.
    static func lastTurnOffscreen(viewportHeight: CGFloat, bounds: LastTurnBounds) -> Bool {
        guard viewportHeight > 1 else { return false }
        if !bounds.present { return true }
        return bounds.minY >= viewportHeight - 1 || bounds.maxY <= 1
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

    static func processStatus(
        live: Bool,
        thinkingRunning: Bool,
        toolsRunning: Bool,
        stopReason: String,
        hasError: Bool,
        durationMs: Int64,
        locale: String = "zh"
    ) -> String {
        let en = locale == "en"
        if live {
            if thinkingRunning && !toolsRunning { return en ? "Thinking" : "正在思考" }
            if toolsRunning { return en ? "Running" : "正在执行" }
            return en ? "Working" : "正在处理"
        }
        if stopReason == "aborted" { return en ? "Stopped" : "已停止" }
        if stopReason == "interrupted" { return en ? "Paused" : "已暂停" }
        if stopReason == "error" || hasError { return en ? "Failed" : "处理失败" }
        let duration = formatProcessDuration(durationMs)
        if !duration.isEmpty {
            return en ? "Completed \(duration)" : "已完成 \(duration)"
        }
        return en ? "Completed" : "已完成"
    }

    /// Compact wall-clock duration used on the Tauri process fold (`12s`, `500ms`).
    static func formatProcessDuration(_ ms: Int64) -> String {
        if ms <= 0 { return "" }
        if ms < 1000 { return "\(ms)ms" }
        var remaining = (ms + 500) / 1000
        let days = remaining / 86_400
        remaining %= 86_400
        let hours = remaining / 3_600
        remaining %= 3_600
        let minutes = remaining / 60
        let seconds = remaining % 60
        var parts: [String] = []
        if days > 0 { parts.append("\(days)d") }
        if hours > 0 { parts.append("\(hours)h") }
        if minutes > 0 { parts.append("\(minutes)m") }
        if seconds > 0 || parts.isEmpty { parts.append("\(seconds)s") }
        return parts.joined(separator: " ")
    }

    static func processCountsLabel(_ summary: String, locale: String = "zh") -> String {
        let trimmed = summary.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty { return "" }
        if trimmed.hasPrefix("+") { return trimmed }
        let en = locale == "en"
        return "+ " + trimmed.replacingOccurrences(of: " · ", with: en ? ", " : "，")
    }
}

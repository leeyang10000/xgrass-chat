import Foundation

/// History already covers the whole session, including pages not loaded into the timeline.
struct SessionStats: Equatable, Sendable {
    private(set) var turns: Int
    private(set) var steps: Int
    private(set) var metrics: AssistantMetrics
    private(set) var pressureTokens: Int64?
    private(set) var contextWindow: Int64
    private var lastTurn: Int?
    private var decodeTokens: Int64
    private var pendingOutput: Int64?
    private var awaitingOutput = false
    private var runUsageSeen = false
    private var usedDoneFallback = false

    init(history: JSONValue = [:]) {
        turns = max(0, history.int("turns"))
        steps = max(0, history.int("steps"))
        lastTurn = history.intOrNull("lastTurn") ?? (turns > 0 ? turns : nil)
        metrics = TurnMetrics.fromHistory(history) ?? AssistantMetrics()
        metrics.totalTokens = nil
        decodeTokens = max(0, history.long("decodeTokens"))
        pendingOutput = history.longOrNull("lastOutputTokens")
        pressureTokens = history.longOrNull("pressureTokens")
        contextWindow = max(0, history.long("contextWindow"))
    }

    var contextPercent: Int? {
        guard let pressureTokens, contextWindow > 0 else { return nil }
        return Int(min(100, max(0, (Double(pressureTokens) / Double(contextWindow) * 100).rounded())))
    }

    var tokensPerSecond: Double? {
        guard let ms = metrics.decodeMs, ms > 0, decodeTokens > 0 else { return nil }
        return Double(decodeTokens) * 1000 / Double(ms)
    }

    var hasData: Bool { steps > 0 || TurnMetrics.totalTokens(metrics) > 0 || contextPercent != nil }

    mutating func start(_ event: ChatEvent) {
        if event.type == "turn-start" || (event.turn != nil && event.turn != lastTurn) {
            runUsageSeen = false
            usedDoneFallback = false
            pendingOutput = nil
            awaitingOutput = false
        }
        if let turn = event.turn, turn != lastTurn {
            turns += 1
            lastTurn = turn
        }
        if event.type == "step-start" { steps += 1 }
    }

    mutating func record(_ event: ChatEvent) {
        let raw = event.raw
        let done = event.type == "done"
        let hasUsage = ["input_tokens", "cache_read_tokens", "cache_write_tokens", "output_tokens", "total_tokens"]
            .contains { raw.doubleOrNull($0) != nil }
        // `done` repeats the run totals, but its occupancy sample is always current.
        if hasUsage && !usedDoneFallback && !(done && runUsageSeen) {
            let input = max(0, raw.long("input_tokens"))
            let read = max(0, raw.long("cache_read_tokens"))
            let write = max(0, raw.long("cache_write_tokens"))
            metrics.inputTokens += input
            metrics.cacheReadTokens += read
            metrics.cacheWriteTokens += write
            pressureTokens = input + read + write
            if let output = raw.longOrNull("output_tokens") {
                metrics.outputTokens += max(0, output)
                pendingOutput = max(0, output)
            }
            runUsageSeen = true
            usedDoneFallback = done
        }
        // Usage and decode time can arrive in separate notes, in either order.
        let includeTiming = done ? (metrics.decodeMs ?? 0) == 0 : !usedDoneFallback || pendingOutput != nil
        if includeTiming, let ms = raw.longOrNull("decode_ms") {
            metrics.decodeMs = (metrics.decodeMs ?? 0) + max(0, ms)
            awaitingOutput = true
        }
        if awaitingOutput, let pendingOutput {
            decodeTokens += pendingOutput
            self.pendingOutput = nil
            awaitingOutput = false
        }
        if let pressure = raw.longOrNull("pressure_tokens") { pressureTokens = max(0, pressure) }
        if let window = raw.longOrNull("context_window") { contextWindow = max(0, window) }
    }
}

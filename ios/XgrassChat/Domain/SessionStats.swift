import Foundation

/// History already covers the whole session, including pages not loaded into the timeline.
struct SessionStats: Equatable, Sendable {
    private(set) var turns: Int
    private(set) var steps: Int
    private(set) var metrics: AssistantMetrics
    private(set) var pressureTokens: Int64?
    private(set) var contextWindow: Int64
    private(set) var llmMs: Int64
    private(set) var ttftMs: Int64
    private(set) var ttftSteps: Int
    private(set) var systemTokens: Int64?
    private(set) var toolsTokens: Int64?
    private(set) var messageTokens: Int64?
    private(set) var skillsTokens: Int64?
    private(set) var mcpTokens: Int64?
    private(set) var subagentTokens: Int64?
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
        llmMs = max(0, history.long("llmMs", history.long("llm_ms")))
        ttftMs = max(0, history.long("ttftMs", history.long("ttft_ms")))
        ttftSteps = max(0, history.int("ttftSteps", history.int("ttft_steps")))
        systemTokens = Self.optional(history, "systemTokens", "system_tokens")
        toolsTokens = Self.optional(history, "toolsTokens", "tools_tokens")
        messageTokens = Self.optional(history, "messageTokens", "message_tokens")
        skillsTokens = Self.optional(history, "skillsTokens", "skills_tokens")
        mcpTokens = Self.optional(history, "mcpTokens", "mcp_tokens")
        subagentTokens = Self.optional(history, "subagentTokens", "subagent_tokens")
    }

    private static func optional(_ raw: JSONValue, _ camel: String, _ snake: String) -> Int64? {
        raw.longOrNull(camel).map { max(0, $0) } ?? raw.longOrNull(snake).map { max(0, $0) }
    }

    var contextPercent: Int? {
        guard let pressureTokens, contextWindow > 0 else { return nil }
        return Int(min(100, max(0, (Double(pressureTokens) / Double(contextWindow) * 100).rounded())))
    }

    var tokensPerSecond: Double? {
        guard let ms = metrics.decodeMs, ms > 0, decodeTokens > 0 else { return nil }
        return Double(decodeTokens) * 1000 / Double(ms)
    }

    /// Average first-token latency across the steps that reported it.
    var firstTokenMs: Double? {
        guard ttftSteps > 0 else { return nil }
        return Double(ttftMs) / Double(ttftSteps)
    }

    var hasData: Bool { steps > 0 || TurnMetrics.totalTokens(metrics) > 0 || contextPercent != nil }

    /// Ordered non-empty context composition rows, matching desktop `statsContextRows`.
    func contextRows() -> [ContextRow] {
        [
            ContextRow(key: "system", tokens: systemTokens ?? 0),
            ContextRow(key: "tools", tokens: toolsTokens ?? 0),
            ContextRow(key: "skills", tokens: skillsTokens ?? 0),
            ContextRow(key: "mcp", tokens: mcpTokens ?? 0),
            ContextRow(key: "subagent", tokens: subagentTokens ?? 0),
            ContextRow(key: "messages", tokens: messageTokens ?? 0),
        ].filter { $0.tokens > 0 }
    }

    /// Bar segments as a share of occupancy; no composition yields one fill segment.
    func contextSegments(occupancy: Int) -> [ContextSegment] {
        guard occupancy > 0 else { return [] }
        let rows = contextRows()
        let total = rows.reduce(Int64(0)) { $0 + $1.tokens }
        if total <= 0 { return [ContextSegment(key: "fill", width: Double(occupancy))] }
        return rows.map { ContextSegment(key: $0.key, width: Double(occupancy) * Double($0.tokens) / Double(total)) }
    }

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
        if includeTiming {
            if let ms = raw.longOrNull("first_token_ms") ?? raw.longOrNull("firstTokenMs") {
                ttftMs += max(0, ms)
                ttftSteps += 1
            }
            if let ms = raw.longOrNull("duration_ms") ?? raw.longOrNull("durationMs") {
                llmMs += max(0, ms)
            }
        }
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
        func sample(_ camel: String, _ snake: String) -> Int64? {
            if let snake = raw.longOrNull(snake) { return max(0, snake) }
            if let camel = raw.longOrNull(camel) { return max(0, camel) }
            return nil
        }
        if let value = sample("systemTokens", "system_tokens") { systemTokens = value }
        if let value = sample("toolsTokens", "tools_tokens") { toolsTokens = value }
        if let value = sample("messageTokens", "message_tokens") { messageTokens = value }
        if let value = sample("skillsTokens", "skills_tokens") { skillsTokens = value }
        if let value = sample("mcpTokens", "mcp_tokens") { mcpTokens = value }
        if let value = sample("subagentTokens", "subagent_tokens") { subagentTokens = value }
    }
}

struct ContextRow: Equatable, Sendable {
    let key: String
    let tokens: Int64
}

struct ContextSegment: Equatable, Sendable {
    let key: String
    let width: Double
}

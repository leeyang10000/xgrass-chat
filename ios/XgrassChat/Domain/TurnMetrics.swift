import Foundation

enum TurnMetrics {
    static func nonNegative(_ value: Int64?) -> Int64 { max(0, value ?? 0) }

    static func billedInputTokens(_ m: AssistantMetrics) -> Int64 {
        nonNegative(m.inputTokens) + nonNegative(m.cacheReadTokens) + nonNegative(m.cacheWriteTokens)
    }

    static func totalTokens(_ m: AssistantMetrics) -> Int64 {
        if let total = m.totalTokens { return nonNegative(total) }
        return billedInputTokens(m) + nonNegative(m.outputTokens)
    }

    static func hasTokenTotal(_ m: AssistantMetrics?) -> Bool {
        guard let m else { return false }
        return totalTokens(m) > 0
    }

    static func number(_ raw: JSONValue, _ names: String...) -> Int64? {
        for name in names {
            let value = raw[name]
            if value.isNull { continue }
            if let number = value.doubleValue, number.isFinite { return Int64(number.rounded()) }
        }
        return nil
    }

    static func string(_ raw: JSONValue, _ names: String...) -> String? {
        for name in names {
            if let text = raw[name].stringValue, !text.trimmingCharacters(in: .whitespaces).isEmpty { return text }
        }
        return nil
    }

    static func hasContextUsage(_ raw: JSONValue) -> Bool {
        number(raw, "input_tokens", "inputTokens") != nil ||
            number(raw, "cache_read_tokens", "cacheReadTokens") != nil ||
            number(raw, "cache_write_tokens", "cacheWriteTokens") != nil ||
            number(raw, "total_tokens", "totalTokens") != nil ||
            number(raw, "output_tokens", "outputTokens") != nil ||
            number(raw, "first_token_ms", "firstTokenMs") != nil ||
            number(raw, "decode_ms", "decodeMs") != nil
    }

    private static func eventTotal(_ raw: JSONValue) -> Int64 {
        if let total = number(raw, "total_tokens", "totalTokens") { return nonNegative(total) }
        return nonNegative(number(raw, "input_tokens", "inputTokens")) +
            nonNegative(number(raw, "cache_read_tokens", "cacheReadTokens")) +
            nonNegative(number(raw, "cache_write_tokens", "cacheWriteTokens")) +
            nonNegative(number(raw, "output_tokens", "outputTokens"))
    }

    static func addMetrics(_ first: AssistantMetrics?, _ second: AssistantMetrics) -> AssistantMetrics {
        let decode: Int64? = (first?.decodeMs != nil || second.decodeMs != nil)
            ? (first?.decodeMs ?? 0) + (second.decodeMs ?? 0) : nil
        let combinedTotal = (first.map { totalTokens($0) } ?? 0) + totalTokens(second)
        return AssistantMetrics(
            inputTokens: (first?.inputTokens ?? 0) + second.inputTokens,
            outputTokens: (first?.outputTokens ?? 0) + second.outputTokens,
            cacheReadTokens: (first?.cacheReadTokens ?? 0) + second.cacheReadTokens,
            cacheWriteTokens: (first?.cacheWriteTokens ?? 0) + second.cacheWriteTokens,
            totalTokens: combinedTotal > 0 ? combinedTotal : nil,
            provider: first?.provider ?? second.provider,
            model: first?.model ?? second.model,
            firstTokenMs: first?.firstTokenMs ?? second.firstTokenMs,
            decodeMs: decode)
    }

    static func addUsage(_ current: AssistantMetrics?, raw: JSONValue) -> AssistantMetrics {
        let base = current ?? AssistantMetrics()
        let eventDecode = number(raw, "decode_ms", "decodeMs")
        let decode: Int64?
        if let baseDecode = base.decodeMs, let eventDecode { decode = baseDecode + nonNegative(eventDecode) }
        else if let baseDecode = base.decodeMs { decode = baseDecode }
        else if let eventDecode { decode = nonNegative(eventDecode) }
        else { decode = nil }
        return AssistantMetrics(
            inputTokens: nonNegative(base.inputTokens) + nonNegative(number(raw, "input_tokens", "inputTokens")),
            outputTokens: nonNegative(base.outputTokens) + nonNegative(number(raw, "output_tokens", "outputTokens")),
            cacheReadTokens: nonNegative(base.cacheReadTokens) + nonNegative(number(raw, "cache_read_tokens", "cacheReadTokens")),
            cacheWriteTokens: nonNegative(base.cacheWriteTokens) + nonNegative(number(raw, "cache_write_tokens", "cacheWriteTokens")),
            totalTokens: (current != nil ? totalTokens(base) : 0) + eventTotal(raw),
            provider: base.provider ?? string(raw, "provider"),
            model: base.model ?? string(raw, "model"),
            firstTokenMs: base.firstTokenMs ?? number(raw, "first_token_ms", "firstTokenMs").map { nonNegative($0) },
            decodeMs: decode)
    }

    static func applyContext(_ current: AssistantMetrics?, live: Bool, raw: JSONValue) -> AssistantMetrics? {
        if !live && hasTokenTotal(current) { return current }
        if !hasContextUsage(raw) && string(raw, "provider", "model") == nil { return current }
        return addUsage(current, raw: raw)
    }

    static func applyDone(_ current: AssistantMetrics?, raw: JSONValue) -> AssistantMetrics? {
        if hasTokenTotal(current) { return current }
        if !hasContextUsage(raw) && current == nil { return current }
        if !hasContextUsage(raw) {
            let provider = current?.provider ?? string(raw, "provider")
            let model = current?.model ?? string(raw, "model")
            if provider == current?.provider && model == current?.model { return current }
            var copy = current ?? AssistantMetrics()
            copy.provider = provider
            copy.model = model
            return copy
        }
        return addUsage(current, raw: raw)
    }

    static func fromHistory(_ raw: JSONValue?) -> AssistantMetrics? {
        guard let raw else { return nil }
        return AssistantMetrics(
            inputTokens: nonNegative(number(raw, "inputTokens", "input_tokens")),
            outputTokens: nonNegative(number(raw, "outputTokens", "output_tokens")),
            cacheReadTokens: nonNegative(number(raw, "cacheReadTokens", "cache_read_tokens")),
            cacheWriteTokens: nonNegative(number(raw, "cacheWriteTokens", "cache_write_tokens")),
            totalTokens: number(raw, "totalTokens", "total_tokens").map { nonNegative($0) },
            provider: string(raw, "provider"), model: string(raw, "model"),
            firstTokenMs: number(raw, "firstTokenMs", "first_token_ms").map { nonNegative($0) },
            decodeMs: number(raw, "decodeMs", "decode_ms").map { nonNegative($0) })
    }

    static func historyDurationMs(_ raw: JSONValue?) -> Int64? {
        guard let raw else { return nil }
        return number(raw, "durationMs", "duration_ms").map { nonNegative($0) }
    }

    static func hasMetrics(_ metrics: AssistantMetrics?) -> Bool {
        guard let metrics else { return false }
        return totalTokens(metrics) > 0 || nonNegative(metrics.outputTokens) > 0 ||
            metrics.firstTokenMs != nil || metrics.decodeMs != nil
    }

    static func exactTokens(_ value: Int64) -> String {
        let formatter = NumberFormatter()
        formatter.numberStyle = .decimal
        return formatter.string(from: NSNumber(value: max(0, value))) ?? "\(max(0, value))"
    }

    static func compactTokens(_ value: Int64) -> String {
        let count = max(0, value)
        func scaled(_ candidate: Double) -> String {
            let rounded = candidate >= 100 ? candidate.rounded() : (candidate * 10).rounded() / 10
            return rounded == rounded.rounded(.down) ? String(Int(rounded)) : String(rounded)
        }
        if count < 1000 { return "\(count)" }
        if count < 1_000_000 { return scaled(Double(count) / 1000) + "K" }
        return scaled(Double(count) / 1_000_000) + "M"
    }

    /// Wall-clock time converted into compact `d` / `h` / `m` / `s` units.
    static func wallDuration(_ ms: Int64) -> String {
        let rounded = max(0, ms)
        if rounded < 1000 { return "\(rounded)ms" }
        var remaining = Int((Double(rounded) / 1000).rounded())
        let days = remaining / 86_400; remaining %= 86_400
        let hours = remaining / 3_600; remaining %= 3_600
        let minutes = remaining / 60
        let seconds = remaining % 60
        var parts: [String] = []
        if days > 0 { parts.append("\(days)d") }
        if hours > 0 { parts.append("\(hours)h") }
        if minutes > 0 { parts.append("\(minutes)m") }
        if seconds > 0 || parts.isEmpty { parts.append("\(seconds)s") }
        return parts.joined(separator: " ")
    }

    static func duration(_ ms: Int64) -> String {
        let rounded = max(0, ms)
        if rounded < 1000 { return "\(rounded) ms" }
        return String(format: "%.2f s", Double(rounded) / 1000)
    }

    static func tokensPerSecond(_ value: Double) -> String {
        guard value.isFinite, value > 0 else { return "0" }
        let rounded = value >= 10 ? value.rounded() : (value * 10).rounded() / 10
        return rounded == rounded.rounded() ? String(format: "%.0f", rounded) : String(rounded)
    }

    static func cacheHitPercent(cacheRead: Int64, prompt: Int64) -> String? {
        guard prompt > 0 else { return nil }
        if cacheRead >= prompt { return "100" }
        // A partial cache hit must stay distinguishable from a full hit.
        var value = Decimal(max(0, cacheRead)) * 100 / Decimal(prompt)
        var rounded = Decimal()
        var places = 0
        repeat {
            NSDecimalRound(&rounded, &value, places, .plain)
            places += 1
        } while rounded == 100 && places <= 18
        return NSDecimalNumber(decimal: rounded).stringValue
    }
}

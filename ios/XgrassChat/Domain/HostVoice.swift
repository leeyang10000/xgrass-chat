import Foundation

struct HoldSpeakChrome: Equatable {
    var active = false
    var cancelling = false
    var level: Float = 0
}

enum HoldSpeak {
    static let cancelDistance: Double = 72
    static let overlayHeight: Double = 360
    static let barCount = 28
    static let maxBarCount = 56
    static let barWidth: Double = 3
    static let barSpacing: Double = 2.5

    static func cancelling(translationY: Double) -> Bool {
        translationY < -cancelDistance
    }

    static func barCount(forWidth width: Double) -> Int {
        let pitch = barWidth + barSpacing
        guard width > pitch else { return barCount }
        return min(maxBarCount, max(barCount, Int((width + barSpacing) / pitch)))
    }

    static func barHeights(level: Float, count: Int = barCount, phase: Double = 0) -> [Double] {
        let strength = Double(max(0.22, min(1, level)))
        return (0..<count).map { index in
            let wave = abs(sin(Double(index) * 0.55 + phase))
            return 6 + (22 * strength * (0.28 + 0.72 * wave))
        }
    }
}

enum VoiceCatalog {
    static let off = "off"
    static let ttsIds = ["mili-tts", "zhima-tts", "lvdou-tts"]
    static let asrIds = ["sensevoice-small"]
    static let sampleRate: UInt32 = 16_000
    static let maxSeconds: UInt32 = 60
    static let streamMs: UInt64 = 200
    static let listenArmMs: UInt64 = 600

    static func normalizeTts(_ value: String?) -> String {
        normalize(value, allowed: Set(ttsIds))
    }

    static func normalizeAsr(_ value: String?) -> String {
        normalize(value, allowed: Set(asrIds))
    }

    /// Hold-to-speak always starts a catalog ASR model, even when auto ASR is Off.
    static func ensureAsrId(_ value: String?) -> String {
        let id = normalizeAsr(value)
        return id == off ? asrIds[0] : id
    }

    /// Speak always starts a catalog TTS model, even when auto TTS is Off.
    static func ensureTtsId(_ value: String?) -> String {
        let id = normalizeTts(value)
        return id == off ? ttsIds[0] : id
    }

    static func ttsLabel(_ id: String) -> String {
        switch id {
        case "mili-tts": return "mili-tts"
        case "zhima-tts": return "芝麻 TTS"
        case "lvdou-tts": return "绿豆 TTS"
        default: return "关闭"
        }
    }

    static func asrLabel(_ id: String) -> String {
        id == "sensevoice-small" ? "SenseVoice" : "关闭"
    }

    static func speakVoice(catalogId: String, stored: String?) -> String? {
        let stored = stored?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let catalog = normalizeTts(catalogId)
        if catalog == off { return stored.isEmpty ? nil : stored }
        let allowed = voices(for: catalog)
        if allowed.contains(stored) { return stored }
        return allowed.first
    }

    static func isNeedModel(_ reason: String) -> Bool {
        reason.range(of: "not loaded|no SenseVoice|onnx host is not attached|Start a TTS|Start mili|Start zhima|Start lvdou", options: .regularExpression) != nil
    }

    static func isMicDenied(_ reason: String) -> Bool {
        reason.range(of: "notallowed|permission|denied|not authorized|not permitted|tcc", options: [.regularExpression, .caseInsensitive]) != nil
    }

    private static func normalize(_ value: String?, allowed: Set<String>) -> String {
        let id = (value ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if id.isEmpty || id == off || id == "none" || id == "false" { return off }
        return allowed.contains(id) ? id : off
    }

    private static func voices(for catalog: String) -> [String] {
        switch catalog {
        case "zhima-tts": return ["zhima"]
        case "lvdou-tts": return ["lvdou", "robot", "child", "uncle", "elf", "drama", "cold", "crowd"]
        case "mili-tts": return ["suqing", "linxi", "luchuan"]
        default: return []
        }
    }
}

enum TtsSpeak {
    static func key(entryId: String, text: String) -> String {
        let id = entryId.trimmingCharacters(in: .whitespacesAndNewlines)
        if !id.isEmpty { return id }
        return text.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// Host `speak` / `speak/next` put each sentence in `wavBase64`. The clip
    /// store keeps only the first sentence, so later parts must use this field.
    static func wavData(from payload: JSONValue) -> Data? {
        wavData(base64: payload.str("wavBase64"))
    }

    static func wavData(base64: String) -> Data? {
        let trimmed = base64.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              let data = Data(base64Encoded: trimmed, options: .ignoreUnknownCharacters),
              isRiffWav(data) else { return nil }
        return data
    }

    static func isRiffWav(_ data: Data) -> Bool {
        guard data.count >= 12 else { return false }
        return data[0] == 0x52 && data[1] == 0x49 && data[2] == 0x46 && data[3] == 0x46
            && data[8] == 0x57 && data[9] == 0x41 && data[10] == 0x56 && data[11] == 0x45
    }
}

struct VoicePrefs: Equatable {
    var autoTts = false
    var ttsModel = VoiceCatalog.ttsIds[0]
    var autoAsr = false
    var asrModel = VoiceCatalog.asrIds[0]
    var autoAsrSend = false

    /// Older builds stored one id per engine, where "off" disabled auto mode.
    static func from(_ value: JSONValue) -> VoicePrefs {
        let legacyTts = VoiceCatalog.normalizeTts(value.str("autoTtsModel"))
        let legacyAsr = VoiceCatalog.normalizeAsr(value.str("autoAsrModel"))
        return VoicePrefs(
            autoTts: value.bool("autoTts", legacyTts != VoiceCatalog.off),
            ttsModel: VoiceCatalog.ensureTtsId(value.str("ttsModel", legacyTts)),
            autoAsr: value.bool("autoAsr", legacyAsr != VoiceCatalog.off),
            asrModel: VoiceCatalog.ensureAsrId(value.str("asrModel", legacyAsr)),
            autoAsrSend: value.bool("autoAsrSend")
        )
    }

    /// Engines to start after a settings change: newly enabled, or switched while enabled.
    func modelsToStart(after previous: VoicePrefs) -> VoicePrefs {
        var next = self
        next.autoTts = autoTts && (!previous.autoTts || previous.ttsModel != ttsModel)
        next.autoAsr = autoAsr && (!previous.autoAsr || previous.asrModel != asrModel)
        return next
    }
}

enum DictationText {
    static func append(_ base: String, _ text: String) -> String {
        if base.isEmpty { return text }
        if text.isEmpty { return base }
        if base.last?.isWhitespace == true { return base + text }
        if let last = base.unicodeScalars.last, let first = text.unicodeScalars.first,
           CharacterSet.alphanumerics.contains(last), CharacterSet.alphanumerics.contains(first) {
            return base + " " + text
        }
        return base + text
    }

    static func stripPartial(_ value: String, tail: String) -> String {
        if tail.isEmpty { return value }
        if value.hasSuffix(tail) { return String(value.dropLast(tail.count)) }
        return value
    }

    static func mergePartial(value: String, tail: String, partial: String) -> (value: String, tail: String) {
        let base = stripPartial(value, tail: tail)
        let text = partial.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.isEmpty { return (base, "") }
        let next = append(base, text)
        return (next, String(next.dropFirst(base.count)))
    }

    static func commit(value: String, tail: String, utterances: [String]) -> (value: String, tail: String) {
        var current = stripPartial(value, tail: tail)
        for raw in utterances {
            let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            if !text.isEmpty { current = append(current, text) }
        }
        return (current, "")
    }
}

enum HostPcm {
    static func resample(_ input: [Float], fromRate: UInt32, toRate: UInt32) -> [Float] {
        if input.isEmpty || fromRate == 0 || toRate == 0 { return [] }
        if fromRate == toRate { return input }
        let ratio = Double(fromRate) / Double(toRate)
        let length = max(1, Int((Double(input.count) / ratio).rounded()))
        let last = input.count - 1
        return (0..<length).map { index in
            let position = Double(index) * ratio
            let left = min(last, Int(position.rounded(.down)))
            let right = min(last, left + 1)
            let mix = Float(position - Double(left))
            return input[left] * (1 - mix) + input[right] * mix
        }
    }

    static func clip(_ samples: [Float], sampleRate: UInt32, maxSeconds: UInt32 = VoiceCatalog.maxSeconds) -> [Float] {
        let maxCount = max(1, Int(sampleRate) * Int(maxSeconds))
        return samples.count > maxCount ? Array(samples.prefix(maxCount)) : samples
    }

    static func encodeF32LeBase64(_ samples: [Float]) -> String {
        var bytes = Data(count: samples.count * 4)
        bytes.withUnsafeMutableBytes { raw in
            let dest = raw.bindMemory(to: Float.self)
            for (index, sample) in samples.enumerated() { dest[index] = sample }
        }
        return bytes.base64EncodedString()
    }

    static func prepare(chunks: [Float], fromRate: UInt32) -> (samples: [Float], sampleRate: UInt32, pcmBase64: String) {
        let merged = clip(chunks, sampleRate: fromRate)
        let samples = resample(merged, fromRate: fromRate, toRate: VoiceCatalog.sampleRate)
        return (samples, VoiceCatalog.sampleRate, encodeF32LeBase64(samples))
    }
}

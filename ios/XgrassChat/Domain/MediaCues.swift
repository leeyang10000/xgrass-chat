import Foundation

struct MediaCue: Equatable, Sendable {
    var start: Double
    var end: Double
    var text: String
}

struct CueTrack: Equatable, Identifiable, Sendable {
    var id: String
    var kind: String
    var label: String
    var lang: String?
}

struct LyricsWindow: Equatable, Sendable {
    var previous: String
    var current: String
    var next: String
    var index: Int
}

enum MediaCues {
    private static let vttTime = try! NSRegularExpression(
        pattern: #"^(?:(\d{2,}):)?(\d{2}):(\d{2})[.,](\d{1,3})$"#
    )
    private static let srtBlockTime = try! NSRegularExpression(
        pattern: #"(\d{2}):(\d{2}):(\d{2})[,.](\d{1,3})\s*-->\s*(\d{2}):(\d{2}):(\d{2})[,.](\d{1,3})"#
    )
    private static let lrcStamp = try! NSRegularExpression(
        pattern: #"\[(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?\]"#
    )
    private static let sidecarId = try! NSRegularExpression(pattern: #"^sidecar:(vtt|srt|lrc|xml|json)$"#)
    private static let tag = try! NSRegularExpression(pattern: #"</?[^>]+>"#)

    static func parseCueTime(_ raw: String) -> Double? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let match = firstMatch(vttTime, in: trimmed) else { return nil }
        let hours = int(match, 1, in: trimmed) ?? 0
        guard let minutes = int(match, 2, in: trimmed),
              let seconds = int(match, 3, in: trimmed),
              let fraction = fraction(match, 4, in: trimmed, digits: 3) else { return nil }
        return Double(hours * 3600 + minutes * 60 + seconds) + fraction
    }

    static func parseWebVtt(_ source: String) -> [MediaCue] {
        var cues: [MediaCue] = []
        let blocks = source.replacingOccurrences(of: "\u{FEFF}", with: "").components(separatedBy: "\n\n")
        for block in blocks {
            let lines = block.split(separator: "\n", omittingEmptySubsequences: false).map { String($0).trimmingCharacters(in: .newlines) }
            guard let timeLine = lines.first(where: { $0.contains("-->") }) else { continue }
            let parts = timeLine.components(separatedBy: "-->")
            guard parts.count >= 2, let start = parseCueTime(parts[0]) else { continue }
            let endRaw = parts[1].trimmingCharacters(in: .whitespaces).split(whereSeparator: { $0.isWhitespace }).first.map(String.init) ?? ""
            guard let end = parseCueTime(endRaw) else { continue }
            let text = lines.drop(while: { $0 != timeLine }).dropFirst()
                .filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty && Int($0.trimmingCharacters(in: .whitespaces)) == nil }
                .joined(separator: "\n")
            pushCue(&cues, start: start, end: end, text: text)
        }
        return cues
    }

    static func parseSrt(_ source: String) -> [MediaCue] {
        var cues: [MediaCue] = []
        let blocks = source.replacingOccurrences(of: "\u{FEFF}", with: "").components(separatedBy: "\n\n")
        for block in blocks {
            guard let match = firstMatch(srtBlockTime, in: block) else { continue }
            guard let start = clock(match, hours: 1, minutes: 2, seconds: 3, fraction: 4, in: block),
                  let end = clock(match, hours: 5, minutes: 6, seconds: 7, fraction: 8, in: block) else { continue }
            let ns = block as NSString
            let after = ns.substring(from: match.range.location + match.range.length)
            pushCue(&cues, start: start, end: end, text: after.trimmingCharacters(in: .whitespacesAndNewlines))
        }
        return cues
    }

    static func parseLrc(_ source: String) -> [MediaCue] {
        var pending: [(Double, String)] = []
        for raw in source.replacingOccurrences(of: "\u{FEFF}", with: "").components(separatedBy: "\n") {
            let line = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            if line.isEmpty || line.hasPrefix("[ti:") || line.hasPrefix("[ar:") || line.hasPrefix("[al:") {
                continue
            }
            var stamps: [Double] = []
            var last = 0
            let ns = line as NSString
            let matches = lrcStamp.matches(in: line, range: NSRange(location: 0, length: ns.length))
            for result in matches {
                last = result.range.location + result.range.length
                guard let minutes = int(result, 1, in: line),
                      let seconds = int(result, 2, in: line) else { continue }
                let fractionRaw = string(result, 3, in: line) ?? "0"
                if fractionRaw.count <= 2 {
                    let fraction = Double(fractionRaw.padding(toLength: 2, withPad: "0", startingAt: 0)) ?? 0
                    stamps.append(Double(minutes * 60 + seconds) + fraction / 100)
                } else {
                    let fraction = Double(String(fractionRaw.padding(toLength: 3, withPad: "0", startingAt: 0).prefix(3))) ?? 0
                    stamps.append(Double(minutes * 60 + seconds) + fraction / 1000)
                }
            }
            let text = ns.substring(from: last).trimmingCharacters(in: .whitespaces)
            guard !text.isEmpty else { continue }
            for start in stamps { pending.append((start, text)) }
        }
        pending.sort { $0.0 < $1.0 }
        return pending.enumerated().map { index, item in
            MediaCue(
                start: item.0,
                end: index + 1 < pending.count ? pending[index + 1].0 : .infinity,
                text: item.1
            )
        }
    }

    static func parseCueSource(_ source: String, hint: String = "") -> [MediaCue] {
        let trimmed = source.drop(while: { $0.isWhitespace })
        let lower = hint.lowercased()
        if lower.contains("lrc") || trimmed.range(of: #"^\s*\[\d{1,3}:\d{2}"#, options: .regularExpression) != nil {
            return parseLrc(source)
        }
        let stripped = source.replacingOccurrences(of: "\u{FEFF}", with: "")
        if lower.contains("srt") || stripped.range(of: #"^\s*\d+\s*\n\d{2}:\d{2}:\d{2},"#, options: .regularExpression) != nil {
            return parseSrt(source)
        }
        if lower.contains("uslt") {
            if source.range(of: #"\[\d{1,3}:\d{2}"#, options: .regularExpression) != nil {
                return parseLrc(source)
            }
            let text = source.trimmingCharacters(in: .whitespacesAndNewlines)
            return text.isEmpty ? [] : [MediaCue(start: 0, end: .infinity, text: text)]
        }
        if lower.contains("vtt") || lower.contains("embedded:") || trimmed.hasPrefix("WEBVTT") {
            return parseWebVtt(source)
        }
        if firstMatch(srtBlockTime, in: source) != nil { return parseSrt(source) }
        if source.contains("-->") { return parseWebVtt(source) }
        return parseLrc(source)
    }

    static func activeCueIndex(_ cues: [MediaCue], time: Double) -> Int {
        guard time.isFinite, !cues.isEmpty else { return -1 }
        var found = -1
        for (index, cue) in cues.enumerated() {
            if time + 1e-6 < cue.start { break }
            if time < cue.end { found = index }
        }
        return found
    }

    static func lyricsWindow(_ cues: [MediaCue], time: Double) -> LyricsWindow {
        let index = activeCueIndex(cues, time: time)
        return LyricsWindow(
            previous: index > 0 ? cues[index - 1].text : "",
            current: index >= 0 ? cues[index].text : "",
            next: index >= 0 ? (index + 1 < cues.count ? cues[index + 1].text : "") : (cues.first?.text ?? ""),
            index: index
        )
    }

    static func captionTracks(_ tracks: [CueTrack]) -> [CueTrack] {
        tracks.filter { $0.kind != "danmaku" }
    }

    static func danmakuTracks(_ tracks: [CueTrack]) -> [CueTrack] {
        tracks.filter { $0.kind == "danmaku" }
    }

    static func defaultCueTrack(_ tracks: [CueTrack]) -> CueTrack? {
        let captions = captionTracks(tracks)
        return captions.first(where: { $0.kind == "sidecar" }) ?? captions.first
    }

    static func defaultDanmakuTrack(_ tracks: [CueTrack]) -> CueTrack? {
        danmakuTracks(tracks).first
    }

    static func sidecarExtOf(_ id: String) -> String? {
        guard let match = firstMatch(sidecarId, in: id) else { return nil }
        return string(match, 1, in: id)
    }

    static func isStaticLyrics(_ cues: [MediaCue]) -> Bool {
        cues.count == 1 && cues[0].start == 0 && !cues[0].end.isFinite
    }

    private static func pushCue(_ cues: inout [MediaCue], start: Double, end: Double, text: String) {
        let cleaned = tag.stringByReplacingMatches(in: text, range: NSRange(location: 0, length: (text as NSString).length), withTemplate: "")
            .replacingOccurrences(of: "\r", with: "")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleaned.isEmpty, start.isFinite, start >= 0 else { return }
        let stop = end.isFinite && end > start ? end : start + 0.01
        cues.append(MediaCue(start: start, end: stop, text: cleaned))
    }

    private static func clock(
        _ match: NSTextCheckingResult,
        hours: Int,
        minutes: Int,
        seconds: Int,
        fraction: Int,
        in text: String
    ) -> Double? {
        guard let h = int(match, hours, in: text),
              let m = int(match, minutes, in: text),
              let s = int(match, seconds, in: text),
              let raw = string(match, fraction, in: text) else { return nil }
        let millis = Double(String(raw.padding(toLength: 3, withPad: "0", startingAt: 0).prefix(3))) ?? 0
        return Double(h * 3600 + m * 60 + s) + millis / 1000
    }

    private static func firstMatch(_ regex: NSRegularExpression, in text: String) -> NSTextCheckingResult? {
        regex.firstMatch(in: text, range: NSRange(location: 0, length: (text as NSString).length))
    }

    private static func string(_ match: NSTextCheckingResult, _ index: Int, in text: String) -> String? {
        let range = match.range(at: index)
        guard range.location != NSNotFound else { return nil }
        return (text as NSString).substring(with: range)
    }

    private static func int(_ match: NSTextCheckingResult, _ index: Int, in text: String) -> Int? {
        string(match, index, in: text).flatMap(Int.init)
    }

    private static func fraction(_ match: NSTextCheckingResult, _ index: Int, in text: String, digits: Int) -> Double? {
        guard let raw = string(match, index, in: text) else { return nil }
        let padded = String(raw.padding(toLength: digits, withPad: "0", startingAt: 0).prefix(digits))
        guard let value = Double(padded) else { return nil }
        return value / pow(10, Double(digits))
    }
}

import Foundation

struct DanmakuItem: Equatable, Sendable {
    var time: Double
    var mode: String
    var color: Int
    var text: String
}

enum MediaDanmaku {
    private static let xmlComment = try! NSRegularExpression(
        pattern: #"<d p="([^"]*)"[^>]*>([\s\S]*?)</d>"#
    )
    private static let maxItems = 5000

    static func modeFromBilibili(_ mode: Int) -> String {
        switch mode {
        case 4: return "bottom"
        case 5: return "top"
        default: return "scroll"
        }
    }

    static func modeFromDplayer(_ type: Int) -> String {
        switch type {
        case 1: return "top"
        case 2: return "bottom"
        default: return "scroll"
        }
    }

    static func decodeText(_ raw: String) -> String {
        var text = raw
        if let hex = try? NSRegularExpression(pattern: #"&#x([0-9a-fA-F]+);"#) {
            text = replaceEntities(text, regex: hex) { Int($0, radix: 16) }
        }
        if let dec = try? NSRegularExpression(pattern: #"&#(\d+);"#) {
            text = replaceEntities(text, regex: dec) { Int($0) }
        }
        text = text
            .replacingOccurrences(of: "&lt;", with: "<")
            .replacingOccurrences(of: "&gt;", with: ">")
            .replacingOccurrences(of: "&quot;", with: "\"")
            .replacingOccurrences(of: "&apos;", with: "'")
            .replacingOccurrences(of: "&amp;", with: "&")
        if let tags = try? NSRegularExpression(pattern: #"<[^>]+>"#) {
            text = tags.stringByReplacingMatches(
                in: text,
                range: NSRange(location: 0, length: (text as NSString).length),
                withTemplate: ""
            )
        }
        return text.replacingOccurrences(of: #"\s+"#, with: " ", options: .regularExpression)
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    static func parseBilibiliXml(_ source: String) -> [DanmakuItem] {
        let ns = source as NSString
        let matches = xmlComment.matches(in: source, range: NSRange(location: 0, length: ns.length))
        var items: [DanmakuItem] = []
        for match in matches {
            if items.count >= maxItems { break }
            let fields = ns.substring(with: match.range(at: 1)).split(separator: ",").map(String.init)
            guard let time = Double(fields.first ?? "") else { continue }
            let mode = modeFromBilibili(Int(fields.count > 1 ? fields[1] : "1") ?? 1)
            let color = Int(fields.count > 3 ? fields[3] : "") ?? 0xFFFFFF
            let text = ns.substring(with: match.range(at: 2))
            push(&items, time: time, mode: mode, color: color, text: text)
        }
        return items.sorted { $0.time < $1.time }
    }

    static func parseDanmakuJson(_ source: String) -> [DanmakuItem] {
        guard let data = source.data(using: .utf8),
              let parsed = try? JSONSerialization.jsonObject(with: data) else { return [] }
        let rows: [Any]
        if let array = parsed as? [Any] {
            rows = array
        } else if let obj = parsed as? [String: Any] {
            rows = (obj["data"] as? [Any]) ?? (obj["comments"] as? [Any]) ?? (obj["danmaku"] as? [Any]) ?? []
        } else {
            return []
        }
        var items: [DanmakuItem] = []
        for row in rows {
            if items.count >= maxItems { break }
            if let item = parseRow(row) { items.append(item) }
        }
        return items.sorted { $0.time < $1.time }
    }

    static func parseDanmakuSource(_ source: String, hint: String = "") -> [DanmakuItem] {
        let trimmed = source.trimmingCharacters(in: .whitespacesAndNewlines)
        let lower = hint.lowercased()
        if lower.contains("json") || trimmed.hasPrefix("[") || trimmed.hasPrefix("{") {
            let json = parseDanmakuJson(source)
            if !json.isEmpty || trimmed.hasPrefix("[") || trimmed.hasPrefix("{") { return json }
        }
        return parseBilibiliXml(source)
    }

    private static func parseRow(_ row: Any) -> DanmakuItem? {
        if let array = row as? [Any], array.count >= 5 {
            guard let time = number(array[0]), let text = array[4] as? String, !text.isEmpty else { return nil }
            let type = Int(number(array[1]) ?? 0)
            let color = Int(number(array[2]) ?? 0xFFFFFF)
            return DanmakuItem(time: time, mode: modeFromDplayer(type), color: color & 0xFFFFFF, text: decodeText(text))
        }
        if let obj = row as? [String: Any] {
            guard let time = number(obj["time"] ?? obj["t"] ?? obj["stime"] as Any) else { return nil }
            let text = (obj["text"] as? String) ?? (obj["m"] as? String) ?? (obj["msg"] as? String) ?? ""
            guard !text.isEmpty else { return nil }
            var color = 0xFFFFFF
            if let hex = obj["color"] as? String, hex.hasPrefix("#") {
                color = Int(hex.dropFirst(), radix: 16) ?? 0xFFFFFF
            } else if let value = number(obj["color"] ?? obj["c"] as Any) {
                color = Int(value)
            }
            let modeRaw = obj["mode"] ?? obj["type"] ?? obj["position"]
            let mode: String
            if let name = modeRaw as? String {
                mode = name == "top" || name == "bottom" ? name : "scroll"
            } else if let value = number(modeRaw as Any) {
                let code = Int(value)
                mode = code == 1 || code == 5 ? "top" : code == 2 || code == 4 ? "bottom" : modeFromBilibili(code)
            } else {
                mode = "scroll"
            }
            return DanmakuItem(time: time, mode: mode, color: color & 0xFFFFFF, text: decodeText(text))
        }
        return nil
    }

    private static func push(_ items: inout [DanmakuItem], time: Double, mode: String, color: Int, text: String) {
        let cleaned = decodeText(text)
        guard !cleaned.isEmpty, time.isFinite, time >= 0 else { return }
        items.append(DanmakuItem(time: time, mode: mode, color: color > 0 ? color & 0xFFFFFF : 0xFFFFFF, text: cleaned))
    }

    private static func number(_ value: Any?) -> Double? {
        switch value {
        case let n as Double: return n
        case let n as Int: return Double(n)
        case let n as NSNumber: return n.doubleValue
        case let n as String: return Double(n)
        default: return nil
        }
    }

    private static func replaceEntities(_ source: String, regex: NSRegularExpression, parse: (String) -> Int?) -> String {
        let ns = source as NSString
        let matches = regex.matches(in: source, range: NSRange(location: 0, length: ns.length))
        var result = source
        for match in matches.reversed() {
            guard match.numberOfRanges > 1,
                  let code = parse(ns.substring(with: match.range(at: 1))),
                  let scalar = UnicodeScalar(code) else { continue }
            let range = Range(match.range, in: result)!
            result.replaceSubrange(range, with: String(Character(scalar)))
        }
        return result
    }
}

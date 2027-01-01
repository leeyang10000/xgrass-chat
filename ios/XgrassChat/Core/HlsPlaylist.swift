import Foundation

enum HlsPlaylist {
    static let index = "index.m3u8"
    static let route = "/api/attachment/hls"
    static let durationTag = "#EXT-X-XGRASS-DURATION:"

    static func isSegment(_ name: String) -> Bool {
        name.utf8.count == 12 && name.hasPrefix("seg_") && name.hasSuffix(".ts")
            && name.utf8.dropFirst(4).prefix(5).allSatisfy { (48...57).contains($0) }
    }

    static func durationSeconds(from data: Data) -> Double {
        guard let text = String(data: data, encoding: .utf8) else { return 0 }
        return durationSeconds(from: text)
    }

    static func durationSeconds(from text: String) -> Double {
        var tagged = 0.0
        var extinf = 0.0
        for raw in text.split(whereSeparator: \.isNewline) {
            let line = raw.trimmingCharacters(in: .whitespaces)
            if line.hasPrefix(durationTag) {
                let raw = String(line.dropFirst(durationTag.count)).trimmingCharacters(in: .whitespaces)
                if let value = Double(raw), value.isFinite, value > 0 { tagged = value }
                continue
            }
            guard line.hasPrefix("#EXTINF:") else { continue }
            let payload = line.dropFirst(8)
            let number = payload.split(separator: ",", maxSplits: 1, omittingEmptySubsequences: false).first
                .map { String($0).trimmingCharacters(in: .whitespaces) } ?? ""
            if let value = Double(number), value.isFinite, value > 0 {
                extinf += value
            }
        }
        return max(tagged, extinf)
    }

    // Only the segment name crosses into AVPlayer. The node origin, relay prefix
    // and attachment path are fixed by the session, never by an incoming HTTP request.
    static func localize(_ data: Data) throws -> Data {
        guard let text = String(data: data, encoding: .utf8) else { throw URLError(.cannotParseResponse) }
        let lines = text.split(whereSeparator: \.isNewline)
        guard lines.first == "#EXTM3U" else { throw URLError(.cannotParseResponse) }
        var output = ""
        for line in lines {
            if line.hasPrefix("#") {
                guard !line.contains("URI=") else { throw URLError(.unsupportedURL) }
                output += line + "\n"
                continue
            }
            guard line.hasPrefix(route + "/seg?"),
                  let components = URLComponents(string: String(line)),
                  let name = components.queryItems?.first(where: { $0.name == "name" })?.value,
                  isSegment(name) else { throw URLError(.unsupportedURL) }
            output += name + "\n"
        }
        return Data(output.utf8)
    }
}

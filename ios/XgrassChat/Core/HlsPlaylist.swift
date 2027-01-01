import Foundation

enum HlsPlaylist {
    static let index = "index.m3u8"
    static let route = "/api/attachment/hls"

    static func isSegment(_ name: String) -> Bool {
        name.utf8.count == 12 && name.hasPrefix("seg_") && name.hasSuffix(".ts")
            && name.utf8.dropFirst(4).prefix(5).allSatisfy { (48...57).contains($0) }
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

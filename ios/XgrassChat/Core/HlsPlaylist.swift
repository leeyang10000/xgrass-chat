import Foundation

/// Node HLS playlists rewrite ffmpeg's `seg_XXXXX.ts` names into root-absolute
/// `/api/attachment/hls/seg…` URIs. Desktop hls.js maps those back through
/// `nodeFetch`. Native players resolve them against the HTTP host, which drops a
/// relay prefix such as `/n/<label>` and 401s/404s because AVPlayer also will
/// not send `AVURLAssetHTTPHeaderFieldsKey` on HLS media requests.
enum HlsPlaylist {
    static let apiMarker = "/api/attachment/hls"
    static let resourceScheme = "xgmedia"

    static func isPlaylistPath(_ path: String) -> Bool {
        path.hasSuffix(apiMarker)
    }

    static func absolutize(_ raw: String, origin: String) -> String {
        let prefix = origin.hasSuffix("/") ? String(origin.dropLast()) : origin
        guard !prefix.isEmpty else { return raw }
        var out = ""
        out.reserveCapacity(raw.count + prefix.count)
        var index = raw.startIndex
        while index < raw.endIndex {
            let newline = raw[index...].firstIndex(of: "\n") ?? raw.endIndex
            var line = String(raw[index..<newline])
            let hadCr = line.hasSuffix("\r")
            if hadCr { line.removeLast() }
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix(apiMarker) {
                out.append(prefix)
                out.append(trimmed)
            } else {
                out.append(line)
            }
            if hadCr { out.append("\r") }
            if newline < raw.endIndex { out.append("\n") }
            index = newline == raw.endIndex ? raw.endIndex : raw.index(after: newline)
        }
        return out
    }

    static func customOriginPrefix(realOrigin: String) -> String {
        guard var components = URLComponents(string: realOrigin) else { return realOrigin }
        components.scheme = resourceScheme
        components.query = nil
        components.fragment = nil
        var value = components.string ?? realOrigin
        if value.hasSuffix("/") { value.removeLast() }
        return value
    }

    static func playbackURL(from real: URL) -> URL {
        var components = URLComponents(url: real, resolvingAgainstBaseURL: false) ?? URLComponents()
        components.scheme = resourceScheme
        return components.url ?? real
    }

    static func realURL(from custom: URL, scheme: String) -> URL? {
        var components = URLComponents(url: custom, resolvingAgainstBaseURL: false)
        components?.scheme = scheme
        return components?.url
    }
}

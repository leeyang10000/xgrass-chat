import Foundation

struct DanmakuHit: Equatable, Identifiable, Sendable {
    var id: String
    var name: String
    var from: String
    var size: Int64
    var score: Int
    var packaged: Bool
    var repo: String
    var file: String
}

struct DanmakuSearchResponse: Equatable, Sendable {
    var query: String
    var results: [DanmakuHit]
    var suggested: DanmakuHit?
}

enum DanmakuBoxStatus: Equatable, Sendable {
    case idle, searching, syncing, empty, error, ready
}

enum DanmakuBox {
    static func validTarget(repo: String, file: String) -> Bool {
        repo.range(of: #"^repo\d{3}$"#, options: .regularExpression) != nil
            && file.range(of: #"^\d{2}/[a-fA-F0-9]{32}$"#, options: .regularExpression) != nil
    }

    static func parseSearch(_ raw: JSONValue?) -> DanmakuSearchResponse {
        guard let raw else { return DanmakuSearchResponse(query: "", results: []) }
        let results = raw.objects("results").compactMap(asHit)
        return DanmakuSearchResponse(
            query: raw.str("query"),
            results: results,
            suggested: asHit(raw.obj("suggested") ?? .null)
        )
    }

    static func formatSize(_ bytes: Int64) -> String {
        guard bytes > 0 else { return "" }
        if bytes >= 1024 * 1024 {
            return String(format: "%.1f MB", Double(bytes) / (1024 * 1024))
        }
        if bytes >= 1024 {
            return String(format: "%.1f KB", Double(bytes) / 1024)
        }
        return "\(bytes) B"
    }

    private static func asHit(_ row: JSONValue) -> DanmakuHit? {
        let name = row.str("name").trimmingCharacters(in: .whitespacesAndNewlines)
        let repo = row.str("repo")
        let file = row.str("file")
        guard !name.isEmpty, validTarget(repo: repo, file: file) else { return nil }
        let id = row.str("id")
        return DanmakuHit(
            id: id.isEmpty ? "\(repo)/\(file)" : id,
            name: name,
            from: {
                let value = row.str("from")
                return value.isEmpty ? "未知" : value
            }(),
            size: max(0, row.long("size")),
            score: max(0, row.int("score")),
            packaged: row.bool("package"),
            repo: repo,
            file: file
        )
    }
}

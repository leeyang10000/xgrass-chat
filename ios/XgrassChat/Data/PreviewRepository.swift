import Foundation
import CryptoKit

enum PreviewSource: Equatable {
    case nodeFile(path: String, name: String, mime: String)
    case localFile(PendingAttachment)
    case inlineText(displayName: String, text: String, mime: String)
    case externalImage(url: String, displayName: String)

    var displayName: String {
        switch self {
        case .nodeFile(_, let name, _):
            return name.isEmpty ? "文件" : name
        case .localFile(let file):
            return file.name.isEmpty ? "附件" : file.name
        case .inlineText(let displayName, _, _):
            return displayName
        case .externalImage(_, let displayName):
            return displayName
        }
    }
}

struct PreparedPreview: Equatable {
    var displayName: String
    var kind: String
    var mime: String
    var fileURL: URL? = nil
    var inlineText: String? = nil
    var size: Int64 = 0
    var truncatedText: Bool = false
    var sourcePath: String? = nil
    var archive: ArchiveList? = nil
    var docx: ParsedDocx? = nil
    var xlsx: ParsedXlsx? = nil
    var pptx: ParsedPptx? = nil
}

struct MediaStreamInfo {
    let url: URL
    let headers: [String: String]
    let mime: String
    var hls: Bool = false
    var origin: String = ""
    var pinnedPEM: String? = nil
    var allowsHTTP: Bool = false
}

@MainActor
final class PreviewRepository: ObservableObject {
    static let maxTextChars = 40_000
    static let maxExternalImageBytes = 25 * 1024 * 1024
    private let nodeManager: NodeSessionManager
    private let store: SecureStore
    private let cacheRoot: URL

    init(nodeManager: NodeSessionManager, store: SecureStore) {
        self.nodeManager = nodeManager
        self.store = store
        self.cacheRoot = FileManager.default.temporaryDirectory.appendingPathComponent("xgrass-preview", isDirectory: true)
    }

    func onSessionReset() {
        clearAll()
    }

    func clearAll() {
        try? FileManager.default.removeItem(at: cacheRoot)
    }

    func prepare(_ source: PreviewSource) async throws -> PreparedPreview {
        switch source {
        case .inlineText(let name, let text, let mime): return prepareInline(name, text, mime)
        case .localFile(let file): return try prepareLocal(file)
        case .nodeFile(let path, let name, let mime): return try await prepareNode(path: path, name: name, mime: mime)
        case .externalImage(let url, let name): return try await prepareExternal(url, name: name)
        }
    }

    private func prepareInline(_ name: String, _ text: String, _ mime: String) -> PreparedPreview {
        let kind = PreviewKindClassifier.isSVG(name) ? "text" : PreviewKindClassifier.previewKind(name, mime: mime)
        let truncated = text.count > Self.maxTextChars
        let keepFull = PreviewKindClassifier.isHTML(name) || PreviewKindClassifier.isSVG(name)
        let kept = (keepFull || !truncated) ? text : String(text.prefix(Self.maxTextChars))
        return PreparedPreview(displayName: name, kind: kind, mime: mime,
                               inlineText: kept, size: Int64(text.utf8.count), truncatedText: truncated)
    }

    private func prepareLocal(_ file: PendingAttachment) throws -> PreparedPreview {
        let name = file.name.isEmpty ? "附件" : file.name
        let mime = (file.mime?.isEmpty == false ? file.mime! : "")
        let kind = PreviewKindClassifier.previewKind(name, mime: mime)
        if kind == "archive" {
            let listing = Self.listZip(file.data)
            return PreparedPreview(displayName: name, kind: "archive", mime: mime,
                                   size: Int64(file.data.count), archive: listing)
        }
        if let unsupported = PreviewKindClassifier.archiveFormat(name), !PreviewKindClassifier.isSupportedArchive(unsupported) {
            return PreparedPreview(displayName: name, kind: "file", mime: mime, size: Int64(file.data.count))
        }
        guard file.data.count <= AppConfig.maxDocumentBytes else {
            throw XgrassError.node("文件过大，超过 64 MiB 限制", code: "too_large")
        }
        let url = makeCacheFile(account: "local", node: "local", extra: "local", name: name)
        try file.data.write(to: url, options: .atomic)
        return try buildPrepared(name: name, kind: kind, mime: mime.isEmpty ? PreviewKindClassifier.mimeForExtension(name) : mime,
                                 data: file.data, fileURL: url, sourcePath: nil)
    }

    private func prepareNode(path: String, name: String, mime: String) async throws -> PreparedPreview {
        guard let session = nodeManager.current else {
            throw XgrassError.node("尚未连接节点", code: "not_connected")
        }
        let gen = session.generation
        let displayName = name.isEmpty ? (path as NSString).lastPathComponent : name
        let kind = PreviewKindClassifier.previewKind(displayName, mime: mime)
        let effectiveMime = mime.isEmpty ? PreviewKindClassifier.mimeForExtension(displayName) : mime
        if kind == "audio" || kind == "video" {
            return PreparedPreview(displayName: displayName, kind: kind, mime: effectiveMime, sourcePath: path)
        }
        if kind == "archive" {
            do {
                let listing = try await session.api.archiveList(path: path)
                try ensureCurrent(gen)
                return PreparedPreview(displayName: displayName, kind: "archive", mime: effectiveMime,
                                       sourcePath: path, archive: listing)
            } catch let error as XgrassError {
                if error.isNodeAuthRejected, nodeManager.isCurrent(gen) { nodeManager.reportAuthFailure(gen, status: 401) }
                throw error
            }
        }
        if PreviewKindClassifier.isUnsupportedArchive(displayName) {
            return PreparedPreview(displayName: displayName, kind: "file", mime: effectiveMime, sourcePath: path)
        }
        do {
            let result = try await session.api.fetchAttachment(path: path, maxBytes: AppConfig.maxDocumentBytes)
            try ensureCurrent(gen)
            let account = accountTag()
            let url = makeCacheFile(account: account, node: session.harnessId,
                                    extra: "gen-\(gen)-\(Self.shortHash(path))", name: displayName)
            try result.data.write(to: url, options: .atomic)
            return try buildPrepared(name: displayName, kind: kind,
                                     mime: effectiveMime.isEmpty ? result.contentType : effectiveMime,
                                     data: result.data, fileURL: url, sourcePath: path)
        } catch let error as XgrassError {
            if error.isNodeAuthRejected, nodeManager.isCurrent(gen) { nodeManager.reportAuthFailure(gen, status: 401) }
            throw error
        }
    }

    private func prepareExternal(_ urlString: String, name: String) async throws -> PreparedPreview {
        guard let url = URL(string: urlString), let scheme = url.scheme?.lowercased(),
              scheme == "https" || scheme == "http" else {
            throw XgrassError.node("外部图片地址无效", code: "invalid_url")
        }
        var request = URLRequest(url: url)
        request.setValue("image/*", forHTTPHeaderField: "Accept")
        request.timeoutInterval = 20
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 20
        let data: Data
        let response: URLResponse
        do {
            (data, response) = try await URLSession(configuration: config).data(for: request)
        } catch {
            throw XgrassError.node("无法加载外部图片：\(error.localizedDescription)", code: "network_error", network: true)
        }
        guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            let status = (response as? HTTPURLResponse)?.statusCode ?? 0
            throw XgrassError.node("外部图片加载失败（HTTP \(status)）", status: status, code: "http_\(status)")
        }
        guard data.count <= Self.maxExternalImageBytes else {
            throw XgrassError.node("图片过大", code: "too_large")
        }
        let displayName = name.isEmpty ? (url.lastPathComponent.isEmpty ? "图片" : url.lastPathComponent) : name
        let mime = http.value(forHTTPHeaderField: "Content-Type")?.split(separator: ";").first?.trimmingCharacters(in: .whitespaces) ?? ""
        let fileURL = makeCacheFile(account: accountTag(), node: "external", extra: Self.shortHash(urlString), name: displayName)
        try data.write(to: fileURL, options: .atomic)
        return PreparedPreview(displayName: displayName, kind: "image",
                               mime: mime.isEmpty ? PreviewKindClassifier.mimeForExtension(displayName) : mime,
                               fileURL: fileURL, size: Int64(data.count))
    }

    private func buildPrepared(name: String, kind: String, mime: String, data: Data,
                               fileURL: URL, sourcePath: String?) throws -> PreparedPreview {
        var preview = PreparedPreview(displayName: name, kind: kind, mime: mime,
                                      fileURL: fileURL, size: Int64(data.count), sourcePath: sourcePath)
        switch kind {
        case "text":
            let keepFull = PreviewKindClassifier.isHTML(name) || PreviewKindClassifier.isSVG(name)
            if keepFull {
                let raw = String(decoding: data, as: UTF8.self)
                preview.inlineText = raw
                preview.truncatedText = raw.count > Self.maxTextChars
            } else {
                let raw = String(decoding: data.prefix(Self.maxTextChars * 4 + 4), as: UTF8.self)
                preview.inlineText = String(raw.prefix(Self.maxTextChars))
                preview.truncatedText = raw.count > Self.maxTextChars
            }
        case "docx":
            do { preview.docx = try OfficeParsers.parseDocx(data) }
            catch let error as OoxmlError { throw XgrassError.node(error.message, code: "invalid_office") }
        case "xlsx":
            do { preview.xlsx = try OfficeParsers.parseXlsx(data) }
            catch let error as OoxmlError { throw XgrassError.node(error.message, code: "invalid_office") }
        case "pptx":
            do { preview.pptx = try OfficeParsers.parsePptx(data) }
            catch let error as OoxmlError { throw XgrassError.node(error.message, code: "invalid_office") }
        default: break
        }
        return preview
    }

    func mediaStream(_ source: PreviewSource) async -> MediaStreamInfo? {
        guard let session = nodeManager.current else { return nil }
        switch source {
        case .nodeFile(let path, let name, let mime):
            let kind = PreviewKindClassifier.previewKind(name, mime: mime)
            let hls = kind == "video" || kind == "audio"
            guard let url = session.api.mediaURL(path: path, hls: hls) else { return nil }
            var headers: [String: String] = ["Accept": "*/*"]
            if let token = session.token as String?, !token.isEmpty {
                headers["Authorization"] = "Bearer \(token)"
            }
            if let relay = session.relayAccess, let ticket = try? await relay.ensureToken() {
                headers["X-Xgrass-Relay-Access"] = ticket
            }
            let effective = hls
                ? "application/vnd.apple.mpegurl"
                : (mime.isEmpty ? PreviewKindClassifier.mimeForExtension(name) : mime)
            return MediaStreamInfo(
                url: url,
                headers: headers,
                mime: effective,
                hls: hls,
                origin: session.origin,
                pinnedPEM: session.api.pinnedCertPEM,
                allowsHTTP: session.api.allowsLoopbackHTTP
            )
        case .localFile(let file):
            let url = makeCacheFile(account: "media", node: "local", extra: UUID().uuidString, name: file.name)
            try? file.data.write(to: url, options: .atomic)
            return MediaStreamInfo(url: url, headers: [:], mime: file.mime ?? PreviewKindClassifier.mimeForExtension(file.name))
        case .externalImage(let urlString, let name):
            guard let url = URL(string: urlString) else { return nil }
            return MediaStreamInfo(url: url, headers: [:], mime: PreviewKindClassifier.mimeForExtension(name))
        case .inlineText:
            return nil
        }
    }

    func listCueTracks(path: String?) async -> [CueTrack] {
        guard let path, !path.isEmpty, let session = nodeManager.current else { return [] }
        return (try? await session.api.listCueTracks(path: path)) ?? []
    }

    func fetchCueFile(path: String, id: String) async throws -> String {
        guard let session = nodeManager.current else { return "" }
        return try await session.api.fetchCueFile(path: path, id: id)
    }

    func searchDanmaku(path: String, q: String = "") async throws -> DanmakuSearchResponse {
        guard let session = nodeManager.current else {
            return DanmakuSearchResponse(query: "", results: [])
        }
        return try await session.api.searchDanmaku(path: path, q: q)
    }

    func syncDanmaku(path: String, repo: String, file: String) async throws -> CueTrack {
        guard let session = nodeManager.current else {
            throw XgrassError.node("节点连接已断开", code: "disconnected")
        }
        return try await session.api.syncDanmaku(path: path, repo: repo, file: file)
    }

    private func ensureCurrent(_ gen: Int64) throws {
        guard nodeManager.isCurrent(gen), nodeManager.current?.generation == gen else {
            throw XgrassError(message: "连接已切换，旧请求已取消", code: "stale_connection", aborted: true, stale: true)
        }
    }

    private func makeCacheFile(account: String, node: String, extra: String, name: String) -> URL {
        let dir = cacheRoot
            .appendingPathComponent(Self.safeSegment(account), isDirectory: true)
            .appendingPathComponent(Self.safeSegment(node), isDirectory: true)
            .appendingPathComponent(Self.safeSegment(extra), isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.appendingPathComponent(Self.safeName(name))
    }

    private func accountTag() -> String {
        guard let value = JSONValue.parse(store.snapshot().accountUserJSON),
              let id = value.strOrNull("id"), !id.isEmpty else { return "anon" }
        return id
    }

    private static func safeSegment(_ value: String) -> String {
        let cleaned = value.replacingOccurrences(of: #"[^A-Za-z0-9._-]"#, with: "_", options: .regularExpression)
        return String(cleaned.prefix(80)).isEmpty ? "_" : String(cleaned.prefix(80))
    }

    private static func safeName(_ name: String) -> String {
        let base = name.split(separator: "/").last.map(String.init) ?? name
        let cleaned = base.replacingOccurrences(of: #"[\x00-\x1f<>:\"/\\|?*]"#, with: "_", options: .regularExpression)
            .trimmingCharacters(in: CharacterSet(charactersIn: ". "))
        return String(cleaned.prefix(120)).isEmpty ? "file" : String(cleaned.prefix(120))
    }

    private static func shortHash(_ value: String) -> String {
        String(SHA256.hash(data: Data(value.utf8)).map { String(format: "%02x", $0) }.joined().prefix(16))
    }

    /// Best-effort listing of ZIP central directory for local pending attachments.
    static func listZip(_ data: Data) -> ArchiveList? {
        let bytes = [UInt8](data)
        guard bytes.count >= 22 else { return nil }
        var eocd: Int? = nil
        var i = bytes.count - 22
        let minOffset = max(0, bytes.count - 22 - 65535)
        while i >= minOffset {
            if bytes[i] == 0x50 && bytes[i + 1] == 0x4b && bytes[i + 2] == 0x05 && bytes[i + 3] == 0x06 {
                eocd = i; break
            }
            i -= 1
        }
        guard let eocd else { return nil }
        func le16(_ o: Int) -> Int { Int(bytes[o]) | (Int(bytes[o + 1]) << 8) }
        func le32(_ o: Int) -> Int { Int(bytes[o]) | (Int(bytes[o + 1]) << 8) | (Int(bytes[o + 2]) << 16) | (Int(bytes[o + 3]) << 24) }
        let count = le16(eocd + 10)
        var offset = le32(eocd + 16)
        var entries: [ArchiveEntry] = []
        var truncated = false
        var encrypted = false
        for _ in 0..<count {
            if offset + 46 > bytes.count || le32(offset) != 0x02014b50 { break }
            let flags = le16(offset + 8)
            let compressedSize = le32(offset + 20)
            let uncompressed = le32(offset + 24)
            let nameLen = le16(offset + 28)
            let extraLen = le16(offset + 30)
            let commentLen = le16(offset + 32)
            guard offset + 46 + nameLen <= bytes.count else { break }
            let rawName = String(decoding: Data(bytes[(offset + 46)..<(offset + 46 + nameLen)]), as: UTF8.self)
            offset += 46 + nameLen + extraLen + commentLen
            if flags & 1 != 0 { encrypted = true }
            let directory = rawName.hasSuffix("/")
            let normalized = rawName.replacingOccurrences(of: "\\", with: "/")
            let unsafe = normalized.hasPrefix("/") || normalized.contains("..")
            if entries.count >= AppConfig.maxArchiveEntries { truncated = true; break }
            entries.append(ArchiveEntry(name: rawName, size: Int64(directory ? 0 : uncompressed),
                                        compressedSize: Int64(compressedSize), directory: directory,
                                        unsafe: unsafe, symlink: false))
        }
        return ArchiveList(format: "zip", entries: entries, truncated: truncated, encrypted: encrypted)
    }
}

import Foundation

struct AttachmentResult: Sendable {
    let data: Data
    let contentType: String
    let contentLength: Int64
}

struct ArchiveEntry: Equatable, Sendable {
    let name: String
    let size: Int64
    let compressedSize: Int64?
    let directory: Bool
    let unsafe: Bool
    let symlink: Bool
}

struct ArchiveList: Equatable, Sendable {
    let format: String
    let entries: [ArchiveEntry]
    let truncated: Bool
    let encrypted: Bool
}

/// Node data-plane client bound to one origin, token, certificate pin and
/// optional relay ticket source. One instance per captured session; never
/// re-reads global state.
final class HarnessAPI: @unchecked Sendable {
    let origin: String
    let baseOrigin: String
    let basePath: String
    let token: String?
    let pinnedCertPEM: String?
    let allowsLoopbackHTTP: Bool
    let relayAccess: RelayAccess?
    private let http: HttpClient
    private let streamHttp: HttpClient
    private let exchangeHttp: HttpClient
    private let apiPrefix: String

    init(origin: String, token: String?, pinnedCertPEM: String? = nil,
         allowsLoopbackHTTP: Bool = false, relayAccess: RelayAccess? = nil) throws {
        let normalized = try Self.normalizeOrigin(origin, allowLoopbackHTTP: allowsLoopbackHTTP)
        self.origin = normalized.full
        self.baseOrigin = normalized.baseOrigin
        self.basePath = normalized.basePath
        self.token = token
        self.pinnedCertPEM = pinnedCertPEM
        self.allowsLoopbackHTTP = allowsLoopbackHTTP
        self.relayAccess = relayAccess
        self.apiPrefix = normalized.basePath + "/api/"
        let timeout: TimeInterval = relayAccess != nil ? 30 : 20
        self.http = HttpClient(pinnedPEM: pinnedCertPEM, timeout: timeout, allowsHTTP: allowsLoopbackHTTP)
        self.streamHttp = HttpClient(pinnedPEM: pinnedCertPEM, timeout: timeout, allowsHTTP: allowsLoopbackHTTP, streaming: true)
        self.exchangeHttp = HttpClient(pinnedPEM: pinnedCertPEM, timeout: 20, allowsHTTP: allowsLoopbackHTTP)
    }

    struct NormalizedOrigin {
        let baseOrigin: String
        let basePath: String
        let full: String
    }

    static func normalizeOrigin(_ raw: String, allowLoopbackHTTP: Bool = false) throws -> NormalizedOrigin {
        var trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        while trimmed.hasSuffix("/") { trimmed.removeLast() }
        guard let components = URLComponents(string: trimmed),
              let scheme = components.scheme?.lowercased(),
              let host = components.host, !host.isEmpty else {
            throw XgrassError.node("节点地址无效", code: "invalid_origin")
        }
        if scheme != "https" {
            guard allowLoopbackHTTP, scheme == "http", Loopback.isLoopbackHost(host) else {
                throw XgrassError.node("节点地址必须使用 HTTPS", code: "insecure_origin")
            }
        }
        guard components.query == nil, components.fragment == nil, components.user == nil, components.password == nil else {
            throw XgrassError.node("节点地址无效", code: "invalid_origin")
        }
        var path = components.path
        while path.hasSuffix("/") { path.removeLast() }
        let port = components.port ?? (scheme == "https" ? 443 : 80)
        let hostText = host.contains(":") ? "[\(host)]" : host
        let defaultPort = (scheme == "https" && port == 443) || (scheme == "http" && port == 80)
        let baseOrigin = defaultPort ? "\(scheme)://\(hostText)" : "\(scheme)://\(hostText):\(port)"
        return NormalizedOrigin(baseOrigin: baseOrigin, basePath: path, full: baseOrigin + path)
    }

    private func urlFor(_ path: String) throws -> URL {
        if path.hasPrefix("http://") || path.hasPrefix("https://") || path.hasPrefix("//") {
            throw XgrassError.node("节点请求只接受受控的相对 API 路径", code: "invalid_node_url")
        }
        let normalized = path.hasPrefix("/") ? path : "/" + path
        guard let url = URL(string: origin + normalized) else {
            throw XgrassError.node("节点地址无效", code: "invalid_node_url")
        }
        return url
    }

    private func relayTicket(for path: String, tokenOverride: String?) async throws -> String? {
        guard let relayAccess, tokenOverride == nil else { return nil }
        if path.hasPrefix("/api/node") { return nil }
        do {
            return try await relayAccess.ensureToken()
        } catch let error as ServerError {
            throw XgrassError(message: "无法获取远程访问票据：\(error.message.isEmpty ? "请求失败" : error.message)",
                              status: nil, code: "relay_ticket_failed", network: error.network,
                              source: .relayTicket, phase: .auth,
                              upstreamStatus: error.status, upstreamCode: error.code)
        } catch {
            throw XgrassError(message: "无法获取远程访问票据：\(error.localizedDescription)",
                              code: "relay_ticket_failed", network: true, source: .relayTicket, phase: .auth)
        }
    }

    func getJSON(_ path: String, phase: RequestPhase = .business) async throws -> JSONValue? {
        try await requestJSON("GET", path, body: nil, tokenOverride: nil, extraHeaders: [:], phase: phase)
    }

    func postJSON(_ path: String, body: JSONValue = .object([:]), extraHeaders: [String: String] = [:],
                  timeout: TimeInterval? = nil) async throws -> JSONValue? {
        try await requestJSON("POST", path, body: body, tokenOverride: nil, extraHeaders: extraHeaders, phase: .business, timeout: timeout)
    }

    func requestJSON(_ method: String, _ path: String, body: JSONValue? = nil,
                     tokenOverride: String? = nil, extraHeaders: [String: String] = [:],
                     phase: RequestPhase = .business, timeout: TimeInterval? = nil) async throws -> JSONValue? {
        let url = try urlFor(path)
        var request = URLRequest(url: url)
        request.httpMethod = method
        if let timeout { request.timeoutInterval = timeout }
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        if let tokenOverride {
            request.setValue("Bearer \(tokenOverride)", forHTTPHeaderField: "Authorization")
        } else if let token, !token.isEmpty, path.hasPrefix("/api/") || path == "/api" {
            request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        }
        for (name, value) in extraHeaders {
            request.setValue(value, forHTTPHeaderField: name)
        }
        if let ticket = try await relayTicket(for: path, tokenOverride: tokenOverride) {
            request.setValue(ticket, forHTTPHeaderField: "X-Xgrass-Relay-Access")
        }
        if let body {
            request.httpBody = body.data()
            request.setValue("application/json; charset=utf-8", forHTTPHeaderField: "Content-Type")
        } else if ["POST", "PUT", "PATCH"].contains(method) {
            request.httpBody = Data("{}".utf8)
            request.setValue("application/json; charset=utf-8", forHTTPHeaderField: "Content-Type")
        }
        let response: HTTPResponseData
        do {
            let client = (timeout ?? 0) > 20 ? streamHttp : http
            response = try await client.send(request)
        } catch let error as XgrassError {
            var mapped = error
            if error.network || error.certificate { mapped.phase = phase }
            throw mapped
        }
        let text = String(data: response.body, encoding: .utf8) ?? ""
        guard (200..<300).contains(response.status) else {
            throw Self.errorFromResponse(response.status, text: text, phase: phase)
        }
        if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return nil }
        guard let payload = JSONValue.parse(response.body) else {
            throw XgrassError.node("节点返回了无法解析的 JSON", status: response.status, code: "invalid_response", phase: phase)
        }
        return payload
    }

    func fetchMeta(phase: RequestPhase = .auth) async throws -> NodeMeta {
        guard let payload = try await requestJSON("GET", "/api/meta", phase: phase) else {
            throw XgrassError.node("节点 meta 响应无效", code: "invalid_meta", phase: phase)
        }
        return try Self.validateMeta(payload)
    }

    func createKey(name: String, token customToken: String? = nil) async throws -> CreatedNodeKey {
        var body: JSONValue = ["name": .string(name)]
        if let customToken, !customToken.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            body.set("token", .string(customToken.trimmingCharacters(in: .whitespacesAndNewlines)))
        }
        guard let payload = try await requestJSON("POST", "/api/keys", body: body) else {
            throw XgrassError.node("节点返回的创建 API Key 响应无效", code: "invalid_response")
        }
        guard let value = payload.strOrNull("token"), !value.isEmpty else {
            throw XgrassError.node("节点返回的创建 API Key 响应缺少 token", code: "invalid_response")
        }
        guard let key = payload.obj("key"), let id = key.strOrNull("id"), !id.isEmpty,
              let keyName = key.strOrNull("name"), !keyName.isEmpty else {
            throw XgrassError.node("节点返回的创建 API Key 响应缺少 key", code: "invalid_response")
        }
        return CreatedNodeKey(id: id, name: keyName, token: value)
    }

    /// Authenticated GET for small binary payloads (app logos). Same bearer, relay ticket, certificate
    /// pin, no-redirect and error-phase handling as `requestJSON`; non-2xx statuses are returned, not thrown,
    /// so callers can map 400/404 themselves. The body is capped after download (the payloads are tiny).
    func getBinary(_ path: String, accept: String, maxBytes: Int,
                   phase: RequestPhase = .business) async throws -> HTTPResponseData {
        let url = try urlFor(path)
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.setValue(accept, forHTTPHeaderField: "Accept")
        if let token, !token.isEmpty, path.hasPrefix("/api/") {
            request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        }
        if let ticket = try await relayTicket(for: path, tokenOverride: nil) {
            request.setValue(ticket, forHTTPHeaderField: "X-Xgrass-Relay-Access")
        }
        let response: HTTPResponseData
        do {
            response = try await http.send(request)
        } catch let error as XgrassError {
            var mapped = error
            if error.network || error.certificate { mapped.phase = phase }
            throw mapped
        }
        if response.body.count > maxBytes {
            throw XgrassError.node("响应过大", status: response.status, code: "too_large", phase: phase)
        }
        return response
    }

    /// Credential-free one-time apps launch exchange (no bearer/relay/cookie/redirect/retry).
    func postLaunchExchange(ticket: String, parentOrigin: String, httpOrigin: String?) async throws -> HTTPResponseData {
        let url = try urlFor("/apps/__launch/exchange")
        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.setValue("application/json; charset=utf-8", forHTTPHeaderField: "Content-Type")
        if let httpOrigin { request.setValue(httpOrigin, forHTTPHeaderField: "Origin") }
        request.httpBody = JSONValue.obj([("ticket", .string(ticket)), ("parent_origin", .string(parentOrigin))]).data()
        return try await exchangeHttp.send(request)
    }

    func fetchBytes(_ path: String, accept: String = "*/*", maxBytes: Int = 8 * 1024 * 1024) async throws -> Data {
        let url = try urlFor(path)
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.setValue(accept, forHTTPHeaderField: "Accept")
        if let token, !token.isEmpty { request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        if let ticket = try await relayTicket(for: path, tokenOverride: nil) {
            request.setValue(ticket, forHTTPHeaderField: "X-Xgrass-Relay-Access")
        }
        let response: HTTPResponseData
        do {
            response = try await http.send(request)
        } catch let error as XgrassError {
            var mapped = error
            if mapped.network || mapped.certificate { mapped.phase = .attachment }
            throw mapped
        }
        let text = String(data: response.body, encoding: .utf8) ?? ""
        guard (200..<300).contains(response.status) else {
            throw Self.errorFromResponse(response.status, text: text, phase: .attachment)
        }
        if response.body.count > maxBytes {
            throw XgrassError.node("文件过大", code: "too_large", phase: .attachment)
        }
        return response.body
    }

    func fetchAttachment(path: String, maxBytes: Int = AppConfig.maxDocumentBytes, range: String? = nil) async throws -> AttachmentResult {
        var components = URLComponents(url: try urlFor("/api/attachment"), resolvingAgainstBaseURL: false)!
        components.queryItems = [URLQueryItem(name: "path", value: path)]
        guard let url = components.url else { throw XgrassError.node("附件地址无效", code: "invalid_attachment_path") }
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.setValue("*/*", forHTTPHeaderField: "Accept")
        if let token, !token.isEmpty { request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        if let range { request.setValue(range, forHTTPHeaderField: "Range") }
        if let ticket = try await relayTicket(for: "/api/attachment", tokenOverride: nil) {
            request.setValue(ticket, forHTTPHeaderField: "X-Xgrass-Relay-Access")
        }
        let response: HTTPResponseData
        do {
            response = try await http.send(request)
        } catch let error as XgrassError {
            var mapped = error
            if mapped.network || mapped.certificate { mapped.phase = .attachment }
            throw mapped
        }
        let text = String(data: response.body, encoding: .utf8) ?? ""
        if response.status == 416 {
            throw XgrassError.node("请求范围无效", status: 416, code: "range_not_satisfiable", phase: .attachment)
        }
        guard (200..<300).contains(response.status) else {
            throw Self.errorFromResponse(response.status, text: text, phase: .attachment)
        }
        if response.body.count > maxBytes {
            throw XgrassError.node("文件过大", code: "too_large", phase: .attachment)
        }
        let declared = Int64(response.headers.first { $0.key.lowercased() == "content-length" }?.value ?? "") ?? -1
        if declared > Int64(maxBytes) {
            throw XgrassError.node("文件过大", code: "too_large", phase: .attachment)
        }
        let contentType = response.headers.first { $0.key.lowercased() == "content-type" }?.value ?? "application/octet-stream"
        return AttachmentResult(data: response.body, contentType: contentType,
                                contentLength: declared >= 0 ? declared : Int64(response.body.count))
    }

    func downloadToFile(path: String, maxBytes: Int = AppConfig.maxDocumentBytes) async throws -> URL {
        let result = try await fetchAttachment(path: path, maxBytes: maxBytes)
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("xgrass-preview", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent(UUID().uuidString)
        try result.data.write(to: url, options: .atomic)
        return url
    }

    func hlsRequest(path: String, segment: String?) async throws -> URLRequest {
        let route = HlsPlaylist.route + (segment == nil ? "" : "/seg")
        var components = URLComponents(url: try urlFor(route), resolvingAgainstBaseURL: false)
        components?.queryItems = [URLQueryItem(name: "path", value: path)]
        if let segment { components?.queryItems?.append(URLQueryItem(name: "name", value: segment)) }
        // Axum decodes a literal plus in the query as a space.
        let query = components?.percentEncodedQuery?.replacingOccurrences(of: "+", with: "%2B")
        components?.percentEncodedQuery = query
        guard let url = components?.url else { throw URLError(.badURL) }
        var request = URLRequest(url: url)
        if let token, !token.isEmpty { request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        if let ticket = try await relayTicket(for: route, tokenOverride: nil) {
            request.setValue(ticket, forHTTPHeaderField: "X-Xgrass-Relay-Access")
        }
        return request
    }

    func cuesURL(path: String) -> URL? {
        var components = URLComponents(string: origin + "/api/attachment/cues")
        components?.queryItems = [URLQueryItem(name: "path", value: path)]
        return components?.url
    }

    func cueFileURL(path: String, id: String) -> URL? {
        var components = URLComponents(string: origin + "/api/attachment/cues/file")
        components?.queryItems = [
            URLQueryItem(name: "path", value: path),
            URLQueryItem(name: "id", value: id),
        ]
        return components?.url
    }

    func danmakuSearchURL(path: String, q: String = "") -> URL? {
        var components = URLComponents(string: origin + "/api/attachment/danmaku/search")
        var items = [URLQueryItem(name: "path", value: path)]
        let trimmed = q.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty { items.append(URLQueryItem(name: "q", value: trimmed)) }
        components?.queryItems = items
        return components?.url
    }

    func searchDanmaku(path: String, q: String = "") async throws -> DanmakuSearchResponse {
        guard let url = danmakuSearchURL(path: path, q: q) else {
            throw XgrassError.node("弹幕搜索地址无效", code: "invalid_attachment_path", phase: .attachment)
        }
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        if let token, !token.isEmpty { request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        if let ticket = try await relayTicket(for: "/api/attachment/danmaku/search", tokenOverride: nil) {
            request.setValue(ticket, forHTTPHeaderField: "X-Xgrass-Relay-Access")
        }
        let response: HTTPResponseData
        do {
            response = try await http.send(request)
        } catch let error as XgrassError {
            var mapped = error
            if error.network || error.certificate { mapped.phase = .attachment }
            throw mapped
        }
        let text = String(data: response.body, encoding: .utf8) ?? ""
        guard (200..<300).contains(response.status) else {
            throw Self.errorFromResponse(response.status, text: text, phase: .attachment)
        }
        return DanmakuBox.parseSearch(JSONValue.parse(response.body))
    }

    func syncDanmaku(path: String, repo: String, file: String) async throws -> CueTrack {
        guard DanmakuBox.validTarget(repo: repo, file: file) else {
            throw XgrassError.node("弹幕下载目标无效", code: "invalid_danmaku_target", phase: .attachment)
        }
        guard let payload = try await requestJSON(
            "POST",
            "/api/attachment/danmaku/sync",
            body: JSONValue.obj([
                ("path", .string(path)),
                ("repo", .string(repo)),
                ("file", .string(file)),
            ]),
            phase: .attachment
        ) else {
            throw XgrassError.node("弹幕同步响应无效", code: "invalid_response", phase: .attachment)
        }
        guard let track = parseCueTrack(payload.obj("track") ?? .null) else {
            throw XgrassError.node("弹幕写入失败", code: "danmaku_write", phase: .attachment)
        }
        return track
    }

    func listCueTracks(path: String) async throws -> [CueTrack] {
        guard let url = cuesURL(path: path) else { return [] }
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        if let token, !token.isEmpty { request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        if let ticket = try await relayTicket(for: "/api/attachment/cues", tokenOverride: nil) {
            request.setValue(ticket, forHTTPHeaderField: "X-Xgrass-Relay-Access")
        }
        let response: HTTPResponseData
        do {
            response = try await http.send(request)
        } catch let error as XgrassError {
            var mapped = error
            if error.network || error.certificate { mapped.phase = .attachment }
            throw mapped
        }
        if response.status == 404 || response.status == 415 { return [] }
        let text = String(data: response.body, encoding: .utf8) ?? ""
        guard (200..<300).contains(response.status) else {
            throw Self.errorFromResponse(response.status, text: text, phase: .attachment)
        }
        guard let payload = JSONValue.parse(response.body) else { return [] }
        return payload.objects("tracks").compactMap(parseCueTrack)
    }

    private func parseCueTrack(_ item: JSONValue) -> CueTrack? {
        let id = item.str("id")
        let kind = item.str("kind")
        guard !id.isEmpty, kind == "sidecar" || kind == "embedded" || kind == "danmaku" else { return nil }
        let lang = item.strOrNull("lang")
        return CueTrack(
            id: id,
            kind: kind,
            label: item.str("label").isEmpty ? id : item.str("label"),
            lang: (lang?.isEmpty == false) ? lang : nil
        )
    }

    func fetchCueFile(path: String, id: String) async throws -> String {
        guard let url = cueFileURL(path: path, id: id) else {
            throw XgrassError.node("字幕地址无效", code: "invalid_attachment_path")
        }
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.setValue("text/plain", forHTTPHeaderField: "Accept")
        if let token, !token.isEmpty { request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        if let ticket = try await relayTicket(for: "/api/attachment/cues/file", tokenOverride: nil) {
            request.setValue(ticket, forHTTPHeaderField: "X-Xgrass-Relay-Access")
        }
        let response = try await http.send(request)
        let text = String(data: response.body, encoding: .utf8) ?? ""
        guard (200..<300).contains(response.status) else {
            throw Self.errorFromResponse(response.status, text: text, phase: .attachment)
        }
        if response.body.count > AppConfig.maxCueBytes {
            throw XgrassError.node("字幕文件过大", code: "too_large", phase: .attachment)
        }
        return text
    }

    func archiveList(path: String) async throws -> ArchiveList {
        var components = URLComponents(url: try urlFor("/api/attachment/archive"), resolvingAgainstBaseURL: false)!
        components.queryItems = [URLQueryItem(name: "path", value: path)]
        var request = URLRequest(url: components.url!)
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        if let token, !token.isEmpty { request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        if let ticket = try await relayTicket(for: "/api/attachment/archive", tokenOverride: nil) {
            request.setValue(ticket, forHTTPHeaderField: "X-Xgrass-Relay-Access")
        }
        let response = try await http.send(request)
        let text = String(data: response.body, encoding: .utf8) ?? ""
        guard (200..<300).contains(response.status),
              let payload = JSONValue.parse(response.body) else {
            throw Self.errorFromResponse(response.status, text: text, phase: .attachment)
        }
        let entries = payload.objects("entries").map { e in
            ArchiveEntry(name: e.str("name"), size: e.long("size"),
                         compressedSize: e.longOrNull("compressedSize"),
                         directory: e.bool("directory"), unsafe: e.bool("unsafe"),
                         symlink: e.bool("symlink"))
        }
        return ArchiveList(format: payload.str("format"), entries: entries,
                           truncated: payload.bool("truncated"), encrypted: payload.bool("encrypted"))
    }

    /// Subscribe to `/api/events`. Reconnects with 0.5s→10s capped backoff;
    /// 401/403 stop retrying and report `unauthorized`/`forbidden`.
    func subscribeEvents(
        onStatus: @escaping @Sendable (String) -> Void,
        onReconnected: @escaping @Sendable () async -> Void,
        onEvent: @escaping @Sendable (ChatEvent) async -> Void
    ) -> Task<Void, Never> {
        Task.detached { [streamHttp] in
            let backoff: [UInt64] = [500, 1000, 2000, 4000, 8000, 10000]
            var attempt = 0
            var everOpened = false
            while !Task.isCancelled {
                var stop = false
                do {
                    let url = try self.urlFor("/api/events")
                    var request = URLRequest(url: url)
                    request.timeoutInterval = 0
                    request.setValue("text/event-stream", forHTTPHeaderField: "Accept")
                    if let token = self.token, !token.isEmpty { request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
                    if let ticket = try await self.relayTicket(for: "/api/events", tokenOverride: nil) {
                        request.setValue(ticket, forHTTPHeaderField: "X-Xgrass-Relay-Access")
                    }
                    let (bytes, response) = try await streamHttp.bytes(for: request)
                    if response.statusCode == 401 { onStatus("unauthorized"); stop = true }
                    else if response.statusCode == 403 { onStatus("forbidden"); stop = true }
                    else if !(200..<300).contains(response.statusCode) {
                        onStatus("reconnecting")
                    } else {
                        attempt = 0
                        // First open loads history via `onStatus("open")`. Calling
                        // onReconnected here too raced a second /api/history GET and
                        // could 401 before the session was marked open (Android skips
                        // calibration until a reconnect).
                        if everOpened {
                            await onReconnected()
                            if Task.isCancelled { return }
                        }
                        everOpened = true
                        onStatus("open")
                        let parser = SseParser()
                        var buffer: [UInt8] = []
                        buffer.reserveCapacity(4096)
                        for try await byte in bytes {
                            if Task.isCancelled { return }
                            buffer.append(byte)
                            if byte == 0x0A || byte == 0x0D {
                                let frames = parser.push(buffer)
                                buffer.removeAll(keepingCapacity: true)
                                for frame in frames {
                                    if let event = parseSseChatEvent(frame) { await onEvent(event) }
                                }
                            }
                        }
                        let tail = parser.push(buffer)
                        let final = tail + parser.finish()
                        for frame in final {
                            if let event = parseSseChatEvent(frame) { await onEvent(event) }
                        }
                        if !Task.isCancelled { onStatus("reconnecting") }
                    }
                } catch let error as XgrassError {
                    if Task.isCancelled { return }
                    if error.isNodeAuthRejected { onStatus("unauthorized"); stop = true }
                    else if error.isNodeForbidden { onStatus("forbidden"); stop = true }
                    else if error.source == .relayTicket,
                            let status = error.upstreamStatus, status == 401 || status == 403 {
                        onStatus("reconnecting"); stop = true
                    } else { onStatus("reconnecting") }
                } catch {
                    if Task.isCancelled { return }
                    onStatus("reconnecting")
                }
                if stop || Task.isCancelled { return }
                let delayMs = backoff[min(attempt, backoff.count - 1)]
                attempt += 1
                try? await Task.sleep(nanoseconds: delayMs * 1_000_000)
            }
        }
    }

    func archiveList(path: String, for session: HarnessAPI) async throws -> ArchiveList {
        try await session.archiveList(path: path)
    }

    static func validateMeta(_ payload: JSONValue) throws -> NodeMeta {
        let protocolVersion = payload.int("protocol_version", -1)
        guard protocolVersion == 1 else {
            let reported = payload.strOrNull("protocol_version") ?? "\(protocolVersion)"
            throw XgrassError.node("节点协议版本不兼容：需要 1，节点返回 \(reported)", code: "protocol_mismatch")
        }
        let harnessId = payload.strOrNull("harness_id") ?? ""
        guard !harnessId.isEmpty else {
            throw XgrassError.node("节点 meta 缺少 harness_id", code: "invalid_meta")
        }
        var caps: [String: Bool] = [:]
        if let object = payload.obj("capabilities")?.objectValue {
            for (key, value) in object { caps[key] = value.boolValue ?? false }
        }
        return NodeMeta(harnessId: harnessId, protocolVersion: protocolVersion, capabilities: caps,
                        provider: payload.str("provider"), model: payload.str("model"),
                        workdir: payload.str("workdir"), thinking: payload.str("thinking"),
                        permission: payload.str("permission"), schedules: payload.int("schedules"), raw: payload)
    }

    static func errorFromResponse(_ status: Int, text: String, phase: RequestPhase) -> XgrassError {
        let payload = JSONValue.parse(text)
        let message = payload?.strOrNull("message") ?? payload?.strOrNull("error")
            ?? text.trimmingCharacters(in: .whitespacesAndNewlines)
        let code = payload?.strOrNull("code") ?? "http_\(status)"
        return XgrassError(message: message.isEmpty ? "HTTP \(status)" : String(message.prefix(300)),
                           status: status, code: code, source: .node, phase: phase)
    }
}

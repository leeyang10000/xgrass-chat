import Foundation

/// Shared Server control-plane client for `/v1` endpoints. Uses Bearer session
/// only (never browser cookies), always identifies itself as iOS, rejects
/// redirects and never automatically retries writes.
final class ServerAPI {
    private let base: String
    private var bearer: String?
    private let allowsHTTP: Bool
    private let http: HttpClient
    var clientInstallCredential: String?

    init(baseURL: String, bearer: String? = nil, allowsHTTP: Bool = false,
         clientInstallCredential: String? = nil) throws {
        self.base = try Self.normalizeBaseURL(baseURL, allowsHTTP: allowsHTTP)
        self.bearer = bearer
        self.allowsHTTP = allowsHTTP
        self.clientInstallCredential = clientInstallCredential
        self.http = HttpClient(timeout: 20, allowsHTTP: allowsHTTP)
    }

    func setBearer(_ token: String?) { bearer = token }

    func register(email: String, password: String, inviteCode: String) async throws -> ServerAuth {
        var body = Self.authClientBody(email: email, password: password)
        body.set("invite_code", .string(inviteCode.trimmingCharacters(in: .whitespacesAndNewlines)))
        if let credential = clientInstallCredential, !credential.isEmpty {
            body.set("client_install", .string(credential))
        }
        let payload = try await request("POST", "/v1/auth/register", body: body, auth: false) ?? .object([:])
        return try parseAuth(payload)
    }

    func login(email: String, password: String) async throws -> ServerAuth {
        var body = Self.authClientBody(email: email, password: password)
        if let credential = clientInstallCredential, !credential.isEmpty {
            body.set("client_install", .string(credential))
        }
        let payload = try await request("POST", "/v1/auth/login", body: body, auth: false) ?? .object([:])
        return try parseAuth(payload)
    }

    /// Body `client` must be a name the deployed Server already treats as Bearer
    /// (`desktop`). Header `X-Xgrass-Client: ios` still lets current servers
    /// record the installation as iOS. Sending `client: ios` against an older
    /// production build issues a cookie/CSRF web session with no token.
    static func authClientBody(email: String, password: String) -> JSONValue {
        ["email": .string(email.trimmingCharacters(in: .whitespacesAndNewlines)),
         "password": .string(password),
         "client": .string("desktop")]
    }

    func health() async -> HealthResult {
        guard let url = URL(string: base + "/health") else {
            return HealthResult(ok: false, latencyMs: 0, error: "Server 地址无效")
        }
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.timeoutInterval = 5
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.setValue("ios", forHTTPHeaderField: "X-Xgrass-Client")
        let started = Date()
        do {
            let response = try await HttpClient(timeout: 5, allowsHTTP: allowsHTTP).send(request)
            let elapsed = Int64(Date().timeIntervalSince(started) * 1000)
            guard response.status == 200 else {
                return HealthResult(ok: false, latencyMs: elapsed, error: "Server 健康检查返回 HTTP \(response.status)")
            }
            guard let payload = JSONValue.parse(response.body), payload.bool("ok") else {
                return HealthResult(ok: false, latencyMs: elapsed, error: "Server 健康检查响应无效")
            }
            return HealthResult(ok: true, latencyMs: elapsed, error: nil)
        } catch {
            let elapsed = Int64(Date().timeIntervalSince(started) * 1000)
            return HealthResult(ok: false, latencyMs: elapsed, error: error.localizedDescription)
        }
    }

    func me() async throws -> ServerMe {
        let payload = try await request("GET", "/v1/auth/me") ?? .object([:])
        guard let user = payload.obj("user") else { throw ServerError(message: "会话响应缺少用户", code: "invalid_response") }
        let session = payload.obj("session") ?? .object([:])
        return ServerMe(user: parseUser(user), sessionId: session.str("id"), kind: session.str("kind"))
    }

    func logout() async throws {
        defer { bearer = nil }
        _ = try await request("POST", "/v1/auth/logout", body: .object([:]))
    }

    func listKeys() async throws -> [ClaimedKey] {
        let payload = try await request("GET", "/v1/keys") ?? .object([:])
        return payload.objects("keys").map(parseClaimedKey)
    }

    func claimKey(_ apiKey: String) async throws -> ClaimedKey {
        let payload = try await request("POST", "/v1/keys/claim",
                                        body: ["api_key": .string(apiKey.trimmingCharacters(in: .whitespacesAndNewlines))])
            ?? .object([:])
        guard let key = payload.obj("key") else {
            throw ServerError(message: "认领响应缺少 key", code: "invalid_response")
        }
        return parseClaimedKey(key)
    }

    func registerDevice(deviceId: String, pushProvider: String, pushToken: String? = nil) async throws -> DeviceInfo {
        var body: JSONValue = ["platform": "ios", "device_id": .string(deviceId),
                               "push_provider": .string(pushProvider)]
        if pushProvider == "fcm", let pushToken, !pushToken.isEmpty {
            body.set("push_token", .string(pushToken))
        }
        let payload = try await request("POST", "/v1/devices", body: body) ?? .object([:])
        guard let deviceValue = payload.obj("device") ?? Optional(payload) else {
            throw ServerError(message: "设备注册响应无效", code: "invalid_response")
        }
        return parseDevice(deviceValue)
    }

    func listDevices() async throws -> [DeviceInfo] {
        let payload = try await request("GET", "/v1/devices") ?? .object([:])
        return payload.objects("devices").map(parseDevice)
    }

    func deleteDevice(id: String) async throws {
        _ = try await request("DELETE", "/v1/devices/\(Self.encodeComponent(id))")
    }

    func deviceNotifications(id: String) async throws -> NotificationPrefs {
        let payload = try await request("GET", "/v1/devices/\(Self.encodeComponent(id))/notifications") ?? .object([:])
        guard let prefs = payload.obj("preferences") else {
            throw ServerError(message: "通知偏好响应无效", code: "invalid_response")
        }
        return decodePrefs(prefs)
    }

    func setDeviceNotifications(id: String, prefs: NotificationPrefs) async throws -> NotificationPrefs {
        let body = prefs.jsonValue
        let payload = try await request("PUT", "/v1/devices/\(Self.encodeComponent(id))/notifications", body: body) ?? .object([:])
        guard let value = payload.obj("preferences") else {
            throw ServerError(message: "通知偏好响应无效", code: "invalid_response")
        }
        return decodePrefs(value)
    }

    func createRelaySession(harnessId: String, keyId: String) async throws -> RelaySessionCreated {
        let payload = try await request("POST", "/v1/relay/sessions",
                                        body: ["harness_id": .string(harnessId), "key_id": .string(keyId)])
            ?? .object([:])
        let id = payload.str("id")
        let token = payload.str("access_token")
        guard !id.isEmpty, !token.isEmpty else {
            throw ServerError(message: "relay session missing id or access_token", code: "invalid_response")
        }
        return RelaySessionCreated(id: id, accessToken: token, expiresAt: payload.strOrNull("expires_at"),
                                   renewAfter: payload.strOrNull("renew_after"))
    }

    func renewRelaySession(id: String) async throws -> RelaySessionRenewed {
        let payload = try await request("POST", "/v1/relay/sessions/\(Self.encodeComponent(id))/renew", body: .object([:]))
            ?? .object([:])
        let token = payload.str("access_token")
        guard !token.isEmpty else {
            throw ServerError(message: "relay renewal missing access_token", code: "invalid_response")
        }
        return RelaySessionRenewed(id: id, accessToken: token, expiresAt: payload.strOrNull("expires_at"),
                                   renewAfter: payload.strOrNull("renew_after"))
    }

    func endRelaySession(id: String) async throws {
        _ = try await request("DELETE", "/v1/relay/sessions/\(Self.encodeComponent(id))")
    }

    private func request(_ method: String, _ path: String, body: JSONValue? = nil, auth: Bool = true) async throws -> JSONValue? {
        guard let url = URL(string: base + path) else {
            throw ServerError(message: "Server 地址无效", code: "invalid_server_url")
        }
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.setValue("ios", forHTTPHeaderField: "X-Xgrass-Client")
        if auth, let bearer, !bearer.isEmpty {
            request.setValue("Bearer \(bearer)", forHTTPHeaderField: "Authorization")
        }
        if let credential = clientInstallCredential, !credential.isEmpty {
            request.setValue(credential, forHTTPHeaderField: "X-Xgrass-Client-Install")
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
            response = try await http.send(request)
        } catch let error as XgrassError {
            throw ServerError(message: error.message, code: error.code, network: error.network)
        }
        let payload = JSONValue.parse(response.body)
        guard (200..<300).contains(response.status) else {
            let message = payload?.strOrNull("message") ?? payload?.strOrNull("error")
                ?? String(data: response.body, encoding: .utf8).flatMap { $0.isEmpty ? nil : $0 }
                ?? "HTTP \(response.status)"
            let code = payload?.strOrNull("code") ?? "http_\(response.status)"
            throw ServerError(message: message, status: response.status, code: code)
        }
        if response.body.isEmpty { return nil }
        return payload
    }

    func parseAuth(_ payload: JSONValue) throws -> ServerAuth {
        let token = [payload.strOrNull("token"), payload.strOrNull("access_token"), payload.obj("session")?.strOrNull("token")]
            .compactMap { $0 }.first { !$0.isEmpty }
        guard let token else {
            let hasWebSession = payload.obj("user") != nil || payload.has("csrf_token")
                || !(payload.strOrNull("session_id") ?? "").isEmpty || payload.obj("session") != nil
            if hasWebSession {
                throw ServerError(message: "当前 Server 按网页会话签发，需要支持原生客户端的 Server", code: "web_session_not_supported")
            }
            throw ServerError(message: "Server 未返回 Bearer session", code: "invalid_response")
        }
        guard let userValue = payload.obj("user") else {
            throw ServerError(message: "登录响应缺少用户", code: "invalid_response")
        }
        let credential = payload.strOrNull("client_credential")
        if let credential, !credential.isEmpty { clientInstallCredential = credential }
        return ServerAuth(user: parseUser(userValue), token: token, sessionId: payload.str("session_id"),
                          expiresAt: payload.str("expires_at"), clientCredential: credential)
    }

    private func parseUser(_ o: JSONValue) -> ServerUser {
        ServerUser(id: o.str("id"), email: o.str("email"), createdAt: o.str("created_at"), role: o.str("role", "user"))
    }

    private func parseClaimedKey(_ o: JSONValue) -> ClaimedKey {
        ClaimedKey(id: o.str("id"), name: o.str("name"), harnessId: o.str("harness_id"), token: o.str("token"),
                   lastSeen: o.strOrNull("last_seen"), local: o.bool("local"),
                   harnessName: o.strOrNull("harness_name"), relayStatus: o.strOrNull("relay_status"),
                   relayEndpoint: o.strOrNull("relay_endpoint"), relayPolicyEpoch: o.long("relay_policy_epoch"))
    }

    private func parseDevice(_ o: JSONValue) -> DeviceInfo {
        DeviceInfo(id: o.str("id", o.str("device_id")), platform: o.str("platform", "ios"),
                   deviceId: o.str("device_id"), pushProvider: o.str("push_provider", o.str("provider", "none")),
                   lastSeen: o.strOrNull("last_seen"))
    }

    private func decodePrefs(_ o: JSONValue) -> NotificationPrefs {
        NotificationPrefs(chatDone: o.bool("chat_done", true),
                          scheduleReminder: o.bool("schedule_reminder", true),
                          approvalAsk: o.bool("approval_ask", true))
    }

    static func normalizeBaseURL(_ raw: String, allowsHTTP: Bool = false) throws -> String {
        var trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        while trimmed.hasSuffix("/") { trimmed.removeLast() }
        guard let components = URLComponents(string: trimmed),
              let scheme = components.scheme?.lowercased(),
              let host = components.host, !host.isEmpty else {
            throw ServerError(message: "Server 地址无效", code: "invalid_server_url")
        }
        if scheme != "https" {
            guard allowsHTTP, scheme == "http", Loopback.isLoopbackHost(host) else {
                throw ServerError(message: "Server 地址只支持 https" + (allowsHTTP ? "（明文例外仅限 debug 回环）" : ""),
                                  code: "invalid_server_url")
            }
        }
        guard (components.path.isEmpty || components.path == "/") && components.query == nil && components.fragment == nil else {
            throw ServerError(message: "Server 地址只支持 origin", code: "invalid_server_url")
        }
        let port = components.port ?? (scheme == "https" ? 443 : 80)
        let hostText = host.contains(":") ? "[\(host)]" : host
        let defaultPort = (scheme == "https" && port == 443) || (scheme == "http" && port == 80)
        return defaultPort ? "\(scheme)://\(hostText)" : "\(scheme)://\(hostText):\(port)"
    }

    static func encodeComponent(_ value: String) -> String {
        var allowed = CharacterSet.urlPathAllowed
        allowed.remove(charactersIn: "/?#%")
        return value.addingPercentEncoding(withAllowedCharacters: allowed) ?? value
    }
}

extension NotificationPrefs {
    var jsonValue: JSONValue {
        ["chat_done": .bool(chatDone), "schedule_reminder": .bool(scheduleReminder), "approval_ask": .bool(approvalAsk)]
    }
}

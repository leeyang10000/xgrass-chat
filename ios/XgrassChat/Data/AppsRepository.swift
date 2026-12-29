import Foundation

struct AppI18nText: Equatable, Sendable {
    let name: String?
    let description: String?
}

struct AppSummary: Equatable, Sendable, Identifiable {
    var id: String { key }
    let key: String
    var appId: String = ""
    var name: String = ""
    var i18n: [String: AppI18nText] = [:]
    var description: String = ""
    var version: String = ""
    var category: String? = nil
    /// Logo glyph published by the Harness manifest (`icon`); the client never invents its own.
    var icon: String? = nil
    /// Opaque logo revision (`[A-Za-z0-9._-]`, ≤64) published only when the Harness validated the app's
    /// PNG logo; fetched via `GET /api/apps/logo?key=&rev=`. nil/invalid means "no logo" (emoji fallback).
    var logo: String? = nil
    var channel: String = "release"
    var taskId: Int64? = nil
    var status: String = "stopped"
    var error: String? = nil
    var diagnostics: [String] = []
    var uiType: String = "static"
    var builtin: Bool = false
    var multiInstance: Bool = true

    var isDev: Bool { channel == "dev" }
    var isRunning: Bool { status == "running" }

    func localizedName(_ locale: String) -> String {
        if let value = i18n[locale]?.name?.trimmingCharacters(in: .whitespacesAndNewlines), !value.isEmpty { return value }
        return name
    }
    func localizedDescription(_ locale: String) -> String {
        if let value = i18n[locale]?.description, !value.isEmpty { return value }
        return description
    }
}

struct AppDiagnostic: Equatable, Sendable {
    let path: String
    let key: String?
    let message: String
}

struct AppListPayload: Equatable, Sendable {
    let apps: [AppSummary]
    let diagnostics: [AppDiagnostic]
}

struct AppEntry: Equatable, Sendable {
    let relativeURL: String
    let pathPrefix: String
}

struct AppLaunchExchange: Equatable, Sendable {
    let appKey: String
    let entry: AppEntry
    let redirectURL: String
    let cookies: [String]
}

struct AppOpenRecord: Equatable, Sendable {
    let app: AppSummary
    let url: String
    let launchURL: String?
    let launchTicket: String?
    let ticketExpiresAt: String?
}

struct PreparedAppLaunch: Equatable, Sendable {
    let record: AppOpenRecord
    let entry: AppEntry
    let ticket: String
}

struct ParsedAppKey: Equatable, Sendable {
    let channel: String
    let id: String
    let taskId: Int64?
    var pathSegments: [String] {
        channel == "release" ? ["apps", "release", id] : ["apps", "dev", taskId.map(String.init) ?? "", id]
    }
    var pathPrefix: String { "/" + pathSegments.joined(separator: "/") }
}

enum AppKeys {
    static func parse(_ raw: String) -> ParsedAppKey? {
        if raw.isEmpty || raw.count > 160 { return nil }
        if raw.hasPrefix("release:") {
            let id = String(raw.dropFirst("release:".count))
            return validId(id) ? ParsedAppKey(channel: "release", id: id, taskId: nil) : nil
        }
        if raw.hasPrefix("dev:") {
            let rest = String(raw.dropFirst("dev:".count))
            guard let colon = rest.firstIndex(of: ":") else { return nil }
            let taskRaw = String(rest[..<colon])
            let id = String(rest[rest.index(after: colon)...])
            guard !taskRaw.isEmpty, taskRaw.allSatisfy({ $0.isNumber }), let taskId = Int64(taskRaw), taskId > 0,
                  validId(id) else { return nil }
            return ParsedAppKey(channel: "dev", id: id, taskId: taskId)
        }
        return nil
    }

    private static func validId(_ id: String) -> Bool {
        guard let first = id.first, first.isLowercase || first.isNumber else { return false }
        return id.count <= 64 && id.allSatisfy { ($0.isLowercase && $0.isASCII) || ($0.isNumber && $0.isASCII) || $0 == "_" || $0 == "-" }
    }
}

enum AppUrlPolicy {
    static let launchPath = "/apps/__launch"

    static func validateEntryURL(_ rawURL: String, appKey: String) throws -> AppEntry {
        guard let key = AppKeys.parse(appKey) else { throw AppFailure(message: "应用标识无效", code: "invalid_app_key") }
        guard !rawURL.isEmpty, rawURL.count <= 8192 else { throw AppFailure(message: "应用地址无效", code: "invalid_app_url") }
        guard rawURL.hasPrefix("/"), !rawURL.hasPrefix("//") else {
            throw AppFailure(message: "应用地址必须是站内相对路径", code: "invalid_app_url")
        }
        for scalar in rawURL.unicodeScalars {
            if scalar.value <= 0x20 || scalar.value == 0x7F || scalar == "\\" {
                throw AppFailure(message: "应用地址包含非法字符", code: "invalid_app_url")
            }
        }
        let hashIndex = rawURL.firstIndex(of: "#")
        let beforeHash = hashIndex.map { String(rawURL[..<$0]) } ?? rawURL
        let fragment = hashIndex.map { String(rawURL[rawURL.index(after: $0)...]) }
        let queryIndex = beforeHash.firstIndex(of: "?")
        let path = queryIndex.map { String(beforeHash[..<$0]) } ?? beforeHash
        let query = queryIndex.map { String(beforeHash[beforeHash.index(after: $0)...]) }
        guard path.hasPrefix("/"), !path.hasPrefix("//"), !path.contains("//"), !path.contains("\\"), !path.contains("#") else {
            throw AppFailure(message: "应用路径存在歧义", code: "invalid_app_url")
        }
        let segments = String(path.dropFirst()).split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        guard !segments.contains(where: { $0.isEmpty }) else {
            throw AppFailure(message: "应用路径存在歧义", code: "invalid_app_url")
        }
        for segment in segments {
            if segment == "." || segment == ".." { throw AppFailure(message: "应用路径包含点段", code: "invalid_app_url") }
            try validateSegmentEncoding(segment)
        }
        let expected = key.pathSegments
        guard segments.count > expected.count, Array(segments.prefix(expected.count)) == expected else {
            throw AppFailure(message: "应用地址不属于该应用", code: "invalid_app_url")
        }
        guard let components = URLComponents(string: "https://node.invalid" + rawURL),
              components.scheme == "https", components.host == "node.invalid", components.port == nil || components.port == 443 else {
            throw AppFailure(message: "应用地址不属于当前节点", code: "invalid_app_url")
        }
        let parsedSegments = components.path.split(separator: "/", omittingEmptySubsequences: false).dropFirst().map(String.init)
        guard parsedSegments.count > expected.count, Array(parsedSegments.prefix(expected.count)) == expected else {
            throw AppFailure(message: "应用地址不属于该应用", code: "invalid_app_url")
        }
        if let query, components.percentEncodedQuery != query {
            throw AppFailure(message: "应用查询参数无效", code: "invalid_app_url")
        }
        if let fragment, components.percentEncodedFragment != fragment {
            throw AppFailure(message: "应用片段参数无效", code: "invalid_app_url")
        }
        return AppEntry(relativeURL: rawURL, pathPrefix: key.pathPrefix)
    }

    static func validateLaunchURL(_ raw: String?) throws -> String? {
        guard let raw else { return nil }
        if raw != launchPath { throw AppFailure(message: "引导页地址无效", code: "invalid_launch_url") }
        return raw
    }

    static func isAllowedAbsoluteURL(_ rawURL: String, expectedOrigin: String, pathPrefix: String) -> Bool {
        guard let expected = URLComponents(string: expectedOrigin.trimmingCharacters(in: .whitespacesAndNewlines)),
              let url = URLComponents(string: rawURL),
              let eHost = expected.host, let host = url.host,
              url.scheme?.lowercased() == expected.scheme?.lowercased(), host.lowercased() == eHost.lowercased(),
              (url.port ?? 443) == (expected.port ?? 443), url.user == nil, url.password == nil else { return false }
        let basePath = (expected.path.isEmpty ? "" : expected.path).trimmingTrailingSlash()
        let fullPrefix = basePath + pathPrefix
        let path = url.percentEncodedPath
        guard path.hasPrefix(fullPrefix + "/"), !path.contains("\\") else { return false }
        let rest = String(path.dropFirst(fullPrefix.count + 1))
        guard !rest.isEmpty else { return false }
        let segments = rest.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        guard !segments.contains(where: { $0.isEmpty }) else { return false }
        for segment in segments {
            if segment == "." || segment == ".." { return false }
            do { try validateSegmentEncoding(segment) } catch { return false }
        }
        return true
    }

    private static func validateSegmentEncoding(_ segment: String) throws {
        let chars = Array(segment)
        var i = 0
        while i < chars.count {
            if chars[i] == "%" {
                guard i + 2 < chars.count, let hi = Int(String(chars[i + 1]), radix: 16), let lo = Int(String(chars[i + 2]), radix: 16) else {
                    throw AppFailure(message: "应用路径编码无效", code: "invalid_app_url")
                }
                let decoded = (hi << 4) | lo
                let ambiguous = decoded <= 0x20 || decoded == 0x7F || decoded == 0x2F || decoded == 0x5C
                    || decoded == 0x2E || decoded == 0x3F || decoded == 0x23
                if ambiguous { throw AppFailure(message: "应用路径包含编码分隔符", code: "invalid_app_url") }
                i += 3
            } else { i += 1 }
        }
    }
}

enum AppsParser {
    static func parseList(_ payload: JSONValue?) throws -> AppListPayload {
        guard let payload else { throw AppFailure(message: "应用列表响应无效", code: "invalid_response") }
        let apps = payload.objects("apps").compactMap { try? parseSummary($0) }.filter { !$0.key.isEmpty }
        let diagnostics = payload.objects("diagnostics").map {
            AppDiagnostic(path: $0.str("path"), key: $0.strOrNull("key"), message: $0.str("message"))
        }
        return AppListPayload(apps: apps, diagnostics: diagnostics)
    }

    static func parseSummary(_ o: JSONValue) -> AppSummary {
        let key = o.str("key")
        var i18n: [String: AppI18nText] = [:]
        for (locale, value) in o.obj("i18n")?.objectValue ?? [:] {
            if let entry = value.objectValue {
                i18n[locale] = AppI18nText(name: entry["name"]?.stringValue, description: entry["description"]?.stringValue)
            }
        }
        let channel = o.str("channel").isEmpty ? (key.hasPrefix("dev:") ? "dev" : "release") : o.str("channel")
        return AppSummary(key: key, appId: o.str("id"), name: o.str("name", o.str("id")), i18n: i18n,
                          description: o.str("description"), version: o.str("version"),
                          category: (o.strOrNull("category")?.trimmingCharacters(in: .whitespaces) ?? "").nonEmpty,
                          icon: (o.strOrNull("icon") ?? "").trimmingCharacters(in: .whitespacesAndNewlines).nonEmpty,
                          logo: AppLogoPolicy.normalizedRev(o.strOrNull("logo")),
                          channel: channel, taskId: o.longOrNull("taskId"), status: o.str("status", "stopped"),
                          error: o.strOrNull("error"), diagnostics: o.strList("diagnostics"),
                          uiType: o.str("uiType", "static"), builtin: o.bool("builtin"),
                          multiInstance: o.has("multiInstance") ? o.bool("multiInstance", true) : true)
    }

    static func parseOpenRecord(_ payload: JSONValue?) throws -> AppOpenRecord {
        guard let payload else { throw AppFailure(message: "应用打开响应无效", code: "invalid_response") }
        guard let appObj = payload.obj("app") else {
            throw AppFailure(message: "应用打开响应缺少应用信息", code: "invalid_app_record")
        }
        let app = parseSummary(appObj)
        guard !app.key.isEmpty, AppKeys.parse(app.key) != nil else {
            throw AppFailure(message: "应用标识无效", code: "invalid_app_key")
        }
        guard let url = payload.strOrNull("url") else {
            throw AppFailure(message: "应用打开响应缺少地址", code: "invalid_app_record")
        }
        let launchURL = payload.strOrNull("launch_url")
        _ = try AppUrlPolicy.validateLaunchURL(launchURL)
        _ = try AppUrlPolicy.validateEntryURL(url, appKey: app.key)
        return AppOpenRecord(app: app, url: url, launchURL: launchURL,
                             launchTicket: (payload.strOrNull("launch_ticket") ?? "").nonEmpty,
                             ticketExpiresAt: payload.strOrNull("ticket_expires_at"))
    }

    static func parseWorkerOpenEvent(_ raw: JSONValue) -> AppOpenRecord? {
        guard raw.str("type") == "app-open", raw.str("source") == "worker", let appObj = raw.obj("app") else { return nil }
        return try? parseOpenRecord(appObj)
    }
}

enum AppLaunchPolicy {
    /// Relay `apps/open` carries the configured Web Origin. Direct/LAN must not
    /// set Origin: a second copy from URLSession is rejected as invalid.
    static func openOriginHeaders(relay: Bool, relayWebOrigin: String) -> [String: String] {
        relay ? ["Origin": relayWebOrigin] : [:]
    }

    static func launchHttpOrigin(relay: Bool, relayWebOrigin: String) -> String? {
        relay ? relayWebOrigin : nil
    }

    static func ticketUsable(_ record: AppOpenRecord, now: Date = Date()) -> Bool {
        guard let ticket = record.launchTicket, !ticket.isEmpty else { return false }
        guard let expires = record.ticketExpiresAt, !expires.isEmpty else { return true }
        guard let date = parseISO8601(expires) else { return false }
        return date > now
    }

    static func prepare(_ record: AppOpenRecord, expectedKey: String?, now: Date = Date()) throws -> PreparedAppLaunch {
        guard AppKeys.parse(record.app.key) != nil else {
            throw AppFailure(message: "应用标识无效", code: "invalid_app_key")
        }
        if let expectedKey, record.app.key != expectedKey {
            throw AppFailure(message: "应用响应与请求不匹配", code: "app_mismatch")
        }
        _ = try AppUrlPolicy.validateLaunchURL(record.launchURL)
        let entry = try AppUrlPolicy.validateEntryURL(record.url, appKey: record.app.key)
        guard let ticket = record.launchTicket, !ticket.isEmpty else {
            throw AppFailure(message: "应用启动票据缺失，请重新打开应用", code: "missing_launch_ticket")
        }
        guard ticketUsable(record, now: now) else {
            throw AppFailure(message: "应用启动票据已过期，请重新打开应用", code: "expired_launch_ticket")
        }
        return PreparedAppLaunch(record: record, entry: entry, ticket: ticket)
    }

    static func validateCookies(_ setCookies: [String], pathPrefix: String, origin: String) throws -> [String] {
        guard !setCookies.isEmpty else { throw AppFailure(message: "应用未返回会话 Cookie", code: "missing_app_cookie") }
        let originPath = (URLComponents(string: origin)?.percentEncodedPath ?? "/").trimmingTrailingSlash()
        let expectedPath = originPath + pathPrefix
        for raw in setCookies {
            guard !raw.isEmpty, let eq = raw.firstIndex(of: "=") else {
                throw AppFailure(message: "应用会话 Cookie 无效", code: "invalid_app_cookie")
            }
            let pair = String(raw[..<eq])
            let name = pair.trimmingCharacters(in: .whitespaces)
            guard name.hasPrefix("xg_app_"), name.count > "xg_app_".count else {
                throw AppFailure(message: "应用会话 Cookie 无效", code: "invalid_app_cookie")
            }
            let attrs = raw.split(separator: ";").dropFirst().map { $0.trimmingCharacters(in: .whitespaces) }
            var pathValue: String? = nil
            for attr in attrs {
                let lower = attr.lowercased()
                if lower.hasPrefix("domain=") { throw AppFailure(message: "应用会话 Cookie 域无效", code: "invalid_app_cookie") }
                if lower.hasPrefix("path=") { pathValue = String(attr.dropFirst("path=".count)) }
            }
            guard pathValue == expectedPath else {
                throw AppFailure(message: "应用会话 Cookie 路径不匹配", code: "invalid_app_cookie")
            }
        }
        return setCookies
    }

    static func cookieContextURL(origin: String, entry: AppEntry) -> String {
        let pathOnly = entry.relativeURL.split(separator: "?").first.map(String.init)?.split(separator: "#").first.map(String.init) ?? entry.relativeURL
        return origin.trimmingTrailingSlash() + pathOnly
    }

    private static func parseISO8601(_ raw: String) -> Date? {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let date = formatter.date(from: raw) { return date }
        formatter.formatOptions = [.withInternetDateTime]
        return formatter.date(from: raw)
    }
}

final class AppsRepository {
    let relayWebOrigin: String
    init(relayWebOrigin: String = AppConfig.relayWebOrigin) { self.relayWebOrigin = relayWebOrigin }

    func listApps(_ session: NodeSession) async throws -> AppListPayload {
        guard let payload = try await session.api.getJSON("/api/apps") else {
            throw AppFailure(message: "应用列表响应为空", code: "invalid_response")
        }
        return try AppsParser.parseList(payload)
    }

    func startApp(_ session: NodeSession, key: String) async throws -> AppSummary {
        try await postSummary(session, "/api/apps/start", key: key)
    }

    func stopApp(_ session: NodeSession, key: String) async throws -> AppSummary {
        try await postSummary(session, "/api/apps/stop", key: key)
    }

    func closeApp(_ session: NodeSession, key: String) async throws {
        _ = try await session.api.postJSON("/api/apps/close", body: ["key": .string(key)])
    }

    /// Relay/host body limit is 64 MB; base64 grows 33%, so raw zips stay under 48 MB.
    static let maxAppZipUploadBytes = 48 * 1024 * 1024

    func installZip(_ session: NodeSession, data: Data, taskId: Int64? = nil) async throws -> AppSummary {
        guard data.count <= Self.maxAppZipUploadBytes else {
            throw AppFailure(message: "应用压缩包超过 48 MB 上限（中继 64 MB base64 限制）", code: "zip_too_large")
        }
        var body: JSONValue = ["data": .string(data.base64EncodedString())]
        if let taskId, taskId > 0 { body.set("taskId", .number(Double(taskId))) }
        guard let payload = try await session.api.postJSON("/api/apps/install-zip", body: body) else {
            throw AppFailure(message: "应用安装响应为空", code: "invalid_response")
        }
        let summary = AppsParser.parseSummary(payload)
        guard !summary.key.isEmpty else { throw AppFailure(message: "应用安装响应无效", code: "invalid_response") }
        return summary
    }

    func exportZip(_ session: NodeSession, key: String) async throws -> (fileName: String, data: Data) {
        guard let payload = try await session.api.postJSON("/api/apps/export-zip", body: ["key": .string(key)]) else {
            throw AppFailure(message: "应用导出响应为空", code: "invalid_response")
        }
        let fileName = payload.str("fileName", "app.zip")
        guard let raw = Data(base64Encoded: payload.str("data")), !raw.isEmpty else {
            throw AppFailure(message: "应用导出数据无效", code: "invalid_response")
        }
        return (fileName.isEmpty ? "app.zip" : fileName, raw)
    }

    func uninstallApp(_ session: NodeSession, key: String, purgeData: Bool) async throws -> AppSummary {
        guard let payload = try await session.api.postJSON("/api/apps/uninstall",
                                                           body: ["key": .string(key), "purgeData": .bool(purgeData)]) else {
            throw AppFailure(message: "应用卸载响应为空", code: "invalid_response")
        }
        let summary = AppsParser.parseSummary(payload)
        guard !summary.key.isEmpty else { throw AppFailure(message: "应用卸载响应无效", code: "invalid_response") }
        return summary
    }

    private func postSummary(_ session: NodeSession, _ path: String, key: String) async throws -> AppSummary {
        guard let payload = try await session.api.postJSON(path, body: ["key": .string(key)]) else {
            throw AppFailure(message: "应用操作响应为空", code: "invalid_response")
        }
        let summary = AppsParser.parseSummary(payload)
        guard !summary.key.isEmpty else { throw AppFailure(message: "应用操作响应无效", code: "invalid_response") }
        if summary.key != key { throw AppFailure(message: "应用响应与请求不匹配", code: "app_mismatch") }
        return summary
    }

    func openApp(_ session: NodeSession, key: String) async throws -> AppOpenRecord {
        guard AppKeys.parse(key) != nil else { throw AppFailure(message: "应用标识无效", code: "invalid_app_key") }
        // Match Android: relay sends the Web Origin; direct/LAN omit Origin so
        // the node binds a Host-derived candidate. Setting Origin on LAN makes
        // URLSession emit a second Origin header, which the node rejects as
        // invalid rather than falling back to Host.
        let headers = AppLaunchPolicy.openOriginHeaders(relay: session.relayAccess != nil, relayWebOrigin: relayWebOrigin)
        guard let payload = try await session.api.postJSON("/api/apps/open", body: ["key": .string(key)], extraHeaders: headers) else {
            throw AppFailure(message: "应用打开响应为空", code: "invalid_response")
        }
        let record = try AppsParser.parseOpenRecord(payload)
        if record.app.key != key { throw AppFailure(message: "应用响应与请求不匹配", code: "app_mismatch") }
        return record
    }

    func launchFromRecord(_ session: NodeSession, record: AppOpenRecord, expectedKey: String?) async throws -> AppLaunchExchange {
        let prepared = try AppLaunchPolicy.prepare(record, expectedKey: expectedKey)
        let relay = session.relayAccess != nil
        let parentOrigin = relay ? relayWebOrigin : session.api.baseOrigin
        let httpOrigin = AppLaunchPolicy.launchHttpOrigin(relay: relay, relayWebOrigin: relayWebOrigin)
        let result: HTTPResponseData
        do {
            result = try await session.api.postLaunchExchange(ticket: prepared.ticket, parentOrigin: parentOrigin, httpOrigin: httpOrigin)
        } catch let error as XgrassError {
            throw AppFailure(message: error.certificate ? "应用启动失败：节点证书不受信任" : "应用启动失败：\(error.message)",
                             code: error.certificate ? "tls_certificate" : error.code, retryable: true)
        }
        guard (200..<300).contains(result.status) else {
            let payload = JSONValue.parse(result.body)
            let rawCode = (payload?.strOrNull("code") ?? "").nonEmpty ?? "exchange_http_\(result.status)"
            let fallback: String
            switch rawCode {
            case "invalid_launch_ticket": fallback = "应用启动票据无效或已过期，请重新打开应用"
            case "forbidden_launch_origin": fallback = "应用启动来源校验失败，请重新打开应用"
            case "invalid_launch": fallback = "应用启动请求无效"
            case "app_session_required": fallback = "应用会话无效，请重新打开应用"
            default: fallback = (result.status == 401 || result.status == 403) ? "应用启动被节点拒绝（\(result.status)），请重新打开应用" : "应用启动失败（HTTP \(result.status)）"
            }
            var message = String(((payload?.strOrNull("message") ?? "").nonEmpty ?? fallback).prefix(200))
            message = message.replacingOccurrences(of: prepared.ticket, with: "[redacted]")
            throw AppFailure(message: message, code: rawCode, status: result.status)
        }
        guard let payload = JSONValue.parse(result.body), let redirect = payload.strOrNull("redirect_url") else {
            throw AppFailure(message: "应用启动响应无效", code: "invalid_exchange_response")
        }
        let entry = try AppUrlPolicy.validateEntryURL(redirect, appKey: prepared.record.app.key)
        let cookies = try AppLaunchPolicy.validateCookies(result.setCookies, pathPrefix: entry.pathPrefix, origin: session.origin)
        return AppLaunchExchange(appKey: prepared.record.app.key, entry: entry, redirectURL: redirect, cookies: cookies)
    }
}

extension String {
    var nonEmpty: String? { isEmpty ? nil : self }
    func trimmingTrailingSlash() -> String {
        var value = self
        while value.hasSuffix("/") { value.removeLast() }
        return value
    }
}

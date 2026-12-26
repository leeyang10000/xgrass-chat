import Foundation
import UIKit
import WebKit
import PDFKit
import UserNotifications
import Speech
import AVFoundation
import Security
import UniformTypeIdentifiers
import Darwin
import React

private let kPreviewDirName = "preview"
private let kEventSse = "XgrassSse"
private let kEventDiscovery = "XgrassDiscovery"
private let kEventVoice = "XgrassVoice"
private let kEventTap = "XgrassNotificationTap"
private let kEventPushToken = "XgrassRemotePushToken"

// MARK: - Shared helpers

private func xgEmitMain(_ block: @escaping () -> Void) {
    if Thread.isMainThread { block() } else { DispatchQueue.main.async(execute: block) }
}

private func xgIsLoopbackHost(_ host: String?) -> Bool {
    let value = (host ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        .trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
    return value == "localhost" || value == "127.0.0.1" || value == "::1" || value == "10.0.2.2"
}

private func xgNormalizeOrigin(_ raw: String, allowLoopbackHttp: Bool) throws -> URL {
    let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        .replacingOccurrences(of: "/+$", with: "", options: .regularExpression)
    guard let url = URL(string: trimmed), let components = URLComponents(url: url, resolvingAgainstBaseURL: false),
          let scheme = components.scheme?.lowercased(), let host = components.host else {
        throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "invalid_origin"])
    }
    if components.user != nil || components.password != nil {
        throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "invalid_credentials_in_url"])
    }
    if scheme != "https" {
        if !(allowLoopbackHttp && xgIsLoopbackHost(host)) {
            throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "insecure_origin"])
        }
    }
    if scheme != "https" && scheme != "http" {
        throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "invalid_origin"])
    }
    return url
}

private func xgValidateRequestUrl(_ raw: String, allowLoopbackHttp: Bool) throws -> URL {
    guard let url = URL(string: raw), let components = URLComponents(url: url, resolvingAgainstBaseURL: false),
          let scheme = components.scheme?.lowercased(), let host = components.host else {
        throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "invalid_url"])
    }
    if components.user != nil || components.password != nil {
        throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "invalid_credentials_in_url"])
    }
    if scheme != "https" && scheme != "http" {
        throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "invalid_url"])
    }
    if scheme != "https" && !(allowLoopbackHttp && xgIsLoopbackHost(host)) {
        throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "insecure_origin"])
    }
    return url
}

private func xgPinnedCertificate(fromPem pem: String?) -> SecCertificate? {
    guard let pem = pem, !pem.isEmpty else { return nil }
    let stripped = pem
        .replacingOccurrences(of: "-----BEGIN CERTIFICATE-----", with: "")
        .replacingOccurrences(of: "-----END CERTIFICATE-----", with: "")
    let compact = stripped.components(separatedBy: .whitespacesAndNewlines).joined()
    guard let data = Data(base64Encoded: compact) else { return nil }
    return SecCertificateCreateWithData(nil, data as CFData)
}

private func xgCertificatePem(_ cert: SecCertificate) -> String {
    let data = SecCertificateCopyData(cert) as Data
    let base64 = data.base64EncodedString(options: [.lineLength64Characters, .endLineWithLineFeed])
    return "-----BEGIN CERTIFICATE-----\n\(base64)\n-----END CERTIFICATE-----\n"
}

private func xgSplitCombinedCookies(_ value: String) -> [String] {
    guard let regex = try? NSRegularExpression(pattern: ",\\s*(?=[^;,=]+=[^;=])") else { return [value] }
    let ns = value as NSString
    let matches = regex.matches(in: value, range: NSRange(location: 0, length: ns.length))
    if matches.isEmpty { return [value] }
    var out: [String] = []
    var start = 0
    for match in matches {
        if match.range.location > start {
            out.append(ns.substring(with: NSRange(location: start, length: match.range.location - start)))
        }
        start = match.range.location + match.range.length
    }
    if start < ns.length { out.append(ns.substring(from: start)) }
    return out.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
}

private func xgResponseSetCookies(_ response: HTTPURLResponse) -> [String] {
    var out: [String] = []
    for (key, value) in response.allHeaderFields {
        let name = "\(key)".lowercased()
        if name == "set-cookie" {
            let text = "\(value)"
            out.append(contentsOf: xgSplitCombinedCookies(text))
        }
    }
    return out
}

private func xgResponseHeaders(_ response: HTTPURLResponse) -> [String: String] {
    var out: [String: String] = [:]
    for (key, value) in response.allHeaderFields {
        let name = "\(key)".lowercased()
        if name == "set-cookie" { continue }
        out[name] = "\(value)"
    }
    return out
}

private func xgFriendlyError(_ error: Error) -> String {
    let ns = error as NSError
    if ns.domain == NSURLErrorDomain {
        switch ns.code {
        case NSURLErrorTimedOut: return "连接超时"
        case NSURLErrorCannotFindHost, NSURLErrorDNSLookupFailed: return "无法解析主机名"
        default: break
        }
        if let message = ns.userInfo[NSLocalizedDescriptionKey] as? String, !message.isEmpty { return message }
    }
    return error.localizedDescription
}

private func xgIsCancelledError(_ error: Error) -> Bool {
    let ns = error as NSError
    return ns.domain == NSURLErrorDomain && ns.code == NSURLErrorCancelled
}

private func xgIsCertificateError(_ error: Error) -> Bool {
    let ns = error as NSError
    if ns.domain == NSOSStatusErrorDomain || ns.domain == NSURLErrorDomain {
        switch ns.code {
        case NSURLErrorServerCertificateUntrusted, NSURLErrorSecureConnectionFailed,
             NSURLErrorServerCertificateHasBadDate, NSURLErrorServerCertificateNotYetValid,
             NSURLErrorServerCertificateHasUnknownRoot, NSURLErrorClientCertificateRejected,
             NSURLErrorClientCertificateRequired:
            return true
        default: return false
        }
    }
    return false
}

private func xgPreviewDir() -> URL {
    let base = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
    let dir = base.appendingPathComponent(kPreviewDirName, isDirectory: true)
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    return dir
}

private func xgTrustLeaf(_ trust: SecTrust) -> SecCertificate? {
    if let chain = SecTrustCopyCertificateChain(trust) as? [SecCertificate], let first = chain.first {
        return first
    }
    if SecTrustGetCertificateCount(trust) > 0 {
        return SecTrustGetCertificateAtIndex(trust, 0)
    }
    return nil
}

private func xgSanitizeFileName(_ name: String) -> String {
    let base = (name as NSString).lastPathComponent
    var allowed = CharacterSet.alphanumerics
    allowed.formUnion(CharacterSet(charactersIn: "._- "))
    let cleaned = String(base.unicodeScalars.map { allowed.contains($0) ? Character($0 == " " ? "_" : $0) : "_" })
        .trimmingCharacters(in: .whitespacesAndNewlines)
        .trimmingCharacters(in: CharacterSet(charactersIn: "."))
    let safe = cleaned.isEmpty ? "file" : String(cleaned.prefix(120))
    return safe.isEmpty ? "file" : safe
}

private func xgSanitizeRelativeName(_ name: String) -> String {
    let allowed = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._-")
    var parts: [String] = []
    for raw in name.replacingOccurrences(of: "\\", with: "/").components(separatedBy: "/") {
        if raw.isEmpty || raw == "." || raw == ".." { continue }
        let cleaned = String(raw.unicodeScalars.map { allowed.contains($0) ? String($0) : "_" }.joined())
            .trimmingCharacters(in: CharacterSet(charactersIn: "."))
        if !cleaned.isEmpty { parts.append(String(cleaned.prefix(100))) }
    }
    return parts.isEmpty ? "file" : parts.joined(separator: "/")
}

private func xgSafeChild(root: URL, relative: String) throws -> URL {
    let canonicalRoot = root.standardizedFileURL
    let target = canonicalRoot.appendingPathComponent(relative).standardizedFileURL
    let rootPath = canonicalRoot.path.hasSuffix("/") ? canonicalRoot.path : canonicalRoot.path + "/"
    guard target.path.hasPrefix(rootPath) else {
        throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "invalid_path"])
    }
    return target
}

private func xgParseUsableLanIpv4(_ raw: String?) -> String? {
    let trimmed = (raw ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    let parts = trimmed.split(separator: ".", omittingEmptySubsequences: false)
    if parts.count != 4 { return nil }
    var octets = [Int]()
    for part in parts {
        if part.isEmpty || part.count > 3 || !part.allSatisfy({ $0.isNumber }) { return nil }
        if part.count > 1 && part.hasPrefix("0") { return nil }
        guard let value = Int(part), value >= 0 && value <= 255 else { return nil }
        octets.append(value)
    }
    let first = octets[0]
    let second = octets[1]
    if first == 0 || first == 127 || first >= 224 { return nil }
    if first == 169 && second == 254 { return nil }
    if first == 100 && second >= 64 && second <= 127 { return nil }
    if octets[3] == 0 || octets[3] == 255 { return nil }
    return octets.map(String.init).joined(separator: ".")
}

private func xgTopViewController() -> UIViewController? {
    let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
    let window = scenes.flatMap { $0.windows }.first(where: { $0.isKeyWindow }) ?? scenes.flatMap { $0.windows }.first
    var controller = window?.rootViewController
    while let presented = controller?.presentedViewController {
        controller = presented
    }
    if let nav = controller as? UINavigationController {
        return nav.visibleViewController ?? nav
    }
    if let tab = controller as? UITabBarController {
        return tab.selectedViewController ?? tab
    }
    return controller
}

// MARK: - TLS delegate

private final class XgrassTlsDelegate: NSObject, URLSessionDelegate, URLSessionTaskDelegate {
    private let pinnedCert: SecCertificate?
    private let lock = NSLock()
    private var _validatedLeaf: SecCertificate?
    private var _observedLeaf: SecCertificate?
    private var _challengeError: Error?

    init(pinnedCert: SecCertificate?) {
        self.pinnedCert = pinnedCert
        super.init()
    }

    var validatedLeaf: SecCertificate? {
        lock.lock(); defer { lock.unlock() }
        return _validatedLeaf
    }

    var observedLeaf: SecCertificate? {
        lock.lock(); defer { lock.unlock() }
        return _observedLeaf
    }

    var challengeError: Error? {
        lock.lock(); defer { lock.unlock() }
        return _challengeError
    }

    func handleChallenge(
        _ challenge: URLAuthenticationChallenge,
        completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
    ) {
        guard challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust,
              let trust = challenge.protectionSpace.serverTrust else {
            completionHandler(.performDefaultHandling, nil)
            return
        }
        let leaf = xgTrustLeaf(trust)
        lock.lock()
        _observedLeaf = leaf
        lock.unlock()
        if let pinned = pinnedCert {
            SecTrustSetAnchorCertificates(trust, [pinned] as CFArray)
            SecTrustSetAnchorCertificatesOnly(trust, true)
        }
        var evaluationError: CFError?
        let ok = SecTrustEvaluateWithError(trust, &evaluationError)
        if ok {
            lock.lock()
            _validatedLeaf = leaf
            lock.unlock()
            completionHandler(.useCredential, URLCredential(trust: trust))
        } else {
            lock.lock()
            _challengeError = (evaluationError as Error?) ?? NSError(
                domain: NSURLErrorDomain,
                code: NSURLErrorServerCertificateUntrusted,
                userInfo: [NSLocalizedDescriptionKey: "TLS certificate rejected"]
            )
            lock.unlock()
            completionHandler(.cancelAuthenticationChallenge, nil)
        }
    }

    func urlSession(
        _ session: URLSession,
        didReceive challenge: URLAuthenticationChallenge,
        completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
    ) {
        handleChallenge(challenge, completionHandler: completionHandler)
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        didReceive challenge: URLAuthenticationChallenge,
        completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
    ) {
        handleChallenge(challenge, completionHandler: completionHandler)
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest,
        completionHandler: @escaping (URLRequest?) -> Void
    ) {
        completionHandler(nil)
    }
}

// MARK: - SSE delegate

private final class XgrassSseDelegate: NSObject, URLSessionDataDelegate {
    private let pinnedCert: SecCertificate?
    private let requestId: String
    private let emit: (String, [String: Any]) -> Void
    private let onFinish: () -> Void
    private let lock = NSLock()
    private var _validatedLeaf: SecCertificate?
    private var _observedLeaf: SecCertificate?
    private var _challengeError: Error?
    private var _cancelled = false
    private var _finished = false
    private var _isErrorResponse = false
    private var _statusCode = 0
    private var _statusText = ""
    private var _errorBody = Data()

    init(
        pinnedCert: SecCertificate?,
        requestId: String,
        emit: @escaping (String, [String: Any]) -> Void,
        onFinish: @escaping () -> Void
    ) {
        self.pinnedCert = pinnedCert
        self.requestId = requestId
        self.emit = emit
        self.onFinish = onFinish
        super.init()
    }

    var cancelled: Bool {
        get { lock.lock(); defer { lock.unlock() }; return _cancelled }
        set { lock.lock(); _cancelled = newValue; lock.unlock() }
    }

    private func emitEvent(_ payload: [String: Any]) {
        var body = payload
        body["requestId"] = requestId
        emit(kEventSse, body)
    }

    func handleChallenge(
        _ challenge: URLAuthenticationChallenge,
        completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
    ) {
        guard challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust,
              let trust = challenge.protectionSpace.serverTrust else {
            completionHandler(.performDefaultHandling, nil)
            return
        }
        let leaf = xgTrustLeaf(trust)
        lock.lock()
        _observedLeaf = leaf
        lock.unlock()
        if let pinned = pinnedCert {
            SecTrustSetAnchorCertificates(trust, [pinned] as CFArray)
            SecTrustSetAnchorCertificatesOnly(trust, true)
        }
        var evaluationError: CFError?
        let ok = SecTrustEvaluateWithError(trust, &evaluationError)
        if ok {
            lock.lock()
            _validatedLeaf = leaf
            lock.unlock()
            completionHandler(.useCredential, URLCredential(trust: trust))
        } else {
            lock.lock()
            _challengeError = (evaluationError as Error?) ?? NSError(
                domain: NSURLErrorDomain,
                code: NSURLErrorServerCertificateUntrusted,
                userInfo: [NSLocalizedDescriptionKey: "TLS certificate rejected"]
            )
            lock.unlock()
            completionHandler(.cancelAuthenticationChallenge, nil)
        }
    }

    func urlSession(
        _ session: URLSession,
        didReceive challenge: URLAuthenticationChallenge,
        completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
    ) {
        handleChallenge(challenge, completionHandler: completionHandler)
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        didReceive challenge: URLAuthenticationChallenge,
        completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
    ) {
        handleChallenge(challenge, completionHandler: completionHandler)
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest,
        completionHandler: @escaping (URLRequest?) -> Void
    ) {
        completionHandler(nil)
    }

    func urlSession(
        _ session: URLSession,
        dataTask: URLSessionDataTask,
        didReceive response: URLResponse,
        completionHandler: @escaping (URLSession.ResponseDisposition) -> Void
    ) {
        if let http = response as? HTTPURLResponse {
            lock.lock()
            _statusCode = http.statusCode
            _statusText = HTTPURLResponse.localizedString(forStatusCode: http.statusCode)
            _isErrorResponse = http.statusCode != 200
            lock.unlock()
            if http.statusCode == 200 {
                emitEvent([
                    "type": "open",
                    "status": http.statusCode,
                    "headers": xgResponseHeaders(http),
                ])
            }
        }
        completionHandler(.allow)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        lock.lock()
        let errorResponse = _isErrorResponse
        if errorResponse {
            if _errorBody.count < 1024 * 1024 {
                _errorBody.append(data.prefix(1024 * 1024 - _errorBody.count))
            }
            lock.unlock()
            return
        }
        let cancelledNow = _cancelled
        lock.unlock()
        if cancelledNow { return }
        emitEvent(["type": "chunk", "base64": data.base64EncodedString()])
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        lock.lock()
        if _finished {
            lock.unlock()
            return
        }
        _finished = true
        let cancelledNow = _cancelled
        let status = _statusCode
        let statusText = _statusText
        let errorBody = _errorBody
        let isErrorResponse = _isErrorResponse
        let challengeError = _challengeError
        let observedLeaf = _observedLeaf
        lock.unlock()
        if !cancelledNow {
            if let error = error {
                let certError = xgIsCertificateError(error) || challengeError != nil
                var payload: [String: Any] = [
                    "type": "error",
                    "message": xgFriendlyError(error),
                    "code": certError ? "tls_certificate" : "network_error",
                    "network": (error as NSError).domain == NSURLErrorDomain,
                    "certificate": certError,
                ]
                if certError, let leaf = observedLeaf {
                    payload["certificatePem"] = xgCertificatePem(leaf)
                } else if certError {
                    payload["certificatePem"] = ""
                }
                emitEvent(payload)
            } else if isErrorResponse {
                emitEvent([
                    "type": "httpError",
                    "status": status,
                    "statusText": statusText,
                    "bodyText": String(data: errorBody, encoding: .utf8) ?? "",
                ])
            }
            emitEvent(["type": "close"])
        }
        DispatchQueue.global(qos: .utility).async { [onFinish] in onFinish() }
    }
}

// MARK: - Document picker delegate

private final class XgrassDocumentPickerDelegate: NSObject, UIDocumentPickerDelegate {
    private let completion: ([String: Any]) -> Void

    init(completion: @escaping ([String: Any]) -> Void) {
        self.completion = completion
        super.init()
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        guard let url = urls.first else {
            completion(["cancelled": true])
            return
        }
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        var size: NSNumber?
        if let values = try? url.resourceValues(forKeys: [.fileSizeKey]), let fileSize = values.fileSize {
            size = NSNumber(value: fileSize)
        }
        let type = UTType(filenameExtension: url.pathExtension)
        var result: [String: Any] = [
            "cancelled": false,
            "name": url.lastPathComponent.isEmpty ? "file" : url.lastPathComponent,
            "uri": url.absoluteString,
        ]
        result["mime"] = type?.preferredMIMEType ?? NSNull()
        result["size"] = size ?? NSNull()
        completion(result)
    }

    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
        completion(["cancelled": true])
    }
}

// MARK: - Notification center delegate

final class XgrassNotificationDelegate: NSObject, UNUserNotificationCenterDelegate {
    static let shared = XgrassNotificationDelegate()
    private let lock = NSLock()
    private var pendingTap: [String: String]?
    var onTap: (([String: String]) -> Void)?

    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler([])
    }

    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        let info = response.notification.request.content.userInfo
        let kind = info["kind"] as? String ?? ""
        let harnessId = info["harnessId"] as? String ?? ""
        let eventId = info["eventId"] as? String ?? ""
        if !kind.isEmpty && !harnessId.isEmpty && !eventId.isEmpty {
            let payload = ["kind": kind, "harnessId": harnessId, "eventId": eventId]
            lock.lock()
            let handler = onTap
            if handler == nil { pendingTap = payload }
            lock.unlock()
            handler?(payload)
        }
        completionHandler()
    }

    func takePendingTap() -> [String: String]? {
        lock.lock()
        defer { lock.unlock() }
        let value = pendingTap
        pendingTap = nil
        return value
    }
}

// MARK: - Bonjour discovery

private final class XgrassBonjourDiscovery: NSObject, NetServiceBrowserDelegate, NetServiceDelegate {
    private let emit: ([String: Any]) -> Void
    private var browser: NetServiceBrowser?
    private var services: [String: NetService] = [:]
    private var serviceToHarness: [String: String] = [:]
    private var harnessOrigins: [String: String] = [:]

    init(emit: @escaping ([String: Any]) -> Void) {
        self.emit = emit
        super.init()
    }

    func start() {
        xgEmitMain {
            if self.browser != nil { return }
            self.emit(["type": "network", "available": true])
            let browser = NetServiceBrowser()
            self.browser = browser
            browser.delegate = self
            browser.searchForServices(ofType: "_xgrass-harness._tcp.", inDomain: "local.")
        }
    }

    func stop() {
        xgEmitMain {
            self.browser?.stop()
            self.browser?.delegate = nil
            self.browser = nil
            self.services.values.forEach { $0.stop(); $0.delegate = nil }
            self.services.removeAll()
            self.serviceToHarness.removeAll()
            self.harnessOrigins.removeAll()
            self.emit(["type": "clear"])
        }
    }

    func netServiceBrowser(_ browser: NetServiceBrowser, didFind service: NetService, moreComing: Bool) {
        xgEmitMain {
            let type = service.type.trimmingCharacters(in: CharacterSet(charactersIn: ".")).lowercased()
            if type != "_xgrass-harness._tcp" && type != "_xgrass-harness._tcp.local" { return }
            service.delegate = self
            self.services[service.name] = service
            service.resolve(withTimeout: 4.0)
        }
    }

    func netServiceBrowser(_ browser: NetServiceBrowser, didRemove service: NetService, moreComing: Bool) {
        xgEmitMain {
            let name = service.name
            let harnessId = self.serviceToHarness.removeValue(forKey: name)
            service.stop()
            service.delegate = nil
            self.services.removeValue(forKey: name)
            if let harnessId = harnessId, !self.serviceToHarness.values.contains(harnessId) {
                self.harnessOrigins.removeValue(forKey: harnessId)
                self.emit(["type": "lost", "harnessId": harnessId])
            }
        }
    }

    func netServiceBrowser(_ browser: NetServiceBrowser, didNotSearch errorDict: [String: NSNumber]) {
        xgEmitMain {
            let message = "discovery_start_failed"
            self.emit(["type": "error", "message": message])
        }
    }

    func netServiceDidResolveAddress(_ sender: NetService) {
        xgEmitMain {
            var attrs: [String: String] = [:]
            if let txt = sender.txtRecordData() {
                let data = txt as Data
                var index = 0
                while index < data.count {
                    let length = Int(data[data.startIndex + index])
                    index += 1
                    if length <= 0 || index + length > data.count { break }
                    let slice = data.subdata(in: (data.startIndex + index)..<(data.startIndex + index + length))
                    index += length
                    if let entry = String(data: slice, encoding: .utf8), let eq = entry.firstIndex(of: "=") {
                        let key = String(entry[..<eq])
                        let value = String(entry[entry.index(after: eq)...])
                        attrs[key] = value
                    }
                }
            }
            let harnessId = (attrs["id"] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if harnessId.isEmpty { return }
            let port = sender.port
            if port <= 0 || port > 65535 { return }
            var candidates: [String] = []
            if let addresses = sender.addresses {
                for address in addresses {
                    if let host = self.ipv4FromAddress(address) { candidates.append(host) }
                }
            }
            guard let host = candidates.compactMap({ xgParseUsableLanIpv4($0) }).first else { return }
            let name = (attrs["name"] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            let version = (attrs["ver"] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            let origin = "https://\(host):\(port)"
            let previous = self.harnessOrigins[harnessId]
            let conflict = previous != nil && previous != origin
            self.harnessOrigins[harnessId] = origin
            self.serviceToHarness[sender.name] = harnessId
            self.emit([
                "type": "row",
                "harnessId": harnessId,
                "name": name.isEmpty ? "Xgrass Node" : name,
                "version": version,
                "host": host,
                "port": port,
                "scheme": "https",
                "conflict": conflict,
                "skipIdentityCheck": false,
            ])
        }
    }

    func netService(_ sender: NetService, didNotResolve errorDict: [String: NSNumber]) {
        // Resolution failures are transient; another resolve or refresh follows.
    }

    private func ipv4FromAddress(_ data: Data) -> String? {
        return data.withUnsafeBytes { (raw: UnsafeRawBufferPointer) -> String? in
            guard let base = raw.baseAddress else { return nil }
            let family = base.assumingMemoryBound(to: sockaddr.self).pointee.sa_family
            if family != UInt8(AF_INET) { return nil }
            let sin = base.assumingMemoryBound(to: sockaddr_in.self).pointee
            var addr = sin.sin_addr
            var buffer = [CChar](repeating: 0, count: Int(INET_ADDRSTRLEN))
            let result = buffer.withUnsafeMutableBufferPointer { pointer -> UnsafePointer<CChar>? in
                inet_ntop(AF_INET, &addr, pointer.baseAddress, socklen_t(INET_ADDRSTRLEN))
            }
            if result != nil {
                return String(cString: buffer)
            }
            return nil
        }
    }
}

// MARK: - Voice

private final class XgrassVoice: NSObject {
    private let emit: ([String: Any]) -> Void
    private var speechRecognizer: SFSpeechRecognizer?
    private var recognitionRequest: SFSpeechAudioBufferRecognitionRequest?
    private var recognitionTask: SFSpeechRecognitionTask?
    private var audioEngine: AVAudioEngine?
    private var starting = false

    init(emit: @escaping ([String: Any]) -> Void) {
        self.emit = emit
        super.init()
    }

    func start() {
        xgEmitMain {
            self.cleanup()
            guard SFSpeechRecognizer(locale: Locale.current) != nil else {
                self.emit(["type": "error", "code": "unavailable"])
                return
            }
            if self.starting { return }
            self.starting = true
            SFSpeechRecognizer.requestAuthorization { status in
                guard status == .authorized else {
                    xgEmitMain {
                        self.starting = false
                        self.emit(["type": "error", "code": "permission_denied"])
                    }
                    return
                }
                AVAudioSession.sharedInstance().requestRecordPermission { granted in
                    xgEmitMain {
                        self.starting = false
                        guard granted else {
                            self.emit(["type": "error", "code": "permission_denied"])
                            return
                        }
                        self.startRecognition()
                    }
                }
            }
        }
    }

    private func startRecognition() {
        guard let recognizer = SFSpeechRecognizer(locale: Locale.current), recognizer.isAvailable else {
            emit(["type": "error", "code": "unavailable"])
            return
        }
        cleanup()
        do {
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.record, mode: .measurement, options: [.duckOthers])
            try session.setActive(true, options: .notifyOthersOnDeactivation)
            let request = SFSpeechAudioBufferRecognitionRequest()
            request.shouldReportPartialResults = true
            let engine = AVAudioEngine()
            let input = engine.inputNode
            let format = input.outputFormat(forBus: 0)
            input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in
                request.append(buffer)
            }
            engine.prepare()
            try engine.start()
            speechRecognizer = recognizer
            recognitionRequest = request
            audioEngine = engine
            recognitionTask = recognizer.recognitionTask(with: request) { [weak self] result, error in
                guard let self = self else { return }
                xgEmitMain {
                    if let error = error {
                        let code = (error as NSError).code == 1110 ? "no_match" : "speech_error"
                        self.emit(["type": "error", "code": code])
                        self.cleanup()
                        return
                    }
                    if let result = result {
                        let text = result.bestTranscription.formattedString
                        if !text.isEmpty {
                            self.emit(["type": result.isFinal ? "final" : "partial", "text": text])
                            if result.isFinal { self.emit(["type": "result", "text": text]) }
                        }
                        if result.isFinal { self.cleanup() }
                    }
                }
            }
        } catch {
            emit(["type": "error", "code": "unavailable"])
            cleanup()
        }
    }

    func stop() {
        xgEmitMain { self.cleanup() }
    }

    private func cleanup() {
        audioEngine?.stop()
        if let engine = audioEngine {
            engine.inputNode.removeTap(onBus: 0)
        }
        recognitionRequest?.endAudio()
        recognitionTask?.cancel()
        audioEngine = nil
        recognitionRequest = nil
        recognitionTask = nil
        speechRecognizer = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }
}

// MARK: - React Native module

@objc(XgrassNative)
final class XgrassNative: RCTEventEmitter {
    private let prefs = UserDefaults.standard
    private let workQueue = DispatchQueue(label: "top.xgrass.chat.native", qos: .userInitiated)
    private let cancelLock = NSLock()
    private var activeTasks: [String: (URLSession, URLSessionTask)] = [:]
    private var pendingPicker: RCTPromiseResolveBlock?
    private var pickerDelegate: XgrassDocumentPickerDelegate?
    private var notificationSeen: [String: TimeInterval] = [:]
    private let notificationLock = NSLock()
    private lazy var discovery = XgrassBonjourDiscovery { [weak self] payload in
        self?.emitMap(kEventDiscovery, payload)
    }
    private lazy var voice = XgrassVoice { [weak self] payload in
        self?.emitMap(kEventVoice, payload)
    }

    @objc static func requiresMainQueueSetup() -> Bool { false }

    override func supportedEvents() -> [String]! {
        return [kEventSse, kEventDiscovery, kEventVoice, kEventTap, kEventPushToken]
    }

    override init() {
        super.init()
        XgrassNotificationDelegate.shared.onTap = { [weak self] payload in
            self?.emitMap(kEventTap, payload)
        }
    }

    private func emitMap(_ name: String, _ payload: [String: Any]) {
        xgEmitMain {
            if self.hasListeners {
                self.sendEvent(withName: name, body: payload)
            }
        }
    }

    private func registerTask(_ requestId: String, session: URLSession, task: URLSessionTask) {
        cancelLock.lock()
        activeTasks[requestId] = (session, task)
        cancelLock.unlock()
    }

    private func unregisterTask(_ requestId: String) {
        cancelLock.lock()
        activeTasks.removeValue(forKey: requestId)
        cancelLock.unlock()
    }

    private func cancelTask(_ requestId: String) {
        cancelLock.lock()
        let entry = activeTasks.removeValue(forKey: requestId)
        cancelLock.unlock()
        entry?.1.cancel()
        entry?.0.invalidateAndCancel()
    }

    override func invalidate() {
        cancelLock.lock()
        let entries = Array(activeTasks.values)
        activeTasks.removeAll()
        cancelLock.unlock()
        entries.forEach { $0.1.cancel(); $0.0.invalidateAndCancel() }
        discovery.stop()
        voice.stop()
        super.invalidate()
    }

    // MARK: build info

    @objc(getBuildInfo:rejecter:)
    func getBuildInfo(
        _ resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        let info = Bundle.main.infoDictionary ?? [:]
        let version = info["CFBundleShortVersionString"] as? String ?? "0.1.0"
        let build = info["CFBundleVersion"] as? String ?? "1"
        let bundleId = Bundle.main.bundleIdentifier ?? "top.xgrass.chat"
        #if DEBUG
        let buildType = "debug"
        let serverUrl = "http://127.0.0.1:3100"
        #else
        let buildType = "release"
        let serverUrl = "https://chat-server.example.com"
        #endif
        let token = prefs.string(forKey: "remote_push_token")
        var result: [String: Any] = [
            "platform": "ios",
            "applicationId": bundleId,
            "versionName": version,
            "versionCode": build,
            "buildType": buildType,
            "serverUrl": serverUrl,
            "relayWebOrigin": "https://chat.example.com",
            "deviceId": deviceId(),
            "hasRemotePush": token != nil && !(token ?? "").isEmpty,
        ]
        let voiceAvailable = SFSpeechRecognizer(locale: Locale.current) != nil
        result["hasVoice"] = voiceAvailable
        result["pushToken"] = (token?.isEmpty == false) ? token! : NSNull()
        resolve(result)
    }

    private func deviceId() -> String {
        if let existing = prefs.string(forKey: "xgrass_device_id"), !existing.isEmpty { return existing }
        let created = "ios-\(UUID().uuidString)"
        prefs.set(created, forKey: "xgrass_device_id")
        return created
    }

    // MARK: HTTP transport

    @objc(httpRequest:resolver:rejecter:)
    func httpRequest(
        _ requestJson: String,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        guard let data = requestJson.data(using: .utf8),
              let options = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
            reject("E_INPUT", "invalid request JSON", nil)
            return
        }
        let requestId = options["requestId"] as? String ?? "req-\(Int(Date().timeIntervalSince1970 * 1000))"
        let method = (options["method"] as? String ?? "GET").uppercased()
        let allowLoopback = options["allowLoopbackHttp"] as? Bool ?? false
        let rawUrl = options["url"] as? String ?? ""
        guard let url = try? xgValidateRequestUrl(rawUrl, allowLoopbackHttp: allowLoopback) else {
            reject("E_INVALID_URL", "invalid_url", nil)
            return
        }
        let timeoutMs = max(1000.0, min(120000.0, options["timeoutMs"] as? Double ?? 30000.0))
        let pinned = xgPinnedCertificate(fromPem: options["pinnedCertPem"] as? String)
        let includeSetCookies = options["includeSetCookies"] as? Bool ?? false
        var headers: [String: String] = [:]
        if let rawHeaders = options["headers"] as? [String: Any] {
            for (key, value) in rawHeaders { headers[key] = "\(value)" }
        }
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.timeoutInterval = timeoutMs / 1000.0
        request.httpShouldHandleCookies = false
        for (key, value) in headers { request.setValue(value, forHTTPHeaderField: key) }
        if let bodyString = options["bodyBase64"] as? String {
            if !bodyString.isEmpty {
                request.httpBody = Data(base64Encoded: bodyString)
            } else {
                request.httpBody = Data()
            }
        } else if method == "POST" || method == "PUT" || method == "PATCH" {
            request.httpBody = Data()
        }
        let config = URLSessionConfiguration.ephemeral
        config.httpShouldSetCookies = false
        config.httpCookieStorage = nil
        config.urlCache = nil
        config.requestCachePolicy = .reloadIgnoringLocalCacheData
        config.timeoutIntervalForRequest = timeoutMs / 1000.0
        config.timeoutIntervalForResource = timeoutMs / 1000.0
        config.waitsForConnectivity = false
        let delegate = XgrassTlsDelegate(pinnedCert: pinned)
        let session = URLSession(configuration: config, delegate: delegate, delegateQueue: nil)
        let task = session.dataTask(with: request) { [weak self] body, response, error in
            defer {
                self?.unregisterTask(requestId)
                session.finishTasksAndInvalidate()
            }
            if let error = error {
                if xgIsCancelledError(error) {
                    reject("E_CANCELLED", "Cancelled", error)
                } else {
                    reject("E_NETWORK", xgFriendlyError(error), error)
                }
                return
            }
            guard let http = response as? HTTPURLResponse else {
                reject("E_NETWORK", "invalid response", nil)
                return
            }
            let bytes = body ?? Data()
            var result: [String: Any] = [
                "requestId": requestId,
                "status": http.statusCode,
                "statusText": HTTPURLResponse.localizedString(forStatusCode: http.statusCode),
                "headers": xgResponseHeaders(http),
                "setCookies": includeSetCookies ? xgResponseSetCookies(http) : [],
                "bodyBase64": bytes.isEmpty ? "" : bytes.base64EncodedString(),
                "bodyText": "",
            ]
            resolve(result)
        }
        registerTask(requestId, session: session, task: task)
        task.resume()
    }

    @objc(cancelHttp:)
    func cancelHttp(_ requestId: String) {
        cancelTask(requestId)
    }

    @objc(openSse:)
    func openSse(_ optionsJson: String) {
        guard let data = optionsJson.data(using: .utf8),
              let options = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
            let payload: [String: Any] = [
                "requestId": "",
                "type": "error",
                "message": "invalid_options",
                "code": "invalid_options",
                "network": false,
                "certificate": false,
            ]
            emitMap(kEventSse, payload)
            return
        }
        let requestId = options["requestId"] as? String ?? ""
        let allowLoopback = options["allowLoopbackHttp"] as? Bool ?? false
        let rawUrl = options["url"] as? String ?? ""
        let url: URL
        do {
            url = try xgValidateRequestUrl(rawUrl, allowLoopbackHttp: allowLoopback)
        } catch {
            emitMap(kEventSse, [
                "requestId": requestId, "type": "error", "message": "invalid_url",
                "code": "invalid_url", "network": false, "certificate": false,
            ])
            emitMap(kEventSse, ["requestId": requestId, "type": "close"])
            return
        }
        let timeoutMs = max(1000.0, min(300000.0, options["timeoutMs"] as? Double ?? 45000.0))
        let pinned = xgPinnedCertificate(fromPem: options["pinnedCertPem"] as? String)
        var headers: [String: String] = [:]
        if let rawHeaders = options["headers"] as? [String: Any] {
            for (key, value) in rawHeaders { headers[key] = "\(value)" }
        }
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.timeoutInterval = timeoutMs / 1000.0
        for (key, value) in headers { request.setValue(value, forHTTPHeaderField: key) }
        if request.value(forHTTPHeaderField: "Accept") == nil {
            request.setValue("text/event-stream", forHTTPHeaderField: "Accept")
        }
        let config = URLSessionConfiguration.ephemeral
        config.httpShouldSetCookies = false
        config.httpCookieStorage = nil
        config.urlCache = nil
        config.requestCachePolicy = .reloadIgnoringLocalCacheData
        config.timeoutIntervalForRequest = timeoutMs / 1000.0
        config.timeoutIntervalForResource = 604800.0
        config.waitsForConnectivity = false
        var sessionRef: URLSession?
        let delegate = XgrassSseDelegate(
            pinnedCert: pinned,
            requestId: requestId,
            emit: { [weak self] name, payload in self?.emitMap(name, payload) },
            onFinish: { [weak self] in
                self?.unregisterTask(requestId)
                sessionRef?.finishTasksAndInvalidate()
            }
        )
        let session = URLSession(configuration: config, delegate: delegate, delegateQueue: nil)
        sessionRef = session
        let task = session.dataTask(with: request)
        registerTask(requestId, session: session, task: task)
        task.resume()
    }

    @objc(cancelSse:)
    func cancelSse(_ requestId: String) {
        cancelLock.lock()
        let entry = activeTasks.removeValue(forKey: requestId)
        cancelLock.unlock()
        if let entry = entry {
            (entry.0.delegate as? XgrassSseDelegate)?.cancelled = true
            entry.1.cancel()
            entry.0.invalidateAndCancel()
        }
    }

    @objc(verifyTls:pinnedCertPem:allowLoopbackHttp:resolver:rejecter:)
    func verifyTls(
        _ origin: String,
        pinnedCertPem: String?,
        allowLoopbackHttp: Bool,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        let base: URL
        do {
            base = try xgNormalizeOrigin(origin, allowLoopbackHttp: allowLoopbackHttp)
        } catch {
            resolve(["ok": false, "certificatePem": NSNull(), "error": xgFriendlyError(error), "certificateError": false])
            return
        }
        if base.scheme?.lowercased() == "http" {
            resolve(["ok": true, "certificatePem": NSNull(), "error": NSNull(), "certificateError": false])
            return
        }
        let metaUrlString = base.absoluteString.trimmingCharacters(in: CharacterSet(charactersIn: "/")) + "/api/meta"
        guard let metaUrl = URL(string: metaUrlString) else {
            resolve(["ok": false, "certificatePem": NSNull(), "error": "invalid_origin", "certificateError": false])
            return
        }
        let pinned = xgPinnedCertificate(fromPem: pinnedCertPem)
        if let pem = pinnedCertPem, !pem.isEmpty, pinned == nil {
            resolve(["ok": false, "certificatePem": NSNull(), "error": "invalid pinned certificate", "certificateError": false])
            return
        }
        var request = URLRequest(url: metaUrl)
        request.httpMethod = "GET"
        request.timeoutInterval = 4.0
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        let config = URLSessionConfiguration.ephemeral
        config.httpShouldSetCookies = false
        config.httpCookieStorage = nil
        config.urlCache = nil
        config.timeoutIntervalForRequest = 4.0
        config.timeoutIntervalForResource = 6.0
        config.waitsForConnectivity = false
        let delegate = XgrassTlsDelegate(pinnedCert: pinned)
        let session = URLSession(configuration: config, delegate: delegate, delegateQueue: nil)
        let task = session.dataTask(with: request) { _, response, error in
            defer { session.finishTasksAndInvalidate() }
            let validated = delegate.validatedLeaf
            let observed = delegate.observedLeaf
            if let error = error {
                let certError = xgIsCertificateError(error) || delegate.challengeError != nil
                var result: [String: Any] = [
                    "ok": false,
                    "error": xgFriendlyError(delegate.challengeError ?? error),
                    "certificateError": certError,
                ]
                if certError, let leaf = observed {
                    result["certificatePem"] = xgCertificatePem(leaf)
                } else {
                    result["certificatePem"] = NSNull()
                }
                resolve(result)
                return
            }
            guard let _ = response else {
                resolve(["ok": false, "certificatePem": NSNull(), "error": "invalid response", "certificateError": false])
                return
            }
            if let leaf = validated ?? observed {
                resolve(["ok": true, "certificatePem": xgCertificatePem(leaf), "error": NSNull(), "certificateError": false])
            } else {
                resolve(["ok": false, "certificatePem": NSNull(), "error": "TLS 验证未取得对端证书", "certificateError": true])
            }
        }
        task.resume()
    }

    @objc(downloadFile:resolver:rejecter:)
    func downloadFile(
        _ optionsJson: String,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        guard let data = optionsJson.data(using: .utf8),
              let options = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
            reject("E_INPUT", "invalid download JSON", nil)
            return
        }
        let requestId = options["requestId"] as? String ?? "dl-\(Int(Date().timeIntervalSince1970 * 1000))"
        let allowLoopback = options["allowLoopbackHttp"] as? Bool ?? false
        let rawUrl = options["url"] as? String ?? ""
        guard let url = try? xgValidateRequestUrl(rawUrl, allowLoopbackHttp: allowLoopback) else {
            reject("E_INVALID_URL", "invalid_url", nil)
            return
        }
        let timeoutMs = max(1000.0, min(300000.0, options["timeoutMs"] as? Double ?? 45000.0))
        let pinned = xgPinnedCertificate(fromPem: options["pinnedCertPem"] as? String)
        let maxBytes = options["maxBytes"] as? Double ?? Double(64 * 1024 * 1024)
        let fileName = xgSanitizeFileName(options["fileName"] as? String ?? "download-\(Int(Date().timeIntervalSince1970 * 1000)).bin")
        var headers: [String: String] = [:]
        if let rawHeaders = options["headers"] as? [String: Any] {
            for (key, value) in rawHeaders { headers[key] = "\(value)" }
        }
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.timeoutInterval = timeoutMs / 1000.0
        for (key, value) in headers { request.setValue(value, forHTTPHeaderField: key) }
        let config = URLSessionConfiguration.ephemeral
        config.httpShouldSetCookies = false
        config.httpCookieStorage = nil
        config.urlCache = nil
        config.timeoutIntervalForRequest = timeoutMs / 1000.0
        config.timeoutIntervalForResource = 604800.0
        config.waitsForConnectivity = false
        let delegate = XgrassTlsDelegate(pinnedCert: pinned)
        let session = URLSession(configuration: config, delegate: delegate, delegateQueue: nil)
        let task = session.downloadTask(with: request) { [weak self] tempUrl, response, error in
            defer {
                self?.unregisterTask(requestId)
                session.finishTasksAndInvalidate()
            }
            if let error = error {
                if xgIsCancelledError(error) {
                    reject("E_CANCELLED", "Cancelled", error)
                } else {
                    reject("E_NETWORK", xgFriendlyError(error), error)
                }
                return
            }
            guard let http = response as? HTTPURLResponse else {
                reject("E_NETWORK", "invalid response", nil)
                return
            }
            let baseResult: [String: Any] = [
                "requestId": requestId,
                "status": http.statusCode,
                "statusText": HTTPURLResponse.localizedString(forStatusCode: http.statusCode),
                "headers": xgResponseHeaders(http),
            ]
            if http.statusCode != 200 && http.statusCode != 206 {
                var bodyText = ""
                if let temp = tempUrl, let body = try? Data(contentsOf: temp) {
                    bodyText = String(data: body.prefix(64 * 1024), encoding: .utf8) ?? ""
                }
                var result = baseResult
                result["path"] = NSNull()
                result["size"] = 0
                result["bodyText"] = bodyText
                resolve(result)
                return
            }
            guard let temp = tempUrl else {
                reject("E_DOWNLOAD", "download missing", nil)
                return
            }
            do {
                let attributes = try? FileManager.default.attributesOfItem(atPath: temp.path)
                let fileSize = (attributes?[.size] as? NSNumber)?.int64Value
                    ?? Int64((try? Data(contentsOf: temp).count) ?? 0)
                if Double(fileSize) > maxBytes {
                    throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "file too large"])
                }
                let target = try xgSafeChild(root: xgPreviewDir(), relative: fileName)
                try FileManager.default.createDirectory(at: target.deletingLastPathComponent(), withIntermediateDirectories: true)
                if FileManager.default.fileExists(atPath: target.path) {
                    try FileManager.default.removeItem(at: target)
                }
                try FileManager.default.moveItem(at: temp, to: target)
                var result = baseResult
                result["path"] = target.path
                result["size"] = fileSize
                result["bodyText"] = ""
                resolve(result)
            } catch {
                reject("E_DOWNLOAD", error.localizedDescription, error)
            }
        }
        registerTask(requestId, session: session, task: task)
        task.resume()
    }

    // MARK: files and sharing

    @objc(readFileBase64:maxBytes:resolver:rejecter:)
    func readFileBase64(
        _ uri: String,
        maxBytes: Double,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        workQueue.async {
            do {
                let url: URL
                if uri.hasPrefix("file://"), let parsed = URL(string: uri) {
                    url = parsed
                } else {
                    url = URL(fileURLWithPath: uri)
                }
                let limit = maxBytes <= 0 ? Int64.max : Int64(maxBytes)
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                let handle = try FileHandle(forReadingFrom: url)
                defer { try? handle.close() }
                var data = Data()
                while true {
                    let chunk = try handle.read(upToCount: 65536) ?? Data()
                    if chunk.isEmpty { break }
                    if Int64(data.count + chunk.count) > limit {
                        throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "file too large"])
                    }
                    data.append(chunk)
                }
                resolve(data.base64EncodedString())
            } catch {
                reject("E_READ_FILE", error.localizedDescription, error)
            }
        }
    }

    @objc(writeCacheFile:base64:resolver:rejecter:)
    func writeCacheFile(
        _ name: String,
        base64: String,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        workQueue.async {
            do {
                guard let data = Data(base64Encoded: base64) else {
                    throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "invalid_base64"])
                }
                let relative = xgSanitizeRelativeName(name)
                let target = try xgSafeChild(root: xgPreviewDir(), relative: relative)
                try FileManager.default.createDirectory(at: target.deletingLastPathComponent(), withIntermediateDirectories: true)
                try data.write(to: target, options: .atomic)
                resolve(target.path)
            } catch {
                reject("E_WRITE_FILE", error.localizedDescription, error)
            }
        }
    }

    @objc(clearPreviewCache:rejecter:)
    func clearPreviewCache(
        _ resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        workQueue.async {
            let dir = xgPreviewDir()
            if let items = try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil) {
                for item in items { try? FileManager.default.removeItem(at: item) }
            }
            resolve(nil)
        }
    }

    @objc(shareFile:mime:title:resolver:rejecter:)
    func shareFile(
        _ path: String,
        mime: String,
        title: String,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        xgEmitMain {
            let fileUrl: URL
            if path.hasPrefix("file://"), let parsed = URL(string: path) {
                fileUrl = parsed
            } else {
                fileUrl = URL(fileURLWithPath: path)
            }
            let root = xgPreviewDir().standardizedFileURL
            let canonical = fileUrl.standardizedFileURL
            guard canonical.path.hasPrefix(root.path + "/"), FileManager.default.fileExists(atPath: canonical.path) else {
                reject("E_SHARE_FILE", "file_not_allowed", nil)
                return
            }
            guard let top = xgTopViewController() else {
                reject("E_SHARE_FILE", "no view controller", nil)
                return
            }
            let controller = UIActivityViewController(activityItems: [canonical], applicationActivities: nil)
            if let popover = controller.popoverPresentationController {
                popover.sourceView = top.view
                popover.sourceRect = CGRect(x: top.view.bounds.midX, y: top.view.bounds.midY, width: 1, height: 1)
            }
            top.present(controller, animated: true) { resolve(nil) }
        }
    }

    @objc(shareText:title:resolver:rejecter:)
    func shareText(
        _ text: String,
        title: String,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        xgEmitMain {
            guard let top = xgTopViewController() else {
                reject("E_SHARE_TEXT", "no view controller", nil)
                return
            }
            let controller = UIActivityViewController(activityItems: [text], applicationActivities: nil)
            if let popover = controller.popoverPresentationController {
                popover.sourceView = top.view
                popover.sourceRect = CGRect(x: top.view.bounds.midX, y: top.view.bounds.midY, width: 1, height: 1)
            }
            top.present(controller, animated: true) { resolve(nil) }
        }
    }

    @objc(copyToClipboard:resolver:rejecter:)
    func copyToClipboard(
        _ text: String,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        xgEmitMain {
            UIPasteboard.general.string = text
            resolve(nil)
        }
    }

    @objc(pickFile:rejecter:)
    func pickFile(
        _ resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        xgEmitMain {
            if self.pendingPicker != nil {
                reject("E_PICK_BUSY", "file picker already open", nil)
                return
            }
            guard let top = xgTopViewController() else {
                reject("E_NO_ACTIVITY", "view controller unavailable", nil)
                return
            }
            let controller = UIDocumentPickerViewController(forOpeningContentTypes: [UTType.item], asCopy: true)
            let delegate = XgrassDocumentPickerDelegate { [weak self] result in
                let resolve = self?.pendingPicker
                self?.pendingPicker = nil
                self?.pickerDelegate = nil
                resolve?(result)
            }
            self.pendingPicker = resolve
            self.pickerDelegate = delegate
            controller.delegate = delegate
            top.present(controller, animated: true, completion: nil)
        }
    }

    // MARK: notifications

    @objc(getNotificationPermission:rejecter:)
    func getNotificationPermission(
        _ resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        UNUserNotificationCenter.current().getNotificationSettings { settings in
            let status: String
            switch settings.authorizationStatus {
            case .authorized, .provisional, .ephemeral: status = "granted"
            case .denied: status = "denied"
            case .notDetermined: status = "not_determined"
            @unknown default: status = "not_determined"
            }
            resolve(status)
        }
    }

    @objc(requestNotificationPermission:rejecter:)
    func requestNotificationPermission(
        _ resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge]) { granted, _ in
            resolve(granted ? "granted" : "denied")
        }
    }

    @objc(openNotificationSettings:rejecter:)
    func openNotificationSettings(
        _ resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        xgEmitMain {
            if let url = URL(string: UIApplication.openSettingsURLString) {
                UIApplication.shared.open(url, options: [:]) { _ in resolve(nil) }
            } else {
                reject("E_NOTIFICATION_SETTINGS", "settings unavailable", nil)
            }
        }
    }

    @objc(showLocalNotification:resolver:rejecter:)
    func showLocalNotification(
        _ payloadJson: String,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        guard let data = payloadJson.data(using: .utf8),
              let payload = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
            reject("E_INPUT", "invalid notification payload", nil)
            return
        }
        let id = payload["id"] as? String ?? ""
        let kind = payload["kind"] as? String ?? "chat_done"
        let harnessId = payload["harnessId"] as? String ?? ""
        let eventId = payload["eventId"] as? String ?? ""
        let title = payload["title"] as? String ?? "Xgrass Chat"
        let body = payload["body"] as? String ?? ""
        if id.isEmpty || harnessId.isEmpty || eventId.isEmpty {
            reject("E_INPUT", "invalid notification coordinates", nil)
            return
        }
        let now = Date().timeIntervalSince1970
        let key = "\(harnessId):\(kind):\(eventId)"
        notificationLock.lock()
        notificationSeen = notificationSeen.filter { now - $0.value <= 600 }
        let duplicate = notificationSeen[key] != nil
        if !duplicate { notificationSeen[key] = now }
        notificationLock.unlock()
        if duplicate {
            resolve(nil)
            return
        }
        let content = UNMutableNotificationContent()
        content.title = title
        content.body = body
        content.sound = .default
        content.userInfo = ["kind": kind, "harnessId": harnessId, "eventId": eventId]
        let request = UNNotificationRequest(identifier: id, content: content, trigger: nil)
        UNUserNotificationCenter.current().add(request) { error in
            if let error = error {
                reject("E_NOTIFICATION", error.localizedDescription, error)
            } else {
                resolve(nil)
            }
        }
    }

    @objc(cancelLocalNotification:resolver:rejecter:)
    func cancelLocalNotification(
        _ id: String,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        UNUserNotificationCenter.current().removePendingNotificationRequests(withIdentifiers: [id])
        UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: [id])
        resolve(nil)
    }

    @objc(startForegroundConnection:body:resolver:rejecter:)
    func startForegroundConnection(
        _ title: String,
        body: String,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        resolve(nil)
    }

    @objc(stopForegroundConnection:rejecter:)
    func stopForegroundConnection(
        _ resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        resolve(nil)
    }

    @objc(setRemotePushToken:resolver:rejecter:)
    func setRemotePushToken(
        _ token: String?,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        if let token = token, !token.isEmpty {
            prefs.set(token, forKey: "remote_push_token")
        } else {
            prefs.removeObject(forKey: "remote_push_token")
        }
        let tokenValue: Any = (token != nil && !(token ?? "").isEmpty) ? token! : NSNull()
        emitMap(kEventPushToken, ["token": tokenValue])
        resolve(nil)
    }

    // MARK: discovery / voice

    @objc(startDiscovery:rejecter:)
    func startDiscovery(
        _ resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        discovery.start()
        resolve(nil)
    }

    @objc(stopDiscovery:rejecter:)
    func stopDiscovery(
        _ resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        discovery.stop()
        resolve(nil)
    }

    @objc(startVoice:rejecter:)
    func startVoice(
        _ resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        voice.start()
        resolve(nil)
    }

    @objc(stopVoice:rejecter:)
    func stopVoice(
        _ resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        voice.stop()
        resolve(nil)
    }

    // MARK: PDF

    private func openPdf(_ path: String) throws -> PDFDocument {
        let url: URL
        if path.hasPrefix("file://"), let parsed = URL(string: path) {
            url = parsed
        } else {
            url = URL(fileURLWithPath: path)
        }
        guard let doc = PDFDocument(url: url) else {
            throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "corrupt"])
        }
        if doc.isLocked || doc.isEncrypted {
            throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "encrypted"])
        }
        if doc.pageCount <= 0 {
            throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "empty_pdf"])
        }
        return doc
    }

    @objc(pdfPageCount:resolver:rejecter:)
    func pdfPageCount(
        _ path: String,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        workQueue.async {
            do {
                resolve(try self.openPdf(path).pageCount)
            } catch {
                reject("E_PDF", error.localizedDescription, error)
            }
        }
    }

    @objc(pdfPageInfo:resolver:rejecter:)
    func pdfPageInfo(
        _ path: String,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        workQueue.async {
            do {
                let doc = try self.openPdf(path)
                let maxPages = min(doc.pageCount, 300)
                var pages: [[String: Double]] = []
                for index in 0..<maxPages {
                    guard let page = doc.page(at: index) else { continue }
                    let bounds = page.bounds(for: .mediaBox)
                    let width = bounds.width > 0 ? Double(bounds.width) : 612.0
                    let height = bounds.height > 0 ? Double(bounds.height) : 792.0
                    pages.append(["width": width, "height": height])
                }
                resolve([
                    "pageCount": doc.pageCount,
                    "pages": pages,
                    "truncated": doc.pageCount > maxPages,
                ])
            } catch {
                reject("E_PDF", error.localizedDescription, error)
            }
        }
    }

    @objc(pdfRenderPage:pageIndex:width:resolver:rejecter:)
    func pdfRenderPage(
        _ path: String,
        pageIndex: Double,
        width: Double,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        workQueue.async {
            do {
                let doc = try self.openPdf(path)
                let index = Int(pageIndex)
                guard index >= 0, index < doc.pageCount, let page = doc.page(at: index) else {
                    throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "invalid_page"])
                }
                let bounds = page.bounds(for: .mediaBox)
                let pageWidth = max(1.0, Double(bounds.width))
                let pageHeight = max(1.0, Double(bounds.height))
                let scale = max(1.0, UIScreen.main.scale)
                let requested = max(64.0, min(2048.0, width * Double(scale)))
                let outW = requested > 0 ? requested : pageWidth
                let outH = max(1.0, outW * pageHeight / pageWidth)
                let maxPixels = 12_000_000.0
                let pixels = outW * outH
                let shrink = pixels > maxPixels ? sqrt(maxPixels / pixels) : 1.0
                let finalW = max(1.0, floor(outW * shrink))
                let finalH = max(1.0, floor(outH * shrink))
                let format = UIGraphicsImageRendererFormat()
                format.scale = 1.0
                format.opaque = true
                let renderer = UIGraphicsImageRenderer(size: CGSize(width: finalW, height: finalH), format: format)
                let image = renderer.image { context in
                    let cg = context.cgContext
                    cg.setFillColor(UIColor.white.cgColor)
                    cg.fill(CGRect(x: 0, y: 0, width: finalW, height: finalH))
                    cg.saveGState()
                    let scaleX = CGFloat(finalW) / CGFloat(pageWidth)
                    let scaleY = CGFloat(finalH) / CGFloat(pageHeight)
                    cg.translateBy(x: 0, y: CGFloat(finalH))
                    cg.scaleBy(x: scaleX, y: -scaleY)
                    page.draw(with: .mediaBox, to: cg)
                    cg.restoreGState()
                }
                guard let png = image.pngData() else {
                    throw NSError(domain: "xgrass", code: 1, userInfo: [NSLocalizedDescriptionKey: "render_failed"])
                }
                resolve(png.base64EncodedString())
            } catch {
                reject("E_PDF", error.localizedDescription, error)
            }
        }
    }

    // MARK: apps / webview

    @objc(getAppOpenUrl:resolver:rejecter:)
    func getAppOpenUrl(
        _ appKey: String,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        resolve(nil)
    }

    @objc(clearWebViewData:rejecter:)
    func clearWebViewData(
        _ resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        DispatchQueue.global(qos: .userInitiated).async {
            let store = WKWebsiteDataStore.default()
            let group = DispatchGroup()
            group.enter()
            store.httpCookieStore.getAllCookies { cookies in
                if cookies.isEmpty {
                    group.leave()
                } else {
                    let cookieGroup = DispatchGroup()
                    for cookie in cookies {
                        cookieGroup.enter()
                        store.httpCookieStore.delete(cookie) { cookieGroup.leave() }
                    }
                    cookieGroup.notify(queue: .global()) { group.leave() }
                }
            }
            group.wait()
            let dataGroup = DispatchGroup()
            dataGroup.enter()
            store.removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), modifiedSince: .distantPast) {
                dataGroup.leave()
            }
            dataGroup.wait()
            URLCache.shared.removeAllCachedResponses()
            resolve(nil)
        }
    }

    @objc(setWebViewCookies:cookiesJson:resolver:rejecter:)
    func setWebViewCookies(
        _ urlString: String,
        cookiesJson: String,
        resolver resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        guard let url = URL(string: urlString), let scheme = url.scheme?.lowercased(), scheme == "https" || scheme == "http" else {
            reject("E_WEBVIEW_COOKIE", "invalid_url", nil)
            return
        }
        guard let data = cookiesJson.data(using: .utf8),
              let rawList = (try? JSONSerialization.jsonObject(with: data)) as? [String] else {
            reject("E_WEBVIEW_COOKIE", "invalid_cookie", nil)
            return
        }
        var cookies: [HTTPCookie] = []
        for raw in rawList {
            var value = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            if value.lowercased().hasPrefix("set-cookie:") {
                value = String(value.dropFirst("set-cookie:".count)).trimmingCharacters(in: .whitespacesAndNewlines)
            }
            if value.isEmpty || value.contains("\r") || value.contains("\n") {
                reject("E_WEBVIEW_COOKIE", "invalid_cookie", nil)
                return
            }
            let parsed = HTTPCookie.cookies(withResponseHeaderFields: ["Set-Cookie": value], for: url)
            if parsed.isEmpty {
                reject("E_WEBVIEW_COOKIE", "invalid_cookie", nil)
                return
            }
            cookies.append(contentsOf: parsed)
        }
        DispatchQueue.global(qos: .userInitiated).async {
            let store = WKWebsiteDataStore.default().httpCookieStore
            let group = DispatchGroup()
            for cookie in cookies {
                group.enter()
                store.setCookie(cookie) { group.leave() }
            }
            group.wait()
            resolve(nil)
        }
    }

    @objc(getPendingNotificationTap:rejecter:)
    func getPendingNotificationTap(
        _ resolve: @escaping RCTPromiseResolveBlock,
        rejecter reject: @escaping RCTPromiseRejectBlock
    ) {
        resolve(XgrassNotificationDelegate.shared.takePendingTap())
    }
}

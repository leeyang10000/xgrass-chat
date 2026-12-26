import Foundation
import CryptoKit
import Security

struct HTTPResponseData: Sendable {
    let status: Int
    let headers: [String: String]
    let body: Data
    let setCookies: [String]
}

struct TlsProbeInfo: Equatable, Sendable {
    let pem: String
    let fingerprintSHA256: String
    let subject: String
    let notBefore: String
    let notAfter: String
    let systemTrusted: Bool
    let pinnedTrusted: Bool
}

enum TlsProbeError: LocalizedError {
    case invalidOrigin(String)
    case noCertificate
    case network(String)
    var errorDescription: String? {
        switch self {
        case .invalidOrigin(let message): return message
        case .noCertificate: return "节点未提供 TLS 证书"
        case .network(let message): return message
        }
    }
}

enum TLSMaterial {
    static func certificates(fromPEM pem: String) -> [SecCertificate] {
        var result: [SecCertificate] = []
        let trimmed = pem.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty { return [] }
        // Accept either a full PEM block or raw base64 DER.
        let lines = trimmed.components(separatedBy: .newlines)
            .filter { !$0.hasPrefix("-----") }
            .joined()
        if let data = Data(base64Encoded: lines, options: [.ignoreUnknownCharacters]),
           let cert = SecCertificateCreateWithData(nil, data as CFData) {
            result.append(cert)
        }
        return result
    }

    static func pem(fromDER data: Data) -> String {
        let base64 = data.base64EncodedString(options: [.lineLength64Characters, .endLineWithLineFeed])
        return "-----BEGIN CERTIFICATE-----\n\(base64)\n-----END CERTIFICATE-----\n"
    }

    static func fingerprint(_ data: Data) -> String {
        SHA256.hash(data: data).map { String(format: "%02X", $0) }.joined()
    }

    static func certificateInfo(trust: SecTrust, host: String) -> (info: TlsProbeInfo, systemTrusted: Bool)? {
        let chain = (SecTrustCopyCertificateChain(trust) as? [SecCertificate]) ?? []
        guard let leaf = chain.first else { return nil }
        let der = SecCertificateCopyData(leaf) as Data
        let pem = pem(fromDER: der)
        let subject = SecCertificateCopySubjectSummary(leaf) as String? ?? host

        var systemTrusted = false
        var evalError: CFError?
        if SecTrustEvaluateWithError(trust, &evalError) {
            systemTrusted = true
        }

        // Evaluate with the explicit SSL hostname policy so hostname and
        // validity checks are reflected even when the chain is private.
        let policy = SecPolicyCreateSSL(true, host as CFString)
        SecTrustSetPolicies(trust, policy)
        let hostPolicyTrusted = SecTrustEvaluateWithError(trust, &evalError)

        let (notBefore, notAfter) = validityDates(leaf)
        let info = TlsProbeInfo(pem: pem, fingerprintSHA256: fingerprint(der), subject: subject,
                                notBefore: notBefore, notAfter: notAfter,
                                systemTrusted: systemTrusted || hostPolicyTrusted,
                                pinnedTrusted: false)
        return (info, systemTrusted || hostPolicyTrusted)
    }

    static func evaluate(trust: SecTrust, host: String, pinnedPEM: String?) -> Bool {
        let policy = SecPolicyCreateSSL(true, host as CFString)
        SecTrustSetPolicies(trust, policy)
        if let pinnedPEM, !pinnedPEM.isEmpty {
            let pinned = certificates(fromPEM: pinnedPEM)
            if !pinned.isEmpty {
                SecTrustSetAnchorCertificates(trust, pinned as CFArray)
                SecTrustSetAnchorCertificatesOnly(trust, true)
                var evalError: CFError?
                if SecTrustEvaluateWithError(trust, &evalError) { return true }
            }
        }
        // System trust is evaluated by the caller before pinning; if the
        // explicit anchor evaluation failed, reject rather than silently
        // accepting some other CA.
        return false
    }

    private static func validityDates(_ cert: SecCertificate) -> (String, String) {
        // Validity is enforced by SecTrustEvaluateWithError above; iOS does not
        // expose SecCertificateCopyValues, so return empty display strings
        // while still rejecting expired/not-yet-valid certificates.
        _ = cert
        return ("", "")
    }
}

final class PinnedSessionDelegate: NSObject, URLSessionDelegate, URLSessionTaskDelegate {
    let pinnedPEM: String?
    private let lock = NSLock()
    private var captured: TlsProbeInfo?

    init(pinnedPEM: String?) {
        self.pinnedPEM = pinnedPEM
    }

    var capturedInfo: TlsProbeInfo? {
        lock.lock(); defer { lock.unlock() }
        return captured
    }

    func urlSession(_ session: URLSession, task: URLSessionTask,
                    willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest,
                    completionHandler: @escaping (URLRequest?) -> Void) {
        // Never follow redirects on API/SSE/control-plane traffic; a redirect
        // could leak credentials or downgrade trust.
        completionHandler(nil)
    }

    func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
                    completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        guard challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust,
              let trust = challenge.protectionSpace.serverTrust else {
            completionHandler(.performDefaultHandling, nil)
            return
        }
        let host = challenge.protectionSpace.host
        var info = TLSMaterial.certificateInfo(trust: trust, host: host)?.info
        let systemTrusted = info?.systemTrusted ?? false
        var trusted = systemTrusted
        if !trusted, let pinned = pinnedPEM, !pinned.isEmpty {
            trusted = TLSMaterial.evaluate(trust: trust, host: host, pinnedPEM: pinned)
            if var value = info {
                value = TlsProbeInfo(pem: value.pem, fingerprintSHA256: value.fingerprintSHA256,
                                     subject: value.subject, notBefore: value.notBefore,
                                     notAfter: value.notAfter, systemTrusted: false, pinnedTrusted: trusted)
                info = value
            }
        }
        if let info {
            lock.lock()
            captured = info
            lock.unlock()
        }
        if trusted {
            completionHandler(.useCredential, URLCredential(trust: trust))
        } else {
            completionHandler(.cancelAuthenticationChallenge, nil)
        }
    }
}

final class HttpClient {
    let delegate: PinnedSessionDelegate
    let session: URLSession
    let allowsHTTP: Bool

    init(pinnedPEM: String? = nil, timeout: TimeInterval = 20, allowsHTTP: Bool = false,
         configuration: URLSessionConfiguration? = nil) {
        let config = configuration ?? URLSessionConfiguration.ephemeral
        config.httpShouldSetCookies = false
        config.httpCookieAcceptPolicy = .never
        config.httpCookieStorage = nil
        config.urlCache = nil
        config.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        config.timeoutIntervalForRequest = timeout
        config.timeoutIntervalForResource = timeout * 4
        config.waitsForConnectivity = false
        config.httpAdditionalHeaders = ["Accept-Language": Locale.preferredLanguages.first ?? "zh-Hans"]
        self.delegate = PinnedSessionDelegate(pinnedPEM: pinnedPEM)
        self.session = URLSession(configuration: config, delegate: delegate, delegateQueue: nil)
        self.allowsHTTP = allowsHTTP
    }

    deinit {
        session.finishTasksAndInvalidate()
    }

    func send(_ request: URLRequest) async throws -> HTTPResponseData {
        do {
            let (data, response) = try await session.data(for: request)
            guard let http = response as? HTTPURLResponse else {
                throw XgrassError.node("响应无效", code: "invalid_response", network: true)
            }
            return Self.response(http: http, data: data)
        } catch let error as XgrassError {
            throw error
        } catch let error as URLError {
            throw Self.mapError(error)
        } catch {
            throw XgrassError.node(error.localizedDescription, code: "network_error", network: true)
        }
    }

    func bytes(for request: URLRequest) async throws -> (URLSession.AsyncBytes, HTTPURLResponse) {
        do {
            let (bytes, response) = try await session.bytes(for: request)
            guard let http = response as? HTTPURLResponse else {
                throw XgrassError.node("响应无效", code: "invalid_response", network: true)
            }
            return (bytes, http)
        } catch let error as XgrassError {
            throw error
        } catch let error as URLError {
            throw Self.mapError(error)
        } catch {
            throw XgrassError.node(error.localizedDescription, code: "network_error", network: true)
        }
    }

    static func mapError(_ error: URLError) -> XgrassError {
        if error.code == .cancelled {
            return XgrassError(message: "请求已取消", code: "aborted", aborted: true)
        }
        let certificateCodes: Set<URLError.Code> = [.serverCertificateUntrusted, .serverCertificateHasBadDate,
            .serverCertificateHasUnknownRoot, .serverCertificateNotYetValid,
            .clientCertificateRejected, .clientCertificateRequired]
        if certificateCodes.contains(error.code) {
            return XgrassError.node("节点 TLS 证书不受信任", code: "tls_certificate", certificate: true, phase: .tls)
        }
        switch error.code {
        case .timedOut: return XgrassError.node("连接超时", code: "timeout", network: true)
        case .notConnectedToInternet: return XgrassError.node("当前无网络连接", code: "offline", network: true)
        case .cannotFindHost, .dnsLookupFailed: return XgrassError.node("无法解析节点主机名", code: "dns_error", network: true)
        case .cannotConnectToHost: return XgrassError.node("无法连接到节点", code: "connect_failed", network: true)
        default: return XgrassError.node(error.localizedDescription, code: "network_error", network: true)
        }
    }

    static func response(http: HTTPURLResponse, data: Data) -> HTTPResponseData {
        var headers: [String: String] = [:]
        var cookies: [String] = []
        for (key, value) in http.allHeaderFields {
            let name = "\(key)"
            if name.lowercased() == "set-cookie" {
                if let list = value as? [String] { cookies.append(contentsOf: list) } else { cookies.append("\(value)") }
            } else if headers[name] == nil {
                headers[name] = "\(value)"
            }
        }
        return HTTPResponseData(status: http.statusCode, headers: headers, body: data, setCookies: cookies)
    }
}

/// Unauthenticated TLS probe: fetches the leaf certificate (and verifies it
/// against the system trust or an explicit pin) without sending any credentials.
enum TlsProbe {
    static func probeResult(origin: String, pinnedPEM: String? = nil,
                            timeout: TimeInterval = 6) async -> (info: TlsProbeInfo?, error: Error?) {
        guard let url = URL(string: origin.trimmingCharacters(in: .whitespacesAndNewlines).trimmingSuffix("/") + "/api/meta") else {
            return (nil, nil)
        }
        let config = URLSessionConfiguration.ephemeral
        config.httpShouldSetCookies = false
        config.timeoutIntervalForRequest = timeout
        config.timeoutIntervalForResource = timeout
        config.waitsForConnectivity = false
        let delegate = PinnedSessionDelegate(pinnedPEM: pinnedPEM)
        let session = URLSession(configuration: config, delegate: delegate, delegateQueue: nil)
        defer { session.finishTasksAndInvalidate() }
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.setValue("ios", forHTTPHeaderField: "X-Xgrass-Client")
        do {
            _ = try await session.data(for: request)
            return (delegate.capturedInfo, nil)
        } catch {
            return (delegate.capturedInfo, error)
        }
    }

    static func probe(origin: String, pinnedPEM: String? = nil, timeout: TimeInterval = 6) async -> TlsProbeInfo? {
        await probeResult(origin: origin, pinnedPEM: pinnedPEM, timeout: timeout).info
    }
}

private extension String {
    func trimmingSuffix(_ suffix: String) -> String {
        var value = self
        while value.hasSuffix(suffix) { value.removeLast(suffix.count) }
        return value
    }
}

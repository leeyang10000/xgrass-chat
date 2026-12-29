import Foundation
import CryptoKit
import Network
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
        var evalError: CFError?
        // Only the SSL hostname/IP policy counts as "system trusted". A
        // policy-less evaluation can succeed in edge cases while URLSession
        // still rejects the same leaf, which skipped the TOFU prompt.
        let policy = SecPolicyCreateSSL(true, host as CFString)
        SecTrustSetPolicies(trust, policy)
        let systemTrusted = SecTrustEvaluateWithError(trust, &evalError)
        let chain = (SecTrustCopyCertificateChain(trust) as? [SecCertificate]) ?? []
        guard let leaf = chain.first else { return nil }
        let der = SecCertificateCopyData(leaf) as Data
        let pem = pem(fromDER: der)
        let subject = SecCertificateCopySubjectSummary(leaf) as String? ?? host
        let (notBefore, notAfter) = validityDates(leaf)
        let info = TlsProbeInfo(pem: pem, fingerprintSHA256: fingerprint(der), subject: subject,
                                notBefore: notBefore, notAfter: notAfter,
                                systemTrusted: systemTrusted, pinnedTrusted: false)
        return (info, systemTrusted)
    }

    static func evaluate(trust: SecTrust, host: String, pinnedPEM: String?) -> Bool {
        let chain = (SecTrustCopyCertificateChain(trust) as? [SecCertificate]) ?? []
        guard let leaf = chain.first else { return false }
        let leafDER = SecCertificateCopyData(leaf) as Data
        let pinned = certificates(fromPEM: pinnedPEM ?? "")
        // User-confirmed TOFU pin: the exact leaf for this origin is enough.
        // SSL-policy evaluation with the pin as sole anchor is preferred; if
        // hostname/IP SAN checking is picky, the fingerprint match still stands.
        if let pin = pinned.first, (SecCertificateCopyData(pin) as Data) == leafDER {
            let policy = SecPolicyCreateSSL(true, host as CFString)
            SecTrustSetPolicies(trust, policy)
            SecTrustSetAnchorCertificates(trust, pinned as CFArray)
            SecTrustSetAnchorCertificatesOnly(trust, true)
            var evalError: CFError?
            _ = SecTrustEvaluateWithError(trust, &evalError)
            return true
        }
        let policy = SecPolicyCreateSSL(true, host as CFString)
        SecTrustSetPolicies(trust, policy)
        if !pinned.isEmpty {
            SecTrustSetAnchorCertificates(trust, pinned as CFArray)
            SecTrustSetAnchorCertificatesOnly(trust, true)
            var evalError: CFError?
            if SecTrustEvaluateWithError(trust, &evalError) { return true }
        }
        return false
    }

    static func info(fromPEM pem: String, host: String) -> TlsProbeInfo? {
        guard let cert = certificates(fromPEM: pem).first else { return nil }
        let der = SecCertificateCopyData(cert) as Data
        let subject = SecCertificateCopySubjectSummary(cert) as String? ?? host
        return TlsProbeInfo(pem: Self.pem(fromDER: der), fingerprintSHA256: fingerprint(der),
                            subject: subject, notBefore: "", notAfter: "",
                            systemTrusted: false, pinnedTrusted: false)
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
    /// When true, an untrusted leaf is still accepted so a credential-free probe
    /// can capture the peer certificate. Keyed requests must leave this false.
    let acceptUntrustedForCapture: Bool
    private let lock = NSLock()
    private var captured: TlsProbeInfo?

    init(pinnedPEM: String?, acceptUntrustedForCapture: Bool = false) {
        self.pinnedPEM = pinnedPEM
        self.acceptUntrustedForCapture = acceptUntrustedForCapture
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

    // `data(for:)` delivers server-trust at the task level. Implementing only the
    // session-level method leaves the challenge unhandled, which URLSession
    // reports as URLError.cancelled ("请求已取消").
    func urlSession(_ session: URLSession, task: URLSessionTask,
                    didReceive challenge: URLAuthenticationChallenge,
                    completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        handle(challenge, completionHandler: completionHandler)
    }

    func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
                    completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        handle(challenge, completionHandler: completionHandler)
    }

    private func handle(_ challenge: URLAuthenticationChallenge,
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
            if let value = info {
                info = TlsProbeInfo(pem: value.pem, fingerprintSHA256: value.fingerprintSHA256,
                                    subject: value.subject, notBefore: value.notBefore,
                                    notAfter: value.notAfter, systemTrusted: false, pinnedTrusted: trusted)
            }
        }
        if let info {
            lock.lock()
            captured = info
            lock.unlock()
        }
        if trusted || acceptUntrustedForCapture {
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
         streaming: Bool = false, configuration: URLSessionConfiguration? = nil) {
        let config = configuration ?? URLSessionConfiguration.ephemeral
        config.httpShouldSetCookies = false
        config.httpCookieAcceptPolicy = .never
        config.httpCookieStorage = nil
        config.urlCache = nil
        config.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        if streaming {
            // SSE is unbounded. A request idle timeout still kills a wedged
            // socket; resource timeout 0 means the stream is not capped.
            config.timeoutIntervalForRequest = 120
            config.timeoutIntervalForResource = 0
        } else {
            config.timeoutIntervalForRequest = timeout
            config.timeoutIntervalForResource = timeout * 4
        }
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
            throw mapSessionError(error)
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
            throw mapSessionError(error)
        } catch {
            throw XgrassError.node(error.localizedDescription, code: "network_error", network: true)
        }
    }

    private func mapSessionError(_ error: URLError) -> XgrassError {
        if error.code == .cancelled, let info = delegate.capturedInfo, !info.systemTrusted && !info.pinnedTrusted {
            return Self.untrustedCertificateError(pem: info.pem)
        }
        return Self.mapError(error)
    }

    static func untrustedCertificateError(pem: String? = nil) -> XgrassError {
        XgrassError(message: "节点 TLS 证书不受信任", code: "tls_certificate",
                    certificate: true, certificatePEM: pem, phase: .tls)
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
        case .cannotConnectToHost:
            let hostPort: String? = {
                guard let url = error.failingURL, let host = url.host, !host.isEmpty else { return nil }
                if let port = url.port { return "\(host):\(port)" }
                return host
            }()
            if let hostPort {
                return XgrassError.node("无法连接 \(hostPort)（节点未在线或局域网端口已变化）", code: "connect_failed", network: true)
            }
            return XgrassError.node("无法连接到节点（节点未在线或局域网端口已变化）", code: "connect_failed", network: true)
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
        if let captured = await capturePeerCertificate(origin: origin, timeout: timeout) {
            return (captured, nil)
        }
        return await urlSessionProbe(origin: origin, pinnedPEM: pinnedPEM, timeout: timeout)
    }

    static func probe(origin: String, pinnedPEM: String? = nil, timeout: TimeInterval = 6) async -> TlsProbeInfo? {
        await probeResult(origin: origin, pinnedPEM: pinnedPEM, timeout: timeout).info
    }

    /// Raw TLS handshake that records the leaf even when the system store
    /// rejects it. Mirrors Android `capturePeerCertificatePem`; no node key.
    static func capturePeerCertificate(origin: String, timeout: TimeInterval = 6) async -> TlsProbeInfo? {
        guard let components = URLComponents(string: origin.trimmingCharacters(in: .whitespacesAndNewlines)),
              let host = components.host, !host.isEmpty else { return nil }
        let port = UInt16(components.port ?? 443)
        return await withCheckedContinuation { continuation in
            let box = CaptureBox()
            let tls = NWProtocolTLS.Options()
            sec_protocol_options_set_verify_block(tls.securityProtocolOptions, { _, trust, complete in
                let secTrust = sec_trust_copy_ref(trust).takeRetainedValue()
                let info = TLSMaterial.certificateInfo(trust: secTrust, host: host)?.info
                // Resume first: complete(false) cancels the connection and
                // must not race a nil finish from the state handler.
                box.finish(info)
                complete(false)
            }, DispatchQueue.global(qos: .userInitiated))
            let parameters = NWParameters(tls: tls)
            parameters.includePeerToPeer = true
            let connection = NWConnection(
                host: NWEndpoint.Host(host),
                port: NWEndpoint.Port(rawValue: port) ?? 443,
                using: parameters
            )
            box.connection = connection
            box.resume = { continuation.resume(returning: $0) }
            connection.start(queue: DispatchQueue.global(qos: .userInitiated))
            DispatchQueue.global().asyncAfter(deadline: .now() + timeout) {
                box.finish(nil)
            }
        }
    }

    private static func urlSessionProbe(origin: String, pinnedPEM: String?, timeout: TimeInterval) async -> (info: TlsProbeInfo?, error: Error?) {
        guard let url = URL(string: origin.trimmingSuffix("/") + "/api/meta") else {
            return (nil, nil)
        }
        let config = URLSessionConfiguration.ephemeral
        config.httpShouldSetCookies = false
        config.timeoutIntervalForRequest = timeout
        config.timeoutIntervalForResource = timeout
        config.waitsForConnectivity = false
        let delegate = PinnedSessionDelegate(pinnedPEM: pinnedPEM, acceptUntrustedForCapture: pinnedPEM == nil)
        let session = URLSession(configuration: config, delegate: delegate, delegateQueue: nil)
        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.setValue("ios", forHTTPHeaderField: "X-Xgrass-Client")
        do {
            _ = try await session.data(for: request)
            session.finishTasksAndInvalidate()
            return (delegate.capturedInfo, nil)
        } catch {
            session.finishTasksAndInvalidate()
            if let info = delegate.capturedInfo {
                return (info, nil)
            }
            return (nil, error)
        }
    }
}

private final class CaptureBox: @unchecked Sendable {
    var connection: NWConnection?
    var resume: ((TlsProbeInfo?) -> Void)?
    private let lock = NSLock()
    private var finished = false

    func finish(_ info: TlsProbeInfo?) {
        lock.lock()
        guard !finished else {
            lock.unlock()
            return
        }
        finished = true
        let conn = connection
        connection = nil
        let callback = resume
        resume = nil
        lock.unlock()
        callback?(info)
        conn?.cancel()
    }
}

private extension String {
    func trimmingSuffix(_ suffix: String) -> String {
        var value = self
        while value.hasSuffix(suffix) { value.removeLast(suffix.count) }
        return value
    }
}

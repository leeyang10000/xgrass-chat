import AVFoundation
import Foundation

/// Fetches node HLS playlists and MPEG-TS segments with the same Bearer / relay
/// ticket / TLS pin as `HarnessAPI`. Playlists are rewritten so subsequent
/// segment URIs stay on this custom scheme (AVPlayer never intercepts https).
final class NodeMediaResourceLoader: NSObject, AVAssetResourceLoaderDelegate {
    let origin: String
    let headers: [String: String]
    private let realScheme: String
    private let http: HttpClient
    private let lock = NSLock()
    private var tasks: [NSObject: Task<Void, Never>] = [:]

    init(origin: String, headers: [String: String], pinnedPEM: String?, allowsHTTP: Bool) {
        self.origin = origin.hasSuffix("/") ? String(origin.dropLast()) : origin
        self.headers = headers
        self.realScheme = URL(string: origin)?.scheme ?? "https"
        self.http = HttpClient(pinnedPEM: pinnedPEM, timeout: 90, allowsHTTP: allowsHTTP)
        super.init()
    }

    func resourceLoader(_ resourceLoader: AVAssetResourceLoader,
                        shouldWaitForLoadingOfRequestedResource loadingRequest: AVAssetResourceLoadingRequest) -> Bool {
        guard let customURL = loadingRequest.request.url,
              let realURL = HlsPlaylist.realURL(from: customURL, scheme: realScheme),
              isAllowed(realURL) else {
            loadingRequest.finishLoading(with: Self.denied)
            return true
        }
        let task = Task { [weak self] in
            guard let self else { return }
            await self.fulfill(loadingRequest, realURL: realURL)
        }
        lock.lock()
        tasks[loadingRequest] = task
        lock.unlock()
        return true
    }

    func resourceLoader(_ resourceLoader: AVAssetResourceLoader,
                        didCancel loadingRequest: AVAssetResourceLoadingRequest) {
        lock.lock()
        let task = tasks.removeValue(forKey: loadingRequest)
        lock.unlock()
        task?.cancel()
    }

    private func fulfill(_ loadingRequest: AVAssetResourceLoadingRequest, realURL: URL) async {
        defer {
            lock.lock()
            tasks.removeValue(forKey: loadingRequest)
            lock.unlock()
        }
        do {
            var request = URLRequest(url: realURL)
            request.httpMethod = "GET"
            request.setValue("*/*", forHTTPHeaderField: "Accept")
            for (name, value) in headers {
                request.setValue(value, forHTTPHeaderField: name)
            }
            let response = try await http.send(request)
            if Task.isCancelled { return }
            guard (200..<300).contains(response.status) else {
                loadingRequest.finishLoading(with: NSError(
                    domain: "XgrassMedia",
                    code: response.status,
                    userInfo: [NSLocalizedDescriptionKey: "节点返回 HTTP \(response.status)，无法读取媒体流"]
                ))
                return
            }
            let playlist = HlsPlaylist.isPlaylistPath(realURL.path)
            var body = response.body
            if playlist {
                let text = String(data: body, encoding: .utf8) ?? ""
                let rewritten = HlsPlaylist.absolutize(text, origin: HlsPlaylist.customOriginPrefix(realOrigin: origin))
                body = Data(rewritten.utf8)
            }
            if let info = loadingRequest.contentInformationRequest {
                info.contentType = playlist ? "public.mpeg-url" : "public.mpeg-2-transport-stream"
                info.contentLength = Int64(body.count)
                info.isByteRangeAccessSupported = true
            }
            if let dataRequest = loadingRequest.dataRequest {
                let offset = Int(dataRequest.requestedOffset)
                guard offset >= 0, offset <= body.count else {
                    loadingRequest.finishLoading(with: Self.denied)
                    return
                }
                let remaining = body.count - offset
                let length: Int
                if dataRequest.requestsAllDataToEndOfResource || dataRequest.requestedLength < 0 {
                    length = remaining
                } else {
                    length = min(remaining, dataRequest.requestedLength)
                }
                dataRequest.respond(with: body.subdata(in: offset..<(offset + length)))
            }
            loadingRequest.finishLoading()
        } catch is CancellationError {
            return
        } catch {
            if !Task.isCancelled {
                loadingRequest.finishLoading(with: error)
            }
        }
    }

    private func isAllowed(_ url: URL) -> Bool {
        let allowed = origin + "/api/attachment"
        return url.absoluteString.hasPrefix(allowed + "?") || url.absoluteString.hasPrefix(allowed + "/")
            || url.absoluteString == allowed
    }

    private static let denied = NSError(
        domain: "XgrassMedia",
        code: 403,
        userInfo: [NSLocalizedDescriptionKey: "媒体地址不受信任"]
    )
}

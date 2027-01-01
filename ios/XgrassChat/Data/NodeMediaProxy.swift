import Foundation
import Network

/// AVPlayer accepts playlist bytes from a custom loader but requires HTTP redirects
/// for HLS segments. The node's credentials and TLS pin cannot follow those redirects.
final class NodeMediaProxy {
    private let api: HarnessAPI
    private let path: String
    private let http: HttpClient
    private let prefix = "/\(UUID().uuidString)/"
    private let queue = DispatchQueue(label: "xgrass.media-proxy")
    private let listener: NWListener
    private var connections: [ObjectIdentifier: NWConnection] = [:]
    private let durationLock = NSLock()
    private var packedDuration: Double = 0

    var playlistDuration: Double {
        durationLock.lock()
        defer { durationLock.unlock() }
        return packedDuration
    }

    init(api: HarnessAPI, path: String, configuration: URLSessionConfiguration? = nil) throws {
        self.api = api
        self.path = path
        http = HttpClient(pinnedPEM: api.pinnedCertPEM, timeout: 90,
                          allowsHTTP: api.allowsLoopbackHTTP, configuration: configuration)
        let params = NWParameters.tcp
        params.requiredInterfaceType = .loopback
        params.requiredLocalEndpoint = .hostPort(host: .ipv4(.loopback), port: .any)
        listener = try NWListener(using: params)
    }

    func start() async throws -> URL {
        let (ports, continuation) = AsyncThrowingStream<UInt16, Error>.makeStream()
        listener.stateUpdateHandler = { [weak listener] state in
            switch state {
            case .ready:
                if let port = listener?.port { continuation.yield(port.rawValue) }
                continuation.finish()
            case .failed(let error), .waiting(let error):
                continuation.finish(throwing: error)
            case .cancelled:
                continuation.finish(throwing: CancellationError())
            default: break
            }
        }
        listener.newConnectionHandler = { [weak self] connection in
            guard let self else { connection.cancel(); return }
            let id = ObjectIdentifier(connection)
            self.connections[id] = connection
            connection.stateUpdateHandler = { [weak self] state in
                switch state {
                case .cancelled, .failed: self?.connections[id] = nil
                default: break
                }
            }
            connection.start(queue: self.queue)
            self.receiveHeaders(connection, buffer: Data())
        }
        listener.start(queue: queue)
        for try await port in ports {
            if let url = URL(string: "http://127.0.0.1:\(port)\(prefix)\(HlsPlaylist.index)") { return url }
        }
        throw URLError(.cannotConnectToHost)
    }

    func stop() {
        listener.cancel()
        http.session.invalidateAndCancel()
        queue.async {
            for connection in self.connections.values { connection.cancel() }
            self.connections.removeAll()
        }
    }

    deinit { listener.cancel() }

    private func receiveHeaders(_ connection: NWConnection, buffer: Data) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 16 * 1024) { [weak self] data, _, done, error in
            guard let self, error == nil, let data, buffer.count + data.count <= 32 * 1024 else {
                connection.cancel()
                return
            }
            let bytes = buffer + data
            guard let end = bytes.range(of: Data("\r\n\r\n".utf8)) else {
                if done { connection.cancel() } else { self.receiveHeaders(connection, buffer: bytes) }
                return
            }
            let line = String(decoding: bytes[..<end.lowerBound].prefix { $0 != 13 }, as: UTF8.self)
            let parts = line.split(separator: " ")
            guard parts.count == 3, parts[0] == "GET" || parts[0] == "HEAD", parts[1].hasPrefix(self.prefix) else {
                self.reply(connection, status: 403)
                return
            }
            let name = String(parts[1].dropFirst(self.prefix.count))
            guard name == HlsPlaylist.index || HlsPlaylist.isSegment(name) else {
                self.reply(connection, status: 403)
                return
            }
            let head = parts[0] == "HEAD"
            Task { await self.serve(connection, name: name, head: head) }
        }
    }

    private func serve(_ connection: NWConnection, name: String, head: Bool) async {
        let playlist = name == HlsPlaylist.index
        do {
            let request = try await api.hlsRequest(path: path, segment: playlist ? nil : name)
            let response = try await http.send(request)
            guard response.status == 200 else {
                reply(connection, status: (400...599).contains(response.status) ? response.status : 502)
                return
            }
            let body = playlist ? try HlsPlaylist.localize(response.body) : response.body
            if playlist {
                let seconds = HlsPlaylist.durationSeconds(from: body)
                durationLock.lock()
                packedDuration = max(packedDuration, seconds)
                durationLock.unlock()
            }
            reply(connection, status: 200, type: playlist ? "application/vnd.apple.mpegurl" : "video/mp2t",
                  body: body, head: head)
        } catch {
            reply(connection, status: 502)
        }
    }

    private func reply(_ connection: NWConnection, status: Int, type: String = "text/plain",
                       body: Data = Data(), head: Bool = false) {
        var header = "HTTP/1.1 \(status) \(status == 200 ? "OK" : "Error")\r\n"
        header += "Content-Type: \(type)\r\nContent-Length: \(body.count)\r\n"
        header += "Cache-Control: no-store\r\nConnection: close\r\n\r\n"
        var packet = Data(header.utf8)
        if !head { packet.append(body) }
        connection.send(content: packet, contentContext: .finalMessage, isComplete: true,
                        completion: .contentProcessed { _ in connection.cancel() })
    }
}

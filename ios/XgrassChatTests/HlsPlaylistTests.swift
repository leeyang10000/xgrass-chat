import XCTest
@testable import XgrassChat

final class HlsPlaylistTests: XCTestCase {
    func testPlaylistDurationUsesTagThenExtinfSum() {
        XCTAssertEqual(
            HlsPlaylist.durationSeconds(from: Data("#EXTM3U\n#EXTINF:2.0,\nseg_00000.ts\n#EXTINF:1.5,\nseg_00001.ts\n".utf8)),
            3.5,
            accuracy: 0.001
        )
        XCTAssertEqual(
            HlsPlaylist.durationSeconds(from: Data("#EXTM3U\n#EXT-X-XGRASS-DURATION:12.25\n#EXTINF:2.0,\nseg_00000.ts\n".utf8)),
            12.25,
            accuracy: 0.001
        )
        XCTAssertEqual(HlsPlaylist.durationSeconds(from: Data("#EXTM3U\n".utf8)), 0)
    }

    func testOnlyNodeTransportStreamSegmentsAreAccepted() throws {
        let raw = "#EXTM3U\r\n#EXTINF:2.0,\r\n/api/attachment/hls/seg?path=a&name=seg_00000.ts\r\n#EXT-X-ENDLIST\r\n"
        let data = try HlsPlaylist.localize(Data(raw.utf8))
        XCTAssertEqual(String(decoding: data, as: UTF8.self), "#EXTM3U\n#EXTINF:2.0,\nseg_00000.ts\n#EXT-X-ENDLIST\n")
        for uri in ["https://example.org/bad.ts", "/api/attachment?path=a", "#EXT-X-KEY:URI=\"key\"",
                    "/api/attachment/hls/seg?name=../seg_00000.ts", "/api/attachment/hls/seg?name=seg_00X00.ts"] {
            XCTAssertThrowsError(try HlsPlaylist.localize(Data("#EXTM3U\n\(uri)\n".utf8)))
        }
    }

    func testLoopbackServesOnlyCurrentHlsSession() async throws {
        let api = try HarnessAPI(origin: "https://node.invalid/n/label", token: "test")
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [HlsNodeStub.self]
        let proxy = try NodeMediaProxy(api: api, path: "/音乐/a+b & c.mp3", configuration: config)
        defer { proxy.stop() }
        let url = try await proxy.start()
        XCTAssertEqual(url.host, "127.0.0.1")
        XCTAssertEqual(url.lastPathComponent, "index.m3u8")
        XCTAssertNil(url.query)
        let (data, _) = try await URLSession.shared.data(from: url)
        XCTAssertEqual(String(decoding: data, as: UTF8.self), "#EXTM3U\n#EXTINF:2,\nseg_00000.ts\n")
        let base = url.deletingLastPathComponent()
        let segment = base.appendingPathComponent("seg_00000.ts")
        let (body, response) = try await URLSession.shared.data(from: segment)
        XCTAssertEqual(body, Data([0x47, 0x40, 0x00]))
        XCTAssertEqual(response.mimeType, "video/mp2t")
        var head = URLRequest(url: segment)
        head.httpMethod = "HEAD"
        let (empty, metadata) = try await URLSession.shared.data(for: head)
        XCTAssertTrue(empty.isEmpty)
        XCTAssertEqual(metadata.expectedContentLength, Int64(body.count))
        for target in ["/api/attachment?path=secret", "/other/index.m3u8", "seg_00000.ts?path=other", "file.mp3"] {
            let request = try XCTUnwrap(URL(string: target, relativeTo: url))
            let (_, denied) = try await URLSession.shared.data(from: request)
            XCTAssertEqual((denied as? HTTPURLResponse)?.statusCode, 403)
        }
        let (_, failed) = try await URLSession.shared.data(from: base.appendingPathComponent("seg_00001.ts"))
        XCTAssertEqual((failed as? HTTPURLResponse)?.statusCode, 401)
    }
}

private final class HlsNodeStub: URLProtocol {
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func stopLoading() {}

    override func startLoading() {
        let url = request.url!
        XCTAssertEqual(url.host, "node.invalid")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer test")
        XCTAssertNil(request.value(forHTTPHeaderField: "Range"))
        XCTAssertTrue(url.absoluteString.contains("a%2Bb"))
        let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
        XCTAssertEqual(items.first { $0.name == "path" }?.value, "/音乐/a+b & c.mp3")
        let name = items.first { $0.name == "name" }?.value
        XCTAssertEqual(url.path, "/n/label/api/attachment/hls" + (name == nil ? "" : "/seg"))
        let playlist = "#EXTM3U\n#EXTINF:2,\n/api/attachment/hls/seg?path=unused&name=seg_00000.ts\n"
        let body = name == nil ? Data(playlist.utf8) : Data([0x47, 0x40, 0x00])
        let status = name == "seg_00001.ts" ? 401 : 200
        let response = HTTPURLResponse(url: url, statusCode: status, httpVersion: nil, headerFields: nil)!
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: body)
        client?.urlProtocolDidFinishLoading(self)
    }
}

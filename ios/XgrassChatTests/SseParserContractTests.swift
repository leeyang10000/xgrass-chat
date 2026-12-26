import XCTest
@testable import XgrassChat

final class SseParserContractTests: XCTestCase {
    private func contractURL(_ name: String) -> URL {
        URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("contracts/v1/\(name)")
    }

    func testSharedSseFixtureChunksSplitUtf8AndEvents() throws {
        let data = try Data(contentsOf: contractURL("sse.json"))
        let payload = try XCTUnwrap(JSONValue.parse(data))
        let chunks = payload.strList("chunks")
        XCTAssertFalse(chunks.isEmpty)
        let parser = SseParser()
        var frames: [SseFrame] = []
        for chunk in chunks {
            let bytes = try XCTUnwrap(Data(base64Encoded: chunk))
            frames.append(contentsOf: parser.push([UInt8](bytes)))
        }
        frames.append(contentsOf: parser.finish())
        let events = frames.compactMap(parseSseChatEvent)
        let expected = payload.objects("expected_events")
        XCTAssertEqual(events.count, expected.count)
        XCTAssertEqual(events.map(\.type), expected.map { $0.str("type") })
        XCTAssertEqual(events.compactMap { $0.type == "done" ? nil : $0.delta },
                       expected.filter { $0.str("type") != "done" }.map { $0.str("delta") })
        XCTAssertEqual(events[0].delta, "你好")
        XCTAssertEqual(events[1].delta, "世界")
    }

    func testByteByByteCrlfAndMultilineData() {
        let parser = SseParser()
        let raw = ": heartbeat\r\n\r\nevent: message\r\nid: 7\r\ndata: line1\r\ndata: line2\r\n\r\n"
        var frames: [SseFrame] = []
        for byte in raw.utf8 { frames.append(contentsOf: parser.push([byte])) }
        frames.append(contentsOf: parser.finish())
        XCTAssertEqual(frames, [SseFrame(event: "message", data: "line1\nline2", id: "7")])
    }

    func testSplitUtf8CodepointAndFinishFlush() {
        let parser = SseParser()
        let text = "data: 你好"
        let bytes = [UInt8](text.utf8)
        // Feed inside the final multi-byte character then finish.
        let frames = parser.push(Array(bytes.dropLast(1))) + parser.push(Array(bytes.suffix(1))) + parser.finish()
        XCTAssertEqual(frames.first?.data, "你好")
    }

    func testNonChatAndMalformedFramesIgnored() {
        let parser = SseParser()
        let frames = parser.push([UInt8]("event: ping\ndata: {}\n\ndata: {bad\n\n".utf8)) + parser.finish()
        XCTAssertEqual(parseSseChatEvent(frames[0]), nil)
        XCTAssertNil(parseSseChatEvent(frames[1]))
    }
}

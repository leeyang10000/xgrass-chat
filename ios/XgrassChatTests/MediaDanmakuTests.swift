import XCTest
@testable import XgrassChat

final class MediaDanmakuTests: XCTestCase {
    private let xml = """
    <?xml version="1.0"?>
    <i>
      <d p="1.5,1,25,16777215,0,0,0,0">hello</d>
      <d p="3,5,25,16711680,0,0,0,0">top &amp; &lt;b&gt;red&lt;/b&gt;</d>
      <d p="4,4,25,255,0,0,0,0">bottom</d>
    </i>
    """
    private let json = "[[1.5,0,16777215,\"u\",\"hello\"],[3,1,16711680,\"u\",\"top\"]]"

    func testParsesBilibiliXml() {
        let items = MediaDanmaku.parseBilibiliXml(xml)
        XCTAssertEqual(items.count, 3)
        XCTAssertEqual(items[0].text, "hello")
        XCTAssertEqual(items[0].time, 1.5)
        XCTAssertEqual(items[0].mode, "scroll")
        XCTAssertEqual(items[1].mode, "top")
        XCTAssertEqual(items[1].text, "top & red")
        XCTAssertEqual(items[1].color, 0xFF0000)
        XCTAssertEqual(items[2].mode, "bottom")
    }

    func testParsesDplayerJson() {
        let items = MediaDanmaku.parseDanmakuJson(json)
        XCTAssertEqual(items.count, 2)
        XCTAssertEqual(items[1].mode, "top")
        XCTAssertEqual(items[1].color, 0xFF0000)
    }

    func testParseSourceFollowsHint() {
        XCTAssertEqual(MediaDanmaku.parseDanmakuSource(xml, hint: "sidecar:xml")[0].text, "hello")
        XCTAssertEqual(MediaDanmaku.parseDanmakuSource(json, hint: "sidecar:json")[1].mode, "top")
    }
}

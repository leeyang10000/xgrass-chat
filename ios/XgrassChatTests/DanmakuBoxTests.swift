import XCTest
@testable import XgrassChat

final class DanmakuBoxTests: XCTestCase {
    func testRejectsPathEscapingDanmakuDownloadTargets() {
        XCTAssertTrue(DanmakuBox.validTarget(repo: "repo001", file: "01/aabbccddeeff00112233445566778899"))
        XCTAssertFalse(DanmakuBox.validTarget(repo: "repo1", file: "01/aabbccddeeff00112233445566778899"))
        XCTAssertFalse(DanmakuBox.validTarget(repo: "repo001", file: "../secret"))
        XCTAssertFalse(DanmakuBox.validTarget(repo: "repo001", file: "01/not-a-hash"))
    }

    func testParseSearchKeepsSuggestedAndDropsInvalidRows() {
        let parsed = DanmakuBox.parseSearch(JSONValue.parse("""
        {
          "query": "进击的巨人",
          "suggested": {
            "id": "dmrepository/repo001/01/aabbccddeeff00112233445566778899",
            "name": "进击的巨人 第01话",
            "from": "bilibili",
            "size": 205982,
            "score": 1280,
            "package": false,
            "repo": "repo001",
            "file": "01/aabbccddeeff00112233445566778899"
          },
          "results": [
            {
              "name": "进击的巨人 第01话",
              "from": "bilibili",
              "size": 205982,
              "score": 1280,
              "repo": "repo001",
              "file": "01/aabbccddeeff00112233445566778899"
            },
            { "name": "evil", "repo": "repo001", "file": "../nope" },
            { "name": "missing-file", "repo": "repo001" }
          ]
        }
        """))
        XCTAssertEqual(parsed.query, "进击的巨人")
        XCTAssertEqual(parsed.results.count, 1)
        XCTAssertEqual(parsed.results[0].name, "进击的巨人 第01话")
        XCTAssertEqual(parsed.suggested?.score, 1280)
        XCTAssertEqual(DanmakuBox.formatSize(205982), "201.2 KB")
    }
}

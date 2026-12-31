import XCTest
@testable import XgrassChat

final class HlsPlaylistTests: XCTestCase {
    func testPlaylistPathIgnoresSegments() {
        XCTAssertTrue(HlsPlaylist.isPlaylistPath("/api/attachment/hls"))
        XCTAssertTrue(HlsPlaylist.isPlaylistPath("/n/label/api/attachment/hls"))
        XCTAssertFalse(HlsPlaylist.isPlaylistPath("/api/attachment/hls/seg"))
        XCTAssertFalse(HlsPlaylist.isPlaylistPath("/n/label/api/attachment/hls/seg"))
    }

    func testRelayOriginKeepsTheNodePrefixOnSegmentURIs() {
        let raw = "#EXTM3U\n#EXTINF:2.0,\n/api/attachment/hls/seg?path=C%3A/work/clip.mp4&name=seg_00000.ts\n"
        let out = HlsPlaylist.absolutize(raw, origin: "https://chat-nodes.example.com/n/label")
        XCTAssertTrue(out.contains("https://chat-nodes.example.com/n/label/api/attachment/hls/seg?path=C%3A/work/clip.mp4&name=seg_00000.ts"))
        XCTAssertFalse(out.split(whereSeparator: \.isNewline).contains(where: { $0.hasPrefix("/api/") }))
        XCTAssertTrue(out.contains("#EXTM3U"))
    }

    func testCustomSchemePrefixSwapsOnlyTheScheme() {
        XCTAssertEqual(
            HlsPlaylist.customOriginPrefix(realOrigin: "https://chat-nodes.example.com/n/label"),
            "xgmedia://chat-nodes.example.com/n/label"
        )
        let play = HlsPlaylist.playbackURL(from: URL(string: "https://chat-nodes.example.com/n/label/api/attachment/hls?path=a.mp3")!)
        XCTAssertEqual(play.scheme, "xgmedia")
        XCTAssertEqual(play.host, "chat-nodes.example.com")
        XCTAssertEqual(play.path, "/n/label/api/attachment/hls")
        let real = HlsPlaylist.realURL(from: play, scheme: "https")
        XCTAssertEqual(real?.absoluteString, "https://chat-nodes.example.com/n/label/api/attachment/hls?path=a.mp3")
    }
}

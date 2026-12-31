import XCTest
@testable import XgrassChat

final class MediaCuesTests: XCTestCase {
    let vtt = """
    WEBVTT

    00:00:01.000 --> 00:00:04.000
    Hello

    00:00:05.000 --> 00:00:08.500
    World
    """

    let srt = """
    1
    00:00:01,000 --> 00:00:04,000
    Hello

    2
    00:00:05,000 --> 00:00:08,500
    World
    """

    let lrc = """
    [00:01.00]Hello
    [00:05.00]World
    [01:18.50]第三行
    """

    func testParsesWebvttSrtAndLrcIntoTimedCues() {
        let parsedVtt = MediaCues.parseWebVtt(vtt)
        XCTAssertEqual(parsedVtt.count, 2)
        XCTAssertEqual(parsedVtt[0].text, "Hello")
        XCTAssertEqual(parsedVtt[0].start, 1)
        XCTAssertEqual(parsedVtt[1].end, 8.5)

        let parsedSrt = MediaCues.parseSrt(srt)
        XCTAssertEqual(parsedSrt[1].text, "World")
        XCTAssertEqual(parsedSrt[1].start, 5)

        let parsedLrc = MediaCues.parseLrc(lrc)
        XCTAssertEqual(parsedLrc.count, 3)
        XCTAssertEqual(parsedLrc[1].end, 78.5)
        XCTAssertEqual(parsedLrc[2].text, "第三行")
        XCTAssertEqual(parsedLrc[2].end, .infinity)
    }

    func testParseCueSourcePicksFormatFromHintOrPayload() {
        XCTAssertEqual(MediaCues.parseCueSource(vtt, hint: "clip.vtt")[0].text, "Hello")
        XCTAssertEqual(MediaCues.parseCueSource(srt, hint: "clip.srt")[1].start, 5)
        XCTAssertEqual(MediaCues.parseCueSource(lrc, hint: "song.lrc")[2].start, 78.5)
        XCTAssertEqual(MediaCues.parseCueSource(lrc, hint: "sidecar:lrc")[0].text, "Hello")
    }

    func testActiveCueAndLyricsWindowFollowCurrentTime() {
        let cues = MediaCues.parseLrc(lrc)
        XCTAssertEqual(MediaCues.activeCueIndex(cues, time: 0.5), -1)
        XCTAssertEqual(MediaCues.activeCueIndex(cues, time: 1), 0)
        XCTAssertEqual(MediaCues.activeCueIndex(cues, time: 5), 1)
        XCTAssertEqual(MediaCues.activeCueIndex(cues, time: 90), 2)
        let window = MediaCues.lyricsWindow(cues, time: 5)
        XCTAssertEqual(window.previous, "Hello")
        XCTAssertEqual(window.current, "World")
        XCTAssertEqual(window.next, "第三行")
    }

    func testDefaultTrackPrefersSidecarAndSidecarIdsStayInWhitelist() {
        let embedded = CueTrack(id: "embedded:0", kind: "embedded", label: "eng", lang: nil)
        let sidecar = CueTrack(id: "sidecar:lrc", kind: "sidecar", label: "LRC", lang: nil)
        XCTAssertEqual(MediaCues.defaultCueTrack([embedded, sidecar])?.id, "sidecar:lrc")
        XCTAssertEqual(MediaCues.defaultCueTrack([embedded])?.id, "embedded:0")
        XCTAssertEqual(MediaCues.sidecarExtOf("sidecar:vtt"), "vtt")
        XCTAssertEqual(MediaCues.sidecarExtOf("sidecar:srt"), "srt")
        XCTAssertEqual(MediaCues.sidecarExtOf("sidecar:lrc"), "lrc")
        XCTAssertEqual(MediaCues.sidecarExtOf("sidecar:xml"), "xml")
        XCTAssertEqual(MediaCues.sidecarExtOf("sidecar:json"), "json")
        XCTAssertNil(MediaCues.sidecarExtOf("sidecar:txt"))
        XCTAssertNil(MediaCues.sidecarExtOf("sidecar:vtt/../../secret"))
        XCTAssertNil(MediaCues.sidecarExtOf("embedded:0"))
    }

    func testCueUrlsEncodePathAndKeepWhitelistIds() throws {
        let api = try HarnessAPI(origin: "http://127.0.0.1:9", token: "xg", allowsLoopbackHTTP: true)
        let list = try XCTUnwrap(api.cuesURL(path: "/a b.mp4"))
        XCTAssertTrue(list.absoluteString.contains("/api/attachment/cues?"))
        XCTAssertTrue(list.absoluteString.contains("path="))
        let file = try XCTUnwrap(api.cueFileURL(path: "/a b.mp4", id: "sidecar:vtt"))
        XCTAssertTrue(file.absoluteString.contains("/api/attachment/cues/file?"))
        XCTAssertTrue(file.absoluteString.contains("id="))
        XCTAssertNil(MediaCues.sidecarExtOf("sidecar:vtt/../../secret"))
    }

    func testUsltWithoutTimelineIsStatic() {
        let cues = MediaCues.parseCueSource("整段歌词", hint: "embedded:uslt")
        XCTAssertTrue(MediaCues.isStaticLyrics(cues))
        XCTAssertEqual(cues[0].text, "整段歌词")
    }
}

final class PlayerClickTests: XCTestCase {
    func testLoneClickFiresAfterDelay() {
        var queued: [() -> Void] = []
        var clicks = 0
        var dbl = 0
        let gate = PlayerClickGate(
            onClick: { clicks += 1 },
            onDblClick: { dbl += 1 },
            schedule: { _, work in queued.append(work); return queued.count },
            cancel: { _ in queued.removeAll() }
        )
        gate.handleClick(detail: 1)
        XCTAssertEqual(clicks, 0)
        queued.first?()
        XCTAssertEqual(clicks, 1)
        XCTAssertEqual(dbl, 0)
        XCTAssertEqual(PlayerClick.delayMs, 250)
        gate.dispose()
    }

    func testDoubleClickCancelsPendingPlayToggle() {
        var queued: [() -> Void] = []
        var clicks = 0
        var dbl = 0
        let gate = PlayerClickGate(
            onClick: { clicks += 1 },
            onDblClick: { dbl += 1 },
            schedule: { _, work in queued.append(work); return queued.count },
            cancel: { _ in queued.removeAll() }
        )
        gate.handleClick(detail: 1)
        gate.handleClick(detail: 2)
        gate.handleDblClick()
        XCTAssertEqual(queued.count, 0)
        XCTAssertEqual(clicks, 0)
        XCTAssertEqual(dbl, 1)
        gate.dispose()
    }

    func testDisposeClearsPendingClick() {
        var clicks = 0
        var canceled = 0
        let gate = PlayerClickGate(
            onClick: { clicks += 1 },
            onDblClick: {},
            schedule: { _, _ in 7 },
            cancel: { _ in canceled += 1 }
        )
        gate.handleClick()
        gate.dispose()
        XCTAssertEqual(canceled, 1)
        XCTAssertEqual(clicks, 0)
    }
}

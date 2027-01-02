import AVFoundation
import UIKit
import XCTest
@testable import XgrassChat

@MainActor
final class TtsPlayerTests: XCTestCase {
    private func makeAPI() throws -> HarnessAPI {
        try HarnessAPI(origin: "http://127.0.0.1:9", token: "xg", allowsLoopbackHTTP: true)
    }

    func testEnteringBackgroundStopsPlayback() throws {
        let center = NotificationCenter()
        let player = TtsPlayer(center: center, inBackground: { false })
        player.speak(text: "hello", api: try makeAPI(), key: "a1")
        XCTAssertEqual(player.activeKey, "a1")

        center.post(name: UIApplication.willResignActiveNotification, object: nil)
        XCTAssertEqual(player.activeKey, "a1")

        center.post(name: UIApplication.didEnterBackgroundNotification, object: nil)
        XCTAssertNil(player.activeKey)
        XCTAssertFalse(player.busy)
    }

    func testAudioInterruptionStopsPlayback() throws {
        let center = NotificationCenter()
        let player = TtsPlayer(center: center, inBackground: { false })
        player.playClip(id: "c1", api: try makeAPI())
        XCTAssertEqual(player.activeKey, "clip:c1")

        center.post(
            name: AVAudioSession.interruptionNotification,
            object: nil,
            userInfo: [AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.began.rawValue]
        )
        XCTAssertNil(player.activeKey)
        XCTAssertFalse(player.busy)
    }

    func testPlaybackDoesNotStartInBackground() throws {
        let player = TtsPlayer(center: NotificationCenter(), inBackground: { true })
        let api = try makeAPI()
        player.speak(text: "hello", api: api, key: "a1")
        player.playClip(id: "c1", api: api)
        XCTAssertNil(player.activeKey)
    }
}

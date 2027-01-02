import AVFoundation
import XCTest
@testable import XgrassChat

final class MediaPlaybackSessionTests: XCTestCase {
    func testPlaybackCategoryIgnoresSilentSwitch() {
        XCTAssertEqual(MediaPlaybackSession.category, .playback)
        XCTAssertEqual(MediaPlaybackSession.mode(audioOnly: false), .moviePlayback)
        XCTAssertEqual(MediaPlaybackSession.mode(audioOnly: true), .default)
        XCTAssertTrue(MediaPlaybackSession.options.contains(.allowBluetoothA2DP))
        XCTAssertTrue(MediaPlaybackSession.options.contains(.allowAirPlay))
    }

    func testDeactivateAfterCurrentFrameDoesNotBlockTheCaller() {
        let start = CFAbsoluteTimeGetCurrent()
        MediaPlaybackSession.deactivateAfterCurrentFrame()
        XCTAssertLessThan(CFAbsoluteTimeGetCurrent() - start, 0.05)
        MediaPlaybackSession.cancelPendingDeactivate()
    }
}

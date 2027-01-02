import AVFoundation

/// Media preview must use the playback session. The default ambient session is
/// silenced by the Ring/Silent switch, so video and audio would play mute.
enum MediaPlaybackSession {
    static let category: AVAudioSession.Category = .playback
    static let options: AVAudioSession.CategoryOptions = [.allowBluetoothA2DP, .allowAirPlay]

    private static var deactivateToken = 0

    static func mode(audioOnly: Bool) -> AVAudioSession.Mode {
        audioOnly ? .default : .moviePlayback
    }

    static func activate(audioOnly: Bool) {
        let session = AVAudioSession.sharedInstance()
        try? session.setCategory(category, mode: mode(audioOnly: audioOnly), options: options)
        try? session.setActive(true)
    }

    static func deactivate() {
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    /// Drop a queued `deactivateAfterCurrentFrame` so a new recording session
    /// is not torn down on the next run-loop turn.
    static func cancelPendingDeactivate() {
        deactivateToken += 1
    }

    /// Audio hardware teardown can stall the current frame for seconds. Leave
    /// the preview first, then drop the session on the next turn of the run loop.
    static func deactivateAfterCurrentFrame() {
        deactivateToken += 1
        let token = deactivateToken
        DispatchQueue.main.async {
            guard token == deactivateToken else { return }
            deactivate()
        }
    }
}

import AVFoundation
import Foundation

/// Plays on-device mili-tts WAV clips returned by `/api/tts`.
@MainActor
final class TtsPlayer: NSObject, AVAudioPlayerDelegate {
    static let shared = TtsPlayer()

    private var player: AVAudioPlayer?
    private var generation = 0

    func stop() {
        generation += 1
        player?.stop()
        player = nil
        MediaPlaybackSession.deactivateAfterCurrentFrame()
    }

    func speak(text: String, api: HarnessAPI) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        let token = generation + 1
        generation = token
        Task { await speak(text: trimmed, api: api, token: token) }
    }

    func playClip(id: String, api: HarnessAPI) {
        let trimmed = id.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        let token = generation + 1
        generation = token
        Task { await playClip(id: trimmed, api: api, token: token) }
    }

    private func speak(text: String, api: HarnessAPI, token: Int) async {
        do {
            guard let result = try await api.postJSON("/api/tts/speak", body: [
                "text": .string(text),
                "play": .bool(false),
            ]) else { return }
            let id = result.str("id")
            guard !id.isEmpty, token == generation else { return }
            await playClip(id: id, api: api, token: token)
        } catch {
            guard token == generation else { return }
            stop()
        }
    }

    private func playClip(id: String, api: HarnessAPI, token: Int) async {
        do {
            let encoded = id.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? id
            let data = try await api.fetchBytes("/api/tts/clips/\(encoded)", accept: "audio/wav")
            guard token == generation else { return }
            playWav(data)
        } catch {
            guard token == generation else { return }
            stop()
        }
    }

    private func playWav(_ data: Data) {
        MediaPlaybackSession.activate(audioOnly: true)
        player?.stop()
        player = try? AVAudioPlayer(data: data)
        player?.delegate = self
        player?.prepareToPlay()
        player?.play()
    }

    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        Task { @MainActor in
            if self.player === player {
                self.player = nil
                MediaPlaybackSession.deactivateAfterCurrentFrame()
            }
        }
    }
}

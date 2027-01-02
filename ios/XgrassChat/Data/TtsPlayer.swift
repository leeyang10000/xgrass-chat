import AVFoundation
import Combine
import Foundation
import UIKit

/// Plays WAV clips returned by host `/api/tts`. Synthesis always runs on the node.
@MainActor
final class TtsPlayer: NSObject, AVAudioPlayerDelegate, ObservableObject {
    static let shared = TtsPlayer(
        center: .default,
        inBackground: { UIApplication.shared.applicationState == .background }
    )

    @Published private(set) var activeKey: String?
    @Published private(set) var busy = false

    private var player: AVAudioPlayer?
    private var generation = 0
    private var playWait: CheckedContinuation<Void, Never>?
    private var runTask: Task<Void, Never>?
    private var nextFetch: Task<JSONValue?, Error>?
    private var hostApi: HarnessAPI?
    private let inBackground: @MainActor () -> Bool

    init(center: NotificationCenter, inBackground: @escaping @MainActor () -> Bool) {
        self.inBackground = inBackground
        super.init()
        // iOS suspends app audio in the background (screen lock included) and
        // never reports the clip as finished, so end playback there.
        observe(center, UIApplication.didEnterBackgroundNotification) { _ in true }
        observe(center, AVAudioSession.mediaServicesWereResetNotification) { _ in true }
        observe(center, AVAudioSession.interruptionNotification) { note in
            let raw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
            return raw.flatMap(AVAudioSession.InterruptionType.init(rawValue:)) == .began
        }
    }

    private func observe(
        _ center: NotificationCenter,
        _ name: Notification.Name,
        when matches: @escaping @Sendable (Notification) -> Bool
    ) {
        center.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
            guard matches(note) else { return }
            MainActor.assumeIsolated { self?.interrupt() }
        }
    }

    private func interrupt() {
        guard activeKey != nil else { return }
        stop()
    }

    /// True while a text-speak stream owns the player (ignore `tts-play` clip events).
    var ownsSpeakPlayback: Bool {
        guard let activeKey, !activeKey.isEmpty else { return false }
        return !activeKey.hasPrefix("clip:")
    }

    func stop() {
        generation += 1
        nextFetch?.cancel()
        nextFetch = nil
        runTask?.cancel()
        runTask = nil
        finishPlayWait()
        activeKey = nil
        busy = false
        retirePlayer()
        MediaPlaybackSession.deactivateAfterCurrentFrame()
        requestHostStop()
    }

    /// `AVAudioPlayer.stop()` / deinit can stall the current frame. Drop the
    /// player reference now, then tear the hardware down on the next turn.
    private func retirePlayer() {
        let old = player
        player = nil
        old?.delegate = nil
        DispatchQueue.main.async {
            old?.stop()
        }
    }

    private func finishPlayWait() {
        playWait?.resume()
        playWait = nil
    }

    private func requestHostStop() {
        let api = hostApi
        Task { _ = try? await api?.postJSON("/api/tts/stop") }
    }

    func speak(text: String, api: HarnessAPI, catalogId: String = VoiceCatalog.off, key: String? = nil) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !inBackground() else { return }
        let token = generation + 1
        generation = token
        nextFetch?.cancel()
        nextFetch = nil
        runTask?.cancel()
        finishPlayWait()
        retirePlayer()
        hostApi = api
        activeKey = TtsSpeak.key(entryId: key ?? "", text: trimmed)
        busy = true
        runTask = Task { await speak(text: trimmed, api: api, catalogId: catalogId, token: token) }
    }

    func playClip(id: String, api: HarnessAPI) {
        let trimmed = id.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !inBackground() else { return }
        if ownsSpeakPlayback { return }
        let token = generation + 1
        generation = token
        nextFetch?.cancel()
        nextFetch = nil
        runTask?.cancel()
        finishPlayWait()
        retirePlayer()
        hostApi = api
        activeKey = "clip:\(trimmed)"
        busy = true
        runTask = Task {
            await playClip(id: trimmed, api: api, token: token)
            if token == generation {
                activeKey = nil
                busy = false
                MediaPlaybackSession.deactivateAfterCurrentFrame()
            }
        }
    }

    private func speak(text: String, api: HarnessAPI, catalogId: String, token: Int) async {
        do {
            let catalog = VoiceCatalog.ensureTtsId(catalogId)
            let ensured = try await VoiceEnsure.run(
                api: api, kind: .tts, catalogId: catalog, locale: "zh", immediate: false
            )
            try Task.checkCancellation()
            guard token == generation else { return }
            let status = try? await api.getJSON("/api/tts")
            let voice = VoiceCatalog.speakVoice(
                catalogId: catalog,
                stored: status?.strOrNull("voice") ?? ensured?.strOrNull("voice")
            )
            var body: JSONValue = [
                "text": .string(text),
                "play": .bool(false),
                "stream": .bool(true),
            ]
            if let voice { body.set("voice", .string(voice)) }
            guard let spoken = try await api.postJSON("/api/tts/speak", body: body) else {
                if token == generation { stop() }
                return
            }
            try Task.checkCancellation()
            let id = spoken.str("id")
            guard !id.isEmpty, token == generation else { return }
            var pending = TtsSpeak.wavData(from: spoken)
            if pending == nil {
                let encoded = id.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? id
                let data = try await api.fetchBytes("/api/tts/clips/\(encoded)", accept: "audio/wav")
                if TtsSpeak.isRiffWav(data) { pending = data }
            }
            var hasMore = spoken.bool("hasMore")
            while let wav = pending, token == generation, !Task.isCancelled {
                if hasMore {
                    let fetch = Task.detached { try await api.postJSON("/api/tts/speak/next", body: ["id": .string(id)]) }
                    nextFetch = fetch
                    await playWav(wav, token: token)
                    pending = nil
                    hasMore = false
                    guard token == generation else {
                        fetch.cancel()
                        nextFetch = nil
                        return
                    }
                    let next = try await fetch.value
                    nextFetch = nil
                    if let next, !next.bool("done"), let nextWav = TtsSpeak.wavData(from: next) {
                        pending = nextWav
                        hasMore = next.bool("hasMore")
                    }
                } else {
                    await playWav(wav, token: token)
                    pending = nil
                }
            }
            if token == generation {
                activeKey = nil
                busy = false
                MediaPlaybackSession.deactivateAfterCurrentFrame()
            }
        } catch is CancellationError {
            if token == generation { stop() }
        } catch {
            guard token == generation else { return }
            let reason = (error as? LocalizedError)?.errorDescription ?? error.localizedDescription
            AppToastCenter.shared.error(reason.isEmpty ? "朗读失败" : reason)
            stop()
        }
    }

    private func playClip(id: String, api: HarnessAPI, token: Int) async {
        do {
            let encoded = id.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? id
            let data = try await api.fetchBytes("/api/tts/clips/\(encoded)", accept: "audio/wav")
            guard token == generation, TtsSpeak.isRiffWav(data) else { return }
            await playWav(data, token: token)
        } catch is CancellationError {
            return
        } catch {
            guard token == generation else { return }
            stop()
        }
    }

    private func playWav(_ data: Data, token: Int) async {
        guard token == generation else { return }
        finishPlayWait()
        busy = false
        await withCheckedContinuation { continuation in
            guard token == generation else {
                continuation.resume()
                return
            }
            playWait = continuation
            MediaPlaybackSession.activate(audioOnly: true)
            retirePlayer()
            let next = try? AVAudioPlayer(data: data)
            player = next
            next?.delegate = self
            next?.prepareToPlay()
            if next?.play() != true {
                finishPlayWait()
            }
        }
    }

    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        Task { @MainActor in
            guard self.player === player else { return }
            self.player = nil
            self.finishPlayWait()
        }
    }

    nonisolated func audioPlayerDecodeErrorDidOccur(_ player: AVAudioPlayer, error: Error?) {
        Task { @MainActor in
            if self.player === player { self.interrupt() }
        }
    }
}

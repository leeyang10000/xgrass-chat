import AVFoundation
import Foundation

/// Captures microphone PCM on device and posts it to host `/api/asr/stream`.
/// Recognition always runs on the connected node.
@MainActor
final class HostDictation: ObservableObject {
    @Published var recording = false
    @Published var transcribing = false
    @Published var error: String? = nil
    @Published var level: Float = 0

    private var engine: AVAudioEngine?
    private var samples = [Float]()
    private var cursor = 0
    private var captureRate: UInt32 = VoiceCatalog.sampleRate
    private var generation = 0
    private var pollTask: Task<Void, Never>?
    private var maxTask: Task<Void, Never>?
    private var tail = ""
    private var heard = false
    private var ensuring = false
    private var capturing = false
    private var pendingSend: Bool?
    private var holdLocale = "zh"
    private var holdDraft: () -> String = { "" }
    private var holdOnText: (String) -> Void = { _ in }
    private var holdOnSend: () -> Bool = { false }
    private var transcript = ""
    private var smoothedLevel: Float = 0
    private var lastLevelPublish: TimeInterval = 0
    private let lock = NSLock()

    static var isAvailable: Bool { true }

    func begin(
        api: HarnessAPI?,
        prefs: VoicePrefs,
        locale: String,
        currentDraft: @escaping () -> String,
        onText: @escaping (String) -> Void,
        onSend: @escaping () -> Bool
    ) {
        if transcribing { return }
        if capturing || recording || ensuring { return }
        pendingSend = nil
        holdLocale = locale
        holdDraft = currentDraft
        holdOnText = onText
        holdOnSend = onSend
        TtsPlayer.shared.stop()
        Task { await start(api: api, prefs: prefs, locale: locale) }
    }

    func complete(
        send: Bool,
        api: HarnessAPI?,
        prefs: VoicePrefs,
        locale: String,
        currentDraft: @escaping () -> String,
        onText: @escaping (String) -> Void,
        onSend: @escaping () -> Bool
    ) {
        if ensuring || (!capturing && !recording) {
            pendingSend = send
            return
        }
        Task { await finish(send: send, api: api, prefs: prefs, locale: locale, currentDraft: currentDraft, onText: onText, onSend: onSend) }
    }

    func stop() {
        generation += 1
        capturing = false
        ensuring = false
        transcribing = false
        pendingSend = nil
        transcript = ""
        resetLevel()
        pollTask?.cancel()
        maxTask?.cancel()
        pollTask = nil
        maxTask = nil
        stopEngine()
        recording = false
    }

    private func start(api: HarnessAPI?, prefs: VoicePrefs, locale: String) async {
        error = nil
        MediaPlaybackSession.cancelPendingDeactivate()
        guard let api else {
            error = locale == "en" ? "Connect a node to use voice input" : "请先连接节点后再使用语音输入"
            return
        }
        let micGranted = await AVAudioApplication.requestRecordPermission()
        guard micGranted else {
            error = locale == "en" ? "Microphone permission required" : "未授予麦克风权限，无法使用语音输入"
            return
        }
        let token = generation + 1
        generation = token
        ensuring = true
        heard = false
        tail = ""
        transcript = ""
        resetLevel()
        do {
            capturing = true
            recording = true
            try startEngine()
            _ = try await VoiceEnsure.run(
                api: api,
                kind: .asr,
                catalogId: VoiceCatalog.ensureAsrId(prefs.autoAsrModel),
                locale: locale,
                immediate: false
            )
            guard token == generation else { return }
            if pendingSend == false {
                pendingSend = nil
                ensuring = false
                capturing = false
                recording = false
                stopEngine()
                try? await api.postJSON("/api/asr/stream", body: ["reset": .bool(true)])
                return
            }
            ensuring = false
            try await api.postJSON("/api/asr/stream", body: ["reset": .bool(true), "language": .string("auto")])
            guard token == generation else {
                capturing = false
                recording = false
                stopEngine()
                return
            }
            if let pending = pendingSend {
                pendingSend = nil
                await finish(send: pending, api: api, prefs: prefs, locale: locale, currentDraft: holdDraft, onText: holdOnText, onSend: holdOnSend)
                return
            }
            pollTask = Task { [weak self] in
                while let self, token == self.generation, !Task.isCancelled {
                    try? await Task.sleep(nanoseconds: VoiceCatalog.streamMs * 1_000_000)
                    await self.poll(api: api, token: token)
                }
            }
            maxTask = Task { [weak self] in
                try? await Task.sleep(nanoseconds: UInt64(VoiceCatalog.maxSeconds) * 1_000_000_000)
                guard let self, token == self.generation else { return }
                await self.finish(send: true, api: api, prefs: prefs, locale: locale, currentDraft: self.holdDraft, onText: self.holdOnText, onSend: self.holdOnSend)
            }
        } catch {
            if token == generation { fail(error, locale: locale) }
        }
        ensuring = false
    }

    private func finish(
        send: Bool,
        api: HarnessAPI?,
        prefs: VoicePrefs,
        locale: String,
        currentDraft: @escaping () -> String,
        onText: @escaping (String) -> Void,
        onSend: @escaping () -> Bool
    ) async {
        capturing = false
        pollTask?.cancel()
        maxTask?.cancel()
        pollTask = nil
        maxTask = nil
        recording = false
        resetLevel()
        let token = generation + 1
        generation = token
        let clip = drain(flush: true)
        stopEngine()
        guard send else {
            transcribing = false
            if let api {
                try? await api.postJSON("/api/asr/stream", body: ["reset": .bool(true)])
            }
            tail = ""
            return
        }
        transcribing = true
        guard let api else {
            transcribing = false
            return
        }
        do {
            var body: JSONValue = ["language": .string("auto"), "flush": .bool(true)]
            if let clip {
                body.set("pcmBase64", .string(clip.pcmBase64))
                body.set("sampleRate", .number(Double(clip.sampleRate)))
            }
            let result = try await api.postJSON("/api/asr/stream", body: body)
            guard token == generation else { return }
            transcript = apply(result, current: transcript)
            let spoken = transcript.trimmingCharacters(in: .whitespacesAndNewlines)
            if spoken.isEmpty && !heard {
                error = locale == "en" ? "Didn’t catch that. Try again." : "没有听清，请再试一次"
                AppToastCenter.shared.error(error ?? "")
            } else if !spoken.isEmpty {
                let merged = DictationText.append(currentDraft(), spoken)
                onText(merged)
                _ = onSend()
            }
        } catch {
            if token == generation {
                let reason = (error as? LocalizedError)?.errorDescription ?? error.localizedDescription
                if reason.range(of: "no dictation session", options: .caseInsensitive) == nil {
                    fail(error, locale: locale)
                }
            }
        }
        if token == generation {
            tail = ""
            transcribing = false
        }
    }

    private func poll(api: HarnessAPI, token: Int) async {
        guard token == generation, let clip = drain(flush: false) else { return }
        do {
            let result = try await api.postJSON("/api/asr/stream", body: [
                "pcmBase64": .string(clip.pcmBase64),
                "sampleRate": .number(Double(clip.sampleRate)),
                "language": .string("auto"),
            ])
            guard token == generation else { return }
            transcript = apply(result, current: transcript)
        } catch {
            if token == generation { fail(error, locale: holdLocale) }
        }
    }

    private func apply(_ result: JSONValue?, current: String) -> String {
        let utterances = result?.strList("utterances") ?? []
        var next = current
        var nextTail = tail
        if !utterances.isEmpty {
            let committed = DictationText.commit(value: next, tail: nextTail, utterances: utterances)
            next = committed.value
            nextTail = committed.tail
            heard = true
        }
        if let partial = result?.strOrNull("partial") {
            let merged = DictationText.mergePartial(value: next, tail: nextTail, partial: partial)
            next = merged.value
            nextTail = merged.tail
            if !merged.tail.isEmpty { heard = true }
        }
        tail = nextTail
        return next
    }

    private func startEngine() throws {
        lock.lock()
        samples.removeAll(keepingCapacity: true)
        cursor = 0
        lock.unlock()
        MediaPlaybackSession.cancelPendingDeactivate()
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(
            .playAndRecord,
            mode: .default,
            options: [.duckOthers, .defaultToSpeaker, .allowBluetoothHFP]
        )
        try session.setPreferredSampleRate(Double(VoiceCatalog.sampleRate))
        try session.setPreferredIOBufferDuration(0.02)
        try session.setActive(true)
        let engine = AVAudioEngine()
        let input = engine.inputNode
        var format = input.inputFormat(forBus: 0)
        if format.sampleRate < 1 || format.channelCount < 1 {
            engine.prepare()
            try engine.start()
            format = input.inputFormat(forBus: 0)
        }
        guard format.sampleRate >= 1, format.channelCount >= 1 else {
            engine.stop()
            throw XgrassError.node("麦克风不可用")
        }
        captureRate = UInt32(format.sampleRate.rounded())
        input.removeTap(onBus: 0)
        input.installTap(onBus: 0, bufferSize: 2048, format: format) { [weak self] buffer, _ in
            self?.append(buffer)
        }
        if !engine.isRunning {
            engine.prepare()
            try engine.start()
        }
        self.engine = engine
    }

    private func append(_ buffer: AVAudioPCMBuffer) {
        let frames = Int(buffer.frameLength)
        guard frames > 0 else { return }
        var mono = [Float](repeating: 0, count: frames)
        if let channels = buffer.floatChannelData {
            let count = Int(buffer.format.channelCount)
            for frame in 0..<frames {
                var sum: Float = 0
                for channel in 0..<max(1, count) { sum += channels[channel][frame] }
                mono[frame] = sum / Float(max(1, count))
            }
        } else if let channels = buffer.int16ChannelData {
            let count = Int(buffer.format.channelCount)
            for frame in 0..<frames {
                var sum: Float = 0
                for channel in 0..<max(1, count) {
                    sum += Float(channels[channel][frame]) / 32768
                }
                mono[frame] = sum / Float(max(1, count))
            }
        } else {
            return
        }
        var energy: Float = 0
        for sample in mono { energy += sample * sample }
        let rms = sqrt(energy / Float(max(1, mono.count)))
        lock.lock()
        let maxCount = Int(captureRate) * Int(VoiceCatalog.maxSeconds)
        if samples.count < maxCount {
            let take = min(mono.count, maxCount - samples.count)
            samples.append(contentsOf: mono.prefix(take))
        }
        lock.unlock()
        Task { @MainActor [weak self] in
            self?.publishLevel(rms)
        }
    }

    private func resetLevel() {
        smoothedLevel = 0
        lastLevelPublish = 0
        level = 0
    }

    private func publishLevel(_ rms: Float) {
        smoothedLevel = min(1, 0.62 * smoothedLevel + 0.38 * min(1, rms * 14))
        let now = ProcessInfo.processInfo.systemUptime
        if abs(smoothedLevel - level) < 0.045, now - lastLevelPublish < 0.05 { return }
        lastLevelPublish = now
        level = smoothedLevel
    }

    private func drain(flush: Bool) -> (pcmBase64: String, sampleRate: UInt32)? {
        lock.lock()
        let start = cursor
        let end = samples.count
        guard end > start || flush else {
            lock.unlock()
            return nil
        }
        let slice = Array(samples[start..<end])
        cursor = end
        let rate = captureRate
        lock.unlock()
        if slice.isEmpty { return nil }
        let prepared = HostPcm.prepare(chunks: slice, fromRate: rate)
        if prepared.samples.isEmpty { return nil }
        return (prepared.pcmBase64, prepared.sampleRate)
    }

    private func stopEngine() {
        engine?.stop()
        engine?.inputNode.removeTap(onBus: 0)
        engine = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        lock.lock()
        samples.removeAll(keepingCapacity: false)
        cursor = 0
        lock.unlock()
    }

    private func fail(_ error: Error, locale: String) {
        capturing = false
        ensuring = false
        transcribing = false
        recording = false
        pendingSend = nil
        resetLevel()
        pollTask?.cancel()
        maxTask?.cancel()
        stopEngine()
        let reason = (error as? LocalizedError)?.errorDescription ?? error.localizedDescription
        if VoiceCatalog.isMicDenied(reason) {
            self.error = locale == "en" ? "Microphone permission required" : "未授予麦克风权限，无法使用语音输入"
        } else if VoiceCatalog.isNeedModel(reason) {
            self.error = locale == "en" ? "Start SenseVoice in Local Models first" : "请先在模型中心启动 SenseVoice"
        } else {
            self.error = locale == "en" ? "Voice input failed: \(reason)" : "语音输入失败：\(reason)"
        }
        AppToastCenter.shared.error(self.error ?? "")
    }
}

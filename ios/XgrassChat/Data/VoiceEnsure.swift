import Foundation

@MainActor
enum VoiceEnsure {
    enum Kind { case tts, asr }

    static func copy(kind: Kind, locale: String) -> (preparing: String, ready: String) {
        let en = locale == "en"
        switch kind {
        case .tts:
            return (
                en ? "Downloading and starting the speech model, please wait" : "正在下载并启动朗读模型，请稍候",
                en ? "Speech model is ready" : "朗读模型已就绪"
            )
        case .asr:
            return (
                en ? "Downloading and starting speech recognition, please wait" : "正在下载并启动语音识别，请稍候",
                en ? "Speech recognition is ready" : "语音识别已就绪"
            )
        }
    }

    @discardableResult
    static func run(
        api: HarnessAPI,
        kind: Kind,
        catalogId: String,
        locale: String,
        immediate: Bool
    ) async throws -> JSONValue? {
        let catalog = kind == .tts ? VoiceCatalog.normalizeTts(catalogId) : VoiceCatalog.normalizeAsr(catalogId)
        guard catalog != VoiceCatalog.off else { return nil }
        let copy = copy(kind: kind, locale: locale)
        let started = Date()
        let toast = VoiceEnsureToast()
        if immediate {
            toast.id = AppToastCenter.shared.loading(copy.preparing)
        }
        let preparingTask: Task<Void, Never>? = immediate ? nil : Task {
            try? await Task.sleep(nanoseconds: 200_000_000)
            guard !Task.isCancelled else { return }
            if toast.id == nil {
                toast.id = AppToastCenter.shared.loading(copy.preparing)
            }
        }
        do {
            let path = kind == .tts ? "/api/tts/ensure" : "/api/asr/ensure"
            let status = try await api.postJSON(path, body: ["catalogId": .string(catalog)], timeout: 120)
            preparingTask?.cancel()
            let usable = status?.bool("loaded") == true || status?.bool("ready") == true
            let prepared = status?.bool("prepared") == true
            let waited = Date().timeIntervalSince(started) >= 0.2
            if usable && (immediate || prepared || waited || toast.id != nil) {
                if let toastId = toast.id {
                    AppToastCenter.shared.update(toastId, kind: .success, text: copy.ready)
                } else {
                    AppToastCenter.shared.success(copy.ready)
                }
            } else if let toastId = toast.id {
                AppToastCenter.shared.dismiss(toastId)
            }
            if !usable {
                throw XgrassError.node(kind == .tts
                    ? (locale == "en" ? "Start a TTS model in Local Models first" : "请先在模型中心启动朗读模型")
                    : (locale == "en" ? "Start SenseVoice in Local Models first" : "请先在模型中心启动 SenseVoice"))
            }
            return status
        } catch {
            preparingTask?.cancel()
            if let toastId = toast.id { AppToastCenter.shared.dismiss(toastId) }
            throw error
        }
    }

    static func autoStart(api: HarnessAPI, prefs: VoicePrefs, locale: String) async {
        if prefs.autoTts {
            _ = try? await run(api: api, kind: .tts, catalogId: prefs.autoTtsModel, locale: locale, immediate: true)
        }
        if prefs.autoAsrModel != VoiceCatalog.off {
            _ = try? await run(api: api, kind: .asr, catalogId: prefs.autoAsrModel, locale: locale, immediate: true)
        }
    }
}

enum VoicePrefsStore {
    static let ttsKey = "voice_auto_tts_model"
    static let asrKey = "voice_auto_asr_model"
    static let sendKey = "voice_auto_asr_send"

    static func load(_ store: SecureStore?) -> VoicePrefs {
        guard let store else { return VoicePrefs() }
        return VoicePrefs(
            autoTtsModel: VoiceCatalog.normalizeTts(store.getPref(ttsKey, default: VoiceCatalog.off)),
            autoAsrModel: VoiceCatalog.normalizeAsr(store.getPref(asrKey, default: VoiceCatalog.off)),
            autoAsrSend: store.getPref(sendKey, default: "false") == "true"
        )
    }

    static func save(_ store: SecureStore?, _ prefs: VoicePrefs) {
        store?.setPref(ttsKey, prefs.autoTtsModel)
        store?.setPref(asrKey, prefs.autoAsrModel)
        store?.setPref(sendKey, prefs.autoAsrSend ? "true" : "false")
    }
}

@MainActor
private final class VoiceEnsureToast {
    var id: Int?
}

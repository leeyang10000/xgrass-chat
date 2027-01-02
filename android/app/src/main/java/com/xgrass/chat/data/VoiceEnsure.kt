package com.xgrass.chat.data

import com.google.gson.JsonObject
import com.xgrass.chat.domain.VoiceCatalog
import com.xgrass.chat.domain.VoicePrefs
import com.xgrass.chat.domain.voicePrefsFrom
import com.xgrass.chat.ui.components.AppToast
import com.xgrass.chat.ui.components.AppToastKind
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

object VoiceEnsure {
    enum class Kind { Tts, Asr }

    fun copy(kind: Kind, en: Boolean): Pair<String, String> = when (kind) {
        Kind.Tts -> if (en) {
            "Downloading and starting the speech model, please wait" to "Speech model is ready"
        } else {
            "正在下载并启动朗读模型，请稍候" to "朗读模型已就绪"
        }
        Kind.Asr -> if (en) {
            "Downloading and starting speech recognition, please wait" to "Speech recognition is ready"
        } else {
            "正在下载并启动语音识别，请稍候" to "语音识别已就绪"
        }
    }

    suspend fun run(
        api: HarnessApi,
        kind: Kind,
        catalogId: String,
        en: Boolean,
        immediate: Boolean,
    ): JsonObject? {
        val catalog = if (kind == Kind.Tts) VoiceCatalog.normalizeTts(catalogId) else VoiceCatalog.normalizeAsr(catalogId)
        if (catalog == VoiceCatalog.OFF) return null
        val (preparing, ready) = copy(kind, en)
        return coroutineScope {
            val started = System.currentTimeMillis()
            var toastId = if (immediate) AppToast.loading(preparing) else 0
            val preparingJob = if (immediate) null else launch {
                delay(200)
                if (toastId == 0) toastId = AppToast.loading(preparing)
            }
            try {
                val path = if (kind == Kind.Tts) "/api/tts/ensure" else "/api/asr/ensure"
                val status = api.postJson(path, Json.obj("catalogId" to catalog), readTimeoutSeconds = 120)
                preparingJob?.cancel()
                val usable = status?.bool("loaded") == true || status?.bool("ready") == true
                val prepared = status?.bool("prepared") == true
                val waited = System.currentTimeMillis() - started >= 200
                if (usable && (immediate || prepared || waited || toastId != 0)) {
                    if (toastId != 0) AppToast.update(toastId, AppToastKind.Success, ready)
                    else AppToast.success(ready)
                } else if (toastId != 0) {
                    AppToast.dismiss(toastId)
                }
                if (!usable) {
                    throw HarnessError(
                        if (kind == Kind.Tts) {
                            if (en) "Start a TTS model in Local Models first" else "请先在模型中心启动朗读模型"
                        } else {
                            if (en) "Start SenseVoice in Local Models first" else "请先在模型中心启动 SenseVoice"
                        },
                    )
                }
                status
            } catch (error: Throwable) {
                preparingJob?.cancel()
                if (toastId != 0) AppToast.dismiss(toastId)
                throw error
            }
        }
    }

    suspend fun autoStart(api: HarnessApi, prefs: VoicePrefs, en: Boolean) {
        if (prefs.autoTts) {
            runCatching { run(api, Kind.Tts, prefs.ttsModel, en, immediate = true) }
        }
        if (prefs.autoAsr) {
            runCatching { run(api, Kind.Asr, prefs.asrModel, en, immediate = true) }
        }
    }
}

object VoicePrefsStore {
    const val LEGACY_TTS = "voice_auto_tts_model"
    const val LEGACY_ASR = "voice_auto_asr_model"
    const val AUTO_TTS = "voice_auto_tts"
    const val TTS_MODEL = "voice_tts_model"
    const val AUTO_ASR = "voice_auto_asr"
    const val ASR_MODEL = "voice_asr_model"
    const val SEND = "voice_auto_asr_send"

    fun load(store: SecureStore?): VoicePrefs {
        if (store == null) return VoicePrefs()
        fun read(key: String): String? = store.getPref(key, "").ifEmpty { null }
        return voicePrefsFrom(
            autoTts = read(AUTO_TTS)?.let { it == "true" },
            ttsModel = read(TTS_MODEL),
            autoAsr = read(AUTO_ASR)?.let { it == "true" },
            asrModel = read(ASR_MODEL),
            autoAsrSend = read(SEND) == "true",
            legacyTts = read(LEGACY_TTS),
            legacyAsr = read(LEGACY_ASR),
        )
    }

    fun save(store: SecureStore?, prefs: VoicePrefs) {
        store?.setPref(AUTO_TTS, prefs.autoTts.toString())
        store?.setPref(TTS_MODEL, prefs.ttsModel)
        store?.setPref(AUTO_ASR, prefs.autoAsr.toString())
        store?.setPref(ASR_MODEL, prefs.asrModel)
        store?.setPref(SEND, if (prefs.autoAsrSend) "true" else "false")
    }
}

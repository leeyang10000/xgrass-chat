package com.xgrass.chat.ui

import android.annotation.SuppressLint
import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.gson.JsonObject
import com.xgrass.chat.data.HarnessApi
import com.xgrass.chat.data.VoiceEnsure
import com.xgrass.chat.data.Json
import com.xgrass.chat.data.TtsPlayer
import com.xgrass.chat.data.bool
import com.xgrass.chat.data.strList
import com.xgrass.chat.data.strOrNull
import com.xgrass.chat.domain.DictationText
import com.xgrass.chat.domain.HostPcm
import com.xgrass.chat.domain.VoiceCatalog
import com.xgrass.chat.domain.VoicePrefs
import com.xgrass.chat.ui.components.AppToast
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Captures microphone PCM on device and posts it to host `/api/asr/stream`. */
internal class HostDictation(
    private val context: Context,
    private val en: Boolean,
    private val scope: CoroutineScope,
) {
    var recording by mutableStateOf(false)
        private set
    var transcribing by mutableStateOf(false)
        private set
    var level by mutableStateOf(0f)
        private set
    private var capturing = false
    private var ensuring = false
    private var generation = 0
    private var waitingForPermission = false
    private var pendingSend: Boolean? = null
    private var heard = false
    private var tail = ""
    private var transcript = ""
    private var captureRate = VoiceCatalog.sampleRate
    private var recorder: AudioRecord? = null
    private var captureJob: Job? = null
    private var pollJob: Job? = null
    private var maxJob: Job? = null
    private val lock = Any()
    private var samples = FloatArray(0)
    private var count = 0
    private var cursor = 0
    private var smoothedLevel = 0f
    private var lastPublishedLevel = 0f
    private var lastLevelAt = 0L

    val dictating: Boolean get() = recording || transcribing

    fun begin(
        requestPermission: () -> Unit,
        api: HarnessApi?,
        prefs: VoicePrefs,
        currentDraft: () -> String,
        onText: (String) -> Unit,
        onSend: () -> Boolean,
        onError: (String) -> Unit,
    ) {
        if (transcribing || capturing || recording || ensuring) return
        pendingSend = null
        if (context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            waitingForPermission = true
            requestPermission()
            return
        }
        TtsPlayer.stop()
        scope.launch { start(api, prefs, currentDraft, onText, onSend, onError) }
    }

    fun complete(
        send: Boolean,
        api: HarnessApi?,
        prefs: VoicePrefs,
        currentDraft: () -> String,
        onText: (String) -> Unit,
        onSend: () -> Boolean,
        onError: (String) -> Unit,
    ) {
        if (ensuring || (!capturing && !recording)) {
            pendingSend = send
            return
        }
        scope.launch { finish(send, api, prefs, currentDraft, onText, onSend, onError) }
    }

    fun permissionResult(
        granted: Boolean,
        api: HarnessApi?,
        prefs: VoicePrefs,
        currentDraft: () -> String,
        onText: (String) -> Unit,
        onSend: () -> Boolean,
        onError: (String) -> Unit,
    ) {
        if (!waitingForPermission) return
        waitingForPermission = false
        if (granted) {
            TtsPlayer.stop()
            scope.launch { start(api, prefs, currentDraft, onText, onSend, onError) }
        } else {
            onError(if (en) "Microphone permission required" else "未授予麦克风权限，无法使用语音输入")
        }
    }

    fun stop() {
        generation += 1
        capturing = false
        ensuring = false
        transcribing = false
        waitingForPermission = false
        pendingSend = null
        transcript = ""
        resetLevel()
        pollJob?.cancel()
        maxJob?.cancel()
        captureJob?.cancel()
        pollJob = null
        maxJob = null
        captureJob = null
        stopRecorder()
        recording = false
    }

    private suspend fun start(
        api: HarnessApi?,
        prefs: VoicePrefs,
        currentDraft: () -> String,
        onText: (String) -> Unit,
        onSend: () -> Boolean,
        onError: (String) -> Unit,
    ) {
        if (api == null) {
            onError(if (en) "Connect a node to use voice input" else "请先连接节点后再使用语音输入")
            return
        }
        val token = generation + 1
        generation = token
        ensuring = true
        heard = false
        tail = ""
        transcript = ""
        resetLevel()
        TtsPlayer.stop()
        try {
            capturing = true
            recording = true
            startRecorder()
            VoiceEnsure.run(api, VoiceEnsure.Kind.Asr, VoiceCatalog.ensureAsrId(prefs.autoAsrModel), en, immediate = false)
            if (token != generation) return
            if (pendingSend == false) {
                pendingSend = null
                ensuring = false
                capturing = false
                recording = false
                stopRecorder()
                api.postJson("/api/asr/stream", Json.obj("reset" to true))
                return
            }
            ensuring = false
            api.postJson("/api/asr/stream", Json.obj("reset" to true, "language" to "auto"))
            if (token != generation) {
                capturing = false
                recording = false
                stopRecorder()
                return
            }
            pendingSend?.let { send ->
                pendingSend = null
                finish(send, api, prefs, currentDraft, onText, onSend, onError)
                return
            }
            pollJob = scope.launch {
                while (isActive && token == generation) {
                    delay(VoiceCatalog.streamMs)
                    poll(api, token, onError)
                }
            }
            maxJob = scope.launch {
                delay(VoiceCatalog.maxSeconds * 1000L)
                if (token == generation) finish(true, api, prefs, currentDraft, onText, onSend, onError)
            }
        } catch (error: Throwable) {
            if (token == generation) fail(error, onError)
        } finally {
            if (token == generation) ensuring = false
        }
    }

    private suspend fun finish(
        send: Boolean,
        api: HarnessApi?,
        prefs: VoicePrefs,
        currentDraft: () -> String,
        onText: (String) -> Unit,
        onSend: () -> Boolean,
        onError: (String) -> Unit,
    ) {
        capturing = false
        pollJob?.cancel()
        maxJob?.cancel()
        captureJob?.cancel()
        pollJob = null
        maxJob = null
        captureJob = null
        recording = false
        resetLevel()
        val token = generation + 1
        generation = token
        val clip = drain(flush = true)
        stopRecorder()
        if (!send) {
            transcribing = false
            if (api != null) runCatching { api.postJson("/api/asr/stream", Json.obj("reset" to true)) }
            tail = ""
            return
        }
        transcribing = true
        if (api == null) {
            transcribing = false
            return
        }
        try {
            val body = Json.obj("language" to "auto", "flush" to true)
            if (clip != null) {
                body.addProperty("pcmBase64", clip.first)
                body.addProperty("sampleRate", clip.second)
            }
            val result = api.postJson("/api/asr/stream", body)
            if (token != generation) return
            transcript = apply(result, transcript)
            val spoken = transcript.trim()
            if (spoken.isEmpty() && !heard) {
                AppToast.error(if (en) "Didn’t catch that. Try again." else "没有听清，请再试一次")
            } else if (spoken.isNotEmpty()) {
                onText(DictationText.append(currentDraft(), spoken))
                onSend()
            }
        } catch (error: Throwable) {
            if (token == generation) {
                val reason = error.message.orEmpty()
                if (!reason.contains("no dictation session", ignoreCase = true)) fail(error, onError)
            }
        }
        if (token == generation) {
            tail = ""
            transcribing = false
        }
    }

    private suspend fun poll(
        api: HarnessApi,
        token: Int,
        onError: (String) -> Unit,
    ) {
        if (token != generation) return
        val clip = drain(flush = false) ?: return
        try {
            val result = api.postJson(
                "/api/asr/stream",
                Json.obj(
                    "pcmBase64" to clip.first,
                    "sampleRate" to clip.second,
                    "language" to "auto",
                ),
            )
            if (token != generation) return
            transcript = apply(result, transcript)
        } catch (error: Throwable) {
            if (token == generation) fail(error, onError)
        }
    }

    private fun apply(result: JsonObject?, current: String): String {
        val utterances = result?.strList("utterances").orEmpty()
        var next = current
        var nextTail = tail
        if (utterances.isNotEmpty()) {
            val committed = DictationText.commit(next, nextTail, utterances)
            next = committed.first
            nextTail = committed.second
            heard = true
        }
        val partial = result?.strOrNull("partial")
        if (partial != null) {
            val merged = DictationText.mergePartial(next, nextTail, partial)
            next = merged.first
            nextTail = merged.second
            if (merged.second.isNotEmpty()) heard = true
        }
        tail = nextTail
        return next
    }

    @SuppressLint("MissingPermission")
    private fun startRecorder() {
        val opened = openRecorder()
        captureRate = opened.second
        synchronized(lock) {
            samples = FloatArray(captureRate * VoiceCatalog.maxSeconds)
            count = 0
            cursor = 0
        }
        recorder = opened.first
        opened.first.startRecording()
        val bufferSize = opened.third
        captureJob = scope.launch(Dispatchers.IO) {
            val shorts = ShortArray(bufferSize / 2)
            val rec = opened.first
            while (isActive && capturing) {
                val read = rec.read(shorts, 0, shorts.size)
                if (read > 0) append(shorts, read)
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun openRecorder(): Triple<AudioRecord, Int, Int> {
        val rates = intArrayOf(VoiceCatalog.sampleRate, 48_000, 44_100, 22_050)
        val sources = intArrayOf(MediaRecorder.AudioSource.VOICE_RECOGNITION, MediaRecorder.AudioSource.MIC)
        for (source in sources) {
            for (rate in rates) {
                val min = AudioRecord.getMinBufferSize(rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
                if (min <= 0) continue
                val bufferSize = maxOf(min, rate / 5 * 2)
                val next = AudioRecord(source, rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, bufferSize)
                if (next.state == AudioRecord.STATE_INITIALIZED) return Triple(next, rate, bufferSize)
                next.release()
            }
        }
        throw IllegalStateException("AudioRecord init failed")
    }

    private fun append(shorts: ShortArray, length: Int) {
        val rms: Float
        synchronized(lock) {
            val maxCount = samples.size
            if (count >= maxCount) return
            val take = minOf(length, maxCount - count)
            var energy = 0f
            for (index in 0 until take) {
                val sample = shorts[index] / 32768f
                samples[count] = sample
                energy += sample * sample
                count += 1
            }
            rms = kotlin.math.sqrt(energy / maxOf(1, take))
        }
        publishLevel(rms)
    }

    private fun resetLevel() {
        smoothedLevel = 0f
        lastPublishedLevel = 0f
        lastLevelAt = 0L
        level = 0f
    }

    private fun publishLevel(rms: Float) {
        smoothedLevel = (0.62f * smoothedLevel + 0.38f * (rms * 14f).coerceAtMost(1f)).coerceIn(0f, 1f)
        val now = android.os.SystemClock.uptimeMillis()
        if (kotlin.math.abs(smoothedLevel - lastPublishedLevel) < 0.045f && now - lastLevelAt < 50L) return
        lastLevelAt = now
        lastPublishedLevel = smoothedLevel
        val next = smoothedLevel
        scope.launch(Dispatchers.Main.immediate) { level = next }
    }

    private fun drain(flush: Boolean): Pair<String, Int>? {
        val slice: FloatArray
        val rate: Int
        synchronized(lock) {
            val start = cursor
            val end = count
            if (end <= start && !flush) return null
            slice = if (end > start) samples.copyOfRange(start, end) else FloatArray(0)
            cursor = end
            rate = captureRate
        }
        if (slice.isEmpty()) return null
        val prepared = HostPcm.prepare(slice, rate)
        if (prepared.first.isEmpty()) return null
        return prepared.third to prepared.second
    }

    private fun stopRecorder() {
        captureJob?.cancel()
        captureJob = null
        val current = recorder
        recorder = null
        if (current != null) {
            runCatching { current.stop() }
            current.release()
        }
        synchronized(lock) {
            count = 0
            cursor = 0
        }
    }

    private suspend fun fail(error: Throwable, onError: (String) -> Unit) {
        capturing = false
        ensuring = false
        transcribing = false
        recording = false
        pendingSend = null
        resetLevel()
        pollJob?.cancel()
        maxJob?.cancel()
        stopRecorder()
        val reason = error.message.orEmpty().ifBlank { error.toString() }
        val message = when {
            VoiceCatalog.isMicDenied(reason) -> if (en) "Microphone permission required" else "未授予麦克风权限，无法使用语音输入"
            VoiceCatalog.isNeedModel(reason) -> if (en) "Start SenseVoice in Local Models first" else "请先在模型中心启动 SenseVoice"
            else -> if (en) "Voice input failed: $reason" else "语音输入失败：$reason"
        }
        withContext(Dispatchers.Main) { AppToast.error(message) }
    }
}

internal data class HoldSpeakHandle(
    val recording: Boolean,
    val transcribing: Boolean,
    val level: Float,
    val begin: () -> Unit,
    val complete: (Boolean) -> Unit,
    val stop: () -> Unit,
)

@Composable
internal fun rememberVoiceInput(
    generation: Long,
    enabled: Boolean,
    api: HarnessApi?,
    prefs: VoicePrefs,
    currentDraft: () -> String,
    onText: (String) -> Unit,
    onSend: () -> Boolean,
    onError: (String) -> Unit,
): HoldSpeakHandle {
    val context = LocalContext.current
    val en = LocalAppLocale.current == "en"
    val owner = LocalLifecycleOwner.current
    val scope = rememberCoroutineScope()
    val voice = remember(context, generation, en, scope) { HostDictation(context, en, scope) }
    val currentEnabled by rememberUpdatedState(enabled)
    val currentApi by rememberUpdatedState(api)
    val currentPrefs by rememberUpdatedState(prefs)
    val currentDraftState by rememberUpdatedState(currentDraft)
    val currentOnText by rememberUpdatedState(onText)
    val currentOnSend by rememberUpdatedState(onSend)
    val currentOnError by rememberUpdatedState(onError)
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (currentEnabled) {
            voice.permissionResult(
                granted,
                currentApi,
                currentPrefs,
                currentDraftState,
                currentOnText,
                currentOnSend,
                currentOnError,
            )
        }
    }
    LaunchedEffect(enabled) { if (!enabled) voice.stop() }
    DisposableEffect(owner, voice, enabled) {
        val observer = LifecycleEventObserver { _, event -> if (event == Lifecycle.Event.ON_STOP) voice.stop() }
        owner.lifecycle.addObserver(observer)
        onDispose {
            owner.lifecycle.removeObserver(observer)
            voice.stop()
        }
    }
    return HoldSpeakHandle(
        recording = voice.recording,
        transcribing = voice.transcribing,
        level = voice.level,
        begin = {
            if (enabled) {
                voice.begin(
                    { permission.launch(Manifest.permission.RECORD_AUDIO) },
                    currentApi,
                    currentPrefs,
                    currentDraftState,
                    currentOnText,
                    currentOnSend,
                    currentOnError,
                )
            }
        },
        complete = { send ->
            voice.complete(
                send,
                currentApi,
                currentPrefs,
                currentDraftState,
                currentOnText,
                currentOnSend,
                currentOnError,
            )
        },
        stop = voice::stop,
    )
}

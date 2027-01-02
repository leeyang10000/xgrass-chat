package com.xgrass.chat.data

import android.media.AudioAttributes
import android.media.MediaPlayer
import com.xgrass.chat.domain.TtsSpeak
import com.xgrass.chat.domain.VoiceCatalog
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import com.xgrass.chat.ui.components.AppToast
import java.io.File

data class TtsPlayback(val activeKey: String? = null, val busy: Boolean = false)

/** Plays WAV clips returned by host `/api/tts`. Synthesis always runs on the node. */
object TtsPlayer {
    private val lock = Any()
    private var player: MediaPlayer? = null
    private var job: Job? = null
    private var generation = 0
    private var tempFile: File? = null
    private var playDone: CompletableDeferred<Unit>? = null
    private var hostApi: HarnessApi? = null
    private var hostScope: CoroutineScope? = null
    @Volatile private var screenLocked: () -> Boolean = { false }
    private val _playback = MutableStateFlow(TtsPlayback())
    val playback: StateFlow<TtsPlayback> = _playback

    val ownsSpeakPlayback: Boolean
        get() {
            val key = _playback.value.activeKey ?: return false
            return key.isNotEmpty() && !key.startsWith("clip:")
        }

    fun stop() {
        val api: HarnessApi?
        val scope: CoroutineScope?
        val old: MediaPlayer?
        val stale: File?
        synchronized(lock) {
            generation += 1
            job?.cancel()
            job = null
            old = player
            player = null
            old?.setOnCompletionListener(null)
            stale = tempFile
            tempFile = null
            playDone?.complete(Unit)
            playDone = null
            api = hostApi
            scope = hostScope
            _playback.value = TtsPlayback()
        }
        android.os.Handler(android.os.Looper.getMainLooper()).post {
            runCatching { old?.stop() }
            old?.release()
            stale?.delete()
        }
        if (api != null && scope != null) {
            scope.launch(Dispatchers.IO) {
                runCatching { api.postJson("/api/tts/stop", Json.obj()) }
            }
        }
    }

    /** Live check for a screen that is off or locked; automatic playback is skipped then. */
    fun watchScreenLock(isLocked: () -> Boolean) {
        screenLocked = isLocked
    }

    /** The screen turned off: drop playback so unlocking finds the control idle. */
    fun interrupt() {
        if (_playback.value.activeKey == null) return
        stop()
    }

    fun speak(api: HarnessApi, text: String, scope: CoroutineScope, catalogId: String = VoiceCatalog.OFF, key: String? = null, auto: Boolean = false) {
        val trimmed = text.trim()
        if (trimmed.isEmpty()) return
        if (auto && screenLocked()) return
        val token = synchronized(lock) {
            job?.cancel()
            generation += 1
            hostApi = api
            hostScope = scope
            _playback.value = TtsPlayback(activeKey = TtsSpeak.key(key, trimmed), busy = true)
            generation
        }
        job = scope.launch(Dispatchers.IO) {
            try {
                val catalog = VoiceCatalog.ensureTtsId(catalogId)
                val ensured = VoiceEnsure.run(api, VoiceEnsure.Kind.Tts, catalog, en = false, immediate = false)
                if (!active(token)) return@launch
                val status = runCatching { api.getJson("/api/tts") }.getOrNull()
                val voice = VoiceCatalog.speakVoice(
                    catalog,
                    status?.strOrNull("voice") ?: ensured?.strOrNull("voice"),
                )
                val body = Json.obj(
                    "text" to trimmed,
                    "play" to false,
                    "stream" to true,
                )
                if (voice != null) body.addProperty("voice", voice)
                val spoken = api.postJson("/api/tts/speak", body) ?: run {
                    if (active(token)) stop()
                    return@launch
                }
                val id = spoken.str("id")
                if (id.isEmpty() || !active(token)) return@launch
                var pending = TtsSpeak.wavBytes(spoken.strOrNull("wavBase64") ?: spoken.str("wavBase64"))
                if (pending == null) {
                    val encoded = java.net.URLEncoder.encode(id, "UTF-8").replace("+", "%20")
                    val bytes = api.fetchBytes("/api/tts/clips/$encoded", accept = "audio/wav")
                    if (TtsSpeak.isRiffWav(bytes)) pending = bytes
                }
                var hasMore = spoken.bool("hasMore")
                while (pending != null && active(token)) {
                    val wav = pending ?: break
                    val fetch = if (hasMore) {
                        async { api.postJson("/api/tts/speak/next", Json.obj("id" to id)) }
                    } else {
                        null
                    }
                    startPlayer(wav, token)
                    pending = null
                    hasMore = false
                    if (!active(token)) {
                        fetch?.cancel()
                        return@launch
                    }
                    if (fetch != null) {
                        val next = withContext(Dispatchers.IO) { fetch.await() } ?: break
                        if (next.bool("done")) break
                        pending = TtsSpeak.wavBytes(next.strOrNull("wavBase64") ?: next.str("wavBase64"))
                        hasMore = next.bool("hasMore")
                    }
                }
                if (active(token)) _playback.value = TtsPlayback()
            } catch (error: Throwable) {
                if (error is CancellationException) throw error
                if (active(token)) {
                    AppToast.error(error.message?.ifBlank { null } ?: "朗读失败")
                    stop()
                }
            }
        }
    }

    fun playClip(api: HarnessApi, id: String, scope: CoroutineScope) {
        val trimmed = id.trim()
        if (trimmed.isEmpty()) return
        if (ownsSpeakPlayback || screenLocked()) return
        val token = synchronized(lock) {
            job?.cancel()
            generation += 1
            hostApi = api
            hostScope = scope
            _playback.value = TtsPlayback(activeKey = "clip:$trimmed", busy = true)
            generation
        }
        job = scope.launch {
            try {
                playClip(api, trimmed, token)
                if (active(token)) _playback.value = TtsPlayback()
            } catch (error: Throwable) {
                if (error is CancellationException) throw error
                if (active(token)) stop()
            }
        }
    }

    private suspend fun playClip(api: HarnessApi, id: String, token: Int) {
        val encoded = java.net.URLEncoder.encode(id, "UTF-8").replace("+", "%20")
        val bytes = api.fetchBytes("/api/tts/clips/$encoded", accept = "audio/wav")
        if (!active(token) || !TtsSpeak.isRiffWav(bytes)) return
        startPlayer(bytes, token)
    }

    private suspend fun startPlayer(bytes: ByteArray, token: Int) {
        val file = withContext(Dispatchers.IO) {
            File.createTempFile("xgrass-tts-", ".wav").also { it.writeBytes(bytes) }
        }
        val done = CompletableDeferred<Unit>()
        withContext(Dispatchers.Main) {
            if (!active(token)) {
                file.delete()
                done.complete(Unit)
                return@withContext
            }
            val old: MediaPlayer?
            synchronized(lock) {
                old = player
                player = null
                old?.setOnCompletionListener(null)
                tempFile?.delete()
                tempFile = file
                playDone?.complete(Unit)
                playDone = done
                _playback.value = _playback.value.copy(busy = false)
            }
            old?.release()
            val next = MediaPlayer()
            next.setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                    .build(),
            )
            try {
                next.setDataSource(file.absolutePath)
                next.setOnCompletionListener {
                    synchronized(lock) {
                        if (token == generation) {
                            it.release()
                            if (player === it) player = null
                            tempFile?.delete()
                            tempFile = null
                        }
                    }
                    done.complete(Unit)
                }
                next.setOnPreparedListener { prepared ->
                    synchronized(lock) {
                        if (token != generation) {
                            prepared.release()
                            done.complete(Unit)
                            return@synchronized
                        }
                        prepared.start()
                        player = prepared
                    }
                }
                synchronized(lock) {
                    if (token != generation) {
                        next.release()
                        file.delete()
                        done.complete(Unit)
                        return@withContext
                    }
                    player = next
                }
                next.prepareAsync()
            } catch (_: Throwable) {
                next.release()
                file.delete()
                done.complete(Unit)
            }
        }
        done.await()
    }

    private fun active(token: Int): Boolean = synchronized(lock) { token == generation }
}

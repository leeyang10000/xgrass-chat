package com.xgrass.chat.data

import android.media.AudioAttributes
import android.media.MediaPlayer
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

/** Plays on-device mili-tts WAV clips returned by `/api/tts`. */
object TtsPlayer {
    private val lock = Any()
    private var player: MediaPlayer? = null
    private var job: Job? = null
    private var generation = 0
    private var tempFile: File? = null

    fun stop() {
        synchronized(lock) {
            generation += 1
            job?.cancel()
            job = null
            player?.setOnCompletionListener(null)
            runCatching { player?.stop() }
            player?.release()
            player = null
            tempFile?.delete()
            tempFile = null
        }
    }

    fun speak(api: HarnessApi, text: String, scope: CoroutineScope) {
        val trimmed = text.trim()
        if (trimmed.isEmpty()) return
        val token = synchronized(lock) {
            job?.cancel()
            generation += 1
            generation
        }
        job = scope.launch {
            try {
                val result = api.postJson("/api/tts/speak", Json.obj("text" to trimmed, "play" to false))
                val id = result?.strOrNull("id").orEmpty()
                if (id.isEmpty() || !active(token)) return@launch
                playClip(api, id, token)
            } catch (_: Throwable) {
                if (active(token)) stop()
            }
        }
    }

    fun playClip(api: HarnessApi, id: String, scope: CoroutineScope) {
        val trimmed = id.trim()
        if (trimmed.isEmpty()) return
        val token = synchronized(lock) {
            job?.cancel()
            generation += 1
            generation
        }
        job = scope.launch {
            try {
                playClip(api, trimmed, token)
            } catch (_: Throwable) {
                if (active(token)) stop()
            }
        }
    }

    private suspend fun playClip(api: HarnessApi, id: String, token: Int) {
        val encoded = java.net.URLEncoder.encode(id, "UTF-8").replace("+", "%20")
        val bytes = api.fetchBytes("/api/tts/clips/$encoded", accept = "audio/wav")
        if (!active(token)) return
        withContext(Dispatchers.Main) {
            if (!active(token)) return@withContext
            startPlayer(bytes, token)
        }
    }

    private fun startPlayer(bytes: ByteArray, token: Int) {
        synchronized(lock) {
            if (token != generation) return
            player?.setOnCompletionListener(null)
            runCatching { player?.stop() }
            player?.release()
            player = null
            tempFile?.delete()
            val file = File.createTempFile("xgrass-tts-", ".wav")
            file.writeBytes(bytes)
            tempFile = file
            val next = MediaPlayer()
            next.setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                    .build(),
            )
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
            }
            next.prepare()
            next.start()
            player = next
        }
    }

    private fun active(token: Int): Boolean = synchronized(lock) { token == generation }
}

package com.xgrass.chat.voice

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioManager
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import java.util.Locale

class AndroidVoiceCallPlatform(
    context: Context,
) : VoiceCallPlatform {
    private val app = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private val audio = app.getSystemService(Context.AUDIO_SERVICE) as AudioManager
    private var callbacks: VoiceCallPlatform.Callbacks? = null
    private var recognizer: SpeechRecognizer? = null
    private var tts: TextToSpeech? = null
    private var ttsReady = false
    private var listening = false
    @Volatile private var wantListen = false
    private var language = "zh-CN"
    private val bargeIn = BargeInMonitor {
        main.post { callbacks?.onAsrBeginning() }
    }
    private var savedAudioMode = AudioManager.MODE_NORMAL
    private var savedSpeaker = false
    private var generation = 0
    private var pauseUntilElapsed = 0L
    private var consecutiveErrors = 0

    override fun attach(callbacks: VoiceCallPlatform.Callbacks) {
        this.callbacks = callbacks
        main.post {
            savedAudioMode = audio.mode
            savedSpeaker = audio.isSpeakerphoneOn
            ensureTts()
        }
    }

    override fun available(): Boolean = SpeechRecognizer.isRecognitionAvailable(app)

    override fun startListening(language: String) {
        this.language = language
        wantListen = true
        val gen = generation
        main.post {
            bargeIn.stop()
            if (wantListen && gen == generation) beginListening()
        }
    }

    override fun stopListening() {
        wantListen = false
        generation += 1
        pauseUntilElapsed = SystemClock.elapsedRealtime() + AFTER_TTS_MS
        main.post {
            listening = false
            dropRecognizer()
        }
    }

    override fun speak(text: String, utteranceId: String) {
        main.post {
            val engine = tts
            if (engine == null || !ttsReady) {
                callbacks?.onTtsDone(utteranceId)
                return@post
            }
            val locale = if (language.startsWith("zh")) Locale.SIMPLIFIED_CHINESE else Locale.US
            runCatching { engine.language = locale }
            engine.stop()
            val spoken = engine.speak(text, TextToSpeech.QUEUE_FLUSH, null, utteranceId)
            if (spoken != TextToSpeech.SUCCESS) callbacks?.onTtsDone(utteranceId)
        }
    }

    override fun stopSpeaking() {
        main.post {
            tts?.stop()
            pauseUntilElapsed = SystemClock.elapsedRealtime() + AFTER_TTS_MS
        }
    }

    override fun setBargeInEnabled(enabled: Boolean) {
        if (enabled) {
            wantListen = true
            main.post {
                dropRecognizer()
                listening = false
                audio.mode = AudioManager.MODE_IN_COMMUNICATION
                bargeIn.start()
            }
        } else {
            bargeIn.stop()
        }
    }

    override fun setSpeakerOn(on: Boolean) {
        main.post {
            audio.mode = AudioManager.MODE_IN_COMMUNICATION
            @Suppress("DEPRECATION")
            audio.isSpeakerphoneOn = on
        }
    }

    override fun shutdown() {
        wantListen = false
        generation += 1
        bargeIn.stop()
        callbacks = null
        main.post {
            listening = false
            dropRecognizer()
            val engine = tts
            tts = null
            ttsReady = false
            engine?.stop()
            engine?.shutdown()
            @Suppress("DEPRECATION")
            audio.isSpeakerphoneOn = savedSpeaker
            audio.mode = savedAudioMode
        }
    }

    private fun beginListening() {
        if (!wantListen || listening || callbacks == null) return
        val wait = pauseUntilElapsed - SystemClock.elapsedRealtime()
        if (wait > 0L) {
            scheduleRestart(wait)
            return
        }
        if (!SpeechRecognizer.isRecognitionAvailable(app)) {
            scheduleRestart(400L)
            return
        }
        audio.mode = AudioManager.MODE_IN_COMMUNICATION
        val service = recognizer ?: SpeechRecognizer.createSpeechRecognizer(app).also { created ->
            recognizer = created
            created.setRecognitionListener(Listener(generation))
        }
        runCatching { service.startListening(listenIntent()) }
            .onSuccess { listening = true }
            .onFailure {
                dropRecognizer()
                scheduleRestart(400L)
            }
    }

    private fun scheduleRestart(delayMs: Long) {
        if (!wantListen) return
        val gen = generation
        main.postDelayed({
            if (wantListen && gen == generation && !listening) beginListening()
        }, delayMs.coerceAtLeast(0L))
    }

    private fun dropRecognizer() {
        val service = recognizer
        recognizer = null
        listening = false
        if (service == null) return
        runCatching { service.setRecognitionListener(null) }
        runCatching { service.cancel() }
        runCatching { service.destroy() }
    }

    private fun ensureTts() {
        if (tts != null) return
        tts = TextToSpeech(app) { status ->
            ttsReady = status == TextToSpeech.SUCCESS
            if (ttsReady) {
                tts?.setAudioAttributes(
                    AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
                        .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                        .build(),
                )
                tts?.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
                    override fun onStart(utteranceId: String?) = Unit
                    override fun onDone(utteranceId: String?) {
                        val id = utteranceId ?: return
                        main.post { callbacks?.onTtsDone(id) }
                    }
                    @Deprecated("Deprecated in Java")
                    override fun onError(utteranceId: String?) {
                        val id = utteranceId ?: return
                        main.post { callbacks?.onTtsError(id) }
                    }
                    override fun onError(utteranceId: String?, errorCode: Int) {
                        val id = utteranceId ?: return
                        main.post { callbacks?.onTtsError(id) }
                    }
                    override fun onStop(utteranceId: String?, interrupted: Boolean) {
                        val id = utteranceId ?: return
                        main.post { callbacks?.onTtsDone(id) }
                    }
                })
            }
        }
    }

    private fun listenIntent(): android.content.Intent = android.content.Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
        putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
        putExtra(RecognizerIntent.EXTRA_LANGUAGE, language)
        putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
        putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1)
        putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_COMPLETE_SILENCE_LENGTH_MILLIS, 1_200)
        putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_POSSIBLY_COMPLETE_SILENCE_LENGTH_MILLIS, 800)
    }

    private inner class Listener(private val gen: Int) : RecognitionListener {
        private fun live(): Boolean = gen == generation && callbacks != null

        override fun onReadyForSpeech(params: Bundle?) {
            if (!live()) return
            consecutiveErrors = 0
            callbacks?.onAsrReady()
        }
        override fun onBeginningOfSpeech() {
            if (!live()) return
            callbacks?.onAsrBeginning()
        }
        override fun onRmsChanged(rmsdB: Float) = Unit
        override fun onBufferReceived(buffer: ByteArray?) = Unit
        override fun onEndOfSpeech() = Unit
        override fun onEvent(eventType: Int, params: Bundle?) = Unit
        override fun onPartialResults(partialResults: Bundle?) {
            if (!live() || !wantListen) return
            val text = partialResults?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull()
            if (!text.isNullOrBlank()) callbacks?.onAsrPartial(text)
        }
        override fun onResults(results: Bundle?) {
            if (!live()) return
            listening = false
            consecutiveErrors = 0
            val text = results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull().orEmpty()
            if (text.isNotBlank()) callbacks?.onAsrFinal(text)
            if (wantListen) scheduleRestart(120L)
        }
        override fun onError(error: Int) {
            if (!live()) return
            listening = false
            if (!wantListen) return
            if (error == SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS) {
                callbacks?.onAsrError("mic_denied", retry = false)
                return
            }
            consecutiveErrors += 1
            dropRecognizer()
            val delay = when {
                error == SpeechRecognizer.ERROR_RECOGNIZER_BUSY || error == SpeechRecognizer.ERROR_AUDIO -> 400L
                consecutiveErrors >= 4 -> 1_200L
                consecutiveErrors >= 2 -> 400L
                else -> 150L
            }
            scheduleRestart(delay)
        }
    }

    companion object {
        private const val AFTER_TTS_MS = 320L
    }
}

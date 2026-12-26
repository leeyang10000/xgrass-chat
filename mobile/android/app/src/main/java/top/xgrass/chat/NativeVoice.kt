package top.xgrass.chat

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import java.util.Locale

/**
 * System speech recognition bridge. Recognition text is returned to the draft
 * only; it is never auto-sent and the recognizer is released on stop/result.
 */
class NativeVoice(
    context: Context,
    private val requestPermission: (Array<String>, Int, (Boolean) -> Unit) -> Unit,
    private val emit: (Map<String, Any?>) -> Unit,
) {
    private val appContext = context.applicationContext
    private val mainHandler = Handler(Looper.getMainLooper())
    private var recognizer: SpeechRecognizer? = null
    private var permissionPending = false
    private var pendingStart = false

    private fun post(block: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) block() else mainHandler.post(block)
    }

    private fun hasAudioPermission(): Boolean =
        appContext.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    fun start() {
        post {
            cleanup()
            if (!isRecognitionAvailable()) {
                emit(mapOf("type" to "error", "code" to "unavailable"))
                return@post
            }
            if (!hasAudioPermission()) {
                if (permissionPending) return@post
                permissionPending = true
                pendingStart = true
                requestPermission(arrayOf(Manifest.permission.RECORD_AUDIO), REQUEST_RECORD_AUDIO) { granted ->
                    post {
                        permissionPending = false
                        if (!granted || !hasAudioPermission()) {
                            pendingStart = false
                            emit(mapOf("type" to "error", "code" to "permission_denied"))
                            return@post
                        }
                        if (pendingStart) {
                            pendingStart = false
                            startRecognition()
                        }
                    }
                }
                return@post
            }
            startRecognition()
        }
    }

    private fun isRecognitionAvailable(): Boolean = runCatching {
        SpeechRecognizer.isRecognitionAvailable(appContext) &&
            Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).resolveActivity(appContext.packageManager) != null
    }.getOrDefault(false)

    private fun startRecognition() {
        if (!isRecognitionAvailable()) {
            emit(mapOf("type" to "error", "code" to "unavailable"))
            return
        }
        if (!hasAudioPermission()) {
            emit(mapOf("type" to "error", "code" to "permission_denied"))
            return
        }
        cleanup()
        val speech = SpeechRecognizer.createSpeechRecognizer(appContext)
        recognizer = speech
        speech.setRecognitionListener(object : RecognitionListener {
            override fun onReadyForSpeech(params: Bundle?) {
                emit(mapOf("type" to "ready"))
            }

            override fun onBeginningOfSpeech() = Unit
            override fun onRmsChanged(rmsdB: Float) = Unit
            override fun onBufferReceived(buffer: ByteArray?) = Unit
            override fun onEndOfSpeech() = Unit

            override fun onError(error: Int) {
                emit(mapOf("type" to "error", "code" to mapSpeechError(error)))
                cleanup()
            }

            override fun onResults(results: Bundle?) {
                val text = results
                    ?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                    ?.firstOrNull()
                    ?.trim()
                    .orEmpty()
                if (text.isEmpty()) {
                    emit(mapOf("type" to "error", "code" to "no_match"))
                } else {
                    emit(mapOf("type" to "result", "text" to text))
                    emit(mapOf("type" to "final", "text" to text))
                }
                cleanup()
            }

            override fun onPartialResults(partialResults: Bundle?) {
                val text = partialResults
                    ?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                    ?.firstOrNull()
                    ?: return
                if (text.isNotEmpty()) emit(mapOf("type" to "partial", "text" to text))
            }

            override fun onEvent(eventType: Int, params: Bundle?) = Unit
        })
        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
            putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
            putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1)
            putExtra(RecognizerIntent.EXTRA_LANGUAGE, Locale.getDefault().toLanguageTag())
        }
        try {
            speech.startListening(intent)
        } catch (error: Throwable) {
            emit(mapOf("type" to "error", "code" to "unavailable"))
            cleanup()
        }
    }

    private fun mapSpeechError(error: Int): String = when (error) {
        SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> "permission_denied"
        SpeechRecognizer.ERROR_NETWORK, SpeechRecognizer.ERROR_NETWORK_TIMEOUT -> "network"
        SpeechRecognizer.ERROR_NO_MATCH -> "no_match"
        SpeechRecognizer.ERROR_RECOGNIZER_BUSY -> "busy"
        SpeechRecognizer.ERROR_SPEECH_TIMEOUT -> "timeout"
        SpeechRecognizer.ERROR_AUDIO -> "audio"
        else -> "speech_error"
    }

    fun stop() {
        post { cleanup() }
    }

    private fun cleanup() {
        val current = recognizer
        recognizer = null
        if (current != null) {
            runCatching { current.stopListening() }
            runCatching { current.cancel() }
            runCatching { current.destroy() }
        }
    }

    fun destroy() {
        post {
            cleanup()
        }
    }

    companion object {
        private const val REQUEST_RECORD_AUDIO = 4304
    }
}

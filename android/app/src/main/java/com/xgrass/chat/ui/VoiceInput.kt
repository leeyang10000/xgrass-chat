package com.xgrass.chat.ui

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner

internal class VoiceInput(private val context: Context, private val en: Boolean) {
    var recording by mutableStateOf(false)
        private set
    private var recognizer: SpeechRecognizer? = null
    private var waitingForPermission = false
    private val unavailable get() = if (en) "Speech recognition unavailable" else "当前设备的语音识别不可用"
    private val denied get() = if (en) "Microphone permission required" else "未授予麦克风权限，无法使用语音输入"

    fun toggle(requestPermission: () -> Unit, onText: (String) -> Unit, onError: (String) -> Unit) {
        if (recording) {
            stop()
        } else if (!SpeechRecognizer.isRecognitionAvailable(context)) {
            onError(unavailable)
        } else if (context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            waitingForPermission = true
            requestPermission()
        } else {
            start(onText, onError)
        }
    }

    fun permissionResult(granted: Boolean, onText: (String) -> Unit, onError: (String) -> Unit) {
        if (!waitingForPermission) return
        waitingForPermission = false
        if (granted) start(onText, onError) else onError(denied)
    }

    private fun listenIntent(): Intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
        putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
        putExtra(RecognizerIntent.EXTRA_LANGUAGE, if (en) "en-US" else "zh-CN")
        putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
        putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_COMPLETE_SILENCE_LENGTH_MILLIS, 30_000)
        putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_POSSIBLY_COMPLETE_SILENCE_LENGTH_MILLIS, 30_000)
    }

    private fun start(onText: (String) -> Unit, fail: (String) -> Unit) {
        runCatching {
            val service = SpeechRecognizer.createSpeechRecognizer(context)
            recognizer = service
            fun restart() {
                if (recognizer !== service || !recording) return
                runCatching { service.startListening(listenIntent()) }
            }
            service.setRecognitionListener(object : RecognitionListener {
                override fun onReadyForSpeech(params: Bundle?) = Unit
                override fun onBeginningOfSpeech() = Unit
                override fun onRmsChanged(rmsdB: Float) = Unit
                override fun onBufferReceived(buffer: ByteArray?) = Unit
                override fun onEndOfSpeech() = Unit
                override fun onEvent(eventType: Int, params: Bundle?) = Unit
                override fun onPartialResults(partialResults: Bundle?) {
                    if (recognizer !== service) return
                    partialResults?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                        ?.firstOrNull()?.takeIf { it.isNotBlank() }?.let(onText)
                }
                override fun onResults(results: Bundle?) {
                    if (recognizer !== service) return
                    onPartialResults(results)
                    restart()
                }
                override fun onError(error: Int) {
                    if (recognizer !== service) return
                    when (error) {
                        SpeechRecognizer.ERROR_NO_MATCH,
                        SpeechRecognizer.ERROR_SPEECH_TIMEOUT,
                        SpeechRecognizer.ERROR_CLIENT,
                        -> restart()
                        SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> {
                            stop()
                            fail(denied)
                        }
                        else -> {
                            stop()
                            fail(unavailable)
                        }
                    }
                }
            })
            recording = true
            service.startListening(listenIntent())
        }.onFailure { stop(); fail(unavailable) }
    }

    fun stop() {
        waitingForPermission = false
        recording = false
        val service = recognizer ?: return
        recognizer = null
        service.cancel()
        service.destroy()
    }
}

@Composable
internal fun rememberVoiceInput(generation: Long, enabled: Boolean, onText: (String) -> Unit, onError: (String) -> Unit): Pair<Boolean, () -> Unit> {
    val context = LocalContext.current
    val en = LocalAppLocale.current == "en"
    val owner = LocalLifecycleOwner.current
    val voice = remember(context, generation, en) { VoiceInput(context, en) }
    val currentEnabled by rememberUpdatedState(enabled)
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (currentEnabled) voice.permissionResult(granted, onText, onError)
    }
    DisposableEffect(owner, voice, enabled) {
        val observer = LifecycleEventObserver { _, event -> if (event == Lifecycle.Event.ON_STOP) voice.stop() }
        owner.lifecycle.addObserver(observer)
        onDispose { owner.lifecycle.removeObserver(observer); voice.stop() }
    }
    return voice.recording to {
        if (enabled) voice.toggle({ permission.launch(Manifest.permission.RECORD_AUDIO) }, onText, onError)
    }
}

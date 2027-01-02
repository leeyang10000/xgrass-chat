package com.xgrass.chat.voice

import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.ChatState
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.launch

interface VoiceCallPlatform {
    fun attach(callbacks: Callbacks)
    fun available(): Boolean
    fun startListening(language: String)
    fun stopListening()
    fun speak(text: String, utteranceId: String)
    fun stopSpeaking()
    fun setBargeInEnabled(enabled: Boolean)
    fun setSpeakerOn(on: Boolean)
    fun shutdown()

    interface Callbacks {
        fun onAsrPartial(text: String)
        fun onAsrFinal(text: String)
        fun onAsrBeginning()
        fun onAsrReady()
        fun onAsrError(code: String, retry: Boolean)
        fun onTtsDone(utteranceId: String)
        fun onTtsError(utteranceId: String)
    }
}

/**
 * Phone-local voice shell: system ASR → worker task send/steer → system TTS.
 * Looks like a live call; it is not OpenAI Realtime and never uses `/api/chat`.
 */
class VoiceCallSession(
    private val platform: VoiceCallPlatform,
    private val sendUtterance: (String) -> Boolean,
    private val chatState: StateFlow<ChatState>,
    private val scope: CoroutineScope,
    private val clock: () -> Long,
    private val liveActive: () -> Boolean,
    private val sessionAlive: () -> Boolean,
    private val chinese: () -> Boolean = { true },
) : VoiceCallPlatform.Callbacks {
    private val _state = MutableStateFlow(VoiceCallState())
    val state: StateFlow<VoiceCallState> = _state

    private val lock = Any()
    private var chatJob: Job? = null
    private var spokenPrefix = ""
    private val spokenKeys = linkedSetOf<String>()
    private var lastAssistantId: String? = null
    private var lastSent = ""
    private var lastSentAt = 0L
    private var pendingUtterance: String? = null
    private var speaking = false
    private var pendingSpeak = 0
    private var utteranceSeq = 0
    private var wantListen = false
    private var skipSpeakAssistantId: String? = null
    private var ignoreNextReady = false

    fun showUi() {
        synchronized(lock) {
            val cur = _state.value
            if (cur.uiOpen) return
            publish(cur.copy(uiOpen = true))
        }
    }

    fun hideUi() {
        synchronized(lock) {
            val cur = _state.value
            if (!cur.uiOpen) return
            if (!cur.active) publish(VoiceCallState()) else publish(cur.copy(uiOpen = false))
        }
    }

    fun setTaskId(id: Int) {
        synchronized(lock) {
            val cur = _state.value
            if (!cur.active) return
            val phase = when {
                cur.micMuted -> VoiceCallPhase.Muted
                cur.phase == VoiceCallPhase.Connecting -> VoiceCallPhase.Waiting
                else -> cur.phase
            }
            publish(cur.copy(taskId = id, error = null, phase = phase))
        }
        syncListen()
    }

    fun fail(code: String) {
        val job: Job?
        synchronized(lock) {
            val cur = _state.value
            if (!cur.active && !cur.uiOpen) return
            job = chatJob
            chatJob = null
            wantListen = false
            speaking = false
            pendingSpeak = 0
            pendingUtterance = null
            skipSpeakAssistantId = null
            ignoreNextReady = false
            publish(
                VoiceCallState(
                    uiOpen = cur.uiOpen,
                    phase = VoiceCallPhase.Error,
                    error = code,
                ),
            )
        }
        job?.cancel()
        platform.stopListening()
        platform.stopSpeaking()
        platform.setSpeakerOn(false)
        platform.shutdown()
    }

    fun start(): String? {
        synchronized(lock) {
            if (liveActive()) return "live_active"
            if (!sessionAlive()) return "no_session"
            if (!platform.available()) return "asr_unavailable"
            val cur = _state.value
            if (cur.active) {
                publish(cur.copy(uiOpen = true, error = null))
                return null
            }
            spokenPrefix = ""
            spokenKeys.clear()
            lastAssistantId = null
            lastSent = ""
            pendingUtterance = null
            speaking = false
            pendingSpeak = 0
            utteranceSeq = 0
            skipSpeakAssistantId = null
            ignoreNextReady = false
            wantListen = true
            publish(
                VoiceCallState(
                    active = true,
                    uiOpen = true,
                    phase = VoiceCallPhase.Connecting,
                    speakerOn = true,
                    startedAtElapsed = clock(),
                ),
            )
        }
        platform.attach(this)
        platform.setSpeakerOn(true)
        chatJob?.cancel()
        chatJob = scope.launch {
            chatState.collect { onChat(it) }
        }
        syncListen()
        return null
    }

    fun stop() {
        val job: Job?
        synchronized(lock) {
            job = chatJob
            chatJob = null
            wantListen = false
            speaking = false
            pendingSpeak = 0
            pendingUtterance = null
            skipSpeakAssistantId = null
            ignoreNextReady = false
            publish(VoiceCallState())
        }
        job?.cancel()
        platform.stopListening()
        platform.stopSpeaking()
        platform.setSpeakerOn(false)
        platform.shutdown()
    }

    fun setMicMuted(muted: Boolean) {
        synchronized(lock) {
            val cur = _state.value
            if (!cur.active || cur.micMuted == muted) return
            val phase = when {
                muted -> VoiceCallPhase.Muted
                speaking -> VoiceCallPhase.Speaking
                cur.phase == VoiceCallPhase.Waiting -> VoiceCallPhase.Waiting
                else -> VoiceCallPhase.Listening
            }
            publish(cur.copy(micMuted = muted, phase = phase, error = null))
        }
        syncListen()
    }

    fun setSpeakerOn(on: Boolean) {
        synchronized(lock) {
            val cur = _state.value
            if (!cur.active || cur.speakerOn == on) return
            publish(cur.copy(speakerOn = on))
            platform.setSpeakerOn(on)
        }
        syncListen()
    }

    override fun onAsrPartial(text: String) {
        val trimmed = text.trim()
        if (trimmed.isBlank()) return
        synchronized(lock) {
            val cur = _state.value
            if (!cur.active || cur.micMuted) return
            publish(cur.copy(phase = VoiceCallPhase.Hearing, userCaption = trimmed, error = null))
        }
    }

    override fun onAsrBeginning() {
        var interrupt = false
        synchronized(lock) {
            val cur = _state.value
            if (!cur.active || cur.micMuted) return
            interrupt = speaking
            if (interrupt) {
                speaking = false
                pendingSpeak = 0
                skipSpeakAssistantId = lastAssistantId
                spokenPrefix = spokenPrefix.ifBlank { cur.assistantCaption }
                ignoreNextReady = true
            }
            publish(_state.value.copy(phase = VoiceCallPhase.Hearing, error = null))
        }
        if (interrupt) platform.stopSpeaking()
        syncListen()
    }

    override fun onAsrReady() {
        synchronized(lock) {
            val cur = _state.value
            if (!cur.active || cur.micMuted || speaking) return
            if (cur.taskId == null) return
            if (ignoreNextReady) {
                ignoreNextReady = false
                return
            }
            if (cur.phase == VoiceCallPhase.Connecting || cur.phase == VoiceCallPhase.Hearing) {
                publish(cur.copy(phase = VoiceCallPhase.Listening, error = null))
            }
        }
    }

    override fun onAsrFinal(text: String) {
        val trimmed = text.trim()
        if (trimmed.isEmpty() || trimmed.all { it.isWhitespace() || it in IGNORE_PUNCT }) return
        var interruptSpeak = false
        val sendNow: String?
        synchronized(lock) {
            val cur = _state.value
            if (!cur.active || cur.micMuted) return
            if (speaking) {
                speaking = false
                pendingSpeak = 0
                skipSpeakAssistantId = lastAssistantId
                interruptSpeak = true
            }
            val now = clock()
            if (trimmed == lastSent && now - lastSentAt < 8_000L) {
                publish(cur.copy(phase = listenPhaseLocked(cur), userCaption = trimmed))
                return
            }
            publish(cur.copy(userCaption = trimmed, phase = VoiceCallPhase.Waiting, error = null))
            sendNow = if (sessionAlive()) trimmed else null
            if (sendNow == null) {
                publish(_state.value.copy(phase = VoiceCallPhase.Error, error = "no_session"))
                return
            }
        }
        if (interruptSpeak) platform.stopSpeaking()
        val utterance = sendNow ?: return
        if (!sendUtterance(utterance)) {
            synchronized(lock) {
                pendingUtterance = utterance
            }
        } else {
            synchronized(lock) {
                lastSent = utterance
                lastSentAt = clock()
                pendingUtterance = null
            }
        }
        syncListen()
    }

    override fun onAsrError(code: String, retry: Boolean) {
        var stop = false
        synchronized(lock) {
            val cur = _state.value
            if (!cur.active) return
            if (code == "mic_denied") {
                wantListen = false
                publish(cur.copy(phase = VoiceCallPhase.Error, error = code))
                stop = true
            }
        }
        if (stop || retry) syncListen()
    }

    override fun onTtsDone(utteranceId: String) {
        synchronized(lock) {
            if (!_state.value.active) return
            pendingSpeak = (pendingSpeak - 1).coerceAtLeast(0)
            if (pendingSpeak != 0) return
            speaking = false
            val cur = _state.value
            if (cur.phase != VoiceCallPhase.Speaking) return
            if (cur.error != "mic_denied" && !cur.micMuted) wantListen = true
            val next = if (cur.micMuted) VoiceCallPhase.Muted else listenPhaseLocked(cur)
            publish(cur.copy(phase = next, error = if (cur.error == "mic_denied") cur.error else null))
        }
        syncListen()
    }

    override fun onTtsError(utteranceId: String) {
        onTtsDone(utteranceId)
    }

    private fun onChat(chat: ChatState) {
        var retry: String? = null
        var speakChunk: Pair<String, String>? = null
        synchronized(lock) {
            val cur = _state.value
            if (!cur.active) return
            retry = pendingUtterance?.takeIf { !chat.submitting && !chat.busy }
            if (retry != null) pendingUtterance = null
            val assistant = chat.entries.asReversed()
                .filterIsInstance<AssistantEntry>()
                .firstOrNull {
                    SpeakableText.of(
                        it.text.ifBlank { it.workerSummary?.summary.orEmpty() },
                        it.thinking,
                    ).isNotBlank()
                }
            if (assistant == null) {
                if (cur.taskId == null) return@synchronized
                val phase = when {
                    cur.micMuted -> VoiceCallPhase.Muted
                    speaking -> VoiceCallPhase.Speaking
                    cur.phase == VoiceCallPhase.Hearing -> VoiceCallPhase.Hearing
                    chat.busy || chat.submitting -> VoiceCallPhase.Waiting
                    else -> VoiceCallPhase.Listening
                }
                if (phase == VoiceCallPhase.Listening && cur.error != "mic_denied" && !cur.micMuted) {
                    wantListen = true
                }
                if (cur.phase != phase || cur.error == "asr_unavailable") {
                    publish(cur.copy(phase = phase, error = if (cur.error == "asr_unavailable") null else cur.error))
                }
                return@synchronized
            }
            val raw = assistant.text.ifBlank { assistant.workerSummary?.summary.orEmpty() }
            val line = SpeakableText.voiceLine(raw, assistant.thinking)
            val key = SpeakableText.speakKey(line)
            if (assistant.id != lastAssistantId) {
                if (skipSpeakAssistantId != null && assistant.id != skipSpeakAssistantId) {
                    skipSpeakAssistantId = null
                }
                lastAssistantId = assistant.id
            }
            val caption = line.ifBlank { if (chat.busy) assistant.processSummary else "" }
            val skip = assistant.id == skipSpeakAssistantId
            val readyToSpeak = !skip &&
                !assistant.thinkingRunning &&
                !assistant.live &&
                line.isNotBlank() &&
                !SpeakableText.alreadyHave(spokenKeys, key)
            if (skip && key.isNotBlank()) spokenKeys.add(key)
            if (readyToSpeak) {
                spokenKeys.add(key)
                spokenPrefix = line
                speaking = true
                pendingSpeak += 1
                utteranceSeq += 1
                val id = "vc-$utteranceSeq"
                publish(
                    cur.copy(
                        phase = VoiceCallPhase.Speaking,
                        assistantCaption = line,
                        error = null,
                    ),
                )
                speakChunk = line to id
            } else {
                val phase = when {
                    cur.micMuted -> VoiceCallPhase.Muted
                    speaking -> VoiceCallPhase.Speaking
                    cur.phase == VoiceCallPhase.Hearing -> VoiceCallPhase.Hearing
                    chat.busy || assistant.live || assistant.thinkingRunning -> VoiceCallPhase.Waiting
                    else -> VoiceCallPhase.Listening
                }
                if (phase == VoiceCallPhase.Listening && cur.error != "mic_denied" && !cur.micMuted) {
                    wantListen = true
                }
                publish(
                    cur.copy(
                        phase = phase,
                        assistantCaption = caption.ifBlank { cur.assistantCaption },
                        error = if (cur.error == "asr_unavailable") null else cur.error,
                    ),
                )
            }
        }
        speakChunk?.let { (text, id) -> platform.speak(text, id) }
        val pending = retry
        if (pending != null) {
            if (sendUtterance(pending)) {
                synchronized(lock) {
                    lastSent = pending
                    lastSentAt = clock()
                }
            } else {
                synchronized(lock) { pendingUtterance = pending }
            }
        }
        syncListen()
    }

    private fun listenPhaseLocked(cur: VoiceCallState): VoiceCallPhase {
        val chat = chatState.value
        return when {
            cur.micMuted -> VoiceCallPhase.Muted
            speaking -> VoiceCallPhase.Speaking
            cur.phase == VoiceCallPhase.Hearing -> VoiceCallPhase.Hearing
            chat.busy || chat.submitting -> VoiceCallPhase.Waiting
            else -> VoiceCallPhase.Listening
        }
    }

    private fun syncListen() {
        val snapshot: Quad
        synchronized(lock) {
            val cur = _state.value
            val canHear = cur.active && wantListen && !cur.micMuted
            snapshot = Quad(
                listen = canHear && !speaking,
                bargeIn = canHear && speaking,
                language = if (chinese()) "zh-CN" else "en-US",
                active = cur.active,
            )
        }
        if (!snapshot.active) return
        if (snapshot.listen) platform.startListening(snapshot.language) else platform.stopListening()
        platform.setBargeInEnabled(snapshot.bargeIn)
    }

    private data class Quad(
        val listen: Boolean,
        val bargeIn: Boolean,
        val language: String,
        val active: Boolean,
    )

    private fun publish(next: VoiceCallState) {
        _state.value = next
    }

    companion object {
        private const val IGNORE_PUNCT = "。！？!?，,.;；、 "
    }
}

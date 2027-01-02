package com.xgrass.chat.live

import com.google.gson.JsonObject

enum class LiveTransportKind { OpenAiRealtime, Gateway }

sealed interface LiveTransportEvent {
    data object Ready : LiveTransportEvent
    data class SpeechStarted(val local: Boolean) : LiveTransportEvent
    data object SpeechEnded : LiveTransportEvent
    data class ToolCall(
        val callId: String,
        val tool: String,
        val args: JsonObject,
        val responseId: String?,
    ) : LiveTransportEvent
    data class AudioState(val playing: Boolean) : LiveTransportEvent
    data class Transcript(val text: String, val final: Boolean) : LiveTransportEvent
    data class Usage(val inputTokens: Long, val outputTokens: Long) : LiveTransportEvent
    data class Disconnected(val reason: String) : LiveTransportEvent
    data class Error(val code: String, val message: String) : LiveTransportEvent
    data class FrameAck(val frameSeq: Long) : LiveTransportEvent
}

interface LiveTransport {
    val kind: LiveTransportKind
    fun connect(config: LiveConnectConfig)
    fun sendSafeFrame(frame: SafeFrame)
    fun sendToolResult(callId: String, output: String, ok: Boolean)
    fun bargeIn()
    fun mute(muted: Boolean)
    fun close(reason: String)
}

data class LiveConnectConfig(
    val liveEpoch: Long,
    val model: String,
    val instructions: String,
    val apiBase: String,
    val credential: String,
    val destination: String,
)

interface RealtimePeer {
    fun createOffer(): String
    fun setRemoteAnswer(sdp: String)
    fun sendData(json: String)
    fun close()
    var listener: RealtimePeerListener?
}

interface RealtimePeerListener {
    fun onDataChannelOpen() {}
    fun onEvent(json: String) {}
    fun onIceComplete() {}
    fun onClosed(reason: String) {}
    fun onLocalSpeech(active: Boolean) {}
}

/** In-memory peer used by JVM tests and as a fallback when native WebRTC is absent. */
class FakeRealtimePeer : RealtimePeer {
    var offerSdp: String = "v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=-\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\n"
    var remoteAnswer: String? = null
        private set
    val sent = ArrayList<String>()
    var closed: String? = null
        private set
    override var listener: RealtimePeerListener? = null

    override fun createOffer(): String = offerSdp

    override fun setRemoteAnswer(sdp: String) {
        remoteAnswer = sdp
        listener?.onIceComplete()
        listener?.onDataChannelOpen()
    }

    override fun sendData(json: String) {
        sent += json
    }

    override fun close() {
        closed = closed ?: "closed"
        listener?.onClosed("closed")
    }

    fun inject(json: String) {
        listener?.onEvent(json)
    }

    fun injectSpeech(active: Boolean) {
        listener?.onLocalSpeech(active)
    }
}

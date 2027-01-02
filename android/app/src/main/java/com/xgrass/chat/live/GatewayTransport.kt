package com.xgrass.chat.live

import com.google.gson.JsonObject
import com.google.gson.JsonParser
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import java.util.concurrent.TimeUnit

/**
 * Phone-side gateway client. Video and microphone tracks are attached via
 * [RealtimePeer]; the data channel only carries restricted tool proposals,
 * results, cancel and frame association. The gateway decrypts media.
 */
class GatewayTransport(
    private val http: OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(0, TimeUnit.SECONDS)
        .followRedirects(false)
        .build(),
    private val peerFactory: () -> RealtimePeer = { FakeRealtimePeer() },
    private val emit: (LiveTransportEvent) -> Unit,
) : LiveTransport {
    override val kind: LiveTransportKind = LiveTransportKind.Gateway
    private var socket: WebSocket? = null
    private var peer: RealtimePeer? = null
    private var sessionId: String? = null
    @Volatile private var ready = false

    override fun connect(config: LiveConnectConfig) {
        val created = createSession(config) ?: run {
            emit(LiveTransportEvent.Error("AUTH_FAILED", "无法创建网关会话"))
            return
        }
        sessionId = created.first
        val ticket = created.second
        val ws = http.newWebSocket(
            Request.Builder()
                .url(config.apiBase.trimEnd('/') + "/v1/live/sessions/${created.first}/signal")
                .header("Authorization", "Bearer $ticket")
                .build(),
            object : WebSocketListener() {
                override fun onMessage(webSocket: WebSocket, text: String) {
                    handleSignal(text)
                }
                override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                    emit(LiveTransportEvent.Disconnected(reason.ifBlank { "closed" }))
                }
                override fun onFailure(webSocket: WebSocket, t: Throwable, response: okhttp3.Response?) {
                    emit(LiveTransportEvent.Error("GATEWAY_WS", t.javaClass.simpleName))
                }
            },
        )
        socket = ws
        val rtc = peerFactory()
        rtc.listener = object : RealtimePeerListener {
            override fun onDataChannelOpen() {
                ready = true
                emit(LiveTransportEvent.Ready)
            }
            override fun onEvent(json: String) = handleData(json)
            override fun onLocalSpeech(active: Boolean) {
                if (active) emit(LiveTransportEvent.SpeechStarted(local = true))
            }
            override fun onClosed(reason: String) {
                emit(LiveTransportEvent.Disconnected(reason))
            }
        }
        peer = rtc
        val offer = rtc.createOffer()
        ws.send(JsonObject().apply {
            addProperty("type", "offer")
            addProperty("sdp", offer)
        }.toString())
    }

    override fun sendSafeFrame(frame: SafeFrame) {
        if (!ready) return
        peer?.sendData(JsonObject().apply {
            addProperty("type", "frame")
            addProperty("frameSeq", frame.frameSeq)
            addProperty("windowVersion", frame.windowVersion)
            addProperty("packageName", frame.packageName)
            addProperty("windowId", frame.windowId)
        }.toString())
        // Video samples are attached on the RTC video track by the peer.
    }

    override fun sendToolResult(callId: String, output: String, ok: Boolean) {
        peer?.sendData(JsonObject().apply {
            addProperty("type", "tool_result")
            addProperty("callId", callId)
            addProperty("ok", ok)
            addProperty("output", output.take(8_000))
        }.toString())
    }

    override fun bargeIn() {
        peer?.sendData("""{"type":"cancel","reason":"barge_in"}""")
        emit(LiveTransportEvent.AudioState(false))
    }

    override fun mute(muted: Boolean) {
        peer?.sendData(JsonObject().apply {
            addProperty("type", "mute")
            addProperty("muted", muted)
        }.toString())
    }

    override fun close(reason: String) {
        ready = false
        peer?.close()
        socket?.close(1000, reason.take(120))
        sessionId = null
        emit(LiveTransportEvent.Disconnected(reason))
    }

    private fun createSession(config: LiveConnectConfig): Pair<String, String>? {
        val body = JsonObject().apply {
            addProperty("model", config.model)
            addProperty("liveEpoch", config.liveEpoch)
        }.toString()
        val request = Request.Builder()
            .url(config.apiBase.trimEnd('/') + "/v1/live/sessions")
            .header("Authorization", "Bearer ${config.credential}")
            .post(body.toRequestBody("application/json".toMediaType()))
            .build()
        http.newCall(request).execute().use { response ->
            if (!response.isSuccessful) return null
            val json = response.body?.string()?.let { JsonParser.parseString(it).asJsonObject } ?: return null
            val id = json.get("id")?.asString ?: return null
            val ticket = json.get("ticket")?.asString ?: return null
            return id to ticket
        }
    }

    private fun handleSignal(raw: String) {
        val obj = runCatching { JsonParser.parseString(raw).asJsonObject }.getOrNull() ?: return
        when (obj.get("type")?.asString) {
            "answer" -> peer?.setRemoteAnswer(obj.get("sdp")?.asString.orEmpty())
            "closed" -> emit(LiveTransportEvent.Disconnected(obj.get("reason")?.asString ?: "closed"))
        }
    }

    private fun handleData(raw: String) {
        val obj = runCatching { JsonParser.parseString(raw).asJsonObject }.getOrNull() ?: return
        when (obj.get("type")?.asString) {
            "tool_call" -> {
                val args = obj.get("args")?.asJsonObject ?: JsonObject()
                emit(
                    LiveTransportEvent.ToolCall(
                        callId = obj.get("callId")?.asString ?: return,
                        tool = obj.get("tool")?.asString ?: return,
                        args = args,
                        responseId = obj.get("responseId")?.asString,
                    ),
                )
            }
            "speech_started" -> emit(LiveTransportEvent.SpeechStarted(local = false))
            "speech_ended" -> emit(LiveTransportEvent.SpeechEnded)
            "transcript" -> emit(LiveTransportEvent.Transcript(obj.get("text")?.asString.orEmpty(), obj.get("final")?.asBoolean == true))
            "frame_ack" -> emit(LiveTransportEvent.FrameAck(obj.get("frameSeq")?.asLong ?: 0L))
        }
    }
}

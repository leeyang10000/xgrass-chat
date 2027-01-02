package com.xgrass.chat.live

import com.google.gson.JsonArray
import com.google.gson.JsonObject
import com.google.gson.JsonParser
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import java.util.ArrayDeque
import java.util.concurrent.TimeUnit

/**
 * OpenAI Realtime WebRTC client. Audio is bidirectional; screen frames travel
 * as `input_image` on the `oai-events` data channel. Native WebRTC is plugged
 * in through [RealtimePeer]; tests inject [FakeRealtimePeer].
 */
class OpenAiRealtimeTransport(
    private val http: OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(20, TimeUnit.SECONDS)
        .followRedirects(false)
        .build(),
    private val peerFactory: () -> RealtimePeer = { FakeRealtimePeer() },
    private val clock: () -> Long = { System.currentTimeMillis() },
    private val emit: (LiveTransportEvent) -> Unit,
) : LiveTransport {
    override val kind: LiveTransportKind = LiveTransportKind.OpenAiRealtime
    private val lock = Any()
    private var peer: RealtimePeer? = null
    private var liveEpoch: Long = 0L
    private var ready = false
    private var muted = false
    private var currentResponseId: String? = null
    private var pendingResponse: Boolean = false
    private val pendingImages = ArrayDeque<Long>()
    private var lastFrameSeq: Long = 0L
    private var serverAutoBarge = false
    private var closed = false

    override fun connect(config: LiveConnectConfig) {
        synchronized(lock) {
            closed = false
            liveEpoch = config.liveEpoch
            ready = false
        }
        val created = peerFactory()
        created.listener = object : RealtimePeerListener {
            override fun onDataChannelOpen() {
                sendSessionUpdate(config)
            }
            override fun onEvent(json: String) = handleEvent(json)
            override fun onClosed(reason: String) {
                emit(LiveTransportEvent.Disconnected(reason))
            }
            override fun onLocalSpeech(active: Boolean) {
                if (active) emit(LiveTransportEvent.SpeechStarted(local = true))
            }
        }
        val offer = created.createOffer()
        val secret = fetchClientSecret(config) ?: run {
            emit(LiveTransportEvent.Error("AUTH_FAILED", "无法换取短期实时凭据"))
            return
        }
        val answer = exchangeSdp(config, secret, offer) ?: run {
            emit(LiveTransportEvent.Error("SDP_FAILED", "无法完成实时通话协商"))
            return
        }
        synchronized(lock) { peer = created }
        created.setRemoteAnswer(answer)
    }

    override fun sendSafeFrame(frame: SafeFrame) {
        val body = synchronized(lock) {
            if (!ready || muted || closed) return
            pendingImages.addLast(frame.frameSeq)
            while (pendingImages.size > 3) pendingImages.removeFirst()
            lastFrameSeq = frame.frameSeq
            imageEvent(frame)
        }
        peer?.sendData(body)
    }

    override fun sendToolResult(callId: String, output: String, ok: Boolean) {
        val event = JsonObject().apply {
            addProperty("type", "conversation.item.create")
            add("item", JsonObject().apply {
                addProperty("type", "function_call_output")
                addProperty("call_id", callId)
                addProperty("output", output.take(8_000))
            })
        }.toString()
        peer?.sendData(event)
        requestResponse(textOnly = false)
    }

    override fun bargeIn() {
        val already = synchronized(lock) {
            val auto = serverAutoBarge
            serverAutoBarge = false
            currentResponseId = null
            pendingResponse = false
            auto
        }
        if (!already) {
            peer?.sendData("""{"type":"response.cancel"}""")
            peer?.sendData("""{"type":"output_audio_buffer.clear"}""")
        }
        emit(LiveTransportEvent.AudioState(false))
    }

    override fun mute(muted: Boolean) {
        synchronized(lock) { this.muted = muted }
    }

    override fun close(reason: String) {
        synchronized(lock) {
            closed = true
            ready = false
        }
        peer?.close()
        peer = null
        emit(LiveTransportEvent.Disconnected(reason))
    }

    private fun sendSessionUpdate(config: LiveConnectConfig) {
        val event = JsonObject().apply {
            addProperty("type", "session.update")
            add("session", JsonObject().apply {
                addProperty("type", "realtime")
                addProperty("model", config.model)
                addProperty("instructions", config.instructions)
                add("audio", JsonObject().apply {
                    add("input", JsonObject().apply {
                        add("turn_detection", JsonObject().apply {
                            addProperty("type", "server_vad")
                            addProperty("create_response", false)
                            addProperty("interrupt_response", true)
                        })
                    })
                })
                add("tools", liveToolSchema())
            })
        }.toString()
        peer?.sendData(event)
    }

    private fun requestResponse(textOnly: Boolean) {
        synchronized(lock) {
            if (pendingResponse) return
            pendingResponse = true
        }
        val event = JsonObject().apply {
            addProperty("type", "response.create")
            add("response", JsonObject().apply {
                add("output_modalities", JsonArray().apply {
                    if (textOnly) add("text") else { add("audio"); add("text") }
                })
            })
        }.toString()
        peer?.sendData(event)
    }

    private fun handleEvent(raw: String) {
        val obj = runCatching { JsonParser.parseString(raw).asJsonObject }.getOrNull() ?: return
        when (obj.str("type")) {
            "session.updated", "session.created" -> {
                synchronized(lock) { ready = true }
                emit(LiveTransportEvent.Ready)
            }
            "input_audio_buffer.speech_started" -> {
                synchronized(lock) { serverAutoBarge = true }
                emit(LiveTransportEvent.SpeechStarted(local = false))
            }
            "input_audio_buffer.speech_stopped" -> {
                emit(LiveTransportEvent.SpeechEnded)
                if (synchronized(lock) { lastFrameSeq == 0L || pendingImages.isEmpty() }) {
                    // Caller should observe first; transport still allows a response.
                }
                requestResponse(textOnly = false)
            }
            "response.created" -> {
                synchronized(lock) { currentResponseId = obj.str("response_id") ?: obj.get("response")?.asJsonObject?.str("id") }
            }
            "response.done" -> {
                synchronized(lock) {
                    pendingResponse = false
                    currentResponseId = null
                }
            }
            "response.function_call_arguments.done" -> {
                val callId = obj.str("call_id") ?: return
                val name = obj.str("name") ?: return
                val argsRaw = obj.str("arguments") ?: "{}"
                val args = runCatching { JsonParser.parseString(argsRaw).asJsonObject }.getOrDefault(JsonObject())
                val responseId = obj.str("response_id")
                val current = synchronized(lock) { currentResponseId }
                if (responseId != null && current != null && responseId != current) return
                emit(LiveTransportEvent.ToolCall(callId, name, args, responseId))
            }
            "response.output_audio.delta", "response.audio.delta" -> emit(LiveTransportEvent.AudioState(true))
            "response.output_audio.done", "response.audio.done" -> emit(LiveTransportEvent.AudioState(false))
            "conversation.item.input_audio_transcription.completed" -> {
                val text = obj.str("transcript").orEmpty()
                if (text.isNotBlank()) emit(LiveTransportEvent.Transcript(text, true))
            }
            "error" -> {
                val err = obj.get("error")?.asJsonObject
                emit(LiveTransportEvent.Error(err?.str("code") ?: "TRANSPORT_ERROR", err?.str("message") ?: "realtime error"))
            }
        }
    }

    private fun fetchClientSecret(config: LiveConnectConfig): String? {
        if (config.credential.startsWith("ek_") || config.credential.startsWith("rtc_")) {
            return config.credential
        }
        val body = JsonObject().apply {
            add("session", JsonObject().apply {
                addProperty("type", "realtime")
                addProperty("model", config.model)
            })
        }.toString()
        val request = Request.Builder()
            .url(config.apiBase.trimEnd('/') + LiveProof.CLIENT_SECRETS_PATH)
            .header("Authorization", "Bearer ${config.credential}")
            .header("Content-Type", "application/json")
            .post(body.toRequestBody("application/json".toMediaType()))
            .build()
        http.newCall(request).execute().use { response ->
            if (!response.isSuccessful) return null
            val json = response.body?.string()?.let { JsonParser.parseString(it).asJsonObject } ?: return null
            return json.str("value") ?: json.get("client_secret")?.asJsonObject?.str("value")
        }
    }

    private fun exchangeSdp(config: LiveConnectConfig, secret: String, offer: String): String? {
        val request = Request.Builder()
            .url(config.apiBase.trimEnd('/') + LiveProof.CALLS_PATH)
            .header("Authorization", "Bearer $secret")
            .header("Content-Type", "application/sdp")
            .post(offer.toRequestBody("application/sdp".toMediaType()))
            .build()
        http.newCall(request).execute().use { response ->
            if (!response.isSuccessful) return null
            return response.body?.string()
        }
    }

    private fun imageEvent(frame: SafeFrame): String {
        val encoded = java.util.Base64.getEncoder().encodeToString(frame.bytes)
        return JsonObject().apply {
            addProperty("type", "conversation.item.create")
            add("item", JsonObject().apply {
                addProperty("type", "message")
                addProperty("role", "user")
                add("content", JsonArray().apply {
                    add(JsonObject().apply {
                        addProperty("type", "input_image")
                        addProperty("image_url", "data:image/jpeg;base64,$encoded")
                    })
                })
            })
        }.toString()
    }

    private fun liveToolSchema(): JsonArray = JsonArray().apply {
        fun fn(name: String, extra: JsonObject.() -> Unit = {}) {
            add(JsonObject().apply {
                addProperty("type", "function")
                addProperty("name", name)
                add("parameters", JsonObject().apply {
                    addProperty("type", "object")
                    add("properties", JsonObject().apply { extra() })
                    addProperty("additionalProperties", false)
                })
            })
        }
        fn("observe")
        fn("click") { add("element_token", JsonObject().apply { addProperty("type", "string") }) }
        fn("type_text") {
            add("element_token", JsonObject().apply { addProperty("type", "string") })
            add("text", JsonObject().apply { addProperty("type", "string") })
        }
        fn("scroll") {
            add("element_token", JsonObject().apply { addProperty("type", "string") })
            add("direction", JsonObject().apply { addProperty("type", "string") })
        }
        fn("ask_user") { add("question", JsonObject().apply { addProperty("type", "string") }) }
        fn("finish_review") { add("summary", JsonObject().apply { addProperty("type", "string") }) }
    }
}

private fun JsonObject.str(key: String): String? =
    get(key)?.takeIf { it.isJsonPrimitive }?.asString

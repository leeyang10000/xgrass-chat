package com.xgrass.chat.live

import com.google.gson.JsonObject
import com.google.gson.JsonParser

/**
 * Machine-checkable P0 criteria. Device probes fill [LiveProofRecord]; JVM
 * tests assert the same pass/fail rules against fixtures so a missing phone
 * cannot silently lower the bar.
 */
object LiveProof {
    const val WEBRTC_CANDIDATE = "io.github.webrtc-sdk:android"
    const val REALTIME_MODEL = "gpt-realtime"
    const val DATA_CHANNEL = "oai-events"
    const val CLIENT_SECRETS_PATH = "/v1/realtime/client_secrets"
    const val CALLS_PATH = "/v1/realtime/calls"

    fun secondImageSeen(events: List<String>, secretLabel: String): Boolean {
        val images = events.mapNotNull { raw ->
            val obj = runCatching { JsonParser.parseString(raw).asJsonObject }.getOrNull() ?: return@mapNotNull null
            if (obj.str("type") != "conversation.item.create") return@mapNotNull null
            val content = obj.get("item")?.asJsonObject?.get("content")?.asJsonArray ?: return@mapNotNull null
            content.firstOrNull { it.isJsonObject && it.asJsonObject.str("type") == "input_image" }
                ?.asJsonObject?.str("image_url")
        }
        if (images.size < 2) return false
        val replies = events.mapNotNull { raw ->
            val obj = runCatching { JsonParser.parseString(raw).asJsonObject }.getOrNull()
            obj?.str("transcript") ?: obj?.str("text")
        }
        return replies.any { it.contains(secretLabel) }
    }

    fun toolRoundTrip(events: List<String>, callId: String, expectedOutput: String): Boolean {
        val call = events.any { raw ->
            val obj = runCatching { JsonParser.parseString(raw).asJsonObject }.getOrNull() ?: return@any false
            obj.str("type") == "response.function_call_arguments.done" && obj.str("call_id") == callId
        }
        val output = events.any { raw ->
            val obj = runCatching { JsonParser.parseString(raw).asJsonObject }.getOrNull() ?: return@any false
            obj.str("type") == "conversation.item.create" &&
                obj.get("item")?.asJsonObject?.str("call_id") == callId &&
                (obj.get("item")?.asJsonObject?.str("output")?.contains(expectedOutput) == true)
        }
        return call && output
    }

    fun chineseRoundTrip(written: String, observed: String): Boolean =
        written == observed && written.any { it.code >= 0x4E00 }

    fun frameIdentityMatches(
        grantedPackage: String,
        capturedPackage: String?,
        fullScreen: Boolean,
        overlay: Boolean,
        protectedWindow: Boolean,
    ): Boolean {
        if (fullScreen || overlay || protectedWindow) return false
        return capturedPackage == grantedPackage
    }
}

data class LiveProofRecord(
    val probe: String,
    val ok: Boolean,
    val detail: String,
    val blockedBy: String? = null,
)

private fun JsonObject.str(key: String): String? =
    get(key)?.takeIf { it.isJsonPrimitive }?.asString

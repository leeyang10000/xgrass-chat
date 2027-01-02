package com.xgrass.chat.live

import com.xgrass.chat.data.SecureStore

/**
 * Phone-local Live credentials. They are never the node business key, manage
 * token, Server session or relay ticket. Values stay in Keystore-backed prefs
 * and are never logged.
 */
class LiveCredentials(private val store: SecureStore) {
    fun openaiKey(): String = store.getPref(KEY_OPENAI, "")
    fun setOpenaiKey(value: String) {
        store.setPref(KEY_OPENAI, value.trim())
    }

    fun openaiBase(): String = store.getPref(KEY_OPENAI_BASE, DEFAULT_OPENAI_BASE).ifBlank { DEFAULT_OPENAI_BASE }
    fun setOpenaiBase(value: String) {
        store.setPref(KEY_OPENAI_BASE, value.trim().trimEnd('/'))
    }

    fun openaiModel(): String = store.getPref(KEY_OPENAI_MODEL, LiveProof.REALTIME_MODEL).ifBlank { LiveProof.REALTIME_MODEL }
    fun setOpenaiModel(value: String) {
        store.setPref(KEY_OPENAI_MODEL, value.trim())
    }

    fun gatewayUrl(): String = store.getPref(KEY_GATEWAY, "")
    fun setGatewayUrl(value: String) {
        store.setPref(KEY_GATEWAY, value.trim().trimEnd('/'))
    }

    fun gatewayToken(): String = store.getPref(KEY_GATEWAY_TOKEN, "")
    fun setGatewayToken(value: String) {
        store.setPref(KEY_GATEWAY_TOKEN, value.trim())
    }

    fun gatewayModel(): String = store.getPref(KEY_GATEWAY_MODEL, "vision-default")
    fun setGatewayModel(value: String) {
        store.setPref(KEY_GATEWAY_MODEL, value.trim())
    }

    fun configured(destination: String): Boolean = when (destination) {
        LiveGrant.DESTINATION_OPENAI_DIRECT -> openaiKey().isNotBlank()
        LiveGrant.DESTINATION_GATEWAY -> gatewayUrl().isNotBlank() && gatewayToken().isNotBlank()
        else -> false
    }

    fun connectConfig(grant: LiveGrant): LiveConnectConfig? {
        if (!configured(grant.destination)) return null
        return when (grant.destination) {
            LiveGrant.DESTINATION_OPENAI_DIRECT -> LiveConnectConfig(
                liveEpoch = grant.liveEpoch,
                model = openaiModel(),
                instructions = "",
                apiBase = openaiBase(),
                credential = openaiKey(),
                destination = grant.destination,
            )
            LiveGrant.DESTINATION_GATEWAY -> LiveConnectConfig(
                liveEpoch = grant.liveEpoch,
                model = gatewayModel(),
                instructions = "",
                apiBase = gatewayUrl(),
                credential = gatewayToken(),
                destination = grant.destination,
            )
            else -> null
        }
    }

    companion object {
        const val DEFAULT_OPENAI_BASE = "https://api.openai.com"
        private const val KEY_OPENAI = "live_openai_key"
        private const val KEY_OPENAI_BASE = "live_openai_base"
        private const val KEY_OPENAI_MODEL = "live_openai_model"
        private const val KEY_GATEWAY = "live_gateway_url"
        private const val KEY_GATEWAY_TOKEN = "live_gateway_token"
        private const val KEY_GATEWAY_MODEL = "live_gateway_model"
    }
}

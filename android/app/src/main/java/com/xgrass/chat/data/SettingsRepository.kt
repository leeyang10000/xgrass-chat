package com.xgrass.chat.data

import com.google.gson.JsonArray
import com.google.gson.JsonObject
import com.xgrass.chat.domain.DEFAULT_COLLAPSE_TIMING
import com.xgrass.chat.domain.DEFAULT_FOLDED_REPLIES
import com.xgrass.chat.domain.DEFAULT_TRANSCRIPT_VIEW
import com.xgrass.chat.domain.PresentationPolicy
import com.xgrass.chat.domain.normalizeCollapseTiming
import com.xgrass.chat.domain.normalizeFoldedReplies
import com.xgrass.chat.domain.normalizeTranscriptView
import com.xgrass.chat.domain.presentationPolicyFor
import com.xgrass.chat.domain.VoicePrefs
import java.util.Base64
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** Node settings / providers / skills / MCP / capabilities API facade. */
class SettingsRepository(
    private val nodeManager: NodeSessionManager,
    private val store: SecureStore? = null,
) {

    private val _codeBlockCollapsed = MutableStateFlow(true)
    /** Latest node `codeBlockCollapsed` seen from /api/settings or /api/appearance. */
    val codeBlockCollapsed: StateFlow<Boolean> = _codeBlockCollapsed

    private val _presentationPolicy = MutableStateFlow(presentationPolicyFor())
    val presentationPolicy: StateFlow<PresentationPolicy> = _presentationPolicy

    private val _voicePrefs = MutableStateFlow(VoicePrefsStore.load(store))
    val voicePrefs: StateFlow<VoicePrefs> = _voicePrefs

    private var transcriptView = DEFAULT_TRANSCRIPT_VIEW
    private var collapseTiming = DEFAULT_COLLAPSE_TIMING
    private var foldedReplies = DEFAULT_FOLDED_REPLIES

    private fun publishPolicy() {
        _presentationPolicy.value = presentationPolicyFor(transcriptView, collapseTiming, foldedReplies)
    }

    private fun adoptSettings(settings: JsonObject) {
        _codeBlockCollapsed.value = settings.bool("codeBlockCollapsed", true)
        transcriptView = normalizeTranscriptView(settings.str("transcriptView").ifBlank { DEFAULT_TRANSCRIPT_VIEW })
        collapseTiming = normalizeCollapseTiming(settings.str("collapseTiming").ifBlank { DEFAULT_COLLAPSE_TIMING })
        foldedReplies = normalizeFoldedReplies(settings.str("foldedReplies").ifBlank { DEFAULT_FOLDED_REPLIES })
        publishPolicy()
    }

    /** Drop node-scoped cached settings when the active session changes. */
    fun onSessionReset() {
        _codeBlockCollapsed.value = true
        transcriptView = DEFAULT_TRANSCRIPT_VIEW
        collapseTiming = DEFAULT_COLLAPSE_TIMING
        foldedReplies = DEFAULT_FOLDED_REPLIES
        publishPolicy()
    }

    fun setVoicePrefs(prefs: VoicePrefs) {
        _voicePrefs.value = prefs
        VoicePrefsStore.save(store, prefs)
    }

    private suspend fun <T> call(block: suspend (NodeSession, HarnessApi) -> T): T {
        val session = nodeManager.current() ?: throw HarnessError("尚未连接节点", code = "not_connected")
        val gen = session.generation
        try {
            val result = block(session, session.api)
            if (!nodeManager.isCurrent(gen)) {
                throw HarnessError("连接已切换，旧响应已丢弃", code = "stale_connection", stale = true, aborted = true)
            }
            return result
        } catch (e: HarnessError) {
            if (e.isNodeAuthRejected && nodeManager.isCurrent(gen)) {
                nodeManager.reportAuthFailure(
                    gen, 401,
                    source = e.source, phase = e.phase,
                    upstreamStatus = e.upstreamStatus, upstreamCode = e.upstreamCode,
                    code = e.code, message = e.message,
                )
            }
            throw e
        }
    }

    suspend fun getSettings(): JsonObject = call { _, api -> api.getJson("/api/settings") ?: JsonObject() }.also(::adoptSettings)

    suspend fun getMeta(): JsonObject = call { _, api -> api.getJson("/api/meta") ?: throw HarnessError("meta 响应为空") }

    suspend fun getProviders(): ProvidersPayload = call { _, api ->
        ProvidersPayload.fromJson(api.getJson("/api/providers") ?: JsonObject())
    }

    suspend fun saveProvider(provider: JsonObject): ProvidersPayload = call { _, api ->
        ProvidersPayload.fromJson(api.postJson("/api/providers", provider) ?: JsonObject())
    }

    suspend fun deleteProvider(id: String): ProvidersPayload = call { _, api ->
        ProvidersPayload.fromJson(api.requestJson("DELETE", "/api/providers/${encode(id)}") ?: JsonObject())
    }

    suspend fun selectModel(provider: String, model: String): ProvidersPayload = call { _, api ->
        ProvidersPayload.fromJson(api.postJson("/api/providers/select", Json.obj("provider" to provider, "model" to model)) ?: JsonObject())
    }

    suspend fun setWorkerModels(models: JsonArray): ProvidersPayload = call { _, api ->
        ProvidersPayload.fromJson(api.postJson("/api/providers/worker-models", Json.obj("models" to models)) ?: JsonObject())
    }

    suspend fun listRemoteModels(baseUrl: String, apiKey: String?, providerId: String?): List<ProviderModel> = call { _, api ->
        val body = Json.obj("baseUrl" to baseUrl)
        if (!apiKey.isNullOrBlank()) body.addProperty("apiKey", apiKey)
        if (!providerId.isNullOrBlank()) body.addProperty("providerId", providerId)
        val payload = api.postJson("/api/models/list", body) ?: JsonObject()
        payload.arr("models").objects().map { ProviderModel.fromJson(it) }
    }

    suspend fun envStatus(names: List<String>): Map<String, Boolean> = call { _, api ->
        if (names.isEmpty()) return@call emptyMap()
        val payload = api.postJson("/api/env-status", Json.obj("names" to names)) ?: JsonObject()
        payload.entrySet().associate { (k, v) -> k to (v.isJsonPrimitive && runCatching { v.asBoolean }.getOrDefault(false)) }
    }

    suspend fun applyAppearance(body: JsonObject): JsonObject = call { _, api ->
        api.postJson("/api/appearance", body) ?: throw HarnessError("外观响应为空")
    }.also { response ->
        _codeBlockCollapsed.value = response.bool("codeBlockCollapsed", _codeBlockCollapsed.value)
        if (response.has("transcriptView")) transcriptView = normalizeTranscriptView(response.str("transcriptView"))
        if (response.has("collapseTiming")) collapseTiming = normalizeCollapseTiming(response.str("collapseTiming"))
        if (response.has("foldedReplies")) foldedReplies = normalizeFoldedReplies(response.str("foldedReplies"))
        publishPolicy()
    }

    suspend fun applySettings(body: JsonObject): JsonObject = call { _, api ->
        api.postJson("/api/settings", body) ?: JsonObject()
    }

    suspend fun clearBrowserProfile(): JsonObject = call { _, api ->
        api.postJson("/api/browser-profile/clear", JsonObject()) ?: JsonObject()
    }

    suspend fun checkCua(): JsonObject? = call { _, api -> api.postJson("/api/cua/check", JsonObject()) }

    suspend fun revokeCua(): JsonObject? = call { _, api -> api.postJson("/api/cua/revoke", JsonObject()) }

    suspend fun saveMcp(server: JsonObject): NodeMeta = call { _, api ->
        val payload = api.postJson("/api/mcp", server) ?: throw HarnessError("MCP 响应为空")
        HarnessApi.validateMeta(payload)
    }

    suspend fun toggleMcp(name: String, enabled: Boolean): NodeMeta = call { _, api ->
        val payload = api.postJson("/api/mcp/toggle", Json.obj("name" to name, "enabled" to enabled)) ?: throw HarnessError("MCP 响应为空")
        HarnessApi.validateMeta(payload)
    }

    suspend fun deleteMcp(name: String): NodeMeta = call { _, api ->
        val payload = api.requestJson("DELETE", "/api/mcp/${encode(name)}") ?: throw HarnessError("MCP 响应为空")
        HarnessApi.validateMeta(payload)
    }

    suspend fun createSkill(name: String): NodeMeta = call { _, api ->
        val payload = api.postJson("/api/skills", Json.obj("name" to name)) ?: throw HarnessError("技能响应为空")
        HarnessApi.validateMeta(payload)
    }

    suspend fun toggleSkill(name: String, disabled: Boolean): NodeMeta = call { _, api ->
        val payload = api.postJson("/api/skills/toggle", Json.obj("name" to name, "disabled" to disabled)) ?: throw HarnessError("技能响应为空")
        HarnessApi.validateMeta(payload)
    }

    fun maxSkillZipBytes(): Long = MAX_SKILL_ZIP_BYTES

    fun validateSkillZipSize(bytes: Int): String? =
        if (bytes > MAX_SKILL_ZIP_BYTES) "压缩包超过 48 MB 上限（中继 64 MB base64 限制）" else null

    suspend fun importSkillZip(bytes: ByteArray, fileName: String): SkillImportOutcome {
        validateSkillZipSize(bytes.size)?.let { throw HarnessError(it, code = "zip_too_large") }
        val encoded = Base64.getEncoder().encodeToString(bytes)
        return importSkills(Json.obj("data" to encoded, "fileName" to fileName))
    }

    suspend fun importSkillMarkdown(markdown: String, fileName: String): SkillImportOutcome =
        importSkills(Json.obj("markdown" to markdown, "fileName" to fileName))

    suspend fun importSkillSource(source: String): SkillImportOutcome =
        importSkills(Json.obj("source" to source))

    private suspend fun importSkills(body: JsonObject): SkillImportOutcome {
        val payload = call { _, api ->
            api.postJson("/api/skills/import", body) ?: throw HarnessError("技能导入响应为空")
        }
        val metaPayload = payload.obj("meta") ?: payload
        return SkillImportOutcome(
            imported = payload.arr("imported").strings(),
            skipped = payload.arr("skipped").strings(),
            meta = HarnessApi.validateMeta(metaPayload),
        )
    }

    private fun encode(value: String): String = java.net.URLEncoder.encode(value, "UTF-8").replace("+", "%20")

    companion object {
        /** Base64 expands by 33%; relay/host body limit is 64 MB. */
        const val MAX_SKILL_ZIP_BYTES = 48L * 1024 * 1024
    }
}

data class SkillImportOutcome(
    val imported: List<String>,
    val skipped: List<String>,
    val meta: NodeMeta,
)

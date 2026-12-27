package com.xgrass.chat.data

import com.google.gson.JsonObject
import kotlinx.coroutines.suspendCancellableCoroutine
import okhttp3.Call
import okhttp3.Callback
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException

/** Shared Server control-plane client for /v1 endpoints. Uses Bearer session only, never browser cookies. */
class ServerApi(
    private val baseUrl: String,
    private var bearer: String? = null,
    private val allowHttp: Boolean = false,
) {
    private val base = normalizeBaseUrl(baseUrl, allowHttp)
    private fun buildClient(retryConnection: Boolean) = OkHttpClient.Builder()
        .followRedirects(false)
        .followSslRedirects(false)
        .retryOnConnectionFailure(retryConnection)
        .connectTimeout(5, TimeUnit.SECONDS)
        .readTimeout(20, TimeUnit.SECONDS)
        .writeTimeout(20, TimeUnit.SECONDS)
        .build()
    /** Read client may retry stale pooled connections; write client is single-shot. */
    private val client by lazy { buildClient(true) }
    private val writeClient by lazy { buildClient(false) }
    private val healthClient by lazy {
        OkHttpClient.Builder()
            .followRedirects(false)
            .followSslRedirects(false)
            .retryOnConnectionFailure(false)
            .connectTimeout(5, TimeUnit.SECONDS)
            .readTimeout(5, TimeUnit.SECONDS)
            .writeTimeout(5, TimeUnit.SECONDS)
            .callTimeout(5, TimeUnit.SECONDS)
            .build()
    }

    fun withBaseUrl(url: String): ServerApi = ServerApi(url, bearer, allowHttp)

    fun setBearer(token: String?) {
        bearer = token
    }

    suspend fun register(email: String, password: String, inviteCode: String): ServerAuth {
        val payload = request(
            "POST", "/v1/auth/register",
            Json.obj(
                "email" to email.trim(),
                "password" to password,
                "invite_code" to inviteCode.trim(),
                "client" to "desktop",
            ),
            auth = false,
        ) ?: throw ServerError("注册响应为空", code = "invalid_response")
        return parseAuth(payload)
    }

    suspend fun login(email: String, password: String): ServerAuth {
        val payload = request(
            "POST", "/v1/auth/login",
            Json.obj("email" to email.trim(), "password" to password, "client" to "desktop"),
            auth = false,
        ) ?: throw ServerError("登录响应为空", code = "invalid_response")
        return parseAuth(payload)
    }

    /**
     * Unauthenticated liveness probe (`GET /health`). Never sends Bearer or
     * cookies, never follows redirects, and times out after 5 seconds.
     */
    suspend fun health(): HealthResult {
        val url = (base + "/health").toHttpUrlOrNull()
            ?: return HealthResult(ok = false, error = "Server 地址无效")
        val request = Request.Builder()
            .url(url)
            .header("Accept", "application/json")
            .header("X-Xgrass-Client", "android")
            .get()
            .build()
        val started = System.nanoTime()
        fun elapsed(): Long = ((System.nanoTime() - started) / 1_000_000L).coerceAtLeast(0L)
        val response = try {
            awaitCall(healthClient.newCall(request))
        } catch (e: IOException) {
            val message = if (e is java.io.InterruptedIOException) {
                "连接 Server 超时"
            } else {
                "无法连接 Server：${e.message ?: e.javaClass.simpleName}"
            }
            return HealthResult(ok = false, latencyMs = elapsed(), error = message)
        }
        response.use { resp ->
            val text = runCatching { resp.body?.string().orEmpty() }.getOrDefault("")
            if (resp.code != 200) {
                return HealthResult(
                    ok = false,
                    latencyMs = elapsed(),
                    error = "Server 健康检查返回 HTTP ${resp.code}",
                )
            }
            val payload = runCatching { Json.parseObject(text) }.getOrNull()
            val okFlag = payload?.get("ok")?.let { element ->
                runCatching { element.asBoolean }.getOrNull()
            } == true
            if (!okFlag) {
                return HealthResult(
                    ok = false,
                    latencyMs = elapsed(),
                    error = "Server 健康检查响应无效",
                )
            }
            return HealthResult(ok = true, latencyMs = elapsed())
        }
    }

    suspend fun me(): ServerMe {
        val payload = request("GET", "/v1/auth/me")
            ?: throw ServerError("会话响应为空", code = "invalid_response")
        val user = payload.obj("user") ?: throw ServerError("会话响应缺少用户", code = "invalid_response")
        val session = payload.obj("session") ?: JsonObject()
        return ServerMe(
            user = parseUser(user),
            sessionId = session.str("id"),
            kind = session.str("kind"),
        )
    }

    suspend fun logout() {
        try {
            request("POST", "/v1/auth/logout", JsonObject())
        } finally {
            bearer = null
        }
    }

    suspend fun listKeys(): List<ClaimedKey> {
        val payload = request("GET", "/v1/keys") ?: return emptyList()
        return payload.arr("keys").objects().map { parseClaimedKey(it) }
    }

    suspend fun claimKey(apiKey: String): ClaimedKey {
        val payload = request("POST", "/v1/keys/claim", Json.obj("api_key" to apiKey.trim()))
            ?: throw ServerError("认领响应为空", code = "invalid_response")
        val key = payload.obj("key") ?: throw ServerError("认领响应缺少 key", code = "invalid_response")
        return parseClaimedKey(key)
    }

    suspend fun registerDevice(
        deviceId: String,
        pushProvider: String,
        pushToken: String? = null,
    ): JsonObject? {
        val body = Json.obj(
            "platform" to "android",
            "device_id" to deviceId,
            "push_provider" to pushProvider,
        )
        if (pushProvider == "fcm" && !pushToken.isNullOrBlank()) body.addProperty("push_token", pushToken)
        val payload = request("POST", "/v1/devices", body)
        return payload?.obj("device") ?: payload
    }

    suspend fun listDevices(): List<DeviceInfo> {
        val payload = request("GET", "/v1/devices") ?: return emptyList()
        return payload.arr("devices").objects().map { d ->
            DeviceInfo(
                id = d.str("id", d.str("device_id")),
                platform = d.str("platform", "android"),
                deviceId = d.str("device_id"),
                pushProvider = d.str("push_provider", d.str("provider", "none")),
                lastSeen = d.strOrNull("last_seen"),
            )
        }
    }

    suspend fun deviceNotifications(id: String, preferences: Map<String, Boolean>? = null): Map<String, Boolean> {
        val path = "/v1/devices/${encodeComponent(id)}/notifications"
        val kinds = listOf("chat_done", "schedule_reminder", "approval_ask")
        val response = if (preferences == null) request("GET", path) else {
            val body = JsonObject()
            for (kind in kinds) body.addProperty(kind, preferences.getValue(kind))
            request("PUT", path, body)
        }
        val prefs = response?.obj("preferences") ?: throw ServerError("通知偏好响应无效", code = "invalid_response")
        return kinds.associateWith { kind -> prefs.bool(kind, true) }
    }

    suspend fun deleteDevice(id: String) {
        request("DELETE", "/v1/devices/${encodeComponent(id)}")
    }

    private fun parseAuth(payload: JsonObject): ServerAuth {
        val token = listOf(
            payload.strOrNull("token"),
            payload.strOrNull("access_token"),
            payload.obj("session")?.strOrNull("token"),
        ).firstOrNull { !it.isNullOrBlank() }
            ?: run {
                val hasWebSession = payload.obj("user") != null ||
                    payload.has("csrf_token") ||
                    !payload.strOrNull("session_id").isNullOrBlank() ||
                    payload.obj("session") != null
                if (hasWebSession) {
                    throw ServerError(
                        "当前 Server 按网页会话签发，需要支持原生客户端的 Server",
                        code = "web_session_not_supported",
                    )
                }
                throw ServerError("Server 未返回 Bearer session", code = "invalid_response")
            }
        val user = payload.obj("user") ?: throw ServerError("登录响应缺少用户", code = "invalid_response")
        return ServerAuth(
            user = parseUser(user),
            token = token,
            sessionId = payload.str("session_id"),
            expiresAt = payload.str("expires_at"),
        )
    }

    private fun parseUser(o: JsonObject) = ServerUser(
        id = o.str("id"),
        email = o.str("email"),
        createdAt = o.str("created_at"),
        role = o.str("role", "user"),
    )

    private fun parseClaimedKey(o: JsonObject) = ClaimedKey(
        id = o.str("id"),
        name = o.str("name"),
        harnessId = o.str("harness_id"),
        token = o.str("token"),
        lastSeen = o.strOrNull("last_seen"),
        local = o.bool("local"),
        harnessName = o.strOrNull("harness_name"),
        relayStatus = o.strOrNull("relay_status"),
        relayEndpoint = o.strOrNull("relay_endpoint"),
        relayPolicyEpoch = o.long("relay_policy_epoch", 0L),
    )

    suspend fun createRelaySession(harnessId: String, keyId: String): RelaySessionCreated {
        val payload = request(
            "POST",
            "/v1/relay/sessions",
            Json.obj("harness_id" to harnessId, "key_id" to keyId),
        ) ?: throw ServerError("relay session response is empty", code = "invalid_response")
        val id = payload.str("id")
        val token = payload.str("access_token")
        if (id.isBlank() || token.isBlank()) {
            throw ServerError("relay session missing id or access_token", code = "invalid_response")
        }
        return RelaySessionCreated(
            id = id,
            accessToken = token,
            expiresAt = payload.strOrNull("expires_at"),
            renewAfter = payload.strOrNull("renew_after"),
        )
    }

    suspend fun renewRelaySession(id: String): RelaySessionRenewed {
        val payload = request(
            "POST",
            "/v1/relay/sessions/${encodeComponent(id)}/renew",
            JsonObject(),
        ) ?: throw ServerError("relay renewal response is empty", code = "invalid_response")
        val token = payload.str("access_token")
        if (token.isBlank()) throw ServerError("relay renewal missing access_token", code = "invalid_response")
        return RelaySessionRenewed(
            id = id,
            accessToken = token,
            expiresAt = payload.strOrNull("expires_at"),
            renewAfter = payload.strOrNull("renew_after"),
        )
    }

    suspend fun endRelaySession(id: String) {
        request("DELETE", "/v1/relay/sessions/${encodeComponent(id)}")
    }

    private suspend fun request(
        method: String,
        path: String,
        body: JsonObject? = null,
        auth: Boolean = true,
    ): JsonObject? {
        val url = (base + path).toHttpUrlOrNull() ?: throw ServerError("Server 地址无效", code = "invalid_server_url")
        val builder = Request.Builder()
            .url(url)
            .header("Accept", "application/json")
            .header("X-Xgrass-Client", "android")
        if (auth && !bearer.isNullOrBlank()) builder.header("Authorization", "Bearer $bearer")
        val requestBody = when {
            body != null -> body.toString().toRequestBody(JSON_MEDIA)
            method == "POST" || method == "PUT" || method == "PATCH" -> "{}".toRequestBody(JSON_MEDIA)
            else -> null
        }
        val request = builder.method(method, requestBody).build()
        val response = try {
            val activeClient = if (method == "GET" || method == "HEAD") client else writeClient
            awaitCall(activeClient.newCall(request))
        } catch (e: IOException) {
            val detail = e.message ?: e.javaClass.simpleName
            throw ServerError("无法连接到 Server：$detail", code = "network_error", network = true)
        }
        response.use { resp ->
            val text = runCatching { resp.body?.string().orEmpty() }.getOrDefault("")
            val payload = Json.parseObject(text)
            if (!resp.isSuccessful) {
                val message = payload?.strOrNull("message") ?: payload?.strOrNull("error")
                val code = payload?.strOrNull("code") ?: "http_${resp.code}"
                throw ServerError(
                    message ?: text.trim().ifEmpty { resp.message.ifEmpty { "HTTP ${resp.code}" } },
                    status = resp.code,
                    code = code,
                )
            }
            return payload
        }
    }

    private suspend fun awaitCall(call: Call): Response = suspendCancellableCoroutine { cont ->
        cont.invokeOnCancellation { runCatching { call.cancel() } }
        call.enqueue(object : Callback {
            override fun onFailure(call: Call, e: IOException) {
                if (!cont.isActive) return
                if (call.isCanceled()) cont.cancel() else cont.resumeWithException(e)
            }

            override fun onResponse(call: Call, response: Response) {
                if (cont.isActive) cont.resume(response) else response.close()
            }
        })
    }

    companion object {
        private val JSON_MEDIA = "application/json; charset=utf-8".toMediaType()

        fun normalizeBaseUrl(raw: String, allowHttp: Boolean = false): String {
            val trimmed = raw.trim().trimEnd('/')
            val parsed = trimmed.toHttpUrlOrNull() ?: throw IllegalArgumentException("Server 地址无效")
            if (parsed.scheme != "https") {
                if (!(allowHttp && isLoopbackHost(parsed.host))) {
                    throw IllegalArgumentException("Server 地址只支持 https" + if (allowHttp) "（明文例外仅限 debug 回环）" else "")
                }
            }
            if (parsed.encodedPath != "/" || parsed.query != null || parsed.fragment != null) {
                throw IllegalArgumentException("Server 地址只支持 origin")
            }
            return parsed.newBuilder().encodedPath("/").build().toString().trimEnd('/')
        }

        private fun encodeComponent(value: String): String =
            java.net.URLEncoder.encode(value, "UTF-8").replace("+", "%20")
    }
}

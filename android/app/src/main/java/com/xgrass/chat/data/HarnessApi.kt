package com.xgrass.chat.data

import java.util.Base64
import com.google.gson.JsonObject
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import okhttp3.Call
import okhttp3.Callback
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import okio.Buffer
import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.net.ConnectException
import java.net.Socket
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import java.security.KeyStore
import java.security.SecureRandom
import java.security.cert.CertificateFactory
import java.security.cert.X509Certificate
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import javax.net.ssl.KeyManagerFactory
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLEngine
import javax.net.ssl.SSLException
import javax.net.ssl.SSLHandshakeException
import javax.net.ssl.SSLSocketFactory
import javax.net.ssl.TrustManager
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509ExtendedTrustManager
import javax.net.ssl.X509TrustManager
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException

data class AttachmentResult(val bytes: ByteArray, val contentType: String, val contentLength: Long = -1)

data class ArchiveEntry(
    val name: String,
    val size: Long = 0,
    val compressedSize: Long? = null,
    val directory: Boolean = false,
    val unsafe: Boolean = false,
    val symlink: Boolean = false,
)

data class ArchiveList(
    val format: String,
    val entries: List<ArchiveEntry>,
    val truncated: Boolean = false,
    val encrypted: Boolean = false,
)

/** Result of the dedicated app launch exchange request (raw Set-Cookie kept). */
data class ExchangeHttpResult(
    val status: Int,
    val statusText: String,
    val body: String,
    val setCookies: List<String>,
)

/** Node data-plane client bound to one origin, token and trust configuration. */
class HarnessApi(
    val origin: String,
    private val token: String?,
    private val pinnedCertPem: String? = null,
    private val allowLoopbackHttp: Boolean = false,
    private val relayAccess: RelayAccess? = null,
) {
    private val httpUrl: HttpUrl = normalizeOrigin(origin, allowLoopbackHttp)
    private val baseOrigin = httpUrl.toString().trimEnd('/')
    private val basePath = httpUrl.encodedPath.trimEnd('/')
    private val apiPathPrefix = "$basePath/api/"

    /** Read client (GET/SSE/streaming); safe to retry stale pooled connections. */
    val okHttpClient: OkHttpClient by lazy { buildClient(pinnedCertPem, retryConnection = true, withAuth = true) }
    /** SSE has keep-alives, not a complete body; never apply the 45s read timeout. */
    private val sseClient: OkHttpClient by lazy {
        okHttpClient.newBuilder().readTimeout(0, TimeUnit.SECONDS).callTimeout(0, TimeUnit.SECONDS).build()
    }
    /** Write client: never automatically retries writes after connection failures. */
    private val writeClient: OkHttpClient by lazy { buildClient(pinnedCertPem, retryConnection = false, withAuth = true) }
    /**
     * Dedicated client for the one-time app launch exchange: same TLS trust,
     * cancellation and timeouts, but no bearer/relay headers, no cookie jar,
     * no redirects and no connection retry. Never logs request bodies.
     */
    private val exchangeClient: OkHttpClient by lazy {
        buildClient(pinnedCertPem, retryConnection = false, withAuth = false).newBuilder()
            .cookieJar(okhttp3.CookieJar.NO_COOKIES)
            .build()
    }

    fun client(): OkHttpClient = okHttpClient

    private suspend fun relayTicketFor(path: String, tokenOverride: String?): String? {
        if (relayAccess == null || tokenOverride != null) return null
        if (path.startsWith("/api/node")) return null
        return try {
            relayAccess.ensureToken()
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: ServerError) {
            // Never silently downgrade relayed Apps/API calls to ticket-less
            // requests. Keep status null so a Server session failure is not
            // mistaken for a revoked node key, while preserving origin details.
            throw HarnessError(
                "无法获取远程访问票据：${e.message ?: "请求失败"}",
                status = null,
                code = "relay_ticket_failed",
                network = e.network,
                source = ErrorSource.RELAY_TICKET,
                phase = RequestPhase.AUTH,
                upstreamStatus = e.status,
                upstreamCode = e.code,
            )
        } catch (e: Throwable) {
            throw HarnessError(
                "无法获取远程访问票据：${e.message ?: e.javaClass.simpleName}",
                code = "relay_ticket_failed",
                network = true,
                source = ErrorSource.RELAY_TICKET,
                phase = RequestPhase.AUTH,
            )
        }
    }

    private fun buildClient(caPem: String?, retryConnection: Boolean, withAuth: Boolean): OkHttpClient {
        val builder = OkHttpClient.Builder()
            .followRedirects(false)
            .followSslRedirects(false)
            .retryOnConnectionFailure(retryConnection)
            .connectTimeout(4, TimeUnit.SECONDS)
            .writeTimeout(30, TimeUnit.SECONDS)
            .readTimeout(45, TimeUnit.SECONDS)
        if (!caPem.isNullOrBlank()) {
            val trust = hostnameAwareTrustManager(trustManagerForPem(caPem))
            val ssl = SSLContext.getInstance("TLS")
            val kmf = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm())
            kmf.init(null, null)
            ssl.init(kmf.keyManagers, arrayOf<TrustManager>(trust), SecureRandom())
            builder.sslSocketFactory(ssl.socketFactory as SSLSocketFactory, trust)
        }
        if (withAuth) {
            // Defense in depth: only attach node credentials to same-origin
            // `/api/` paths (never app pages, launch exchange or other routes).
            builder.addInterceptor { chain ->
                val request = chain.request()
                val sameOrigin = request.url.scheme == httpUrl.scheme &&
                    request.url.host == httpUrl.host && request.url.port == httpUrl.port
                val isApi = request.url.encodedPath.startsWith(apiPathPrefix)
                var next = request
                if (!token.isNullOrBlank() && sameOrigin && isApi && next.header("Authorization") == null) {
                    next = next.newBuilder().header("Authorization", "Bearer $token").build()
                }
                val rest = request.url.encodedPath.removePrefix(apiPathPrefix)
                val nodeManagement = rest == "node" || rest.startsWith("node/")
                if (relayAccess != null && sameOrigin && isApi && !nodeManagement &&
                    next.header("X-Xgrass-Relay-Access") == null
                ) {
                    val ticket = relayAccess.peekValidToken()
                    if (ticket != null) {
                        next = next.newBuilder().header("X-Xgrass-Relay-Access", ticket).build()
                    }
                }
                chain.proceed(next)
            }
            // HLS playlists emit root-absolute `/api/attachment/hls/seg` URIs.
            // Native players resolve those against the host, dropping a relay
            // prefix such as `/n/<label>`. Rewrite them onto this session origin.
            builder.addInterceptor { chain ->
                val request = chain.request()
                val playlist = HlsPlaylist.isPlaylistPath(request.url.encodedPath)
                val response = if (playlist) {
                    chain.withReadTimeout(90, TimeUnit.SECONDS).proceed(request)
                } else {
                    chain.proceed(request)
                }
                if (!playlist || !response.isSuccessful) return@addInterceptor response
                val body = response.body ?: return@addInterceptor response
                val rewritten = HlsPlaylist.absolutize(body.string(), baseOrigin)
                response.newBuilder()
                    .body(rewritten.toResponseBody(body.contentType()))
                    .build()
            }
        }
        builder.addNetworkInterceptor { chain ->
            val original = chain.request()
            val requestId = original.header(NodeDiag.REQUEST_ID_HEADER) ?: NodeDiag.requestId()
            val request = original.newBuilder().header(NodeDiag.REQUEST_ID_HEADER, requestId).build()
            val phase = request.tag(RequestPhase::class.java) ?: RequestPhase.BUSINESS
            val attachedAuth = request.header("Authorization") != null
            val attachedRelay = request.header("X-Xgrass-Relay-Access") != null
            val started = System.nanoTime()
            try {
                val response = chain.proceed(request)
                NodeDiag.logRequest(
                    requestId = requestId,
                    method = request.method,
                    path = request.url.encodedPath,
                    phase = phase,
                    attachedAuth = attachedAuth,
                    attachedRelay = attachedRelay,
                    status = response.code,
                    source = ErrorSource.NODE,
                    durationMs = (System.nanoTime() - started) / 1_000_000,
                )
                response
            } catch (e: IOException) {
                NodeDiag.logRequest(
                    requestId = requestId,
                    method = request.method,
                    path = request.url.encodedPath,
                    phase = phase,
                    attachedAuth = attachedAuth,
                    attachedRelay = attachedRelay,
                    source = ErrorSource.NETWORK,
                    durationMs = (System.nanoTime() - started) / 1_000_000,
                )
                throw e
            }
        }
        return builder.build()
    }

    private fun urlFor(path: String): HttpUrl {
        if (path.startsWith("http://") || path.startsWith("https://") || path.startsWith("//")) {
            throw HarnessError("节点请求只接受受控的相对 API 路径", code = "invalid_node_url")
        }
        val normalized = if (path.startsWith("/")) path else "/$path"
        return (baseOrigin + normalized).toHttpUrlOrNull()
            ?: throw HarnessError("节点地址无效", code = "invalid_node_url")
    }

    private fun encodePathComponent(value: String): String =
        java.net.URLEncoder.encode(value, "UTF-8").replace("+", "%20")

    suspend fun getJson(path: String): JsonObject? = requestJson("GET", path)

    suspend fun postJson(path: String, body: JsonObject = JsonObject(), readTimeoutSeconds: Long? = null): JsonObject? =
        requestJson("POST", path, body, readTimeoutSeconds = readTimeoutSeconds)

    suspend fun requestJson(
        method: String,
        path: String,
        body: JsonObject? = null,
        tokenOverride: String? = null,
        extraHeaders: Map<String, String> = emptyMap(),
        phase: RequestPhase = RequestPhase.BUSINESS,
        readTimeoutSeconds: Long? = null,
    ): JsonObject? {
        val url = urlFor(path)
        val builder = Request.Builder().url(url).header("Accept", "application/json")
        if (tokenOverride != null) builder.header("Authorization", "Bearer $tokenOverride")
        for ((name, value) in extraHeaders) builder.header(name, value)
        relayTicketFor(path, tokenOverride)?.let { builder.header("X-Xgrass-Relay-Access", it) }
        val requestBody = when {
            body != null -> body.toString().toRequestBody(JSON_MEDIA)
            method == "POST" || method == "PUT" || method == "PATCH" -> JsonObject().toString().toRequestBody(JSON_MEDIA)
            else -> null
        }
        val request = builder
            .header(NodeDiag.REQUEST_ID_HEADER, extraHeaders[NodeDiag.REQUEST_ID_HEADER] ?: NodeDiag.requestId())
            .tag(RequestPhase::class.java, phase)
            .method(method, requestBody)
            .build()
        val response = try {
            val base = if (method == "GET" || method == "HEAD") okHttpClient else writeClient
            val client = if (readTimeoutSeconds != null) {
                base.newBuilder()
                    .readTimeout(readTimeoutSeconds, TimeUnit.SECONDS)
                    .callTimeout(readTimeoutSeconds + 15, TimeUnit.SECONDS)
                    .build()
            } else {
                base
            }
            awaitCall(client.newCall(request))
        } catch (e: IOException) {
            throw networkError(e, phase)
        }
        response.use { resp ->
            val text = try {
                resp.body?.string().orEmpty()
            } catch (e: IOException) {
                throw networkError(e, phase)
            }
            if (!resp.isSuccessful) throw errorFromResponse(resp.code, resp.message.orEmpty(), text, phase)
            if (text.isBlank()) return null
            return Json.parseObject(text)
                ?: throw HarnessError("节点返回了无法解析的 JSON", status = resp.code, code = "invalid_response", source = ErrorSource.NODE, phase = phase)
        }
    }

    suspend fun fetchMeta(phase: RequestPhase = RequestPhase.AUTH): NodeMeta {
        val payload = requestJson("GET", "/api/meta", phase = phase)
            ?: throw HarnessError("节点 meta 响应无效", code = "invalid_meta", source = ErrorSource.NODE, phase = phase)
        return validateMeta(payload)
    }

    /** Create an ordinary node key via the business-key endpoint `POST /api/keys`. */
    suspend fun createKey(name: String, token: String? = null): CreatedNodeKey {
        val body = Json.obj("name" to name)
        val customToken = token?.trim()
        if (!customToken.isNullOrEmpty()) body.addProperty("token", customToken)
        val payload = requestJson("POST", "/api/keys", body)
            ?: throw HarnessError("节点返回的创建 API Key 响应无效", code = "invalid_response")
        val value = payload.strOrNull("token")?.takeIf { it.isNotEmpty() }
            ?: throw HarnessError("节点返回的创建 API Key 响应缺少 token", code = "invalid_response")
        val key = payload.obj("key")
            ?: throw HarnessError("节点返回的创建 API Key 响应缺少 key", code = "invalid_response")
        val id = key.strOrNull("id")?.takeIf { it.isNotEmpty() }
            ?: throw HarnessError("节点返回的创建 API Key 响应缺少 key.id", code = "invalid_response")
        val keyName = key.strOrNull("name")?.takeIf { it.isNotEmpty() }
            ?: throw HarnessError("节点返回的创建 API Key 响应缺少 key.name", code = "invalid_response")
        return CreatedNodeKey(id = id, name = keyName, token = value)
    }

    /** List node-managed keys (`GET /api/node/keys`). Metadata only; tokens are never returned. */
    suspend fun listNodeKeys(): List<NodeKeyMeta> {
        val payload = requestJson("GET", "/api/node/keys") ?: JsonObject()
        return payload.arr("keys").objects().map { key ->
            NodeKeyMeta(
                id = key.str("id"),
                name = key.str("name").ifEmpty { key.str("id") },
                default = key.bool("default"),
                revokedAt = key.strOrNull("revoked_at"),
            )
        }
    }

    /** Create a node-managed key (`POST /api/node/keys`). The token is shown once. */
    suspend fun createNodeManagedKey(name: String, token: String? = null): CreatedNodeKey {
        val body = Json.obj("name" to name)
        val customToken = token?.trim()
        if (!customToken.isNullOrEmpty()) body.addProperty("token", customToken)
        val payload = requestJson("POST", "/api/node/keys", body)
            ?: throw HarnessError("节点未返回新 Key 令牌", code = "invalid_response")
        val token = payload.strOrNull("token")?.takeIf { it.isNotEmpty() }
            ?: throw HarnessError("节点未返回新 Key 令牌", code = "invalid_response")
        val key = payload.obj("key")
        val id = key?.str("id").orEmpty()
        val keyName = key?.str("name")?.ifEmpty { name } ?: name
        return CreatedNodeKey(id = id, name = keyName, token = token)
    }

    suspend fun renameNodeKey(id: String, name: String) {
        requestJson("PATCH", "/api/node/keys/${encodePathComponent(id)}", Json.obj("name" to name))
    }

    suspend fun revokeNodeKey(id: String) {
        requestJson("DELETE", "/api/node/keys/${encodePathComponent(id)}")
    }

    suspend fun fetchNodeStatus(): JsonObject =
        requestJson("GET", "/api/node/status") ?: JsonObject()

    suspend fun fetchNodeLanStatus(): JsonObject =
        requestJson("GET", "/api/node/lan") ?: JsonObject()

    suspend fun setNodeLanEnabled(enabled: Boolean): JsonObject =
        requestJson("PUT", "/api/node/lan", Json.obj("enabled" to enabled)) ?: JsonObject()

    suspend fun fetchNodeRelayStatus(): JsonObject =
        requestJson("GET", "/api/node/relay") ?: JsonObject()

    suspend fun setNodeRelayEnabled(enabled: Boolean): JsonObject =
        requestJson("PUT", "/api/node/relay", Json.obj("enabled" to enabled)) ?: JsonObject()

    suspend fun loginServerForNode(serverUrl: String, sessionToken: String, name: String?): JsonObject {
        val body = Json.obj(
            "server_url" to serverUrl,
            "session_token" to sessionToken,
        )
        if (!name.isNullOrBlank()) body.addProperty("name", name)
        return requestJson("POST", "/api/node/login-server", body) ?: JsonObject()
    }

    /**
     * POST `/apps/__launch/exchange` with the dedicated credential-free client.
     * The caller supplies the JSON ticket + parent origin; `httpOrigin` is only
     * set for relay exchanges and is never derived from a response.
     */
    suspend fun postLaunchExchange(
        ticket: String,
        parentOrigin: String,
        httpOrigin: String?,
    ): ExchangeHttpResult {
        val url = urlFor("/apps/__launch/exchange")
        val payload = Json.obj("ticket" to ticket, "parent_origin" to parentOrigin)
        val builder = Request.Builder()
            .url(url)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json; charset=utf-8")
        if (httpOrigin != null) builder.header("Origin", httpOrigin)
        val request = builder.post(payload.toString().toRequestBody(JSON_MEDIA)).build()
        val response = try {
            awaitCall(exchangeClient.newCall(request))
        } catch (e: IOException) {
            throw networkError(e, RequestPhase.BUSINESS)
        }
        response.use { resp ->
            val text = try {
                resp.body?.string().orEmpty()
            } catch (e: IOException) {
                throw networkError(e, RequestPhase.BUSINESS)
            }
            return ExchangeHttpResult(
                status = resp.code,
                statusText = resp.message.orEmpty(),
                body = text,
                setCookies = resp.headers.values("Set-Cookie"),
            )
        }
    }

    suspend fun fetchBytes(path: String, accept: String = "*/*", maxBytes: Long = 8L * 1024 * 1024): ByteArray =
        withContext(Dispatchers.IO) {
            val ticket = relayTicketFor(path, null)
            val response = try {
                val builder = Request.Builder()
                    .url(urlFor(path))
                    .header("Accept", accept)
                if (ticket != null) builder.header("X-Xgrass-Relay-Access", ticket)
                okHttpClient.newCall(builder.build()).execute()
            } catch (e: IOException) {
                throw networkError(e, RequestPhase.ATTACHMENT)
            }
            response.use { resp ->
                if (!resp.isSuccessful) {
                    val text = runCatching { resp.body?.string() }.getOrNull().orEmpty()
                    throw errorFromResponse(resp.code, resp.message.orEmpty(), text, RequestPhase.ATTACHMENT)
                }
                val body = resp.body ?: throw HarnessError("响应没有内容", code = "empty_body")
                val declared = body.contentLength()
                if (declared > maxBytes) {
                    throw HarnessError("文件过大", code = "too_large")
                }
                val bytes = body.bytes()
                if (bytes.size > maxBytes) {
                    throw HarnessError("文件过大", code = "too_large")
                }
                bytes
            }
        }

    suspend fun fetchAttachment(path: String): AttachmentResult = withContext(Dispatchers.IO) {
        val ticket = relayTicketFor("/api/attachment", null)
        val response = try {
            val builder = Request.Builder()
                .url(urlFor("/api/attachment?path=${encodeUrlComponent(path)}"))
                .header("Accept", "*/*")
            if (ticket != null) builder.header("X-Xgrass-Relay-Access", ticket)
            okHttpClient.newCall(builder.build()).execute()
        } catch (e: IOException) {
            throw networkError(e, RequestPhase.ATTACHMENT)
        }
        response.use { resp ->
            if (!resp.isSuccessful) {
                val text = runCatching { resp.body?.string() }.getOrNull().orEmpty()
                throw errorFromResponse(resp.code, resp.message.orEmpty(), text, RequestPhase.ATTACHMENT)
            }
            val body = resp.body ?: throw HarnessError("响应没有内容", code = "empty_body")
            val declared = body.contentLength()
            if (declared > MAX_DOCUMENT_BYTES) {
                throw HarnessError("文件过大，超过 64 MiB 限制", code = "too_large")
            }
            val out = java.io.ByteArrayOutputStream(if (declared in 1..MAX_DOCUMENT_BYTES) declared.toInt() else 8192)
            val buffer = ByteArray(16 * 1024)
            var total = 0L
            body.byteStream().use { input ->
                while (true) {
                    if (!coroutineContext.isActive) throw HarnessError("请求已取消", code = "aborted", aborted = true)
                    val read = input.read(buffer)
                    if (read < 0) break
                    total += read
                    if (total > MAX_DOCUMENT_BYTES) {
                        throw HarnessError("文件过大，超过 64 MiB 限制", code = "too_large")
                    }
                    out.write(buffer, 0, read)
                }
            }
            AttachmentResult(
                out.toByteArray(),
                resp.header("Content-Type") ?: "application/octet-stream",
                if (declared >= 0) declared else total,
            )
        }
    }

    /**
     * `GET /api/apps/logo?key=&rev=` through the same authenticated read client as `/api/apps`
     * (bearer + relay ticket + pinned TLS). Accepts only `200 image/png` and at most [maxBytes];
     * 404/400 surface as [HarnessError] with that status. Cancellation cancels the HTTP call.
     */
    suspend fun fetchAppLogo(key: String, rev: String?, maxBytes: Int): ByteArray {
        val path = AppLogoRequest.path(key, rev)
            ?: throw HarnessError("应用标识无效", code = "invalid_input", phase = RequestPhase.ATTACHMENT)
        val ticket = relayTicketFor(path, null)
        val builder = Request.Builder()
            .url(urlFor(path))
            .header("Accept", "image/png")
            .tag(RequestPhase::class.java, RequestPhase.ATTACHMENT)
        if (ticket != null) builder.header("X-Xgrass-Relay-Access", ticket)
        val response = try {
            awaitCall(okHttpClient.newCall(builder.build()))
        } catch (e: IOException) {
            throw networkError(e, RequestPhase.ATTACHMENT)
        }
        return try {
            withContext(Dispatchers.IO) {
                response.use { resp ->
                    if (!resp.isSuccessful) {
                        val text = runCatching { resp.peekBody(4096).string() }.getOrDefault("")
                        throw errorFromResponse(resp.code, resp.message, text, RequestPhase.ATTACHMENT)
                    }
                    val type = resp.header("Content-Type").orEmpty().substringBefore(';').trim().lowercase()
                    if (type != "image/png") {
                        throw HarnessError("logo 响应类型无效", status = resp.code, code = "invalid_response", phase = RequestPhase.ATTACHMENT)
                    }
                    val body = resp.body ?: throw HarnessError("响应没有内容", code = "empty_body", phase = RequestPhase.ATTACHMENT)
                    val declared = body.contentLength()
                    if (declared > maxBytes) {
                        throw HarnessError("logo 过大", code = "too_large", phase = RequestPhase.ATTACHMENT)
                    }
                    val out = java.io.ByteArrayOutputStream(if (declared in 1..maxBytes.toLong()) declared.toInt() else 8192)
                    val buffer = ByteArray(8 * 1024)
                    var total = 0
                    try {
                        body.byteStream().use { input ->
                            while (true) {
                                ensureActive()
                                val read = input.read(buffer)
                                if (read < 0) break
                                total += read
                                if (total > maxBytes) {
                                    throw HarnessError("logo 过大", code = "too_large", phase = RequestPhase.ATTACHMENT)
                                }
                                out.write(buffer, 0, read)
                            }
                        }
                    } catch (e: IOException) {
                        throw networkError(e, RequestPhase.ATTACHMENT)
                    }
                    out.toByteArray()
                }
            }
        } catch (e: Throwable) {
            // withContext may throw before `use` runs (cancelled): never leak the connection.
            runCatching { response.close() }
            throw e
        }
    }

    suspend fun downloadToFile(path: String, destination: File, maxBytes: Long = MAX_DOCUMENT_BYTES): Long =
        withContext(Dispatchers.IO) {
            val ticket = relayTicketFor("/api/attachment", null)
            val response = try {
                val builder = Request.Builder()
                    .url(urlFor("/api/attachment?path=${encodeUrlComponent(path)}"))
                    .header("Accept", "*/*")
                if (ticket != null) builder.header("X-Xgrass-Relay-Access", ticket)
                okHttpClient.newCall(builder.build()).execute()
            } catch (e: IOException) {
                throw networkError(e, RequestPhase.ATTACHMENT)
            }
            response.use { resp ->
                if (!resp.isSuccessful) {
                    val text = runCatching { resp.body?.string() }.getOrNull().orEmpty()
                    throw errorFromResponse(resp.code, resp.message.orEmpty(), text, RequestPhase.ATTACHMENT)
                }
                val body = resp.body ?: throw HarnessError("响应没有内容", code = "empty_body")
                if (body.contentLength() > maxBytes) throw HarnessError("文件过大", code = "too_large")
                destination.parentFile?.mkdirs()
                var total = 0L
                val buffer = ByteArray(16 * 1024)
                destination.outputStream().use { out ->
                    body.byteStream().use { input ->
                        while (true) {
                            if (!coroutineContext.isActive) {
                                destination.delete()
                                throw HarnessError("请求已取消", code = "aborted", aborted = true)
                            }
                            val read = input.read(buffer)
                            if (read < 0) break
                            total += read
                            if (total > maxBytes) {
                                destination.delete()
                                throw HarnessError("文件过大", code = "too_large")
                            }
                            out.write(buffer, 0, read)
                        }
                    }
                }
                total
            }
        }

    fun mediaUrl(path: String, hls: Boolean = false): String {
        val route = if (hls) "/api/attachment/hls" else "/api/attachment"
        return "$route?path=${encodeUrlComponent(path)}"
    }

    fun cuesUrl(path: String): String =
        "/api/attachment/cues?path=${encodeUrlComponent(path)}"

    fun cueFileUrl(path: String, id: String): String =
        "/api/attachment/cues/file?path=${encodeUrlComponent(path)}&id=${encodeUrlComponent(id)}"

    fun danmakuSearchUrl(path: String, q: String = ""): String {
        val query = q.trim().takeIf { it.isNotEmpty() }?.let { "&q=${encodeUrlComponent(it)}" }.orEmpty()
        return "/api/attachment/danmaku/search?path=${encodeUrlComponent(path)}$query"
    }

    suspend fun searchDanmaku(path: String, q: String = ""): com.xgrass.chat.domain.DanmakuSearchResponse {
        val payload = requestJson("GET", danmakuSearchUrl(path, q), phase = RequestPhase.ATTACHMENT)
        return com.xgrass.chat.domain.DanmakuBox.parseSearch(payload)
    }

    suspend fun syncDanmaku(path: String, repo: String, file: String): com.xgrass.chat.domain.CueTrack {
        if (!com.xgrass.chat.domain.DanmakuBox.validTarget(repo, file)) {
            throw HarnessError("弹幕下载目标无效", code = "invalid_danmaku_target", phase = RequestPhase.ATTACHMENT)
        }
        val payload = requestJson(
            "POST",
            "/api/attachment/danmaku/sync",
            Json.obj("path" to path, "repo" to repo, "file" to file),
            phase = RequestPhase.ATTACHMENT,
        ) ?: throw HarnessError("弹幕同步响应无效", code = "invalid_response", phase = RequestPhase.ATTACHMENT)
        return parseCueTrack(payload.obj("track"))
            ?: throw HarnessError("弹幕写入失败", code = "danmaku_write", phase = RequestPhase.ATTACHMENT)
    }

    suspend fun listCueTracks(path: String): List<com.xgrass.chat.domain.CueTrack> {
        val payload = try {
            requestJson("GET", cuesUrl(path), phase = RequestPhase.ATTACHMENT) ?: return emptyList()
        } catch (e: HarnessError) {
            if (e.status == 404 || e.status == 415) return emptyList()
            throw e
        }
        return payload.arr("tracks").objects().mapNotNull { parseCueTrack(it) }
    }

    private fun parseCueTrack(item: JsonObject?): com.xgrass.chat.domain.CueTrack? {
        val id = item?.strOrNull("id")?.takeIf { it.isNotBlank() } ?: return null
        val kind = item.str("kind")
        if (kind != "sidecar" && kind != "embedded" && kind != "danmaku") return null
        return com.xgrass.chat.domain.CueTrack(
            id = id,
            kind = kind,
            label = item.str("label").ifBlank { id },
            lang = item.strOrNull("lang")?.takeIf { it.isNotBlank() },
        )
    }

    suspend fun fetchCueFile(path: String, id: String): String = withContext(Dispatchers.IO) {
        val ticket = relayTicketFor("/api/attachment/cues/file", null)
        val response = try {
            val builder = Request.Builder()
                .url(urlFor(cueFileUrl(path, id)))
                .header("Accept", "text/plain")
            if (ticket != null) builder.header("X-Xgrass-Relay-Access", ticket)
            okHttpClient.newCall(builder.build()).execute()
        } catch (e: IOException) {
            throw networkError(e, RequestPhase.ATTACHMENT)
        }
        response.use { resp ->
            if (!resp.isSuccessful) {
                val text = runCatching { resp.body?.string() }.getOrNull().orEmpty()
                throw errorFromResponse(resp.code, resp.message.orEmpty(), text, RequestPhase.ATTACHMENT)
            }
            val body = resp.body ?: throw HarnessError("响应没有内容", code = "empty_body")
            val declared = body.contentLength()
            if (declared > MAX_CUE_BYTES) {
                throw HarnessError("字幕文件过大", code = "too_large")
            }
            val out = java.io.ByteArrayOutputStream(
                if (declared in 1..MAX_CUE_BYTES) declared.toInt() else 4096,
            )
            val buffer = ByteArray(8 * 1024)
            var total = 0L
            body.byteStream().use { input ->
                while (true) {
                    if (!coroutineContext.isActive) throw HarnessError("请求已取消", code = "aborted", aborted = true)
                    val read = input.read(buffer)
                    if (read < 0) break
                    total += read
                    if (total > MAX_CUE_BYTES) {
                        throw HarnessError("字幕文件过大", code = "too_large")
                    }
                    out.write(buffer, 0, read)
                }
            }
            String(out.toByteArray(), Charsets.UTF_8)
        }
    }

    /** Warm the cached relay ticket so media Range requests can attach it. */
    suspend fun ensureRelayTicket() {
        relayAccess?.ensureToken()
    }

    /** List an archive's directory metadata without downloading the package. */
    suspend fun archiveList(path: String): ArchiveList = withContext(Dispatchers.IO) {
        val ticket = relayTicketFor("/api/attachment/archive", null)
        val response = try {
            val builder = Request.Builder()
                .url(urlFor("/api/attachment/archive?path=${encodeAttachmentPath(path)}"))
                .header("Accept", "application/json")
            if (ticket != null) builder.header("X-Xgrass-Relay-Access", ticket)
            okHttpClient.newCall(builder.build()).execute()
        } catch (e: IOException) {
            throw networkError(e, RequestPhase.ATTACHMENT)
        }
        response.use { resp ->
            val text = try {
                resp.body?.string().orEmpty()
            } catch (e: IOException) {
                throw networkError(e, RequestPhase.ATTACHMENT)
            }
            if (!resp.isSuccessful) throw errorFromResponse(resp.code, resp.message.orEmpty(), text, RequestPhase.ATTACHMENT)
            val payload = Json.parseObject(text)
                ?: throw HarnessError("节点返回了无法解析的压缩包列表", status = resp.code, code = "invalid_response", phase = RequestPhase.ATTACHMENT)
            parseArchiveList(payload)
        }
    }

    private fun parseArchiveList(payload: JsonObject): ArchiveList = ArchiveList(
        format = payload.str("format"),
        entries = payload.arr("entries").objects().map { item ->
            ArchiveEntry(
                name = item.str("name"),
                size = item.long("size"),
                compressedSize = item.longOrNull("compressedSize"),
                directory = item.bool("directory"),
                unsafe = item.bool("unsafe"),
                symlink = item.bool("symlink"),
            )
        },
        truncated = payload.bool("truncated"),
        encrypted = payload.bool("encrypted"),
    )

    private fun encodeAttachmentPath(path: String): String =
        encodeUrlComponent(path.replace('\\', '/'))

    /**
     * Subscribe to /api/events on this node. Reconnects with capped backoff;
     * 401/403 stop retrying and are reported through status. The callback
     * receives parsed ChatEvents and status strings: open/reconnecting/unauthorized/forbidden/closed.
     */
    fun subscribeEvents(
        scope: CoroutineScope,
        backoffMs: LongArray = longArrayOf(500, 1000, 2000, 4000, 8000, 10000),
        onReconnected: suspend () -> Unit = {},
        onStatus: (String) -> Unit = {},
        onEvent: suspend (ChatEvent) -> Unit,
    ): Job = scope.launch(Dispatchers.IO) {
        var attempt = 0
        var everOpened = false
        while (isActive) {
            var reconnect = true
            try {
                val ticket = relayTicketFor("/api/events", null)
                val requestBuilder = Request.Builder()
                    .url(urlFor("/api/events"))
                    .header("Accept", "text/event-stream")
                    .header(NodeDiag.REQUEST_ID_HEADER, NodeDiag.requestId())
                    .tag(RequestPhase::class.java, RequestPhase.SSE)
                if (ticket != null) requestBuilder.header("X-Xgrass-Relay-Access", ticket)
                val call = sseClient.newCall(requestBuilder.build())
                val response = awaitCall(call)
                response.use { resp ->
                    when {
                        resp.code == 401 -> {
                            onStatus("unauthorized"); reconnect = false; return@use
                        }
                        resp.code == 403 -> {
                            onStatus("forbidden"); reconnect = false; return@use
                        }
                        !resp.isSuccessful -> {
                            val text = runCatching { resp.body?.string() }.getOrNull().orEmpty()
                            throw errorFromResponse(resp.code, resp.message.orEmpty(), text, RequestPhase.SSE)
                        }
                    }
                    val body = resp.body ?: throw HarnessError("事件流没有响应体", code = "empty_stream")
                    attempt = 0
                    if (everOpened) {
                        onReconnected()
                        ensureActive()
                    }
                    everOpened = true
                    onStatus("open")
                    val parser = SseParser()
                    body.byteStream().use { input ->
                        val buffer = ByteArray(8 * 1024)
                        while (isActive) {
                            val read = input.read(buffer)
                            if (read < 0) break
                            for (frame in parser.push(buffer, 0, read)) {
                                parseSseChatEvent(frame)?.let { onEvent(it) }
                            }
                        }
                        for (frame in parser.finish()) {
                            parseSseChatEvent(frame)?.let { onEvent(it) }
                        }
                    }
                }
                if (!isActive || !reconnect) return@launch
                if (call.isCanceled()) return@launch
                onStatus("reconnecting")
            } catch (e: IOException) {
                if (!isActive) return@launch
                onStatus("reconnecting")
            } catch (e: HarnessError) {
                if (e.isNodeAuthRejected) {
                    onStatus("unauthorized"); return@launch
                }
                if (e.isNodeForbidden) {
                    onStatus("forbidden"); return@launch
                }
                if (!isActive) return@launch
                onStatus("reconnecting")
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            }
            val delayMs = backoffMs[minOf(attempt, backoffMs.size - 1)]
            attempt += 1
            delay(delayMs)
        }
    }

    private suspend fun awaitCall(call: Call): Response = suspendCancellableCoroutine { cont ->
        cont.invokeOnCancellation { runCatching { call.cancel() } }
        call.enqueue(object : Callback {
            override fun onFailure(call: Call, e: IOException) {
                if (!cont.isActive) return
                if (call.isCanceled()) {
                    cont.cancel()
                } else {
                    cont.resumeWithException(e)
                }
            }

            override fun onResponse(call: Call, response: Response) {
                if (cont.isActive) cont.resume(response) else response.close()
            }
        })
    }

    private fun errorFromResponse(
        status: Int,
        statusText: String,
        text: String,
        phase: RequestPhase = RequestPhase.BUSINESS,
    ): HarnessError {
        val payload = Json.parseObject(text)
        if (payload != null) {
            val explicit = payload.strOrNull("message")
            if (!explicit.isNullOrEmpty()) {
                return HarnessError(
                    explicit, status = status, code = payload.strOrNull("code") ?: "http_$status",
                    source = ErrorSource.NODE, phase = phase,
                )
            }
            // Migration compatibility: legacy handlers return `{error: "code: message"}`.
            val legacy = payload.strOrNull("error")
            if (!legacy.isNullOrEmpty()) {
                val colon = legacy.indexOf(':')
                val code = if (colon > 0) legacy.substring(0, colon).trim() else "http_$status"
                return HarnessError(
                    legacy, status = status, code = code.ifEmpty { "http_$status" },
                    source = ErrorSource.NODE, phase = phase,
                )
            }
        }
        return HarnessError(
            text.trim().ifEmpty { statusText.ifEmpty { "HTTP $status" } },
            status = status, code = "http_$status", source = ErrorSource.NODE, phase = phase,
        )
    }

    companion object {
        const val MAX_DOCUMENT_BYTES = 64L * 1024 * 1024
        const val MAX_CUE_BYTES = 16L * 1024 * 1024
        private val JSON_MEDIA = "application/json; charset=utf-8".toMediaType()

        fun normalizeOrigin(raw: String, allowLoopbackHttp: Boolean = false): HttpUrl {
            val trimmed = raw.trim().trimEnd('/')
            val parsed = trimmed.toHttpUrlOrNull() ?: throw HarnessError("节点地址无效", code = "invalid_origin")
            if (parsed.scheme != "https") {
                if (!(allowLoopbackHttp && isLoopbackHost(parsed.host))) {
                    throw HarnessError("节点地址必须使用 HTTPS", code = "insecure_origin")
                }
            }
            return parsed
        }

        fun validateMeta(payload: JsonObject): NodeMeta {
            val protocol = payload.int("protocol_version", -1)
            if (protocol != 1) {
                throw HarnessError("节点协议版本不兼容：需要 1，节点返回 ${payload.strOrNull("protocol_version") ?: protocol}", code = "protocol_mismatch")
            }
            val harnessId = payload.strOrNull("harness_id").orEmpty()
            if (harnessId.isEmpty()) throw HarnessError("节点 meta 缺少 harness_id", code = "invalid_meta")
            val caps = payload.obj("capabilities")?.entrySet()?.associate { (k, v) ->
                k to (v.isJsonPrimitive && runCatching { v.asBoolean }.getOrDefault(false))
            } ?: emptyMap()
            return NodeMeta(
                harnessId = harnessId,
                protocolVersion = protocol,
                capabilities = caps,
                provider = payload.str("provider"),
                model = payload.str("model"),
                workdir = payload.str("workdir"),
                thinking = payload.str("thinking"),
                permission = payload.str("permission"),
                schedules = payload.int("schedules"),
                raw = payload,
            )
        }

        /**
         * Validate TLS of an origin without sending any credential. Returns the
         * validated leaf certificate PEM on success (never a value when
         * unverified) so callers can pin exactly what was validated; on failure
         * returns the observed peer certificate PEM for trust confirmation.
         * Hostname verification is never disabled.
         */
        suspend fun verifyTls(
            origin: String,
            pinnedCertPem: String? = null,
            allowLoopbackHttp: Boolean = false,
            phase: RequestPhase = RequestPhase.TLS,
        ): Result<String?> =
            withContext(Dispatchers.IO) {
                val base = try {
                    normalizeOrigin(origin, allowLoopbackHttp)
                } catch (e: HarnessError) {
                    return@withContext Result.failure(e)
                }
                if (base.scheme == "http") return@withContext Result.success(null)
                val url = (base.toString().trimEnd('/') + "/api/meta").toHttpUrlOrNull()
                    ?: return@withContext Result.failure(
                        HarnessError("节点地址无效", code = "invalid_origin", source = ErrorSource.TLS, phase = phase),
                    )
                val captured = AtomicReference<X509Certificate?>()
                val delegate = if (!pinnedCertPem.isNullOrBlank()) {
                    trustManagerForPem(pinnedCertPem)
                } else {
                    defaultTrustManager()
                }
                val capturing = capturingTrustManager(delegate, captured)
                val ssl = SSLContext.getInstance("TLS")
                val kmf = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm())
                kmf.init(null, null)
                ssl.init(kmf.keyManagers, arrayOf<TrustManager>(capturing), SecureRandom())
                val client = OkHttpClient.Builder()
                    .followRedirects(false).followSslRedirects(false)
                    .retryOnConnectionFailure(false)
                    .connectTimeout(3, TimeUnit.SECONDS).readTimeout(3, TimeUnit.SECONDS)
                    .sslSocketFactory(ssl.socketFactory as SSLSocketFactory, capturing)
                    .build()
                try {
                    val requestId = NodeDiag.requestId()
                    client.newCall(
                        Request.Builder()
                            .url(url)
                            .header("Accept", "application/json")
                            .header(NodeDiag.REQUEST_ID_HEADER, requestId)
                            .build(),
                    ).execute().use { resp ->
                        // Any HTTP status proves TLS + hostname verification succeeded; no key was sent.
                        NodeDiag.logRequest(
                            requestId = requestId,
                            method = "GET",
                            path = url.encodedPath,
                            phase = phase,
                            attachedAuth = false,
                            status = resp.code,
                            source = ErrorSource.TLS,
                        )
                        val leaf = captured.get()
                        if (leaf == null) {
                            Result.failure(
                                HarnessError(
                                    "TLS 验证未取得对端证书",
                                    code = "tls_certificate",
                                    network = true,
                                    certificate = true,
                                    source = ErrorSource.TLS,
                                    phase = phase,
                                ),
                            )
                        } else {
                            Result.success(certificateToPem(leaf))
                        }
                    }
                } catch (e: SSLException) {
                    val pem = runCatching {
                        captured.get()?.let(::certificateToPem) ?: capturePeerCertificatePem(origin)
                    }.getOrNull()
                    Result.failure(sslFailure(e.message ?: e.javaClass.simpleName, pem, phase))
                } catch (e: IOException) {
                    Result.failure(networkError(e, phase))
                }
            }

        /**
         * Verify TLS + node identity + auth with the node key. Never follows redirects.
         * The expected harness id is optional (used by manual connect) or required (LAN/account).
         */
        suspend fun probeNodeMeta(
            origin: String,
            token: String,
            expectedHarnessId: String? = null,
            pinnedCertPem: String? = null,
            allowLoopbackHttp: Boolean = false,
            relayAccess: RelayAccess? = null,
        ): NodeMeta {
            val api = HarnessApi(origin, token, pinnedCertPem, allowLoopbackHttp, relayAccess)
            val meta = api.fetchMeta(RequestPhase.AUTH)
            if (!expectedHarnessId.isNullOrEmpty() && meta.harnessId != expectedHarnessId) {
                throw HarnessError(
                    "节点身份不匹配：meta 的 harness_id 与所选节点不一致",
                    code = "identity_mismatch",
                    source = ErrorSource.NODE,
                    phase = RequestPhase.AUTH,
                )
            }
            return meta
        }

        private fun networkError(e: IOException, phase: RequestPhase = RequestPhase.BUSINESS): HarnessError {
            if (e is SSLException || e is SSLHandshakeException) {
                return sslFailure(e.message ?: e.javaClass.simpleName, phase = phase)
            }
            val detail = describeNetworkFailure(e)
            return HarnessError(
                "无法连接到节点：$detail",
                code = "network_error",
                network = true,
                source = ErrorSource.NETWORK,
                phase = phase,
            )
        }

        /** Turn OkHttp/Java connect strings like `Failed to connect to /192.168.1.2:6178` into copy. */
        internal fun describeNetworkFailure(e: IOException): String {
            if (e is SocketTimeoutException) return "连接超时"
            if (e is UnknownHostException) return "无法解析主机名"
            val raw = e.message?.trim().orEmpty()
            val connect = Regex(
                """Failed to connect to (?:[^/\s]+)?/\s*(\S+):(\d+)""",
                RegexOption.IGNORE_CASE,
            ).find(raw)
            if (e is ConnectException || connect != null) {
                val host = connect?.groupValues?.getOrNull(1)
                val port = connect?.groupValues?.getOrNull(2)
                return if (!host.isNullOrBlank() && !port.isNullOrBlank()) {
                    "无法连接 $host:$port（节点未在线或局域网端口已变化）"
                } else {
                    "无法连接节点（节点未在线或局域网端口已变化）"
                }
            }
            return raw.ifBlank { e.javaClass.simpleName }
        }

        /**
         * Handshake alerts (missing site cert / protocol abort) are reachability
         * failures. Trust-path errors stay terminal certificate failures.
         */
        internal fun sslFailure(
            detail: String,
            certificatePem: String? = null,
            phase: RequestPhase = RequestPhase.TLS,
        ): HarnessError {
            val lower = detail.lowercase()
            val protocolAbort = lower.contains("alert internal") ||
                lower.contains("protocol") ||
                lower.contains("unexpected eof") ||
                lower.contains("connection reset") ||
                lower.contains("handshake abort")
            val hostnameAwareApi = lower.contains("hostname aware") && lower.contains("checkservertrusted")
            if (hostnameAwareApi) {
                return HarnessError(
                    "无法完成 TLS 校验：$detail",
                    code = "network_error",
                    network = true,
                    source = ErrorSource.TLS,
                    phase = phase,
                    certificatePem = certificatePem,
                )
            }
            val trustFailure = lower.contains("trust") ||
                lower.contains("certpath") ||
                lower.contains("pkix") ||
                lower.contains("unverified") ||
                lower.contains("hostname") ||
                (lower.contains("certificate") && !protocolAbort)
            if (trustFailure || !protocolAbort) {
                return HarnessError(
                    "节点 TLS 证书不受信任：$detail",
                    code = "tls_certificate",
                    network = true,
                    certificate = true,
                    certificatePem = certificatePem,
                    source = ErrorSource.TLS,
                    phase = phase,
                )
            }
            return HarnessError(
                "无法连接到节点：$detail",
                code = "network_error",
                network = true,
                source = ErrorSource.NETWORK,
                phase = phase,
            )
        }

        private fun encodeUrlComponent(value: String): String =
            java.net.URLEncoder.encode(value, "UTF-8").replace("+", "%20")

        private fun splitPemCertificates(input: String): List<String> {
            val blocks = ArrayList<String>()
            var current: StringBuilder? = null
            for (rawLine in input.lineSequence()) {
                val line = rawLine.trim()
                if (line.startsWith("-----BEGIN CERTIFICATE-----")) current = StringBuilder()
                current?.append(line)?.append('\n')
                if (line.startsWith("-----END CERTIFICATE-----") && current != null) {
                    blocks.add(current.toString())
                    current = null
                }
            }
            return blocks
        }

        private fun certificatesFromPem(pem: String): List<X509Certificate> {
            val factory = CertificateFactory.getInstance("X.509")
            val blocks = splitPemCertificates(pem).ifEmpty { listOf(pem) }
            return blocks.flatMap { block ->
                runCatching {
                    factory.generateCertificates(ByteArrayInputStream(block.toByteArray())).map { it as X509Certificate }
                }.getOrDefault(emptyList())
            }
        }

        private fun trustManagerForPem(pem: String): X509TrustManager {
            val certs = certificatesFromPem(pem)
            require(certs.isNotEmpty()) { "pinned certificate is empty" }
            val keyStore = KeyStore.getInstance(KeyStore.getDefaultType()).apply { load(null, null) }
            certs.forEachIndexed { index, cert -> keyStore.setCertificateEntry("pinned-$index", cert) }
            val tmf = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm())
            tmf.init(keyStore)
            return tmf.trustManagers.filterIsInstance<X509TrustManager>().first()
        }

        private fun defaultTrustManager(): X509TrustManager {
            val tmf = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm())
            tmf.init(null as KeyStore?)
            return tmf.trustManagers.filterIsInstance<X509TrustManager>().first()
        }

        /**
         * Android network-security-config with any `<domain-config>` requires the
         * hostname-aware TrustManager overloads. A 2-arg wrapper throws
         * "Domain specific configurations require that hostname aware
         * checkServerTrusted(X509Certificate[], String, String) is used".
         */
        private fun hostnameAwareTrustManager(delegate: X509TrustManager): X509ExtendedTrustManager {
            if (delegate is X509ExtendedTrustManager) return delegate
            return object : X509ExtendedTrustManager() {
                override fun checkClientTrusted(chain: Array<out X509Certificate>, authType: String) =
                    delegate.checkClientTrusted(chain, authType)

                override fun checkClientTrusted(chain: Array<out X509Certificate>, authType: String, socket: Socket) =
                    delegate.checkClientTrusted(chain, authType)

                override fun checkClientTrusted(chain: Array<out X509Certificate>, authType: String, engine: SSLEngine) =
                    delegate.checkClientTrusted(chain, authType)

                override fun checkServerTrusted(chain: Array<out X509Certificate>, authType: String) =
                    delegate.checkServerTrusted(chain, authType)

                override fun checkServerTrusted(chain: Array<out X509Certificate>, authType: String, socket: Socket) =
                    delegate.checkServerTrusted(chain, authType)

                override fun checkServerTrusted(chain: Array<out X509Certificate>, authType: String, engine: SSLEngine) =
                    delegate.checkServerTrusted(chain, authType)

                override fun getAcceptedIssuers(): Array<X509Certificate> = delegate.acceptedIssuers
            }
        }

        private fun capturingTrustManager(
            delegate: X509TrustManager,
            captured: AtomicReference<X509Certificate?>,
        ): X509ExtendedTrustManager {
            val extended = hostnameAwareTrustManager(delegate)
            return object : X509ExtendedTrustManager() {
                private fun record(chain: Array<out X509Certificate>) {
                    chain.firstOrNull()?.let { captured.set(it) }
                }

                override fun checkClientTrusted(chain: Array<out X509Certificate>, authType: String) =
                    extended.checkClientTrusted(chain, authType)

                override fun checkClientTrusted(chain: Array<out X509Certificate>, authType: String, socket: Socket) =
                    extended.checkClientTrusted(chain, authType, socket)

                override fun checkClientTrusted(chain: Array<out X509Certificate>, authType: String, engine: SSLEngine) =
                    extended.checkClientTrusted(chain, authType, engine)

                override fun checkServerTrusted(chain: Array<out X509Certificate>, authType: String) {
                    extended.checkServerTrusted(chain, authType)
                    record(chain)
                }

                override fun checkServerTrusted(chain: Array<out X509Certificate>, authType: String, socket: Socket) {
                    extended.checkServerTrusted(chain, authType, socket)
                    record(chain)
                }

                override fun checkServerTrusted(chain: Array<out X509Certificate>, authType: String, engine: SSLEngine) {
                    extended.checkServerTrusted(chain, authType, engine)
                    record(chain)
                }

                override fun getAcceptedIssuers(): Array<X509Certificate> = extended.acceptedIssuers
            }
        }

        private fun permissiveTrustManager(): X509ExtendedTrustManager = object : X509ExtendedTrustManager() {
            override fun checkClientTrusted(chain: Array<out X509Certificate>, authType: String) = Unit
            override fun checkClientTrusted(chain: Array<out X509Certificate>, authType: String, socket: Socket) = Unit
            override fun checkClientTrusted(chain: Array<out X509Certificate>, authType: String, engine: SSLEngine) = Unit
            override fun checkServerTrusted(chain: Array<out X509Certificate>, authType: String) = Unit
            override fun checkServerTrusted(chain: Array<out X509Certificate>, authType: String, socket: Socket) = Unit
            override fun checkServerTrusted(chain: Array<out X509Certificate>, authType: String, engine: SSLEngine) = Unit
            override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
        }

        private fun certificateToPem(cert: X509Certificate): String {
            val encoder = Base64.getEncoder()
            return "-----BEGIN CERTIFICATE-----\n" +
                encoder.encodeToString(cert.encoded).chunked(64).joinToString("\n") +
                "\n-----END CERTIFICATE-----\n"
        }

        /** Fetch the peer certificate chain without validating it. Never sends credentials. */
        private fun capturePeerCertificatePem(origin: String): String? {
            val url = origin.trim().trimEnd('/').toHttpUrlOrNull() ?: return null
            var socket: javax.net.ssl.SSLSocket? = null
            return try {
                val permissive = permissiveTrustManager()
                val ssl = SSLContext.getInstance("TLS")
                val kmf = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm())
                kmf.init(null, null)
                ssl.init(kmf.keyManagers, arrayOf<TrustManager>(permissive), SecureRandom())
                val raw = java.net.Socket()
                raw.connect(java.net.InetSocketAddress(url.host, url.port), 1500)
                raw.soTimeout = 2000
                socket = ssl.socketFactory.createSocket(raw, url.host, url.port, true) as javax.net.ssl.SSLSocket
                socket.startHandshake()
                val chain = socket.session.peerCertificates.filterIsInstance<X509Certificate>()
                val leaf = chain.firstOrNull() ?: return null
                certificateToPem(leaf)
            } catch (_: Throwable) {
                null
            } finally {
                runCatching { socket?.close() }
            }
        }
    }
}



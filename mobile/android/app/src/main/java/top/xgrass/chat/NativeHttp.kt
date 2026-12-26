package top.xgrass.chat

import android.content.Context
import android.util.Base64
import okhttp3.Call
import okhttp3.CookieJar
import okhttp3.Headers
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okio.Buffer
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.net.InetSocketAddress
import java.net.Socket
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import java.security.KeyStore
import java.security.SecureRandom
import java.security.cert.CertificateFactory
import java.security.cert.X509Certificate
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import javax.net.ssl.KeyManagerFactory
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLException
import javax.net.ssl.SSLSocket
import javax.net.ssl.SSLSocketFactory
import javax.net.ssl.TrustManager
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509TrustManager

/**
 * TLS / HTTP helpers shared by the native transport bridge. Certificates are
 * pinned per node key; hostname verification is never disabled. Redirects are
 * never followed and cookies are never stored in OkHttp.
 */
object NativeTls {
    private val PEM_BLOCK = Regex(
        "-----BEGIN CERTIFICATE-----[\\s\\S]*?-----END CERTIFICATE-----",
    )

    fun isLoopbackHost(host: String?): Boolean {
        val value = (host ?: "").trim().lowercase().trim('[', ']')
        return value == "localhost" ||
            value == "127.0.0.1" ||
            value == "::1" ||
            value == "10.0.2.2"
    }

    fun normalizeOrigin(raw: String, allowLoopbackHttp: Boolean): HttpUrl {
        val trimmed = raw.trim().trimEnd('/')
        val parsed = trimmed.toHttpUrlOrNull()
            ?: throw IllegalArgumentException("invalid_origin")
        if (parsed.username.isNotEmpty() || parsed.password.isNotEmpty()) {
            throw IllegalArgumentException("invalid_credentials_in_url")
        }
        if (parsed.scheme != "https") {
            if (!(allowLoopbackHttp && isLoopbackHost(parsed.host))) {
                throw IllegalArgumentException("insecure_origin")
            }
        }
        return parsed
    }

    fun validateRequestUrl(raw: String, allowLoopbackHttp: Boolean): HttpUrl {
        val parsed = raw.trim().toHttpUrlOrNull()
            ?: throw IllegalArgumentException("invalid_url")
        if (parsed.username.isNotEmpty() || parsed.password.isNotEmpty()) {
            throw IllegalArgumentException("invalid_credentials_in_url")
        }
        if (parsed.scheme != "https") {
            if (!(allowLoopbackHttp && isLoopbackHost(parsed.host))) {
                throw IllegalArgumentException("insecure_origin")
            }
        }
        return parsed
    }

    fun certificatesFromPem(pem: String): List<X509Certificate> {
        val factory = CertificateFactory.getInstance("X.509")
        val out = ArrayList<X509Certificate>()
        val blocks = PEM_BLOCK.findAll(pem).map { it.value }.toList()
        val sources = if (blocks.isNotEmpty()) blocks else listOf(pem)
        for (block in sources) {
            val body = block
                .replace("-----BEGIN CERTIFICATE-----", "")
                .replace("-----END CERTIFICATE-----", "")
                .replace(Regex("\\s+"), "")
            if (body.isEmpty()) continue
            val der = Base64.decode(body, Base64.DEFAULT)
            val cert = factory.generateCertificate(ByteArrayInputStream(der))
            if (cert is X509Certificate) out.add(cert)
        }
        return out
    }

    fun trustManagerForPem(pem: String): X509TrustManager {
        val certs = certificatesFromPem(pem)
        require(certs.isNotEmpty()) { "pinned certificate is empty" }
        val keyStore = KeyStore.getInstance(KeyStore.getDefaultType()).apply { load(null, null) }
        certs.forEachIndexed { index, cert ->
            keyStore.setCertificateEntry("pinned-$index", cert)
        }
        val tmf = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm())
        tmf.init(keyStore)
        return tmf.trustManagers.filterIsInstance<X509TrustManager>().first()
    }

    fun defaultTrustManager(): X509TrustManager {
        val tmf = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm())
        tmf.init(null as KeyStore?)
        return tmf.trustManagers.filterIsInstance<X509TrustManager>().first()
    }

    fun certificateToPem(cert: X509Certificate): String {
        val encoded = Base64.encodeToString(cert.encoded, Base64.NO_WRAP)
        val lines = encoded.chunked(64).joinToString("\n")
        return "-----BEGIN CERTIFICATE-----\n$lines\n-----END CERTIFICATE-----\n"
    }

    fun trustManagerForPemOrNull(pem: String?): X509TrustManager? {
        if (pem.isNullOrBlank()) return null
        return trustManagerForPem(pem)
    }

    fun buildSslContext(trustManager: X509TrustManager): SSLContext {
        val ssl = SSLContext.getInstance("TLS")
        val kmf = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm())
        kmf.init(null, null)
        ssl.init(kmf.keyManagers, arrayOf<TrustManager>(trustManager), SecureRandom())
        return ssl
    }

    fun baseClientBuilder(
        trustManager: X509TrustManager?,
        retryConnection: Boolean = false,
    ): OkHttpClient.Builder {
        val builder = OkHttpClient.Builder()
            .followRedirects(false)
            .followSslRedirects(false)
            .retryOnConnectionFailure(retryConnection)
            .cookieJar(CookieJar.NO_COOKIES)
        if (trustManager != null) {
            val ssl = buildSslContext(trustManager)
            builder.sslSocketFactory(ssl.socketFactory as SSLSocketFactory, trustManager)
        }
        return builder
    }

    /** Fetch the leaf certificate without validating it. Never sends credentials. */
    fun capturePeerCertificatePem(url: HttpUrl): String? {
        if (url.scheme != "https") return null
        var socket: SSLSocket? = null
        return try {
            val permissive = object : X509TrustManager {
                override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?) = Unit
                override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) = Unit
                override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
            }
            val ssl = buildSslContext(permissive)
            val raw = Socket()
            raw.connect(InetSocketAddress(url.host, url.port), 1500)
            raw.soTimeout = 2000
            socket = ssl.socketFactory.createSocket(raw, url.host, url.port, true) as SSLSocket
            socket.startHandshake()
            val chain = socket.session.peerCertificates.filterIsInstance<X509Certificate>()
            chain.firstOrNull()?.let(::certificateToPem)
        } catch (_: Throwable) {
            null
        } finally {
            runCatching { socket?.close() }
        }
    }

    fun isCertificateError(error: Throwable): Boolean =
        error is SSLException || error is javax.net.ssl.SSLKeyException ||
            error is java.security.cert.CertificateException

    fun friendlyNetworkError(error: Throwable): String = when (error) {
        is SocketTimeoutException -> "连接超时"
        is UnknownHostException -> "无法解析主机名"
        is SSLException -> "TLS：${error.message ?: "certificate error"}"
        else -> error.message ?: error.javaClass.simpleName
    }
}

class NativeHttp(private val context: Context) {
    private data class SseHandle(val call: Call, val cancelled: AtomicBoolean)

    private val httpCalls = ConcurrentHashMap<String, Call>()
    private val sseCalls = ConcurrentHashMap<String, SseHandle>()
    private val previewDir: File
        get() = File(context.filesDir, "preview").apply { mkdirs() }

    fun cancelHttp(requestId: String) {
        httpCalls.remove(requestId)?.cancel()
    }

    fun cancelSse(requestId: String) {
        val handle = sseCalls.remove(requestId)
        handle?.cancelled?.set(true)
        handle?.call?.cancel()
    }

    fun cancelAll() {
        val http = httpCalls.values.toList()
        httpCalls.clear()
        http.forEach { runCatching { it.cancel() } }
        val sse = sseCalls.values.toList()
        sseCalls.clear()
        sse.forEach {
            it.cancelled.set(true)
            runCatching { it.call.cancel() }
        }
    }

    private fun clientFor(
        pinnedCertPem: String?,
        timeoutMs: Long,
        connectTimeoutMs: Long,
        writeTimeoutMs: Long,
        callTimeoutMs: Long?,
        retryConnection: Boolean = false,
    ): OkHttpClient {
        val builder = NativeTls.baseClientBuilder(NativeTls.trustManagerForPemOrNull(pinnedCertPem), retryConnection)
            .connectTimeout(connectTimeoutMs.coerceAtLeast(1000L), TimeUnit.MILLISECONDS)
            .readTimeout(timeoutMs.coerceAtLeast(1000L), TimeUnit.MILLISECONDS)
            .writeTimeout(writeTimeoutMs.coerceAtLeast(1000L), TimeUnit.MILLISECONDS)
        if (callTimeoutMs != null) {
            builder.callTimeout(callTimeoutMs.coerceAtLeast(1000L), TimeUnit.MILLISECONDS)
        } else {
            builder.callTimeout(0, TimeUnit.MILLISECONDS)
        }
        return builder.build()
    }

    private fun headersToJson(headers: Headers, includeSetCookies: Boolean): Pair<JSONObject, JSONArray> {
        val out = JSONObject()
        val names = headers.names().distinct()
        for (name in names) {
            val lower = name.lowercase()
            if (lower == "set-cookie") continue
            out.put(lower, headers.values(name).joinToString(", "))
        }
        val cookies = JSONArray()
        if (includeSetCookies) {
            for (value in headers.values("Set-Cookie")) cookies.put(value)
        }
        return out to cookies
    }

    fun request(requestJson: String): JSONObject {
        val options = JSONObject(requestJson)
        val requestId = options.optString("requestId", "req-${System.nanoTime()}")
        val method = options.optString("method", "GET").uppercase()
        val allowLoopbackHttp = options.optBoolean("allowLoopbackHttp", false)
        val url = NativeTls.validateRequestUrl(options.optString("url"), allowLoopbackHttp)
        val timeoutMs = options.optLong("timeoutMs", 30000L).coerceIn(1000L, 120000L)
        val pinned = if (options.isNull("pinnedCertPem")) null else options.optString("pinnedCertPem")
        val includeSetCookies = options.optBoolean("includeSetCookies", false)
        val headers = options.optJSONObject("headers") ?: JSONObject()

        val requestBuilder = Request.Builder().url(url)
        val keys = headers.keys()
        while (keys.hasNext()) {
            val key = keys.next()
            requestBuilder.header(key, headers.optString(key))
        }
        val contentType = headers.optString("Content-Type", "").ifEmpty { null }?.toMediaTypeOrNull()
        val bodyBytes = if (!options.isNull("bodyBase64")) {
            val raw = options.optString("bodyBase64", "")
            if (raw.isEmpty()) ByteArray(0) else Base64.decode(raw, Base64.DEFAULT)
        } else {
            null
        }
        val requestBody: RequestBody? = when {
            bodyBytes != null -> bodyBytes.toRequestBody(contentType)
            method == "POST" || method == "PUT" || method == "PATCH" -> ByteArray(0).toRequestBody(contentType)
            else -> null
        }
        requestBuilder.method(method, requestBody)

        val client = clientFor(
            pinnedCertPem = pinned,
            timeoutMs = timeoutMs,
            connectTimeoutMs = minOf(timeoutMs, 10000L),
            writeTimeoutMs = minOf(timeoutMs, 30000L),
            callTimeoutMs = timeoutMs,
        )
        val call = client.newCall(requestBuilder.build())
        httpCalls[requestId] = call
        try {
            call.execute().use { response ->
                val bytes = readLimited(response, MAX_HTTP_RESPONSE_BYTES)
                val (headersJson, setCookies) = headersToJson(response.headers, includeSetCookies)
                val result = JSONObject()
                result.put("requestId", requestId)
                result.put("status", response.code)
                result.put("statusText", response.message)
                result.put("headers", headersJson)
                result.put("setCookies", setCookies)
                result.put("bodyBase64", if (bytes.isEmpty()) "" else Base64.encodeToString(bytes, Base64.NO_WRAP))
                result.put("bodyText", "")
                return result
            }
        } finally {
            httpCalls.remove(requestId, call)
        }
    }

    fun verifyTls(origin: String, pinnedCertPem: String?, allowLoopbackHttp: Boolean): JSONObject {
        val result = JSONObject()
        result.put("ok", false)
        result.put("certificatePem", JSONObject.NULL)
        result.put("error", JSONObject.NULL)
        result.put("certificateError", false)
        val base = try {
            NativeTls.normalizeOrigin(origin, allowLoopbackHttp)
        } catch (error: Throwable) {
            result.put("error", error.message ?: "invalid_origin")
            return result
        }
        if (base.scheme == "http") {
            result.put("ok", true)
            return result
        }
        val metaUrl = (base.toString().trimEnd('/') + "/api/meta").toHttpUrlOrNull()
        if (metaUrl == null) {
            result.put("error", "invalid_origin")
            return result
        }
        var validated: X509Certificate? = null
        var observed: X509Certificate? = null
        val delegate = try {
            NativeTls.trustManagerForPemOrNull(pinnedCertPem) ?: NativeTls.defaultTrustManager()
        } catch (error: Throwable) {
            result.put("error", error.message ?: "invalid pinned certificate")
            return result
        }
        val capturing = object : X509TrustManager {
            override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?) {
                delegate.checkClientTrusted(chain, authType)
            }

            override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) {
                observed = chain?.firstOrNull()
                delegate.checkServerTrusted(chain, authType)
                validated = chain?.firstOrNull()
            }

            override fun getAcceptedIssuers(): Array<X509Certificate> = delegate.acceptedIssuers
        }
        val ssl = NativeTls.buildSslContext(capturing)
        val client = OkHttpClient.Builder()
            .followRedirects(false)
            .followSslRedirects(false)
            .retryOnConnectionFailure(false)
            .cookieJar(CookieJar.NO_COOKIES)
            .connectTimeout(4, TimeUnit.SECONDS)
            .readTimeout(4, TimeUnit.SECONDS)
            .callTimeout(6, TimeUnit.SECONDS)
            .sslSocketFactory(ssl.socketFactory as SSLSocketFactory, capturing)
            .build()
        return try {
            client.newCall(
                Request.Builder()
                    .url(metaUrl)
                    .header("Accept", "application/json")
                    .method("GET", null)
                    .build(),
            ).execute().use { response ->
                val leaf = validated ?: observed
                if (leaf == null) {
                    result.put("error", "TLS 验证未取得对端证书")
                    result.put("certificateError", true)
                } else {
                    result.put("ok", true)
                    result.put("certificatePem", NativeTls.certificateToPem(leaf))
                }
                result
            }
        } catch (error: Throwable) {
            val certificateError = NativeTls.isCertificateError(error)
            result.put("certificateError", certificateError)
            result.put("error", NativeTls.friendlyNetworkError(error))
            if (certificateError) {
                val pem = observed?.let(NativeTls::certificateToPem)
                    ?: NativeTls.capturePeerCertificatePem(metaUrl)
                if (pem != null) result.put("certificatePem", pem)
            }
            result
        }
    }

    fun openSse(optionsJson: String, emit: (String, Map<String, Any?>) -> Unit) {
        val options = JSONObject(optionsJson)
        val requestId = options.optString("requestId")
        val allowLoopbackHttp = options.optBoolean("allowLoopbackHttp", false)
        val url = try {
            NativeTls.validateRequestUrl(options.optString("url"), allowLoopbackHttp)
        } catch (error: Throwable) {
            emit(
                "XgrassSse",
                mapOf(
                    "requestId" to requestId,
                    "type" to "error",
                    "message" to (error.message ?: "invalid_url"),
                    "code" to "invalid_url",
                    "network" to false,
                    "certificate" to false,
                ),
            )
            emit("XgrassSse", mapOf("requestId" to requestId, "type" to "close"))
            return
        }
        val timeoutMs = options.optLong("timeoutMs", 45000L).coerceIn(1000L, 300000L)
        val pinned = if (options.isNull("pinnedCertPem")) null else options.optString("pinnedCertPem")
        val headers = options.optJSONObject("headers") ?: JSONObject()

        val requestBuilder = Request.Builder().url(url).method("GET", null)
        val keys = headers.keys()
        val hasAccept = (0 until headers.length()).any { i ->
            headers.names()?.optString(i)?.equals("Accept", ignoreCase = true) == true
        }
        if (!hasAccept) requestBuilder.header("Accept", "text/event-stream")
        while (keys.hasNext()) {
            val key = keys.next()
            requestBuilder.header(key, headers.optString(key))
        }

        val client = try {
            clientFor(
                pinnedCertPem = pinned,
                timeoutMs = timeoutMs,
                connectTimeoutMs = minOf(timeoutMs, 15000L),
                writeTimeoutMs = 15000L,
                callTimeoutMs = null,
            )
        } catch (error: Throwable) {
            emit(
                "XgrassSse",
                mapOf(
                    "requestId" to requestId,
                    "type" to "error",
                    "message" to NativeTls.friendlyNetworkError(error),
                    "code" to "tls_config",
                    "network" to false,
                    "certificate" to true,
                ),
            )
            emit("XgrassSse", mapOf("requestId" to requestId, "type" to "close"))
            return
        }
        val call = client.newCall(requestBuilder.build())
        val handle = SseHandle(call, AtomicBoolean(false))
        sseCalls[requestId] = handle
        Thread {
            try {
                call.execute().use { response ->
                    if (handle.cancelled.get()) return@use
                    if (response.code != 200) {
                        val body = runCatching {
                            val bytes = readLimited(response, 1024L * 1024L)
                            String(bytes, Charsets.UTF_8)
                        }.getOrDefault("")
                        val headersMap = mutableMapOf<String, Any?>()
                        for (name in response.headers.names().distinct()) {
                            val lower = name.lowercase()
                            if (lower == "set-cookie") continue
                            headersMap[lower] = response.headers.values(name).joinToString(", ")
                        }
                        emit(
                            "XgrassSse",
                            mapOf(
                                "requestId" to requestId,
                                "type" to "httpError",
                                "status" to response.code,
                                "statusText" to response.message,
                                "bodyText" to body,
                            ),
                        )
                        emit("XgrassSse", mapOf("requestId" to requestId, "type" to "close"))
                        return@use
                    }
                    val headersMap = mutableMapOf<String, Any?>()
                    for (name in response.headers.names().distinct()) {
                        val lower = name.lowercase()
                        if (lower == "set-cookie") continue
                        headersMap[lower] = response.headers.values(name).joinToString(", ")
                    }
                    emit(
                        "XgrassSse",
                        mapOf(
                            "requestId" to requestId,
                            "type" to "open",
                            "status" to response.code,
                            "headers" to headersMap,
                        ),
                    )
                    val body = response.body ?: return@use
                    val source = body.source()
                    val buffer = Buffer()
                    while (!handle.cancelled.get()) {
                        val read = source.read(buffer, 8192L)
                        if (read == -1L) break
                        if (read <= 0L) continue
                        val chunk = buffer.readByteArray()
                        if (handle.cancelled.get()) break
                        emit(
                            "XgrassSse",
                            mapOf(
                                "requestId" to requestId,
                                "type" to "chunk",
                                "base64" to Base64.encodeToString(chunk, Base64.NO_WRAP),
                            ),
                        )
                    }
                }
            } catch (error: Throwable) {
                if (!handle.cancelled.get()) {
                    val certificate = NativeTls.isCertificateError(error)
                    val event = mutableMapOf<String, Any?>(
                        "requestId" to requestId,
                        "type" to "error",
                        "message" to NativeTls.friendlyNetworkError(error),
                        "code" to if (certificate) "tls_certificate" else "network_error",
                        "network" to (error is IOException),
                        "certificate" to certificate,
                    )
                    if (certificate) {
                        event["certificatePem"] =
                            NativeTls.capturePeerCertificatePem(url) ?: ""
                    }
                    emit("XgrassSse", event)
                }
            } finally {
                sseCalls.remove(requestId, handle)
                if (!handle.cancelled.get()) {
                    emit("XgrassSse", mapOf("requestId" to requestId, "type" to "close"))
                }
            }
        }.apply {
            name = "xgrass-sse-$requestId"
            isDaemon = true
            start()
        }
    }

    fun downloadFile(optionsJson: String): JSONObject {
        val options = JSONObject(optionsJson)
        val requestId = options.optString("requestId", "dl-${System.nanoTime()}")
        val allowLoopbackHttp = options.optBoolean("allowLoopbackHttp", false)
        val url = NativeTls.validateRequestUrl(options.optString("url"), allowLoopbackHttp)
        val timeoutMs = options.optLong("timeoutMs", 45000L).coerceIn(1000L, 300000L)
        val pinned = if (options.isNull("pinnedCertPem")) null else options.optString("pinnedCertPem")
        val maxBytes = options.optLong("maxBytes", 64L * 1024L * 1024L).let {
            if (it <= 0L) Long.MAX_VALUE else it
        }
        val requestedName = if (options.isNull("fileName")) null else options.optString("fileName")
        val fileName = sanitizeFileName(requestedName ?: "download-${System.currentTimeMillis()}.bin")
        val headers = options.optJSONObject("headers") ?: JSONObject()

        val requestBuilder = Request.Builder().url(url).method("GET", null)
        val keys = headers.keys()
        while (keys.hasNext()) {
            val key = keys.next()
            requestBuilder.header(key, headers.optString(key))
        }
        val client = clientFor(
            pinnedCertPem = pinned,
            timeoutMs = timeoutMs,
            connectTimeoutMs = minOf(timeoutMs, 15000L),
            writeTimeoutMs = timeoutMs,
            callTimeoutMs = null,
        )
        val call = client.newCall(requestBuilder.build())
        httpCalls[requestId] = call
        try {
            call.execute().use { response ->
                val (headersJson, _) = headersToJson(response.headers, false)
                val result = JSONObject()
                result.put("requestId", requestId)
                result.put("status", response.code)
                result.put("statusText", response.message)
                result.put("headers", headersJson)
                if (response.code != 200 && response.code != 206) {
                    val bytes = runCatching { readLimited(response, 64L * 1024L) }.getOrDefault(ByteArray(0))
                    result.put("path", JSONObject.NULL)
                    result.put("size", 0)
                    result.put("bodyText", String(bytes, Charsets.UTF_8))
                    return result
                }
                val body = response.body
                val contentLength = body?.contentLength() ?: -1L
                if (contentLength > maxBytes) {
                    throw IOException("file too large")
                }
                val dir = previewDir
                val target = safeChild(dir, fileName)
                target.parentFile?.mkdirs()
                val temp = File(target.parentFile, ".${target.name}.part-${System.nanoTime()}")
                var total = 0L
                try {
                    FileOutputStream(temp).use { output ->
                        if (body != null) {
                            val source = body.source()
                            val buffer = Buffer()
                            while (true) {
                                val read = source.read(buffer, 8192L)
                                if (read == -1L) break
                                if (read <= 0L) continue
                                total += read
                                if (total > maxBytes) throw IOException("file too large")
                                val chunk = buffer.readByteArray()
                                output.write(chunk)
                            }
                        }
                        output.flush()
                    }
                    if (target.exists()) target.delete()
                    if (!temp.renameTo(target)) {
                        temp.copyTo(target, overwrite = true)
                        temp.delete()
                    }
                } catch (error: Throwable) {
                    temp.delete()
                    throw error
                }
                result.put("path", target.absolutePath)
                result.put("size", total)
                result.put("bodyText", "")
                return result
            }
        } finally {
            httpCalls.remove(requestId, call)
        }
    }

    fun writeCacheFile(name: String, base64: String): String {
        val safe = sanitizeRelativeName(name)
        val bytes = Base64.decode(base64, Base64.DEFAULT)
        val target = safeChild(previewDir, safe)
        target.parentFile?.mkdirs()
        FileOutputStream(target).use { it.write(bytes) }
        return target.absolutePath
    }

    fun readFileBase64(uri: String, maxBytes: Long): String {
        val limit = if (maxBytes <= 0L) Long.MAX_VALUE else maxBytes
        val inputStream = when {
            uri.startsWith("content://") -> context.contentResolver.openInputStream(android.net.Uri.parse(uri))
            uri.startsWith("file://") -> File(android.net.Uri.parse(uri).path ?: throw IOException("invalid_file_uri")).inputStream()
            else -> File(uri).inputStream()
        } ?: throw IOException("file_unavailable")
        inputStream.use { input ->
            val out = java.io.ByteArrayOutputStream()
            val buffer = ByteArray(8192)
            var total = 0L
            while (true) {
                val read = input.read(buffer)
                if (read == -1) break
                if (read <= 0) continue
                total += read
                if (total > limit) throw IOException("file too large")
                out.write(buffer, 0, read)
            }
            return Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP)
        }
    }

    fun clearPreviewCache() {
        val dir = previewDir
        dir.listFiles()?.forEach { child ->
            runCatching { child.deleteRecursively() }
        }
    }

    fun resolveCachePath(path: String): File {
        if (path.startsWith("file://")) {
            return File(android.net.Uri.parse(path).path ?: throw IOException("invalid_file_uri"))
        }
        val file = File(path)
        val canonicalRoot = File(context.filesDir, "preview").canonicalFile
        val canonical = file.canonicalFile
        if (!canonical.path.startsWith(canonicalRoot.path + File.separator) && canonical != canonicalRoot) {
            throw IOException("file_not_allowed")
        }
        if (!canonical.isFile) throw IOException("file_unavailable")
        return canonical
    }

    fun safeChild(root: File, relative: String): File {
        val canonicalRoot = root.canonicalFile
        val target = File(canonicalRoot, relative).canonicalFile
        if (!target.path.startsWith(canonicalRoot.path + File.separator)) {
            throw IOException("invalid_path")
        }
        return target
    }

    fun sanitizeFileName(name: String): String {
        val base = name.split('/', '\\').lastOrNull().orEmpty()
        val cleaned = base
            .replace(Regex("[\\x00-\\x1f<>:\"|?*]"), "_")
            .trim()
            .trim('.')
        val safe = if (cleaned.isEmpty()) "file" else cleaned.take(120)
        return safe
    }

    private fun sanitizeRelativeName(name: String): String {
        val segments = name.split('/', '\\').filter { it.isNotEmpty() }
        val clean = ArrayList<String>()
        for (segment in segments) {
            if (segment == "." || segment == "..") continue
            val part = segment
                .replace(Regex("[^A-Za-z0-9._-]"), "_")
                .trim('.')
                .take(100)
            if (part.isNotEmpty()) clean.add(part)
        }
        return if (clean.isEmpty()) "file" else clean.joinToString("/")
    }

    private fun readLimited(response: Response, limit: Long): ByteArray {
        val body = response.body ?: return ByteArray(0)
        val declared = body.contentLength()
        if (declared > limit) throw IOException("response_too_large")
        val out = java.io.ByteArrayOutputStream()
        body.source().use { source ->
            val buffer = Buffer()
            var total = 0L
            while (true) {
                val read = source.read(buffer, 8192L)
                if (read == -1L) break
                if (read <= 0L) continue
                total += read
                if (total > limit) throw IOException("response_too_large")
                out.write(buffer.readByteArray())
            }
        }
        return out.toByteArray()
    }

    companion object {
        private const val MAX_HTTP_RESPONSE_BYTES = 64L * 1024L * 1024L
    }
}

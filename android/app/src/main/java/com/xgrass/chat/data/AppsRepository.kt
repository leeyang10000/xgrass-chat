package com.xgrass.chat.data

/**
 * Minimal node Apps API client. Every operation uses the caller-captured
 * [NodeSession] (origin, key, relay access and generation) and never re-reads
 * the current session from async callbacks.
 */
data class AppExportZip(val fileName: String, val bytes: ByteArray)

interface AppsDataSource {
    suspend fun listApps(session: NodeSession): AppListPayload
    suspend fun startApp(session: NodeSession, key: String): AppSummary
    suspend fun stopApp(session: NodeSession, key: String): AppSummary
    suspend fun closeApp(session: NodeSession, key: String)
    suspend fun openApp(session: NodeSession, key: String): AppOpenRecord
    suspend fun launchFromRecord(
        session: NodeSession,
        record: AppOpenRecord,
        expectedKey: String? = null,
    ): AppLaunchExchange
    suspend fun installZip(session: NodeSession, bytes: ByteArray, taskId: Long? = null): AppSummary
    suspend fun exportZip(session: NodeSession, key: String): AppExportZip
    suspend fun uninstallApp(session: NodeSession, key: String, purgeData: Boolean): AppSummary
}

class AppsRepository(
    private val relayWebOrigin: String = DEFAULT_RELAY_WEB_ORIGIN,
    private val nowMs: () -> Long = { System.currentTimeMillis() },
) : AppsDataSource {
    override suspend fun listApps(session: NodeSession): AppListPayload {
        val payload = session.api.getJson("/api/apps")
            ?: throw AppFailure("应用列表响应为空", "invalid_response")
        return AppsParser.parseList(payload)
    }

    override suspend fun startApp(session: NodeSession, key: String): AppSummary =
        postSummary(session, "/api/apps/start", key)

    override suspend fun stopApp(session: NodeSession, key: String): AppSummary =
        postSummary(session, "/api/apps/stop", key)

    override suspend fun closeApp(session: NodeSession, key: String) {
        session.api.postJson("/api/apps/close", Json.obj("key" to key))
    }

    override suspend fun installZip(session: NodeSession, bytes: ByteArray, taskId: Long?): AppSummary {
        MAX_APP_ZIP_UPLOAD_BYTES.let { limit ->
            if (bytes.size > limit) {
                throw AppFailure("应用压缩包超过 48 MB 上限（中继 64 MB base64 限制）", "zip_too_large")
            }
        }
        val body = Json.obj(
            "data" to java.util.Base64.getEncoder().encodeToString(bytes),
        )
        if (taskId != null && taskId > 0) body.addProperty("taskId", taskId)
        val payload = session.api.postJson("/api/apps/install-zip", body)
            ?: throw AppFailure("应用安装响应为空", "invalid_response")
        return runCatching { AppsParser.parseSummary(payload) }.getOrNull()
            ?: throw AppFailure("应用安装响应无效", "invalid_response")
    }

    override suspend fun exportZip(session: NodeSession, key: String): AppExportZip {
        val payload = session.api.postJson("/api/apps/export-zip", Json.obj("key" to key))
            ?: throw AppFailure("应用导出响应为空", "invalid_response")
        val fileName = payload.str("fileName").ifBlank { "app.zip" }
        val encoded = payload.str("data")
        if (encoded.isBlank()) throw AppFailure("应用导出响应缺少文件数据", "invalid_response")
        val bytes = runCatching { java.util.Base64.getDecoder().decode(encoded) }.getOrNull()
            ?: throw AppFailure("应用导出数据无效", "invalid_response")
        return AppExportZip(fileName, bytes)
    }

    override suspend fun uninstallApp(session: NodeSession, key: String, purgeData: Boolean): AppSummary {
        val payload = session.api.postJson(
            "/api/apps/uninstall",
            Json.obj("key" to key, "purgeData" to purgeData),
        ) ?: throw AppFailure("应用卸载响应为空", "invalid_response")
        return runCatching { AppsParser.parseSummary(payload) }.getOrNull()
            ?: throw AppFailure("应用卸载响应无效", "invalid_response")
    }

    private suspend fun postSummary(session: NodeSession, path: String, key: String): AppSummary {
        val payload = session.api.postJson(path, Json.obj("key" to key))
            ?: throw AppFailure("应用操作响应为空", "invalid_response")
        val summary = runCatching { AppsParser.parseSummary(payload) }.getOrNull()
            ?: throw AppFailure("应用操作响应无效", "invalid_response")
        if (summary.key.isNotEmpty() && summary.key != key) {
            throw AppFailure("应用响应与请求不匹配", "app_mismatch")
        }
        return summary
    }

    /**
     * `POST /api/apps/open`. On a trusted relay session the request carries the
     * configured Web Origin (matching Server/Host `XGRASS_RELAY_WEB_ORIGIN`).
     * Direct/LAN/manual sessions send no Origin.
     */
    override suspend fun openApp(session: NodeSession, key: String): AppOpenRecord {
        if (AppKeys.parse(key) == null) {
            throw AppFailure("应用标识无效", "invalid_app_key")
        }
        val headers = if (session.relayAccess != null) {
            mapOf("Origin" to relayWebOrigin)
        } else {
            emptyMap()
        }
        val payload = session.api.requestJson(
            method = "POST",
            path = "/api/apps/open",
            body = Json.obj("key" to key),
            extraHeaders = headers,
        ) ?: throw AppFailure("应用打开响应为空", "invalid_response")
        val record = AppsParser.parseOpenRecord(payload)
        if (record.app.key != key) {
            throw AppFailure("应用响应与请求不匹配", "app_mismatch")
        }
        return record
    }

    fun prepareLaunch(record: AppOpenRecord, expectedKey: String? = null): PreparedAppLaunch =
        AppLaunchPolicy.prepare(record, expectedKey, nowMs())

    /**
     * Validate a record (RPC open or worker event) and exchange its one-time
     * ticket. Shared by the manual open path and worker event path.
     */
    override suspend fun launchFromRecord(
        session: NodeSession,
        record: AppOpenRecord,
        expectedKey: String?,
    ): AppLaunchExchange {
        val prepared = prepareLaunch(record, expectedKey)
        val relay = session.relayAccess != null
        val parentOrigin = if (relay) relayWebOrigin else session.origin.trimEnd('/')
        val httpOrigin = if (relay) relayWebOrigin else null
        val result = try {
            session.api.postLaunchExchange(prepared.ticket, parentOrigin, httpOrigin)
        } catch (e: HarnessError) {
            // Network/TLS failure is an app-level exchange failure, never a
            // node key rejection.
            throw AppFailure(
                if (e.certificate) "应用启动失败：节点证书不受信任"
                else "应用启动失败：${e.message ?: "网络错误"}",
                code = if (e.certificate) "tls_certificate" else e.code,
                status = null,
                retryable = true,
            )
        }
        if (result.status !in 200..299) {
            throw exchangeFailure(result, prepared.ticket)
        }
        val payload = Json.parseObject(result.body)
            ?: throw AppFailure("应用启动响应无效", "invalid_exchange_response")
        val redirect = payload.strOrNull("redirect_url")
            ?: throw AppFailure("应用启动响应缺少跳转地址", "invalid_redirect")
        val entry = AppUrlPolicy.validateEntryUrl(redirect, prepared.record.app.key)
        val cookies = AppLaunchPolicy.validateCookies(result.setCookies, entry.pathPrefix, session.origin)
        return AppLaunchExchange(
            appKey = prepared.record.app.key,
            entry = entry,
            redirectUrl = redirect,
            cookies = cookies,
        )
    }

    private fun exchangeFailure(result: ExchangeHttpResult, ticket: String): AppFailure {
        val payload = Json.parseObject(result.body)
        val code = payload?.strOrNull("code")?.takeIf { it.isNotBlank() }
            ?: "exchange_http_${result.status}"
        val rawMessage = payload?.strOrNull("message")?.takeIf { it.isNotBlank() }
        val fallback = when (code) {
            "invalid_launch_ticket" -> "应用启动票据无效或已过期，请重新打开应用"
            "forbidden_launch_origin" -> "应用启动来源校验失败，请重新打开应用"
            "invalid_launch" -> "应用启动请求无效"
            "app_session_required" -> "应用会话无效，请重新打开应用"
            else -> if (result.status == 401 || result.status == 403) {
                "应用启动被节点拒绝（${result.status}），请重新打开应用"
            } else {
                "应用启动失败（HTTP ${result.status}）"
            }
        }
        val message = (rawMessage ?: fallback)
            .replace(ticket, "[redacted]")
            .take(200)
        return AppFailure(message.ifBlank { fallback }, code = code, status = result.status)
    }

    companion object {
        const val DEFAULT_RELAY_WEB_ORIGIN = "https://chat.example.com"
        /** Relay/host body limit is 64 MB; base64 grows 33%, so raw zips stay under 48 MB. */
        const val MAX_APP_ZIP_UPLOAD_BYTES = 48 * 1024 * 1024
    }
}

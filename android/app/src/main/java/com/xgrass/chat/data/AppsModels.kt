package com.xgrass.chat.data

import com.google.gson.JsonObject
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import java.time.Instant

/** Localized display name/description from app.json i18n. */
data class AppI18nText(val name: String? = null, val description: String? = null)

/** One installed app summary. Contains no credentials or launch tickets. */
data class AppSummary(
    val key: String,
    val id: String,
    val name: String,
    val i18n: Map<String, AppI18nText> = emptyMap(),
    val description: String = "",
    val version: String = "",
    val category: String? = null,
    /** Logo glyph published by the Harness manifest (`icon`). */
    val icon: String? = null,
    /**
     * Opaque logo revision (`[A-Za-z0-9._-]`, <=64) published by the Harness only when it verified a
     * valid logo; fetch the image with `GET /api/apps/logo?key=&rev=`. Null = no logo (emoji fallback).
     */
    val logo: String? = null,
    val channel: String = "release",
    val taskId: Long? = null,
    val status: String = "stopped",
    val error: String? = null,
    val diagnostics: List<String> = emptyList(),
    val uiType: String = "static",
    val builtin: Boolean = false,
    val multiInstance: Boolean = true,
) {
    val isDev: Boolean get() = channel == "dev"
    val isRunning: Boolean get() = status == "running"

    fun localizedName(locale: String): String {
        val entry = i18n[locale]?.name?.trim()
        return if (!entry.isNullOrEmpty()) entry else name
    }

    fun localizedDescription(locale: String): String {
        val entry = i18n[locale]?.description?.trim()
        return if (!entry.isNullOrEmpty()) entry else description
    }

    companion object {
        /** Default true unless the host explicitly sends false. */
        fun multiInstanceDefault(o: JsonObject): Boolean =
            if (o.has("multiInstance")) o.bool("multiInstance", true) else true
    }
}

data class AppDiagnostic(
    val path: String,
    val key: String? = null,
    val message: String,
)

data class AppListPayload(
    val apps: List<AppSummary> = emptyList(),
    val diagnostics: List<AppDiagnostic> = emptyList(),
)

/**
 * Validated app entry. The URL is kept exactly as returned by the host
 * (including any query/fragment capability values), but its [toString] never
 * prints it.
 */
data class AppEntry(val relativeUrl: String, val pathPrefix: String) {
    override fun toString(): String = "AppEntry(pathPrefix=$pathPrefix)"
}

/** Result of a successful ticket exchange. Cookies are raw Set-Cookie values. */
data class AppLaunchExchange(
    val appKey: String,
    val entry: AppEntry,
    val redirectUrl: String,
    val cookies: List<String>,
) {
    override fun toString(): String = "AppLaunchExchange(appKey=$appKey, cookies=${cookies.size})"
}

/** Raw app open record from RPC or worker SSE. Never printed with ticket/URL. */
data class AppOpenRecord(
    val app: AppSummary,
    val url: String,
    val launchUrl: String? = null,
    val launchTicket: String? = null,
    val ticketExpiresAt: String? = null,
) {
    override fun toString(): String =
        "AppOpenRecord(app=${app.key}, hasTicket=${!launchTicket.isNullOrEmpty()})"
}

/** Validated record ready for the exchange request. Never printed. */
data class PreparedAppLaunch(
    val record: AppOpenRecord,
    val entry: AppEntry,
    val ticket: String,
) {
    override fun toString(): String = "PreparedAppLaunch(app=${record.app.key})"
}

/** App-level failure. Never contains keys, tickets, cookies or capability URLs. */
class AppFailure(
    message: String,
    val code: String,
    val status: Int? = null,
    val retryable: Boolean = false,
) : Exception(message)

object AppKeys {
    data class Parsed(
        val channel: String,
        val id: String,
        val taskId: Long? = null,
    ) {
        val pathSegments: List<String>
            get() = if (channel == "release") {
                listOf("apps", "release", id)
            } else {
                listOf("apps", "dev", taskId.toString(), id)
            }

        val pathPrefix: String get() = "/" + pathSegments.joinToString("/")
    }

    fun parse(raw: String): Parsed? {
        if (raw.isEmpty() || raw.length > 160) return null
        return if (raw.startsWith("release:")) {
            val id = raw.substringAfter("release:")
            if (!validId(id)) null else Parsed("release", id)
        } else if (raw.startsWith("dev:")) {
            val rest = raw.substringAfter("dev:")
            val colon = rest.indexOf(':')
            if (colon <= 0) return null
            val taskRaw = rest.substring(0, colon)
            val id = rest.substring(colon + 1)
            if (taskRaw.isEmpty() || !taskRaw.all { it in '0'..'9' }) return null
            val taskId = taskRaw.toLongOrNull() ?: return null
            if (taskId <= 0 || !validId(id)) return null
            Parsed("dev", id, taskId)
        } else {
            null
        }
    }

    private fun validId(id: String): Boolean {
        if (id.isEmpty() || id.length > 64) return false
        val first = id[0]
        if (!(first in 'a'..'z' || first in '0'..'9')) return false
        return id.all { it in 'a'..'z' || it in '0'..'9' || it == '_' || it == '-' }
    }
}

/**
 * Strict relative app URL policy matching host `apps_proxy::app_path_prefix`.
 * Rejects control characters, backslashes, dot segments, encoded separators,
 * double slashes, foreign/protocol-relative URLs, other apps sharing a prefix,
 * `/api/` and the launch page. Valid query/fragment values are preserved.
 */
object AppUrlPolicy {
    const val LAUNCH_PATH = "/apps/__launch"

    fun validateEntryUrl(rawUrl: String, appKey: String): AppEntry {
        val key = AppKeys.parse(appKey)
            ?: throw AppFailure("应用标识无效", "invalid_app_key")
        if (rawUrl.isEmpty() || rawUrl.length > 8192) {
            throw AppFailure("应用地址无效", "invalid_app_url")
        }
        if (!rawUrl.startsWith("/") || rawUrl.startsWith("//")) {
            throw AppFailure("应用地址必须是站内相对路径", "invalid_app_url")
        }
        for (ch in rawUrl) {
            val code = ch.code
            if (code <= 0x20 || code == 0x7F || ch == '\\') {
                throw AppFailure("应用地址包含非法字符", "invalid_app_url")
            }
        }
        val hashIndex = rawUrl.indexOf('#')
        val beforeHash = if (hashIndex >= 0) rawUrl.substring(0, hashIndex) else rawUrl
        val fragment = if (hashIndex >= 0) rawUrl.substring(hashIndex + 1) else null
        val queryIndex = beforeHash.indexOf('?')
        val path = if (queryIndex >= 0) beforeHash.substring(0, queryIndex) else beforeHash
        val query = if (queryIndex >= 0) beforeHash.substring(queryIndex + 1) else null
        if (!path.startsWith("/") || path.startsWith("//") || path.contains("//")) {
            throw AppFailure("应用路径存在歧义", "invalid_app_url")
        }
        if (path.contains('\\') || path.contains('#')) {
            throw AppFailure("应用路径存在歧义", "invalid_app_url")
        }
        val segments = path.substring(1).split('/')
        if (segments.any { it.isEmpty() }) {
            throw AppFailure("应用路径存在歧义", "invalid_app_url")
        }
        for (segment in segments) {
            if (segment == "." || segment == "..") {
                throw AppFailure("应用路径包含点段", "invalid_app_url")
            }
            validateSegmentEncoding(segment)
        }
        val expected = key.pathSegments
        if (segments.size <= expected.size || segments.subList(0, expected.size) != expected) {
            throw AppFailure("应用地址不属于该应用", "invalid_app_url")
        }

        // After raw checks, parse with the URL library and re-verify origin and
        // path boundary (the original raw string is preserved for loading).
        val parsed = ("https://node.invalid$rawUrl").toHttpUrlOrNull()
            ?: throw AppFailure("应用地址无法解析", "invalid_app_url")
        if (parsed.scheme != "https" || parsed.host != "node.invalid" || parsed.port != 443) {
            throw AppFailure("应用地址不属于当前节点", "invalid_app_url")
        }
        val parsedSegments = parsed.pathSegments
        if (parsedSegments.size <= expected.size ||
            parsedSegments.subList(0, expected.size) != expected
        ) {
            throw AppFailure("应用地址不属于该应用", "invalid_app_url")
        }
        if (parsed.encodedPath != path) {
            throw AppFailure("应用路径被归一化", "invalid_app_url")
        }
        // Preserve query/fragment exactly as provided; only verify they did not
        // smuggle a different path or scheme.
        if (query != null && parsed.encodedQuery != query) {
            throw AppFailure("应用查询参数无效", "invalid_app_url")
        }
        if (fragment != null && parsed.encodedFragment != fragment) {
            throw AppFailure("应用片段参数无效", "invalid_app_url")
        }
        return AppEntry(relativeUrl = rawUrl, pathPrefix = key.pathPrefix)
    }

    fun validateLaunchUrl(raw: String?): String? {
        if (raw == null) return null
        if (raw != LAUNCH_PATH) {
            throw AppFailure("引导页地址无效", "invalid_launch_url")
        }
        return raw
    }

    /**
     * Re-check an absolute main-frame/resource URL against the current node
     * origin and app path boundary. Used by WebView navigation/resource guards.
     */
    fun isAllowedAbsoluteUrl(rawUrl: String, expectedOrigin: String, pathPrefix: String): Boolean {
        val expected = expectedOrigin.trim().trimEnd('/').toHttpUrlOrNull() ?: return false
        val url = rawUrl.toHttpUrlOrNull() ?: return false
        if (url.scheme != expected.scheme || url.host != expected.host || url.port != expected.port) {
            return false
        }
        if (url.username.isNotEmpty() || url.password.isNotEmpty()) return false
        val path = url.encodedPath
        val basePath = expected.encodedPath.trimEnd('/')
        val fullPrefix = "$basePath$pathPrefix"
        if (!path.startsWith("$fullPrefix/")) return false
        if (path.contains('\\')) return false
        val rest = path.substring(fullPrefix.length + 1)
        if (rest.isEmpty()) return false
        val segments = rest.split('/')
        if (segments.any { it.isEmpty() }) return false
        for (segment in segments) {
            if (segment == "." || segment == "..") return false
            try {
                validateSegmentEncoding(segment)
            } catch (_: AppFailure) {
                return false
            }
        }
        return true
    }

    private fun validateSegmentEncoding(segment: String) {
        var i = 0
        while (i < segment.length) {
            if (segment[i] == '%') {
                if (i + 2 >= segment.length) {
                    throw AppFailure("应用路径编码无效", "invalid_app_url")
                }
                val hi = segment[i + 1].digitToIntOrNull(16)
                val lo = segment[i + 2].digitToIntOrNull(16)
                if (hi == null || lo == null) {
                    throw AppFailure("应用路径编码无效", "invalid_app_url")
                }
                val decoded = (hi shl 4) or lo
                val ambiguous = decoded <= 0x20 || decoded == 0x7F ||
                    decoded == '/'.code || decoded == '\\'.code ||
                    decoded == '.'.code || decoded == '?'.code || decoded == '#'.code
                if (ambiguous) {
                    throw AppFailure("应用路径包含编码分隔符", "invalid_app_url")
                }
                i += 3
            } else {
                i += 1
            }
        }
    }
}

object AppsParser {
    fun parseList(payload: JsonObject?): AppListPayload {
        if (payload == null) throw AppFailure("应用列表响应无效", "invalid_response")
        val apps = payload.arr("apps").objects().mapNotNull { runCatching { parseSummary(it) }.getOrNull() }
            .filter { it.key.isNotEmpty() }
        val diagnostics = payload.arr("diagnostics").objects().map { o ->
            AppDiagnostic(
                path = o.str("path"),
                key = o.strOrNull("key"),
                message = o.str("message"),
            )
        }
        return AppListPayload(apps, diagnostics)
    }

    fun parseSummary(o: JsonObject): AppSummary {
        val key = o.str("key")
        val i18nObj = o.obj("i18n")
        val i18n = LinkedHashMap<String, AppI18nText>()
        if (i18nObj != null) {
            for ((locale, value) in i18nObj.entrySet()) {
                if (!value.isJsonObject) continue
                val entry = value.asJsonObject
                i18n[locale] = AppI18nText(
                    name = entry.strOrNull("name"),
                    description = entry.strOrNull("description"),
                )
            }
        }
        val diagnostics = o.arr("diagnostics").mapNotNull { el ->
            if (el.isJsonPrimitive && el.asJsonPrimitive.isString) el.asString else null
        }
        val channel = o.str("channel").ifEmpty { if (key.startsWith("dev:")) "dev" else "release" }
        return AppSummary(
            key = key,
            id = o.str("id"),
            name = o.str("name", o.str("id")),
            i18n = i18n,
            description = o.str("description"),
            version = o.str("version"),
            category = o.strOrNull("category")?.trim()?.takeIf { it.isNotEmpty() },
            icon = o.strOrNull("icon")?.trim()?.takeIf { it.isNotEmpty() },
            logo = AppLogoRev.sanitize(o.strOrNull("logo")),
            channel = channel,
            taskId = o.longOrNull("taskId"),
            status = o.str("status", "stopped"),
            error = o.strOrNull("error"),
            diagnostics = diagnostics,
            uiType = o.str("uiType", "static"),
            builtin = o.bool("builtin", false),
            multiInstance = AppSummary.multiInstanceDefault(o),
        )
    }

    fun parseOpenRecord(payload: JsonObject?): AppOpenRecord {
        if (payload == null) throw AppFailure("应用打开响应无效", "invalid_response")
        val appObj = payload.obj("app")
            ?: throw AppFailure("应用打开响应缺少应用信息", "invalid_app_record")
        val app = runCatching { parseSummary(appObj) }.getOrNull()
            ?: throw AppFailure("应用打开响应无效", "invalid_app_record")
        if (app.key.isEmpty() || AppKeys.parse(app.key) == null) {
            throw AppFailure("应用标识无效", "invalid_app_key")
        }
        val url = payload.strOrNull("url")
            ?: throw AppFailure("应用打开响应缺少地址", "invalid_app_record")
        val launchUrl = payload.strOrNull("launch_url")
        AppUrlPolicy.validateLaunchUrl(launchUrl)
        AppUrlPolicy.validateEntryUrl(url, app.key)
        return AppOpenRecord(
            app = app,
            url = url,
            launchUrl = launchUrl,
            launchTicket = payload.strOrNull("launch_ticket")?.takeIf { it.isNotEmpty() },
            ticketExpiresAt = payload.strOrNull("ticket_expires_at"),
        )
    }

    /** Parse `{type:"app-open", source:"worker", app:{app:{key...}, url, launch_ticket...}}`. */
    fun parseWorkerOpenEvent(raw: JsonObject): AppOpenRecord? {
        if (raw.str("type") != "app-open") return null
        if (raw.str("source") != "worker") return null
        val appObj = raw.obj("app") ?: return null
        return runCatching { parseOpenRecord(appObj) }.getOrNull()
    }
}

object AppLaunchPolicy {
    /** True when the record carries a syntactically usable, unexpired ticket. */
    fun ticketUsable(record: AppOpenRecord, nowMs: Long): Boolean {
        val ticket = record.launchTicket
        if (ticket.isNullOrBlank()) return false
        val expires = record.ticketExpiresAt
        if (expires.isNullOrBlank()) return true
        val instant = runCatching { Instant.parse(expires) }.getOrNull() ?: return false
        return instant.toEpochMilli() > nowMs
    }

    fun prepare(record: AppOpenRecord, expectedKey: String?, nowMs: Long): PreparedAppLaunch {
        val key = record.app.key
        if (AppKeys.parse(key) == null) {
            throw AppFailure("应用标识无效", "invalid_app_key")
        }
        if (expectedKey != null && key != expectedKey) {
            throw AppFailure("应用响应与请求不匹配", "app_mismatch")
        }
        AppUrlPolicy.validateLaunchUrl(record.launchUrl)
        val entry = AppUrlPolicy.validateEntryUrl(record.url, key)
        val ticket = record.launchTicket
        if (ticket.isNullOrBlank()) {
            throw AppFailure("应用启动票据缺失，请重新打开应用", "missing_launch_ticket")
        }
        if (!ticketUsable(record, nowMs)) {
            throw AppFailure("应用启动票据已过期，请重新打开应用", "expired_launch_ticket")
        }
        return PreparedAppLaunch(record, entry, ticket)
    }

    /**
     * Verify every Set-Cookie is an `xg_app_*` cookie scoped to the app's own
     * path prefix under the current node base path and carries no explicit
     * Domain override. Raw values are returned unchanged for the WebView
     * CookieManager.
     */
    fun validateCookies(setCookies: List<String>, pathPrefix: String, origin: String): List<String> {
        if (setCookies.isEmpty()) {
            throw AppFailure("应用未返回会话 Cookie", "missing_app_cookie")
        }
        val originPath = (origin.trim().toHttpUrlOrNull()?.encodedPath ?: "/").trimEnd('/')
        val expectedPath = "$originPath$pathPrefix"
        for (raw in setCookies) {
            if (raw.isBlank() || !raw.contains('=')) {
                throw AppFailure("应用会话 Cookie 无效", "invalid_app_cookie")
            }
            val pair = raw.substringBefore(';')
            val name = pair.substringBefore('=').trim()
            if (!name.startsWith("xg_app_") || name.length <= "xg_app_".length) {
                throw AppFailure("应用会话 Cookie 无效", "invalid_app_cookie")
            }
            val attrs = raw.split(';').drop(1).map { it.trim() }
            var pathValue: String? = null
            for (attr in attrs) {
                val lower = attr.lowercase()
                if (lower.startsWith("domain=")) {
                    throw AppFailure("应用会话 Cookie 域无效", "invalid_app_cookie")
                }
                if (lower.startsWith("path=")) {
                    pathValue = attr.substringAfter('=')
                }
            }
            if (pathValue != expectedPath) {
                throw AppFailure("应用会话 Cookie 路径不匹配", "invalid_app_cookie")
            }
        }
        return setCookies
    }

    /** Node origin + app entry path with query/fragment removed, for CookieManager.setCookie. */
    fun cookieContextUrl(origin: String, entry: AppEntry): String {
        val pathOnly = entry.relativeUrl.substringBefore('?').substringBefore('#')
        return origin.trimEnd('/') + pathOnly
    }
}

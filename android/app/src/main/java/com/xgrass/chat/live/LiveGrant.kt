package com.xgrass.chat.live

import com.xgrass.chat.cua.ControlPolicy
import com.xgrass.chat.cua.ControlProjection
import java.net.URI

/**
 * Independent Live permissions. Every capability is granted separately:
 * microphone, continuous screen upload, write/代填 and local OCR never imply
 * each other. The grant lives only in memory.
 */
data class LivePermissions(
    val microphone: Boolean = false,
    val continuousScreen: Boolean = false,
    val allowWrites: Boolean = false,
    val allowLocalOcr: Boolean = false,
) {
    val hasAnyMedia: Boolean get() = microphone || continuousScreen

    companion object {
        val READ_ONLY = LivePermissions(microphone = true, continuousScreen = true, allowWrites = false)
        val READ_WRITE = LivePermissions(microphone = true, continuousScreen = true, allowWrites = true)
    }
}

/** Explicit user choices collected before consent. No field is persisted. */
data class LiveGrantDraft(
    val targetPackage: String,
    val backend: String,
    val route: String = ControlProjection.ROUTE_MAIN,
    val browserOrigin: String? = null,
    val destination: String,
    val model: String,
    val durationMs: Long = LiveGrant.DEFAULT_DURATION_MS,
    val permissions: LivePermissions,
) {
    fun validate(): String? {
        val pkg = targetPackage.trim()
        if (pkg != ControlPolicy.ALL_PACKAGES_TOKEN && !ControlPolicy.isEligiblePackage(pkg)) {
            return "APP_NOT_ALLOWED"
        }
        if (backend.trim().lowercase() !in ControlProjection.BACKENDS) return "INVALID_BACKEND"
        val route = route.trim().lowercase()
        if (route != ControlProjection.ROUTE_MAIN && route != ControlProjection.ROUTE_BACKGROUND) {
            return "INVALID_ROUTE"
        }
        if (browserOrigin != null) {
            if (!LiveGrant.isValidBrowserOrigin(browserOrigin, pkg)) return "INVALID_BROWSER_ORIGIN"
        }
        if (destination.trim() !in LiveGrant.ALLOWED_DESTINATIONS) return "INVALID_DESTINATION"
        if (model.trim().isEmpty()) return "INVALID_MODEL"
        if (durationMs !in LiveGrant.ALLOWED_DURATIONS_MS) return "INVALID_DURATION"
        if (!permissions.hasAnyMedia && !permissions.allowWrites) return "NO_CAPABILITY_SELECTED"
        return null
    }
}

/**
 * Phone-exclusive, in-memory Live authorization. Deadline uses a monotonic
 * clock (elapsedRealtime), never wall-clock time. Process recreation never
 * restores a grant.
 */
data class LiveGrant(
    val liveEpoch: Long,
    val backend: String,
    val route: String,
    val targetPackage: String,
    val browserOrigin: String?,
    val destination: String,
    val model: String,
    val permissions: LivePermissions,
    val issuedAtElapsed: Long,
    val deadlineElapsed: Long,
    val ownerTaskId: Long? = null,
) {
    fun remainingMs(nowElapsed: Long): Long = (deadlineElapsed - nowElapsed).coerceAtLeast(0L)

    fun isExpired(nowElapsed: Long): Boolean = nowElapsed >= deadlineElapsed

    companion object {
        const val DEFAULT_DURATION_MS = 10 * 60_000L
        const val ALLOWED_5_MIN_MS = 5 * 60_000L
        const val ALLOWED_10_MIN_MS = 10 * 60_000L
        const val ALLOWED_30_MIN_MS = 30 * 60_000L
        val ALLOWED_DURATIONS_MS = setOf(ALLOWED_5_MIN_MS, ALLOWED_10_MIN_MS, ALLOWED_30_MIN_MS)
        const val DESTINATION_OPENAI_DIRECT = "openai_realtime_direct"
        const val DESTINATION_GATEWAY = "xgrass_live_gateway"
        val ALLOWED_DESTINATIONS = setOf(DESTINATION_OPENAI_DIRECT, DESTINATION_GATEWAY)

        /**
         * Browser source must be a bare HTTPS origin (scheme + host + optional
         * port) and the target must be a real browser package. Same-package
         * cross-site navigation is detected by comparing normalized origins.
         */
        fun isValidBrowserOrigin(origin: String, targetPackage: String): Boolean {
            val pkg = targetPackage.trim()
            if (!BROWSER_PACKAGES.any { pkg == it || pkg.startsWith("$it.") }) return false
            val trimmed = origin.trim()
            if (trimmed.isEmpty() || trimmed != trimmed.lowercase()) return false
            val uri = runCatching { URI(trimmed) }.getOrNull() ?: return false
            if (uri.scheme != "https") return false
            if (uri.userInfo != null || uri.query != null || uri.fragment != null) return false
            if (uri.path != null && uri.path != "" && uri.path != "/") return false
            if (uri.host.isNullOrBlank()) return false
            val port = if (uri.port == -1) 443 else uri.port
            val canonical = "https://${uri.host.lowercase()}" + if (port == 443) "" else ":$port"
            return trimmed == canonical
        }

        /** True only when the current top document origin is the granted one. */
        fun browserSourceMatches(grantedOrigin: String?, currentOrigin: String?): Boolean {
            if (grantedOrigin.isNullOrBlank() || currentOrigin.isNullOrBlank()) return false
            return grantedOrigin.trim() == currentOrigin.trim()
        }

        val BROWSER_PACKAGES = setOf(
            "com.android.chrome",
            "com.chrome.beta",
            "com.chrome.dev",
            "com.chrome.canary",
            "org.chromium.chrome",
            "com.microsoft.emmx",
            "org.mozilla.firefox",
            "org.mozilla.firefox_beta",
            "com.brave.browser",
            "com.sec.android.app.sbrowser",
            "com.quark.browser",
            "com.UCMobile",
            "com.tencent.mtt",
            "com.android.browser",
        )
    }
}

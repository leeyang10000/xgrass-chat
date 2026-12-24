package com.xgrass.chat.data

import java.util.UUID

/**
 * Connection/auth diagnostics. Never records keys, Authorization values,
 * relay tickets, certificate bodies or request/response bodies.
 */
internal object NodeDiag {
    const val REQUEST_ID_HEADER = "X-Xgrass-Request-Id"
    const val TAG = "XgrassNode"

    @Volatile
    var sink: ((String) -> Unit)? = null

    fun requestId(): String = UUID.randomUUID().toString()

    fun redactedHarnessId(id: String?): String {
        val trimmed = id?.trim().orEmpty()
        if (trimmed.isEmpty()) return "-"
        return "…" + trimmed.takeLast(6)
    }

    fun pathTemplate(path: String): String {
        val noQuery = path.substringBefore('?').ifEmpty { "/" }
        val parts = noQuery.split('/').filter { it.isNotEmpty() }
        if (parts.isEmpty()) return "/"
        val keep = when {
            parts[0] != "api" -> 1
            parts.size <= 2 -> parts.size
            parts[1] == "node" -> minOf(3, parts.size)
            else -> 2
        }
        val extra = parts.size > keep
        return "/" + parts.take(keep).joinToString("/") + if (extra) "/*" else ""
    }

    fun logRequest(
        requestId: String,
        method: String,
        path: String,
        phase: RequestPhase,
        attachedAuth: Boolean,
        attachedRelay: Boolean = false,
        status: Int? = null,
        source: ErrorSource? = null,
        code: String? = null,
        durationMs: Long = 0,
        generation: Long? = null,
        attempt: Long? = null,
        harnessId: String? = null,
        entry: String? = null,
    ) {
        val message = buildString {
            append("req=").append(requestId)
            if (attempt != null) append(" attempt=").append(attempt)
            if (generation != null) append(" gen=").append(generation)
            if (entry != null) append(" entry=").append(entry)
            if (harnessId != null) append(" harness=").append(redactedHarnessId(harnessId))
            append(" method=").append(method)
            append(" path=").append(pathTemplate(path))
            append(" phase=").append(phase.name.lowercase())
            append(" authed=").append(attachedAuth)
            append(" relay=").append(attachedRelay)
            append(" status=").append(status?.toString() ?: "-")
            if (source != null) append(" source=").append(source.name.lowercase())
            if (!code.isNullOrBlank()) append(" code=").append(code)
            append(" ms=").append(durationMs)
        }
        emit(message)
    }

    fun logConnect(
        attempt: Long,
        epoch: Long,
        generation: Long?,
        entry: String,
        harnessId: String?,
        stage: String,
        outcome: String,
        status: Int? = null,
        durationMs: Long = 0,
        extra: String? = null,
    ) {
        val message = buildString {
            append("connect attempt=").append(attempt)
            append(" epoch=").append(epoch)
            if (generation != null) append(" gen=").append(generation)
            append(" entry=").append(entry)
            append(" harness=").append(redactedHarnessId(harnessId))
            append(" stage=").append(stage)
            append(" outcome=").append(outcome)
            if (status != null) append(" status=").append(status)
            append(" ms=").append(durationMs)
            if (!extra.isNullOrBlank()) append(' ').append(extra)
        }
        emit(message)
    }

    fun emit(message: String) {
        val safe = sanitize(message)
        sink?.invoke(safe)
        runCatching { android.util.Log.i(TAG, safe) }
    }

    fun sanitize(message: String): String {
        var out = message
        out = Regex("Bearer\\s+\\S+", RegexOption.IGNORE_CASE).replace(out, "Bearer ***")
        out = Regex("x(g|s|ra)_[A-Za-z0-9_-]+").replace(out, "x\$1_***")
        return out
    }
}

package com.xgrass.chat.ui.apps

import android.annotation.SuppressLint
import android.net.Uri
import android.webkit.WebView
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebMessageCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import com.google.gson.JsonObject
import com.xgrass.chat.data.AppUrlPolicy
import com.xgrass.chat.data.Json
import com.xgrass.chat.data.str
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull

/**
 * Trusted main-frame message bridge for built-in Tasks, Library and Knowledge. Uses
 * AndroidX WebKit's addWebMessageListener (never addJavascriptInterface) and
 * validates source origin, main frame, current Tasks UI document, activity
 * state and the per-open generation/openId on every message.
 */
@SuppressLint("RequiresFeature")
class TasksNativeBridge(
    private val expectedOrigin: String,
    private val isStillValid: () -> Boolean,
    private val isActive: () -> Boolean,
    private val onOpenTask: (Int) -> Unit,
    private val onOpenLibrary: (Int) -> Unit = {},
    private val onOpenKnowledge: (String) -> Unit = {},
    private val pendingLibraryTask: () -> Int? = { null },
    private val pendingKnowledgeArtifact: () -> String? = { null },
    private val pathPrefix: String = TASKS_PATH_PREFIX,
) {
    private var webView: WebView? = null
    private var attached = false
    private var replyProxy: JavaScriptReplyProxy? = null
    private var ready = false
    private var lastFocusSeq = 0L

    val available: Boolean
        get() = WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)

    fun attach(view: WebView): Boolean {
        if (!available) return false
        val origin = listenerOrigin(expectedOrigin) ?: return false
        return try {
            WebViewCompat.addWebMessageListener(
                view,
                LISTENER_NAME,
                setOf(origin),
                object : WebViewCompat.WebMessageListener {
                    override fun onPostMessage(
                        webView: WebView,
                        message: WebMessageCompat,
                        sourceOrigin: Uri,
                        isMainFrame: Boolean,
                        proxy: JavaScriptReplyProxy,
                    ) {
                        handle(webView, message, sourceOrigin, isMainFrame, proxy)
                    }
                },
            )
            webView = view
            attached = true
            true
        } catch (_: Throwable) {
            false
        }
    }

    fun detach() {
        val view = webView
        if (view != null && attached) {
            runCatching { WebViewCompat.removeWebMessageListener(view, LISTENER_NAME) }
        }
        webView = null
        attached = false
        replyProxy = null
        ready = false
        lastFocusSeq = 0L
    }

    /** Push active/inactive on ready, foreground/background, detail overlay and back. */
    fun syncActive() {
        val proxy = replyProxy ?: return
        if (!ready || !isStillValid()) return
        val message = Json.obj("type" to "xgrass.tasksActive", "active" to isActive())
        runCatching { proxy.postMessage(message.toString()) }
    }

    fun postJson(message: JsonObject) {
        val proxy = replyProxy ?: return
        if (!ready || !isStillValid()) return
        runCatching { proxy.postMessage(message.toString()) }
    }

    private fun handle(
        view: WebView,
        message: WebMessageCompat,
        sourceOrigin: Uri,
        isMainFrame: Boolean,
        proxy: JavaScriptReplyProxy,
    ) {
        if (!isMainFrame) return
        if (!isStillValid()) return
        if (!sameOrigin(sourceOrigin.toString(), expectedOrigin)) return
        if (!validTasksDocument(view.url)) return
        val text = message.data ?: return
        val payload = Json.parseObject(text) ?: return
        when (payload.str("type")) {
            TYPE_READY -> {
                ready = true
                replyProxy = proxy
                syncActive()
                val taskId = pendingLibraryTask()
                if (taskId != null && taskId > 0) {
                    postJson(Json.obj("type" to TYPE_OPEN_LIBRARY, "taskId" to taskId))
                }
                val artifactId = pendingKnowledgeArtifact()?.trim().orEmpty()
                if (artifactId.isNotEmpty() && validArtifactId(artifactId)) {
                    postJson(
                        Json.obj(
                            "type" to "xgrass.knowledgePendingArtifact",
                            "artifactId" to artifactId,
                        ),
                    )
                }
            }
            TYPE_OPEN_PREVIEW -> {
                if (!ready) return
                if (!isActive()) return
                val taskId = positiveInteger(payload, "taskId", Int.MAX_VALUE.toLong()) ?: return
                val hasFocusSeq = payload.has("focusSeq")
                var focusSeq: Long? = null
                if (hasFocusSeq) {
                    focusSeq = positiveInteger(payload, "focusSeq", MAX_SAFE_INTEGER) ?: return
                }
                if (focusSeq != null) {
                    if (focusSeq <= lastFocusSeq) return
                    lastFocusSeq = focusSeq
                }
                onOpenTask(taskId.toInt())
            }
            TYPE_OPEN_LIBRARY -> {
                if (!ready || !isActive()) return
                if (pathPrefix != TASKS_PATH_PREFIX) return
                val taskId = positiveInteger(payload, "taskId", Int.MAX_VALUE.toLong()) ?: return
                onOpenLibrary(taskId.toInt())
            }
            TYPE_OPEN_KNOWLEDGE -> {
                if (!ready || !isActive()) return
                if (pathPrefix != LIBRARY_PATH_PREFIX) return
                val artifactId = payload.str("artifactId").orEmpty()
                if (!validArtifactId(artifactId)) return
                onOpenKnowledge(artifactId.trim())
            }
            else -> Unit
        }
    }

    private fun validTasksDocument(rawUrl: String?): Boolean =
        isAllowedDocumentUrl(rawUrl, expectedOrigin, pathPrefix)

    private fun sameOrigin(raw: String, expected: String): Boolean {
        val a = raw.toHttpUrlOrNull() ?: return false
        val b = expected.trimEnd('/').toHttpUrlOrNull() ?: return false
        return a.scheme == b.scheme && a.host == b.host && a.port == b.port
    }

    companion object {
        const val LISTENER_NAME = "xgrassTasksNative"
        const val TYPE_READY = "xgrass.tasksReady"
        const val TYPE_ACTIVE = "xgrass.tasksActive"
        const val TYPE_OPEN_PREVIEW = "xgrass.openTaskPreview"
        const val TYPE_OPEN_LIBRARY = "xgrass.openLibraryTask"
        const val TYPE_OPEN_KNOWLEDGE = "xgrass.openKnowledgeImport"
        const val TASKS_PATH_PREFIX = "/apps/release/tasks"
        const val LIBRARY_PATH_PREFIX = "/apps/release/library"
        const val KNOWLEDGE_PATH_PREFIX = "/apps/release/knowledge"
        private const val MAX_SAFE_INTEGER = 9_007_199_254_740_991L
        private val POSITIVE_INT = Regex("^[1-9][0-9]*$")

        fun validArtifactId(raw: String): Boolean = com.xgrass.chat.data.validKnowledgeArtifactId(raw)

        // AndroidX accepts an origin, not a relay base path. The document check below also enforces the path.
        internal fun listenerOrigin(expectedOrigin: String): String? {
            val base = expectedOrigin.toHttpUrlOrNull() ?: return null
            if (base.username.isNotEmpty() || base.password.isNotEmpty() || base.query != null || base.fragment != null) return null
            return base.newBuilder().encodedPath("/").build().toString().removeSuffix("/")
        }

        /** Trusted app document check, shared by Tasks, Library and Knowledge. */
        fun isAllowedDocumentUrl(rawUrl: String?, expectedOrigin: String, pathPrefix: String): Boolean {
            if (rawUrl.isNullOrBlank()) return false
            if (!AppUrlPolicy.isAllowedAbsoluteUrl(rawUrl, expectedOrigin, pathPrefix)) return false
            val url = rawUrl.toHttpUrlOrNull() ?: return false
            val basePath = expectedOrigin.toHttpUrlOrNull()?.encodedPath?.trimEnd('/') ?: return false
            return url.encodedPath.startsWith("$basePath$pathPrefix/ui/")
        }

        /** Strict JSON positive integer: rejects strings, floats, negatives and overflow. */
        fun positiveInteger(obj: JsonObject, name: String, max: Long): Long? {
            val el = obj.get(name) ?: return null
            if (!el.isJsonPrimitive) return null
            val prim = el.asJsonPrimitive
            if (!prim.isNumber) return null
            val raw = prim.asString
            if (!POSITIVE_INT.matches(raw)) return null
            val value = raw.toLongOrNull() ?: return null
            if (value <= 0 || value > max) return null
            return value
        }
    }
}

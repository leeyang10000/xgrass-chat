package com.xgrass.chat.node

import com.google.gson.JsonObject
import com.xgrass.chat.data.Json
import org.json.JSONObject

/** Callbacks from Rust into Kotlin while an embedded node is running. */
interface NativeCallbacks {
    /** Called from a native worker thread; must return quickly and schedule work off-main. */
    fun onControlRequest(hostEpoch: String, requestId: String, requestJson: String)
    fun onControlCancel(hostEpoch: String, requestId: String)
    fun onControlRevoked(hostEpoch: String)
    fun onReleaseTask(hostEpoch: String, grantEpoch: Long, taskId: Long)
}

data class EmbeddedReady(
    val protocolVersion: Int,
    val hostEpoch: String,
    val harnessId: String,
    val origin: String,
    val trustedCertPem: String,
    /** Internal business credential. Never log, render or persist. */
    internal val businessToken: String,
)

sealed interface StartNativeResult {
    data class Ready(val ready: EmbeddedReady) : StartNativeResult
    data class Failed(val error: String) : StartNativeResult
}

/**
 * Thin JNI wrapper for libxgrass_android.so. Loading failure is non-fatal so
 * the existing remote client still works on ABIs without the bundled node lib.
 */
object NativeHostBridge {
    val libraryLoaded: Boolean by lazy {
        runCatching { System.loadLibrary("xgrass_android") }.isSuccess
    }

    @JvmStatic external fun nativeVersion(): Int
    @JvmStatic external fun nativeStart(configJson: String, callbacks: NativeCallbacks): String
    @JvmStatic external fun nativeStop(hostEpoch: String): Boolean
    @JvmStatic external fun nativeUpdateLan(hostEpoch: String, addressesCsv: String): String
    @JvmStatic external fun nativeCancelControlRequest(hostEpoch: String, requestId: String)
    @JvmStatic external fun nativeOnControlState(hostEpoch: String, stateJson: String)
    @JvmStatic external fun nativeOnActionResult(
        hostEpoch: String,
        requestId: String,
        resultJson: String,
        image: ByteArray?,
    )
    @JvmStatic external fun nativeLiveCommand(hostEpoch: String, commandJson: String): String

    fun abiVersion(): Int = if (!libraryLoaded) 0 else runCatching { nativeVersion() }.getOrDefault(0)

    fun start(configJson: String, callbacks: NativeCallbacks): StartNativeResult {
        if (!libraryLoaded) return StartNativeResult.Failed("native_library_unavailable")
        return runCatching { nativeStart(configJson, callbacks) }.fold(
            onSuccess = { raw -> parseStartResponse(raw) },
            onFailure = { error -> StartNativeResult.Failed("native_start_failed: ${error.javaClass.simpleName}") },
        )
    }

    fun stop(hostEpoch: String): Boolean {
        if (!libraryLoaded) return false
        return runCatching { nativeStop(hostEpoch) }.getOrDefault(false)
    }

    fun updateLan(hostEpoch: String, addressesCsv: String): String {
        if (!libraryLoaded) return """{"error":"native_library_unavailable"}"""
        return runCatching { nativeUpdateLan(hostEpoch, addressesCsv) }
            .getOrElse { """{"error":"native_update_lan_failed"}""" }
    }

    fun pushControlState(hostEpoch: String, stateJson: String) {
        if (!libraryLoaded) return
        runCatching { nativeOnControlState(hostEpoch, stateJson) }
    }

    fun cancelControlRequest(hostEpoch: String, requestId: String) {
        if (!libraryLoaded) return
        runCatching { nativeCancelControlRequest(hostEpoch, requestId) }
    }

    fun onActionResult(hostEpoch: String, requestId: String, resultJson: String, image: ByteArray?) {
        if (!libraryLoaded) return
        runCatching { nativeOnActionResult(hostEpoch, requestId, resultJson, image) }
    }

    fun liveCommand(hostEpoch: String, commandJson: String): String {
        if (!libraryLoaded) return """{"ok":false,"code":"native_library_unavailable","message":"native library unavailable"}"""
        return runCatching { nativeLiveCommand(hostEpoch, commandJson) }
            .getOrElse { """{"ok":false,"code":"TOOL_ERROR","message":"native_live_failed"}""" }
    }

    internal fun parseStartResponse(raw: String): StartNativeResult {
        val obj = runCatching { JSONObject(raw) }.getOrNull()
            ?: return StartNativeResult.Failed("invalid_native_response")
        if (!obj.optBoolean("ok", false)) {
            return StartNativeResult.Failed(obj.optString("error").ifBlank { "native_start_failed" })
        }
        val protocol = obj.optInt("protocolVersion", 0)
        val hostEpoch = obj.optString("hostEpoch")
        val harnessId = obj.optString("harnessId")
        val origin = obj.optString("origin")
        val cert = obj.optString("trustedCertPem")
        val token = obj.optString("businessToken")
        if (protocol != 1 || hostEpoch.isBlank() || harnessId.isBlank() ||
            !origin.startsWith("https://127.0.0.1:") || cert.isBlank() || token.isBlank()
        ) {
            return StartNativeResult.Failed("invalid_native_ready_projection")
        }
        return StartNativeResult.Ready(
            EmbeddedReady(
                protocolVersion = protocol,
                hostEpoch = hostEpoch,
                harnessId = harnessId,
                origin = origin,
                trustedCertPem = cert,
                businessToken = token,
            ),
        )
    }
}

/** Safe public view of the running node (never contains credentials). */
data class NodeHostInfo(
    val hostEpoch: String,
    val harnessId: String,
    val origin: String,
)

fun EmbeddedReady.publicInfo(): NodeHostInfo = NodeHostInfo(hostEpoch, harnessId, origin)

fun JsonObject.toPrettyOrNull(): String? = runCatching { com.google.gson.Gson().toJson(this) }.getOrNull()

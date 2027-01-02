package com.xgrass.chat.live

import com.google.gson.JsonObject
import com.google.gson.JsonParser
import com.xgrass.chat.node.NativeHostBridge

/** JNI wrapper for the internal Live CUA entries. Media never crosses this. */
class LiveCuaClient(
    private val hostEpoch: () -> String?,
) : LiveCuaPort {
    override fun begin(liveEpoch: Long, targetPackage: String): Result<JsonObject> =
        command(JsonObject().apply {
            addProperty("op", "begin")
            addProperty("liveEpoch", liveEpoch)
            addProperty("targetPackage", targetPackage)
        })

    override fun invoke(liveEpoch: Long, turnEpoch: Long, callId: String, tool: String, args: JsonObject): Result<JsonObject> =
        command(JsonObject().apply {
            addProperty("op", "invoke")
            addProperty("liveEpoch", liveEpoch)
            addProperty("turnEpoch", turnEpoch)
            addProperty("callId", callId)
            addProperty("tool", tool)
            add("args", args)
        })

    override fun cancel(liveEpoch: Long, reason: String): Result<JsonObject> =
        command(JsonObject().apply {
            addProperty("op", "cancel")
            addProperty("liveEpoch", liveEpoch)
            addProperty("reason", reason)
        })

    override fun end(liveEpoch: Long): Result<JsonObject> =
        command(JsonObject().apply {
            addProperty("op", "end")
            addProperty("liveEpoch", liveEpoch)
        })

    private fun command(body: JsonObject): Result<JsonObject> {
        val epoch = hostEpoch()?.takeIf { it.isNotBlank() }
            ?: return Result.failure(IllegalStateException("node is not running"))
        val raw = NativeHostBridge.liveCommand(epoch, body.toString())
        val obj = runCatching { JsonParser.parseString(raw).asJsonObject }.getOrNull()
            ?: return Result.failure(IllegalStateException("invalid live response"))
        if (obj.get("ok")?.asBoolean == false) {
            val code = obj.get("code")?.asString ?: "TOOL_ERROR"
            val message = obj.get("message")?.asString ?: "live command failed"
            return Result.failure(LiveCuaException(code, message))
        }
        return Result.success(obj.get("data")?.asJsonObject ?: obj)
    }
}

class LiveCuaException(val code: String, override val message: String) : RuntimeException(message)

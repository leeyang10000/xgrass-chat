package com.xgrass.chat.cua

import com.google.gson.JsonArray
import com.google.gson.JsonObject
import com.google.gson.JsonParser

/**
 * Bounded JSON protocol shared by the Shizuku UserService and the local
 * wireless-debug helper. The model never sees these messages: Kotlin fills
 * every identifier and the auxiliary side re-checks them.
 */
object PrivilegedUiProtocol {
    const val VERSION = 1
    const val OP_PING = "ping"
    const val OP_CAPABILITIES = "capabilities"
    const val OP_FOREGROUND = "foreground"
    const val OP_OBSERVE = "observe"
    const val OP_CLICK = "click"
    const val OP_SET_TEXT = "setText"
    const val OP_SCROLL = "scroll"
    const val OP_SWIPE = "swipe"
    const val OP_BACK = "back"
    const val OP_LAUNCH = "launch"
    const val OP_APPS = "apps"
    const val OP_FRAME = "frame"
    const val OP_DISCONNECT = "disconnect"

    val OPS = setOf(
        OP_PING, OP_CAPABILITIES, OP_FOREGROUND, OP_OBSERVE, OP_CLICK,
        OP_SET_TEXT, OP_SCROLL, OP_SWIPE, OP_BACK, OP_LAUNCH, OP_APPS, OP_FRAME, OP_DISCONNECT,
    )

    private val ARG_KEYS = mapOf(
        OP_PING to emptySet(),
        OP_CAPABILITIES to emptySet(),
        OP_FOREGROUND to setOf("displayId"),
        OP_OBSERVE to setOf("displayId"),
        OP_CLICK to setOf("displayId", "ref"),
        OP_SET_TEXT to setOf("displayId", "ref", "text"),
        OP_SCROLL to setOf("displayId", "ref", "direction"),
        OP_SWIPE to setOf("displayId", "direction"),
        OP_BACK to setOf("displayId"),
        OP_LAUNCH to setOf("displayId", "packageName"),
        OP_APPS to emptySet(),
        OP_FRAME to setOf("displayId", "windowId"),
        OP_DISCONNECT to emptySet(),
    )

    private val FORBIDDEN_KEYS = setOf(
        "command", "shell", "clipboard", "host", "uri", "intent", "args",
        "argv", "env", "script", "remote",
    )

    fun parseRequest(raw: String): PrivilegedRequest? {
        val root = runCatching { JsonParser.parseString(raw).asJsonObject }.getOrNull() ?: return null
        val version = root.get("version")?.takeIf { it.isJsonPrimitive }?.asInt ?: return null
        if (version != VERSION) return null
        val op = root.get("op")?.takeIf { it.isJsonPrimitive }?.asString?.trim().orEmpty()
        if (op !in OPS) return null
        if (root.keySet().any { it in FORBIDDEN_KEYS }) return null
        val args = root.get("args")?.takeIf { it.isJsonObject }?.asJsonObject ?: JsonObject()
        val allowed = ARG_KEYS[op].orEmpty()
        if (args.keySet().any { it !in allowed || it in FORBIDDEN_KEYS }) return null
        val backend = root.get("backend")?.takeIf { it.isJsonPrimitive }?.asString?.trim().orEmpty()
        val backendEpoch = root.get("backendEpoch")?.takeIf { it.isJsonPrimitive }?.asLong ?: return null
        val displayId = args.get("displayId")?.takeIf { it.isJsonPrimitive }?.asInt
            ?: root.get("displayId")?.takeIf { it.isJsonPrimitive }?.asInt
            ?: 0
        return PrivilegedRequest(
            op = op,
            backend = backend,
            backendEpoch = backendEpoch,
            displayId = displayId,
            ref = args.str("ref"),
            text = args.str("text"),
            direction = args.str("direction"),
            packageName = args.str("packageName"),
            windowId = args.get("windowId")?.takeIf { it.isJsonPrimitive }?.asInt,
        )
    }

    fun encodeRequest(
        op: String,
        backend: String,
        backendEpoch: Long,
        displayId: Int = 0,
        ref: String? = null,
        text: String? = null,
        direction: String? = null,
        packageName: String? = null,
        windowId: Int? = null,
    ): String {
        val args = JsonObject()
        args.addProperty("displayId", displayId)
        if (!ref.isNullOrBlank()) args.addProperty("ref", ref)
        if (text != null) args.addProperty("text", text)
        if (!direction.isNullOrBlank()) args.addProperty("direction", direction)
        if (!packageName.isNullOrBlank()) args.addProperty("packageName", packageName)
        if (windowId != null) args.addProperty("windowId", windowId)
        return JsonObject().apply {
            addProperty("version", VERSION)
            addProperty("op", op)
            addProperty("backend", backend)
            addProperty("backendEpoch", backendEpoch)
            add("args", args)
        }.toString()
    }

    fun encodeOk(data: JsonObject = JsonObject()): String = JsonObject().apply {
        addProperty("ok", true)
        add("data", data)
    }.toString()

    fun encodeError(code: String, message: String): String = JsonObject().apply {
        addProperty("ok", false)
        addProperty("code", code)
        addProperty("message", message)
    }.toString()

    fun parseResponse(raw: String): PrivilegedResponse {
        val root = runCatching { JsonParser.parseString(raw).asJsonObject }.getOrNull()
            ?: return PrivilegedResponse(ok = false, code = "BACKEND_UNAVAILABLE", message = "invalid helper response")
        val ok = root.get("ok")?.takeIf { it.isJsonPrimitive }?.asBoolean == true
        return PrivilegedResponse(
            ok = ok,
            code = root.get("code")?.takeIf { it.isJsonPrimitive }?.asString,
            message = root.get("message")?.takeIf { it.isJsonPrimitive }?.asString,
            data = root.get("data")?.takeIf { it.isJsonObject }?.asJsonObject,
        )
    }

    fun encodeWindow(info: WindowInfo, handles: Map<String, PrivilegedNodeHandle>): JsonObject {
        val elements = JsonArray()
        fun visit(node: WindowNode) {
            val handle = node.handle as? PrivilegedNodeHandle
            val obj = JsonObject().apply {
                addProperty("role", node.role)
                if (!node.text.isNullOrBlank() && !node.password) addProperty("text", node.text)
                if (!node.description.isNullOrBlank() && !node.password) addProperty("description", node.description)
                addProperty("editable", node.editable)
                addProperty("clickable", node.clickable)
                addProperty("scrollable", node.scrollable)
                addProperty("enabled", node.enabled)
                addProperty("password", node.password)
                add("bounds", JsonArray().apply { node.bounds.take(4).forEach { add(it) } })
                add("actions", JsonArray().apply { node.actions.forEach { add(it) } })
                if (handle != null) addProperty("ref", handle.ref)
                val children = JsonArray()
                node.children.forEach { child ->
                    visit(child)
                    // children encoded depth-first into the same array? keep tree:
                }
            }
            val children = JsonArray()
            node.children.forEach { child ->
                children.add(encodeNode(child))
            }
            obj.add("children", children)
            elements.add(obj)
        }
        val root = info.root?.let { encodeNode(it) }
        return JsonObject().apply {
            addProperty("packageName", info.packageName)
            addProperty("windowId", info.windowId)
            addProperty("truncated", info.truncated)
            add("bounds", JsonArray().apply { info.bounds.take(4).forEach { add(it) } })
            if (root != null) add("root", root) else add("root", com.google.gson.JsonNull.INSTANCE)
        }
    }

    fun encodeNode(node: WindowNode): JsonObject = JsonObject().apply {
        val handle = node.handle as? PrivilegedNodeHandle
        addProperty("role", node.role)
        if (!node.text.isNullOrBlank() && !node.password) addProperty("text", node.text)
        if (!node.description.isNullOrBlank() && !node.password) addProperty("description", node.description)
        addProperty("editable", node.editable)
        addProperty("clickable", node.clickable)
        addProperty("scrollable", node.scrollable)
        addProperty("enabled", node.enabled)
        addProperty("password", node.password)
        add("bounds", JsonArray().apply { node.bounds.take(4).forEach { add(it) } })
        add("actions", JsonArray().apply { node.actions.forEach { add(it) } })
        if (handle != null) addProperty("ref", handle.ref)
        add("children", JsonArray().apply { node.children.forEach { add(encodeNode(it)) } })
    }

    fun decodeWindow(data: JsonObject, backend: String, backendEpoch: Long, displayId: Int, clock: () -> Long, ttlMs: Long): WindowInfo? {
        val pkg = data.get("packageName")?.takeIf { it.isJsonPrimitive }?.asString?.trim().orEmpty()
        val windowId = data.get("windowId")?.takeIf { it.isJsonPrimitive }?.asInt ?: return null
        if (pkg.isEmpty()) return null
        val truncated = data.get("truncated")?.takeIf { it.isJsonPrimitive }?.asBoolean == true
        val bounds = data.get("bounds")?.takeIf { it.isJsonArray }?.asJsonArray?.mapNotNull {
            if (it.isJsonPrimitive) runCatching { it.asInt }.getOrNull() else null
        } ?: emptyList()
        val rootEl = data.get("root")?.takeIf { it.isJsonObject }?.asJsonObject
        val expires = clock() + ttlMs
        val root = rootEl?.let { decodeNode(it, backend, backendEpoch, displayId, pkg, windowId, expires) }
        return WindowInfo(pkg, windowId, root, truncated, bounds)
    }

    fun decodeNode(
        obj: JsonObject,
        backend: String,
        backendEpoch: Long,
        displayId: Int,
        packageName: String,
        windowId: Int,
        expiresAtElapsed: Long,
    ): WindowNode {
        val role = obj.str("role") ?: "View"
        val password = obj.get("password")?.takeIf { it.isJsonPrimitive }?.asBoolean == true
        val editable = obj.get("editable")?.takeIf { it.isJsonPrimitive }?.asBoolean == true
        val clickable = obj.get("clickable")?.takeIf { it.isJsonPrimitive }?.asBoolean == true
        val scrollable = obj.get("scrollable")?.takeIf { it.isJsonPrimitive }?.asBoolean == true
        val enabled = obj.get("enabled")?.takeIf { it.isJsonPrimitive }?.asBoolean != false
        val bounds = obj.get("bounds")?.takeIf { it.isJsonArray }?.asJsonArray?.mapNotNull {
            if (it.isJsonPrimitive) runCatching { it.asInt }.getOrNull() else null
        } ?: listOf(0, 0, 0, 0)
        val actions = obj.get("actions")?.takeIf { it.isJsonArray }?.asJsonArray?.mapNotNull {
            if (it.isJsonPrimitive) it.asString else null
        } ?: emptyList()
        val ref = obj.str("ref")
        val handle = if (!ref.isNullOrBlank()) PrivilegedNodeHandle(
            backend = backend,
            backendEpoch = backendEpoch,
            displayId = displayId,
            packageName = packageName,
            windowId = windowId,
            ref = ref,
            expiresAtElapsed = expiresAtElapsed,
            allowedActions = buildSet {
                if (clickable) add("click")
                if (editable) add("setText")
                if (scrollable) add("scroll")
            },
        ) else null
        val children = obj.get("children")?.takeIf { it.isJsonArray }?.asJsonArray?.mapNotNull {
            it.takeIf { child -> child.isJsonObject }?.asJsonObject?.let { child ->
                decodeNode(child, backend, backendEpoch, displayId, packageName, windowId, expiresAtElapsed)
            }
        } ?: emptyList()
        return WindowNode(
            handle = handle,
            role = role,
            text = if (password) null else obj.str("text"),
            description = if (password) null else obj.str("description"),
            editable = editable,
            clickable = clickable,
            scrollable = scrollable,
            enabled = enabled,
            password = password,
            bounds = bounds,
            actions = actions,
            children = children,
        )
    }

    private fun JsonObject.str(key: String): String? =
        get(key)?.takeIf { it.isJsonPrimitive }?.asString?.takeIf { it.isNotBlank() }
}

data class PrivilegedRequest(
    val op: String,
    val backend: String,
    val backendEpoch: Long,
    val displayId: Int,
    val ref: String?,
    val text: String?,
    val direction: String?,
    val packageName: String?,
    val windowId: Int?,
)

data class PrivilegedResponse(
    val ok: Boolean,
    val code: String? = null,
    val message: String? = null,
    val data: JsonObject? = null,
)

package com.xgrass.chat.cua

import com.google.gson.JsonArray
import com.google.gson.JsonElement
import com.google.gson.JsonNull
import com.google.gson.JsonObject
import com.google.gson.JsonParser

data class AppEntry(val packageName: String, val label: String)

data class WindowIdentity(val packageName: String, val windowId: Int)

data class WindowNode(
    val handle: Any? = null,
    val role: String,
    val text: String? = null,
    val description: String? = null,
    val editable: Boolean = false,
    val clickable: Boolean = false,
    val scrollable: Boolean = false,
    val enabled: Boolean = true,
    val password: Boolean = false,
    val bounds: List<Int> = listOf(0, 0, 0, 0),
    val actions: List<String> = emptyList(),
    val children: List<WindowNode> = emptyList(),
)

data class WindowInfo(
    val packageName: String,
    val windowId: Int,
    val root: WindowNode?,
    val truncated: Boolean = false,
)

enum class LaunchOutcome { LAUNCHED, BLOCKED_BACKGROUND, FAILED }

/** Platform seam implemented by XgrassAccessibilityService and faked in JVM tests. */
interface ControlPlatform {
    fun accessibilityBound(): Boolean
    fun foregroundIdentity(): WindowIdentity?
    /** Only called after the executor validated the active grant and target package. */
    fun readActiveWindow(): WindowInfo?
    fun click(node: WindowNode): Boolean
    fun setText(node: WindowNode, text: String): Boolean
    fun scroll(node: WindowNode?, direction: String): Boolean
    fun swipe(direction: String): Boolean
    fun back(): Boolean
    fun launchPackage(packageName: String): LaunchOutcome
    fun launchableApps(): List<AppEntry>
    fun apiLevel(): Int
    /** API 34+ takeScreenshotOfWindow; null when unavailable/refused. Never falls back to full screen. */
    fun takeWindowScreenshot(windowId: Int): ByteArray?
}

data class ControlResponse(
    val requestId: String,
    val resultJson: String,
    val image: ByteArray? = null,
)

/**
 * Pure execution engine for phone control actions. All requests are validated
 * against the authoritative [ControlSession] and the accessibility platform.
 * No request is dispatched and no window is read when authorization is absent.
 */
class ControlExecutor(
    private val session: ControlSession,
    private val platform: ControlPlatform,
    private val hostEpochProvider: () -> String?,
    private val clock: () -> Long,
) {
    private val lock = Any()
    private var currentTaskId: Long? = null
    private var currentTaskGrantEpoch: Long = 0L
    private var snapshot: Snapshot? = null
    private var snapshotSeq = 0L
    /// Tasks whose lease was terminated by revocation/expiry can never borrow a later grant.
    private val blockedTaskIds = LinkedHashSet<Long>()

    private data class Snapshot(
        val id: String,
        val taskId: Long,
        val grantEpoch: Long,
        val packageName: String,
        val windowId: Int,
        val elements: Map<String, WindowNode>,
    )

    private val allowedOps = setOf(
        "list_apps", "launch_app", "get_window_state", "click", "type_text",
        "scroll", "swipe", "back",
    )
    private val allowedArgKeys = mapOf(
        "list_apps" to emptySet(),
        "launch_app" to setOf("package"),
        "get_window_state" to setOf("include_screenshot"),
        "click" to setOf("element_token"),
        "type_text" to setOf("element_token", "text"),
        "scroll" to setOf("element_token", "direction"),
        "swipe" to setOf("direction"),
        "back" to emptySet(),
    )
    private val directions = setOf("up", "down", "left", "right")

    fun invalidateForGrantChange() {
        synchronized(lock) {
            currentTaskId?.let { blockedTaskIds.add(it) }
            if (blockedTaskIds.size > 512) {
                val first = blockedTaskIds.firstOrNull()
                if (first != null) blockedTaskIds.remove(first)
            }
            snapshot = null
            currentTaskId = null
            currentTaskGrantEpoch = 0L
        }
    }

    fun releaseTask(taskId: Long, grantEpoch: Long? = null) {
        synchronized(lock) {
            if (currentTaskId == taskId && (grantEpoch == null || currentTaskGrantEpoch == grantEpoch)) {
                currentTaskId = null
                currentTaskGrantEpoch = 0L
            }
            if (snapshot?.taskId == taskId) snapshot = null
        }
    }

    /** Called on window/content changes; never reads or caches the tree itself. */
    fun invalidateWindow() {
        synchronized(lock) { snapshot = null }
    }

    /** Test/UI introspection: number of cached snapshots (0 or 1). */
    fun cachedSnapshotCount(): Int = synchronized(lock) { if (snapshot == null) 0 else 1 }

    fun handleRequest(expectedHostEpoch: String?, requestJson: String): ControlResponse {
        val requestId = runCatching {
            JsonParser.parseString(requestJson).asJsonObject.get("requestId")?.asString
        }.getOrNull().orEmpty()
        return synchronized(lock) {
            try {
                process(expectedHostEpoch, requestId, requestJson)
            } catch (e: Throwable) {
                failure(requestId, "TOOL_ERROR", "action failed: ${e.javaClass.simpleName}")
            }
        }
    }

    private fun process(expectedHostEpoch: String?, requestId: String, requestJson: String): ControlResponse {
        val root = runCatching { JsonParser.parseString(requestJson).asJsonObject }.getOrNull()
            ?: return failure(requestId, "TOOL_ERROR", "invalid request JSON")
        val version = root.optInt("version", -1)
        if (version != 1) return failure(requestId, "TOOL_ERROR", "unsupported bridge version")
        val reqId = root.optString("requestId")
        if (reqId.isBlank()) return failure(requestId, "TOOL_ERROR", "missing requestId")
        val op = root.optString("op")
        if (op !in allowedOps) return failure(reqId, "CONTROL_NOT_GRANTED", "operation is not allowed")
        val args = root.get("args")?.takeIf { it.isJsonObject }?.asJsonObject ?: JsonObject()
        val allowedKeys = allowedArgKeys[op].orEmpty()
        if (args.keySet().any { it !in allowedKeys }) {
            return failure(reqId, "TOOL_ERROR", "unexpected argument")
        }
        val requestHostEpoch = root.optString("hostEpoch")
        val expected = expectedHostEpoch?.takeIf { it.isNotBlank() }
        if (expected == null || requestHostEpoch != expected) {
            return failure(reqId, "CONTROL_NOT_GRANTED", "host instance no longer matches")
        }
        val requestGrantEpoch = root.optLong("grantEpoch", -1L)
        val requestTaskId = root.optLong("taskId", -1L)
        if (requestTaskId <= 0L) return failure(reqId, "CONTROL_NOT_GRANTED", "invalid task identity")
        if (requestTaskId in blockedTaskIds) {
            return failure(reqId, "CONTROL_EXPIRED", "该任务持有的旧授权已失效，不能借用新的授权")
        }

        // 1) Authorization check happens before any platform read/action.
        val projection = session.tick()
        if (!projection.accessibilityBound || !platform.accessibilityBound()) {
            session.refreshAccessibility(false)
            session.revoke("accessibility_unbound")
            return failure(reqId, "ACCESSIBILITY_UNAVAILABLE", "无障碍服务不可用，请在系统设置中重新启用")
        }
        if (projection.state == ControlProjection.STATE_EXPIRED) {
            return failure(reqId, "CONTROL_EXPIRED", "限时控制授权已过期，请手机持有人重新授权")
        }
        if (!projection.isActive) {
            return failure(reqId, "CONTROL_NOT_GRANTED", "手机持有人尚未授权")
        }
        if (requestGrantEpoch != projection.grantEpoch) {
            return failure(reqId, "CONTROL_EXPIRED", "应用授权已变更，旧任务不能借用新授权")
        }
        // 2) Single task lease (Rust holds one too; Kotlin re-verifies).
        val leasedTask = currentTaskId
        if (leasedTask != null && leasedTask != requestTaskId) {
            return failure(reqId, "CONTROL_BUSY", "另一任务正在使用手机控制")
        }
        if (leasedTask == null) {
            currentTaskId = requestTaskId
            currentTaskGrantEpoch = projection.grantEpoch
        } else if (currentTaskGrantEpoch != projection.grantEpoch) {
            return failure(reqId, "CONTROL_EXPIRED", "应用授权已更新，旧任务不能继续")
        }

        val response = when (op) {
            "list_apps" -> listApps(reqId, projection)
            "launch_app" -> launchApp(reqId, projection, args)
            "get_window_state" -> getWindowState(reqId, projection, requestTaskId, args)
            "click" -> click(reqId, projection, requestTaskId, args)
            "type_text" -> typeText(reqId, projection, requestTaskId, args)
            "scroll" -> scroll(reqId, projection, requestTaskId, args)
            "swipe" -> swipe(reqId, projection, requestTaskId, args)
            "back" -> back(reqId, projection, requestTaskId)
            else -> failure(reqId, "CONTROL_NOT_GRANTED", "operation is not allowed")
        }
        return response
    }

    private fun listApps(requestId: String, projection: ControlProjection): ControlResponse {
        val packages = projection.packages.toSet()
        val apps = platform.launchableApps()
            .filter { it.packageName in packages && ControlPolicy.isEligiblePackage(it.packageName) }
            .sortedBy { it.label.lowercase() }
        val array = JsonArray()
        apps.forEach { entry ->
            array.add(JsonObject().apply {
                addProperty("package", entry.packageName)
                addProperty("name", entry.label)
            })
        }
        return success(requestId, JsonObject().apply { add("apps", array) })
    }

    private fun launchApp(requestId: String, projection: ControlProjection, args: JsonObject): ControlResponse {
        val pkg = args.get("package")?.takeIf { it.isJsonPrimitive }?.asString?.trim().orEmpty()
        if (pkg.isEmpty()) return failure(requestId, "TOOL_ERROR", "package is required")
        if (!ControlPolicy.isEligiblePackage(pkg) || pkg !in projection.packages) {
            return failure(requestId, "APP_NOT_ALLOWED", "应用不在本次授权范围内")
        }
        // Authorization could change while deciding; recheck before action.
        val latest = session.tick()
        if (!latest.isActive || latest.grantEpoch != projection.grantEpoch) {
            return failure(requestId, "CONTROL_EXPIRED", "授权已失效")
        }
        val outcome = platform.launchPackage(pkg)
        snapshot = null
        return when (outcome) {
            LaunchOutcome.LAUNCHED -> success(requestId, JsonObject().apply {
                addProperty("package", pkg)
                addProperty("launched", true)
            })
            LaunchOutcome.BLOCKED_BACKGROUND -> failure(
                requestId,
                "USER_ACTION_REQUIRED",
                "Android 不允许后台启动该应用，请手机持有人手动打开它。",
            )
            LaunchOutcome.FAILED -> failure(
                requestId,
                "USER_ACTION_REQUIRED",
                "无法通过标准启动入口打开该应用，请手机持有人手动打开。",
            )
        }
    }

    private sealed interface WindowRead {
        data class Ok(val info: WindowInfo, val identity: WindowIdentity) : WindowRead
        data class Err(val response: ControlResponse) : WindowRead
    }

    private fun readAllowedWindow(
        requestId: String,
        projection: ControlProjection,
    ): WindowRead {
        val identity = platform.foregroundIdentity()
            ?: return WindowRead.Err(failure(requestId, "USER_ACTION_REQUIRED", "没有可读取的授权前台窗口"))
        val pkg = identity.packageName
        if (pkg in ControlPolicy.SYSTEM_BLOCKED_PACKAGES) {
            return if (pkg == "com.xgrass.chat") {
                WindowRead.Err(failure(requestId, "APP_NOT_ALLOWED", "不能自动操作 Xgrass 自身"))
            } else {
                WindowRead.Err(failure(requestId, "SENSITIVE_UI", "当前是系统界面，需要人工处理"))
            }
        }
        if (!ControlPolicy.isEligiblePackage(pkg) || pkg !in projection.packages) {
            return WindowRead.Err(failure(requestId, "APP_NOT_ALLOWED", "当前前台应用不在本次授权范围内"))
        }
        val info = platform.readActiveWindow()
            ?: return WindowRead.Err(failure(requestId, "WINDOW_CHANGED", "窗口已变化，请重新观察"))
        if (info.packageName != pkg || info.windowId != identity.windowId) {
            return WindowRead.Err(failure(requestId, "WINDOW_CHANGED", "窗口已变化，请重新观察"))
        }
        // Re-verify authorization and foreground identity after the async read.
        val latest = session.tick()
        if (!latest.isActive || latest.grantEpoch != projection.grantEpoch) {
            return WindowRead.Err(failure(requestId, "CONTROL_EXPIRED", "读取期间授权已失效"))
        }
        val after = platform.foregroundIdentity()
        if (after != identity) {
            return WindowRead.Err(failure(requestId, "WINDOW_CHANGED", "读取期间窗口已变化，请重新观察"))
        }
        return WindowRead.Ok(info, identity)
    }

    private fun getWindowState(
        requestId: String,
        projection: ControlProjection,
        taskId: Long,
        args: JsonObject,
    ): ControlResponse {
        val includeScreenshot = args.get("include_screenshot")?.takeIf { it.isJsonPrimitive }?.asBoolean == true
        val read = when (val result = readAllowedWindow(requestId, projection)) {
            is WindowRead.Err -> return result.response
            is WindowRead.Ok -> result
        }
        val identity = read.identity
        val info = read.info
        snapshotSeq += 1
        val snapshotId = "s$snapshotSeq"
        val tokens = LinkedHashMap<String, WindowNode>()
        val elements = JsonArray()
        var bytesBudget = 48_000
        var truncated = info.truncated
        var hasPassword = false

        fun visit(node: WindowNode, depth: Int) {
            if (elements.size() >= MAX_ELEMENTS || depth > MAX_DEPTH) {
                truncated = true
                return
            }
            if (node.password) hasPassword = true
            val text = if (node.password) null else {
                (node.text?.takeIf { it.isNotBlank() } ?: node.description?.takeIf { it.isNotBlank() })
                    ?.trim()?.take(MAX_TEXT_CHARS)
            }
            val actions = buildList {
                if (node.clickable && !node.password) add("click")
                if (node.editable && !node.password) add("setText")
                if (node.scrollable) add("scroll")
            }
            val meaningful = text != null || actions.isNotEmpty() || node.password
            if (meaningful) {
                val token = "$snapshotId:${tokens.size + 1}"
                val element = JsonObject().apply {
                    addProperty("elementToken", token)
                    addProperty("role", if (node.password) "PasswordField" else node.role)
                    if (text != null) addProperty("text", text)
                    add("actions", JsonArray().apply { actions.forEach { add(it) } })
                    add("bounds", JsonArray().apply { node.bounds.take(4).forEach { add(it) } })
                    if (!node.enabled) addProperty("enabled", false)
                }
                val lineBytes = element.toString().toByteArray().size
                if (lineBytes > bytesBudget) {
                    truncated = true
                    return
                }
                bytesBudget -= lineBytes
                tokens[token] = node
                elements.add(element)
            }
            for (child in node.children) {
                if (elements.size() >= MAX_ELEMENTS) {
                    truncated = true
                    break
                }
                visit(child, depth + 1)
            }
        }
        info.root?.let { visit(it, 0) }
        snapshot = Snapshot(snapshotId, taskId, projection.grantEpoch, identity.packageName, identity.windowId, tokens)

        val data = JsonObject().apply {
            addProperty("package", identity.packageName)
            addProperty("windowId", identity.windowId)
            addProperty("snapshotId", snapshotId)
            add("elements", elements)
            addProperty("truncated", truncated)
        }
        var image: ByteArray? = null
        if (includeScreenshot) {
            val unavailable = when {
                !projection.allowScreenshot -> "not_allowed"
                platform.apiLevel() < 34 -> "api_unsupported"
                hasPassword -> "sensitive"
                else -> null
            }
            if (unavailable != null) {
                data.addProperty("screenshotUnavailable", unavailable)
            } else {
                // Recheck authorization before requesting image bytes.
                val latest = session.tick()
                if (!latest.isActive || latest.grantEpoch != projection.grantEpoch) {
                    return failure(requestId, "CONTROL_EXPIRED", "截图前授权已失效")
                }
                val bytes = runCatching { platform.takeWindowScreenshot(identity.windowId) }.getOrNull()
                if (bytes != null && bytes.isNotEmpty() && bytes.size <= MAX_SCREENSHOT_BYTES) {
                    image = bytes
                    data.addProperty("screenshot", true)
                } else {
                    data.addProperty("screenshotUnavailable", "capture_failed")
                }
            }
        }
        return ControlResponse(requestId, successJson(requestId, data), image)
    }

    private fun validateToken(
        requestId: String,
        projection: ControlProjection,
        taskId: Long,
        token: String,
    ): Pair<WindowNode?, ControlResponse?> {
        val snap = snapshot
        if (snap == null) {
            return null to failure(requestId, "STALE_ELEMENT", "没有有效快照，请先观察窗口")
        }
        if (snap.taskId != taskId || snap.grantEpoch != projection.grantEpoch) {
            return null to failure(requestId, "STALE_ELEMENT", "快照不属于当前授权或任务")
        }
        val node = if (token.startsWith("${snap.id}:")) snap.elements[token] else null
        if (node == null) {
            return null to failure(requestId, "STALE_ELEMENT", "元素令牌已失效，请重新观察窗口")
        }
        val identity = platform.foregroundIdentity()
        if (identity == null || identity.packageName != snap.packageName || identity.windowId != snap.windowId) {
            snapshot = null
            return null to failure(requestId, "WINDOW_CHANGED", "窗口已变化，请重新观察")
        }
        val latest = session.tick()
        if (!latest.isActive || latest.grantEpoch != projection.grantEpoch) {
            return null to failure(requestId, "CONTROL_EXPIRED", "授权已失效")
        }
        return node to null
    }

    private fun click(
        requestId: String,
        projection: ControlProjection,
        taskId: Long,
        args: JsonObject,
    ): ControlResponse {
        val token = args.get("element_token")?.takeIf { it.isJsonPrimitive }?.asString.orEmpty()
        if (token.isBlank()) return failure(requestId, "TOOL_ERROR", "element_token is required")
        val (node, error) = validateToken(requestId, projection, taskId, token)
        if (error != null || node == null) return error!!
        if (node.password) return failure(requestId, "SENSITIVE_UI", "密码控件需要人工输入")
        if (!node.enabled || !node.clickable) {
            return failure(requestId, "STALE_ELEMENT", "该元素当前不可点击，请重新观察")
        }
        val ok = platform.click(node)
        snapshot = null
        return if (ok) success(requestId, JsonObject().apply { addProperty("clicked", true) })
        else failure(requestId, "USER_ACTION_REQUIRED", "系统未接受点击，请重新观察或人工接管")
    }

    private fun typeText(
        requestId: String,
        projection: ControlProjection,
        taskId: Long,
        args: JsonObject,
    ): ControlResponse {
        val token = args.get("element_token")?.takeIf { it.isJsonPrimitive }?.asString.orEmpty()
        val text = args.get("text")?.takeIf { it.isJsonPrimitive }?.asString
            ?: return failure(requestId, "TOOL_ERROR", "text is required")
        if (text.length > 20_000) return failure(requestId, "TOOL_ERROR", "text is too long")
        if (token.isBlank()) return failure(requestId, "TOOL_ERROR", "element_token is required")
        val (node, error) = validateToken(requestId, projection, taskId, token)
        if (error != null || node == null) return error!!
        if (node.password) return failure(requestId, "SENSITIVE_UI", "禁止自动填写密码控件")
        if (!node.editable) return failure(requestId, "STALE_ELEMENT", "目标不是可编辑控件，请重新观察")
        val ok = platform.setText(node, text)
        snapshot = null
        return if (ok) success(requestId, JsonObject().apply {
            addProperty("replaced", true)
            addProperty("length", text.length)
        }) else failure(requestId, "USER_ACTION_REQUIRED", "系统未接受文本输入，请重新观察或人工接管")
    }

    private fun scroll(
        requestId: String,
        projection: ControlProjection,
        taskId: Long,
        args: JsonObject,
    ): ControlResponse {
        val direction = args.get("direction")?.takeIf { it.isJsonPrimitive }?.asString.orEmpty()
        if (direction !in directions) return failure(requestId, "TOOL_ERROR", "invalid direction")
        val snap = snapshot ?: return failure(requestId, "STALE_ELEMENT", "请先观察窗口")
        var node: WindowNode? = null
        val token = args.get("element_token")?.takeIf { it.isJsonPrimitive }?.asString
        if (!token.isNullOrBlank()) {
            val result = validateToken(requestId, projection, taskId, token)
            if (result.second != null) return result.second!!
            node = result.first
        } else {
            if (snap.taskId != taskId || snap.grantEpoch != projection.grantEpoch) {
                return failure(requestId, "STALE_ELEMENT", "快照不属于当前授权或任务")
            }
            val identity = platform.foregroundIdentity()
            if (identity == null || identity.packageName != snap.packageName || identity.windowId != snap.windowId) {
                snapshot = null
                return failure(requestId, "WINDOW_CHANGED", "窗口已变化，请重新观察")
            }
        }
        val ok = platform.scroll(node, direction)
        snapshot = null
        return if (ok) success(requestId, JsonObject().apply { addProperty("scrolled", direction) })
        else failure(requestId, "USER_ACTION_REQUIRED", "无法滚动目标窗口，请重新观察")
    }

    private fun swipe(
        requestId: String,
        projection: ControlProjection,
        taskId: Long,
        args: JsonObject,
    ): ControlResponse {
        val direction = args.get("direction")?.takeIf { it.isJsonPrimitive }?.asString.orEmpty()
        if (direction !in directions) return failure(requestId, "TOOL_ERROR", "invalid direction")
        val snap = snapshot ?: return failure(requestId, "STALE_ELEMENT", "请先观察窗口")
        if (snap.taskId != taskId || snap.grantEpoch != projection.grantEpoch) {
            return failure(requestId, "STALE_ELEMENT", "快照不属于当前授权或任务")
        }
        val identity = platform.foregroundIdentity()
        if (identity == null || identity.packageName != snap.packageName || identity.windowId != snap.windowId) {
            snapshot = null
            return failure(requestId, "WINDOW_CHANGED", "窗口已变化，请重新观察")
        }
        val ok = platform.swipe(direction)
        snapshot = null
        return if (ok) success(requestId, JsonObject().apply { addProperty("swiped", direction) })
        else failure(requestId, "USER_ACTION_REQUIRED", "无法在当前授权窗口内滑动")
    }

    private fun back(
        requestId: String,
        projection: ControlProjection,
        taskId: Long,
    ): ControlResponse {
        val snap = snapshot
        val identity = platform.foregroundIdentity()
            ?: return failure(requestId, "USER_ACTION_REQUIRED", "没有授权前台窗口")
        if (identity.packageName in ControlPolicy.SYSTEM_BLOCKED_PACKAGES || identity.packageName !in projection.packages) {
            return failure(requestId, "APP_NOT_ALLOWED", "当前前台窗口不在授权范围内")
        }
        if (snap != null && snap.packageName != identity.packageName) {
            snapshot = null
            return failure(requestId, "WINDOW_CHANGED", "窗口已变化，请重新观察")
        }
        val latest = session.tick()
        if (!latest.isActive || latest.grantEpoch != projection.grantEpoch) {
            return failure(requestId, "CONTROL_EXPIRED", "授权已失效")
        }
        val ok = platform.back()
        snapshot = null
        return if (ok) success(requestId, JsonObject().apply { addProperty("back", true) })
        else failure(requestId, "USER_ACTION_REQUIRED", "系统未接受返回操作")
    }

    private fun success(requestId: String, data: JsonObject): ControlResponse =
        ControlResponse(requestId, successJson(requestId, data))

    private fun successJson(requestId: String, data: JsonObject): String =
        JsonObject().apply {
            addProperty("version", 1)
            addProperty("requestId", requestId)
            addProperty("ok", true)
            add("code", JsonNull.INSTANCE)
            add("message", JsonNull.INSTANCE)
            add("data", data)
        }.toString()

    private fun failure(requestId: String, code: String, message: String): ControlResponse =
        ControlResponse(
            requestId,
            JsonObject().apply {
                addProperty("version", 1)
                addProperty("requestId", requestId)
                addProperty("ok", false)
                addProperty("code", code)
                addProperty("message", message)
                add("data", JsonNull.INSTANCE)
            }.toString(),
        )

    private fun JsonObject.optString(key: String): String =
        get(key)?.takeIf { it.isJsonPrimitive }?.asString.orEmpty()

    private fun JsonObject.optInt(key: String, fallback: Int): Int =
        runCatching { get(key)?.asInt ?: fallback }.getOrDefault(fallback)

    private fun JsonObject.optLong(key: String, fallback: Long): Long =
        runCatching { get(key)?.asLong ?: fallback }.getOrDefault(fallback)

    companion object {
        const val MAX_ELEMENTS = 250
        const val MAX_DEPTH = 12
        const val MAX_TEXT_CHARS = 300
        const val MAX_SCREENSHOT_BYTES = 1_500_000
    }
}

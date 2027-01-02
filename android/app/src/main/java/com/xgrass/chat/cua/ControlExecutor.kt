package com.xgrass.chat.cua

import com.xgrass.chat.live.LiveElementView
import com.xgrass.chat.live.LiveFormPolicy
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
    /** Window bounds in screen pixels [left, top, right, bottom], when known. */
    val bounds: List<Int> = emptyList(),
)

enum class LaunchOutcome { LAUNCHED, BLOCKED_BACKGROUND, FAILED }

/** Platform seam implemented by XgrassAccessibilityService and faked in JVM tests. */
interface ControlPlatform {
    /** Real Android accessibility service binding. Only the accessibility backend requires it. */
    fun accessibilityBound(): Boolean

    /** Backend kind; non-accessibility platforms override this. */
    fun backendKind(): String = ControlProjection.BACKEND_ACCESSIBILITY

    /** Unified backend readiness used by the registry; defaults to accessibility binding. */
    fun ready(): Boolean = accessibilityBound()

    fun foregroundIdentity(): WindowIdentity?
    /** Only called after the executor validated the active grant and target package. */
    fun readActiveWindow(): WindowInfo?
    fun click(node: WindowNode): Boolean
    fun setText(node: WindowNode, text: String): Boolean
    fun scroll(node: WindowNode?, direction: String): Boolean
    fun swipe(direction: String): Boolean
    fun back(): Boolean
    /** Leave the host app and show the launcher. Safe even when Xgrass is in front. */
    fun home(): Boolean = false
    fun launchPackage(packageName: String): LaunchOutcome
    fun launchableApps(): List<AppEntry>
    fun apiLevel(): Int
    /** API 34+ takeScreenshotOfWindow; null when unavailable/refused/cancelled. Never falls back to full screen. */
    fun takeWindowFrame(windowId: Int, isCancelled: () -> Boolean = { false }): WindowFrame?
}

data class ControlResponse(
    val requestId: String,
    val resultJson: String,
    val image: ByteArray? = null,
)

/**
 * Pure execution engine for phone control actions. All requests are validated
 * against the authoritative [ControlSession] and the accessibility actionPlatform.
 * No request is dispatched and no window is read when authorization is absent.
 */
class ControlExecutor(
    private val session: ControlSession,
    private val platform: ControlPlatform,
    private val hostEpochProvider: () -> String?,
    private val clock: () -> Long,
    private val recognizer: WindowTextRecognizer = UnavailableWindowTextRecognizer,
    private val backgroundPlatform: () -> ControlPlatform? = { null },
    private val backendRegistry: ControlBackendRegistry? = null,
    private val yieldHost: () -> Unit = {},
) {
    private val registry: ControlBackendRegistry = backendRegistry ?: ControlBackendRegistry().apply {
        register(
            ControlProjection.BACKEND_ACCESSIBILITY,
            ControlProjection.ROUTE_MAIN,
            ready = { platform.ready() },
            platform = { platform },
        )
        register(
            ControlProjection.BACKEND_ACCESSIBILITY,
            ControlProjection.ROUTE_BACKGROUND,
            ready = { backgroundPlatform()?.ready() == true },
            platform = { backgroundPlatform() },
        )
    }
    private val lock = Any()
    private var actionPlatform: ControlPlatform = platform
    private var currentTaskId: Long? = null
    private var currentTaskGrantEpoch: Long = 0L
    private var snapshot: Snapshot? = null
    private var snapshotSeq = 0L
    private val blockedTaskIds = LinkedHashSet<Long>()
    private val cancelledRequests = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
    private val appLabels = HashMap<String, String>()

    private data class Snapshot(
        val id: String,
        val taskId: Long,
        val hostEpoch: String,
        val grantEpoch: Long,
        val route: String,
        val surfaceEpoch: Long,
        val actionEpoch: Long,
        val packageName: String,
        val windowId: Int,
        val elements: Map<String, WindowNode>,
    )

    private val allowedOps = setOf(
        "list_apps", "launch_app", "get_window_state", "click", "type_text",
        "scroll", "swipe", "back", "home",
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
        "home" to emptySet(),
    )
    private val directions = setOf("up", "down", "left", "right")

    /** Pause drops the cached observation but keeps the task lease for the original task. */
    fun pauseForGrant() {
        synchronized(lock) { snapshot = null }
    }

    /** Cancel one queued or in-flight request by id; late results are ignored by Rust. */
    fun cancelRequest(requestId: String) {
        if (requestId.isBlank()) return
        if (cancelledRequests.size > 512) cancelledRequests.clear()
        cancelledRequests.add(requestId)
    }

    fun ownerTaskId(): Long? = synchronized(lock) { currentTaskId }

    private fun cancellation(requestId: String): ControlResponse? =
        if (requestId.isNotBlank() && cancelledRequests.contains(requestId)) {
            failure(requestId, "CANCELLED", "request was cancelled")
        } else null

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
        session.releaseTask(taskId, grantEpoch)
    }

    private fun labelFor(packageName: String): String {
        appLabels[packageName]?.let { return it }
        val label = runCatching {
            actionPlatform.launchableApps().firstOrNull { it.packageName == packageName }?.label
        }.getOrNull()?.takeIf { it.isNotBlank() } ?: packageName.substringAfterLast('.').ifBlank { packageName }
        appLabels[packageName] = label
        return label
    }

    private fun reportActing(packageName: String) {
        if (packageName.isBlank()) return
        session.updateTaskProgress(packageName, labelFor(packageName), ControlTaskProgress.PHASE_ACTING)
    }

    private fun reportStep(packageName: String) {
        if (packageName.isBlank()) return
        session.recordTaskStep(packageName, labelFor(packageName))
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
                cancellation(requestId)?.let { return it }
                process(expectedHostEpoch, requestId, requestJson)
            } catch (e: Throwable) {
                failure(requestId, "TOOL_ERROR", "action failed: ${e.javaClass.simpleName}")
            } finally {
                if (requestId.isNotBlank()) cancelledRequests.remove(requestId)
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

        // 1a) Authorization check happens before any platform read/action.
        actionPlatform = platform
        val projection = session.tick()
        if (projection.state == ControlProjection.STATE_EXPIRED) {
            return failure(reqId, "CONTROL_EXPIRED", "Timed control grant expired")
        }
        if (projection.state == ControlProjection.STATE_PAUSED) {
            return failure(reqId, "CONTROL_PAUSED", "Phone control is paused by the phone holder")
        }
        if (!projection.isActive) {
            return failure(reqId, "CONTROL_NOT_GRANTED", "Phone holder has not granted control")
        }
        if (requestGrantEpoch != projection.grantEpoch) {
            return failure(reqId, "CONTROL_EXPIRED", "应用授权已变更，旧任务不能借用新授权")
        }
        // 1b) Backend / owner / backend epoch live outside model-controlled
        // args. Old requests omitting all three remain accepted only for a
        // legacy accessibility worker grant; a privileged backend or Live
        // owner can never be reached through absent fields.
        val projectionBackend = projection.backend.ifBlank { ControlProjection.BACKEND_ACCESSIBILITY }
        val projectionOwner = projection.owner.ifBlank { ControlProjection.OWNER_WORKER }
        val projectionBackendEpoch = projection.backendEpoch
        val hasBackend = root.has("backend")
        val hasOwner = root.has("owner")
        val hasBackendEpoch = root.has("backendEpoch")
        val anyBindingField = hasBackend || hasOwner || hasBackendEpoch
        if (!anyBindingField) {
            if (projectionBackend != ControlProjection.BACKEND_ACCESSIBILITY ||
                projectionOwner != ControlProjection.OWNER_WORKER
            ) {
                return failure(
                    reqId,
                    "BACKEND_MISMATCH",
                    "该授权要求显式后端、所有者与后端代次，旧请求不能借用新后端或 Live 授权",
                )
            }
        } else {
            if (!hasBackend || !hasOwner || !hasBackendEpoch) {
                return failure(reqId, "BACKEND_MISMATCH", "后端、所有者与后端代次必须同时显式给出")
            }
            val requestBackend = root.optString("backend").trim().lowercase()
            val requestOwner = root.optString("owner").trim().lowercase()
            val requestBackendEpoch = root.optLong("backendEpoch", -1L)
            if (requestBackend != projectionBackend) {
                return failure(reqId, "BACKEND_MISMATCH", "请求后端与手机授权后端不一致")
            }
            if (requestOwner != projectionOwner) {
                return failure(reqId, "OWNER_MISMATCH", "请求所有者与当前任务租约所有者不一致")
            }
            if (requestBackendEpoch != projectionBackendEpoch) {
                return failure(reqId, "BACKEND_MISMATCH", "控制后端代次已变更，请重新授权或观察")
            }
        }
        // 1c) Route/surface fields live outside model-controlled args. Old
        // requests without them are accepted only for a main-screen grant.
        val projectionRoute = projection.route.ifBlank { ControlProjection.ROUTE_MAIN }
        val hasRoute = root.has("route")
        val requestRoute = if (hasRoute) root.optString("route").trim().lowercase() else ControlProjection.ROUTE_MAIN
        val hasSurface = root.has("surfaceEpoch")
        val requestSurface = if (hasSurface) root.optLong("surfaceEpoch", -1L) else 0L
        if (projectionRoute != ControlProjection.ROUTE_MAIN && (!hasRoute || requestRoute != projectionRoute)) {
            return failure(reqId, "ROUTE_MISMATCH", "background grant requires an explicit matching route")
        }
        if (requestRoute != projectionRoute) {
            return failure(reqId, "ROUTE_MISMATCH", "target screen route does not match the phone holder grant")
        }
        if ((projectionRoute == ControlProjection.ROUTE_BACKGROUND || hasSurface) &&
            requestSurface != projection.surfaceEpoch
        ) {
            return failure(reqId, "SURFACE_CHANGED", "target screen instance changed; observe again")
        }
        val resolvedPlatform = when (val resolved = registry.resolve(projection)) {
            is BackendResolution.Ready -> resolved.platform
            is BackendResolution.Unavailable -> {
                if (projectionBackend == ControlProjection.BACKEND_ACCESSIBILITY &&
                    projectionRoute == ControlProjection.ROUTE_MAIN
                ) {
                    session.refreshAccessibility(false)
                    session.revoke("accessibility_unbound")
                    return failure(reqId, "ACCESSIBILITY_UNAVAILABLE", "无障碍服务不可用，请在系统设置中重新启用")
                }
                return failure(reqId, resolved.code, resolved.message)
            }
        }
        actionPlatform = resolvedPlatform

        // 2) Single task lease (Rust holds one too; Kotlin re-verifies).
        val leasedTask = currentTaskId
        if (leasedTask != null && leasedTask != requestTaskId) {
            return failure(reqId, "CONTROL_BUSY", "another task is using phone control")
        }
        if (leasedTask == null) {
            currentTaskId = requestTaskId
            currentTaskGrantEpoch = projection.grantEpoch
            session.bindOwnerTask(requestTaskId)
        } else if (currentTaskGrantEpoch != projection.grantEpoch) {
            return failure(reqId, "CONTROL_EXPIRED", "control grant changed; old task cannot continue")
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
            "home" -> home(reqId, projection)
            else -> failure(reqId, "CONTROL_NOT_GRANTED", "operation is not allowed")
        }
        return response
    }

    private fun listApps(requestId: String, projection: ControlProjection): ControlResponse {
        val apps = actionPlatform.launchableApps()
            .filter { ControlPolicy.allows(projection, it.packageName) }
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
        if (!ControlPolicy.allows(projection, pkg)) {
            return failure(requestId, "APP_NOT_ALLOWED", "应用不在本次授权范围内")
        }
        // Authorization could change while deciding; recheck before action.
        cancellation(requestId)?.let { return it }
        val latest = session.tick()
        if (!latest.isActive || latest.grantEpoch != projection.grantEpoch) {
            return failure(
                requestId,
                if (latest.state == ControlProjection.STATE_PAUSED) "CONTROL_PAUSED" else "CONTROL_EXPIRED",
                "control grant changed",
            )
        }
        runCatching { yieldHost() }
        reportActing(pkg)
        val outcome = actionPlatform.launchPackage(pkg)
        snapshot = null
        return when (outcome) {
            LaunchOutcome.LAUNCHED -> {
                reportStep(pkg)
                success(requestId, JsonObject().apply {
                    addProperty("package", pkg)
                    addProperty("launched", true)
                })
            }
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
        val identity = actionPlatform.foregroundIdentity()
            ?: return WindowRead.Err(failure(requestId, "USER_ACTION_REQUIRED", "没有可读取的授权前台窗口"))
        val pkg = identity.packageName
        if (ControlPolicy.isSelfBlocked(pkg)) {
            yieldHostForControl(projection)
            return WindowRead.Err(
                failure(
                    requestId,
                    "WINDOW_CHANGED",
                    "Xgrass 已离开前台。再次观察当前窗口，或对允许的应用调用 launch_app。不要让手机持有人手动切桌面。",
                ),
            )
        }
        if (!ControlPolicy.allows(projection, pkg)) {
            return WindowRead.Err(failure(requestId, "APP_NOT_ALLOWED", "当前前台应用不在本次授权范围内"))
        }
        val info = actionPlatform.readActiveWindow()
            ?: return WindowRead.Err(failure(requestId, "WINDOW_CHANGED", "window changed; observe again"))
        if (info.packageName != pkg || info.windowId != identity.windowId) {
            return WindowRead.Err(failure(requestId, "WINDOW_CHANGED", "window changed; observe again"))
        }
        cancellation(requestId)?.let { return WindowRead.Err(it) }
        // Re-verify authorization and foreground identity after the async read.
        val latest = session.tick()
        if (!latest.isActive || latest.grantEpoch != projection.grantEpoch) {
            return WindowRead.Err(failure(
                requestId,
                if (latest.state == ControlProjection.STATE_PAUSED) "CONTROL_PAUSED" else "CONTROL_EXPIRED",
                "control grant changed while reading",
            ))
        }
        val after = actionPlatform.foregroundIdentity()
        if (after != identity) {
            return WindowRead.Err(failure(requestId, "WINDOW_CHANGED", "window changed while reading; observe again"))
        }
        return WindowRead.Ok(info, identity)
    }

    private fun getWindowState(
        requestId: String,
        projection: ControlProjection,
        taskId: Long,
        args: JsonObject,
    ): ControlResponse {
        val includeScreenshot = projection.owner != ControlProjection.OWNER_LIVE &&
            args.get("include_screenshot")?.takeIf { it.isJsonPrimitive }?.asBoolean == true
        val read = when (val result = readAllowedWindow(requestId, projection)) {
            is WindowRead.Err -> return result.response
            is WindowRead.Ok -> result
        }
        val identity = read.identity
        val info = read.info
        session.updateTaskProgress(identity.packageName, labelFor(identity.packageName), ControlTaskProgress.PHASE_READING)
        snapshotSeq += 1
        val snapshotId = "s$snapshotSeq"
        val tokens = LinkedHashMap<String, WindowNode>()
        var elements = JsonArray()
        val accessibleTexts = ArrayList<Pair<String, List<Int>>>()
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
                val bounds = node.bounds.take(4)
                val element = JsonObject().apply {
                    addProperty("elementToken", token)
                    addProperty("role", if (node.password) "PasswordField" else node.role)
                    addProperty("source", "accessibility")
                    if (text != null) addProperty("text", text)
                    add("actions", JsonArray().apply { actions.forEach { add(it) } })
                    add("bounds", JsonArray().apply { bounds.forEach { add(it) } })
                    if (!node.enabled) addProperty("enabled", false)
                }
                val lineBytes = element.toString().toByteArray().size
                if (lineBytes > bytesBudget) {
                    truncated = true
                    return
                }
                bytesBudget -= lineBytes
                tokens[token] = node
                if (text != null) accessibleTexts.add(text to bounds)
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
        if (projection.owner == ControlProjection.OWNER_LIVE) {
            val allowed = JsonArray()
            val allowedTokens = LinkedHashMap<String, WindowNode>()
            for (i in 0 until elements.size()) {
                val el = elements[i].asJsonObject
                val token = el.get("elementToken")?.asString ?: continue
                val node = tokens[token] ?: continue
                val view = LiveElementView(
                    role = node.role,
                    label = node.text ?: node.description.orEmpty(),
                    editable = node.editable,
                    clickable = node.clickable,
                    password = node.password,
                    enabled = node.enabled,
                    actions = buildList {
                        if (node.clickable && !node.password) add("click")
                        if (node.editable && !node.password) add("setText")
                        if (node.scrollable) add("scroll")
                    },
                )
                if (LiveFormPolicy.elementUsable(LiveFormPolicy.classify(view))) {
                    allowed.add(el)
                    allowedTokens[token] = node
                }
            }
            elements = allowed
            tokens.clear()
            tokens.putAll(allowedTokens)
        }

        // Protected pages stop reading/operating and hand control back to the
        // phone holder. Password-field snapshots remain filtered read-only for
        // compatibility; OTP/payment pages pause the task immediately.
        if (!hasPassword && WindowOcr.isSensitivePage(accessibleTexts.asSequence().map { it.first })) {
            snapshot = null
            if (session.state.value.isActive) session.pause("sensitive_ui")
            return failure(requestId, "SENSITIVE_UI", "当前页面涉及验证码或支付，已停止读取和操作，请由手机持有人接管")
        }

        snapshot = Snapshot(
            snapshotId,
            taskId,
            projection.hostEpoch,
            projection.grantEpoch,
            projection.route.ifBlank { ControlProjection.ROUTE_MAIN },
            projection.surfaceEpoch,
            session.actionEpoch(),
            identity.packageName,
            identity.windowId,
            tokens,
        )

        // OCR only supplements a window whose accessibility tree exposes no
        // text. It requires separate local-OCR consent, API 34+, and a safe
        // non-password frame. One capture is shared with an explicitly allowed
        // screenshot request below.
        val treeHasText = accessibleTexts.isNotEmpty()
        val ocrNeeded = projection.allowLocalOcr && !treeHasText && !hasPassword && actionPlatform.apiLevel() >= 34
        val ocrJson = JsonObject()
        val screenshotAllowed = includeScreenshot &&
            projection.allowScreenshot && actionPlatform.apiLevel() >= 34 && !hasPassword
        val needFrame = ocrNeeded || screenshotAllowed
        var frame: WindowFrame? = null
        if (needFrame) {
            cancellation(requestId)?.let { return it }
            val latest = session.tick()
            if (!latest.isActive || latest.grantEpoch != projection.grantEpoch) {
                return failure(
                    requestId,
                    if (latest.state == ControlProjection.STATE_PAUSED) "CONTROL_PAUSED" else "CONTROL_EXPIRED",
                    "control grant changed before capturing the window",
                )
            }
            frame = runCatching {
                actionPlatform.takeWindowFrame(identity.windowId) { cancellation(requestId) != null }
            }.getOrNull()
            cancellation(requestId)?.let { return it }
            val afterCapture = session.tick()
            if (!afterCapture.isActive || afterCapture.grantEpoch != projection.grantEpoch) {
                snapshot = null
                return failure(
                    requestId,
                    if (afterCapture.state == ControlProjection.STATE_PAUSED) "CONTROL_PAUSED" else "CONTROL_EXPIRED",
                    "control grant changed while capturing the window",
                )
            }
            if (actionPlatform.foregroundIdentity() != identity) {
                snapshot = null
                return failure(requestId, "WINDOW_CHANGED", "window changed while capturing; observe again")
            }
        }

        if (ocrNeeded) {
            if (frame == null) {
                ocrJson.addProperty("used", false)
                ocrJson.addProperty("reason", "capture_failed")
            } else {
                val startedAt = clock()
                val recognition = runCatching {
                    recognizer.recognize(frame, OCR_TIMEOUT_MS) { cancellation(requestId) != null }
                }.getOrElse { WindowRecognition.Unavailable("failed") }
                cancellation(requestId)?.let { return it }
                val latest = session.tick()
                if (!latest.isActive || latest.grantEpoch != projection.grantEpoch) {
                    snapshot = null
                    return failure(
                        requestId,
                        if (latest.state == ControlProjection.STATE_PAUSED) "CONTROL_PAUSED" else "CONTROL_EXPIRED",
                        "control grant changed while recognizing text",
                    )
                }
                if (actionPlatform.foregroundIdentity() != identity) {
                    snapshot = null
                    return failure(requestId, "WINDOW_CHANGED", "window changed while recognizing; observe again")
                }
                val elapsed = (clock() - startedAt).coerceAtLeast(0L)
                when {
                    elapsed > OCR_TIMEOUT_MS -> {
                        ocrJson.addProperty("used", false)
                        ocrJson.addProperty("reason", "timeout")
                    }
                    recognition is WindowRecognition.Unavailable -> {
                        ocrJson.addProperty("used", false)
                        ocrJson.addProperty("reason", recognition.reason)
                    }
                    recognition is WindowRecognition.Text -> {
                        if (WindowOcr.isSensitivePage(recognition.items.asSequence().map { it.text })) {
                            snapshot = null
                            if (session.state.value.isActive) session.pause("sensitive_ui")
                            return failure(
                                requestId,
                                "SENSITIVE_UI",
                                "识别到验证码或支付内容，已丢弃结果并停止，请由手机持有人接管",
                            )
                        }
                        val windowBounds = frame.windowBounds.takeIf { it.size >= 4 } ?: info.bounds
                        val merged = WindowOcr.merge(accessibleTexts, recognition.items, frame, windowBounds)
                        for (item in merged) {
                            if (elements.size() >= MAX_ELEMENTS) {
                                truncated = true
                                break
                            }
                            val element = JsonObject().apply {
                                addProperty("role", "Text")
                                addProperty("source", "ocr")
                                addProperty("text", item.text)
                                add("actions", JsonArray())
                                add("bounds", JsonArray().apply { item.bounds.take(4).forEach { add(it) } })
                                if (item.confidence > 0f) addProperty("confidence", item.confidence)
                            }
                            val lineBytes = element.toString().toByteArray().size
                            if (lineBytes > bytesBudget) {
                                truncated = true
                                continue
                            }
                            bytesBudget -= lineBytes
                            elements.add(element)
                        }
                        ocrJson.addProperty("used", true)
                        ocrJson.addProperty("source", "on_device")
                        ocrJson.addProperty("count", merged.size)
                    }
                }
            }
        } else {
            ocrJson.addProperty("used", false)
            ocrJson.addProperty(
                "reason",
                when {
                    !projection.allowLocalOcr -> "not_allowed"
                    hasPassword -> "sensitive"
                    actionPlatform.apiLevel() < 34 -> "api_unsupported"
                    treeHasText -> "accessibility_text_present"
                    else -> "unavailable"
                },
            )
        }

        val data = JsonObject().apply {
            addProperty("package", identity.packageName)
            addProperty("windowId", identity.windowId)
            addProperty("snapshotId", snapshotId)
            add("elements", elements)
            addProperty("truncated", truncated)
            add("ocr", ocrJson)
        }
        var image: ByteArray? = null
        if (includeScreenshot) {
            val unavailable = when {
                !projection.allowScreenshot -> "not_allowed"
                actionPlatform.apiLevel() < 34 -> "api_unsupported"
                hasPassword -> "sensitive"
                frame == null -> "capture_failed"
                frame.bytes.isEmpty() || frame.bytes.size > MAX_SCREENSHOT_BYTES -> "capture_failed"
                else -> null
            }
            if (unavailable != null) {
                data.addProperty("screenshotUnavailable", unavailable)
            } else {
                image = frame!!.bytes
                data.addProperty("screenshot", true)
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
            return null to failure(requestId, "STALE_ELEMENT", "no fresh snapshot; observe the window first")
        }
        val currentRoute = projection.route.ifBlank { ControlProjection.ROUTE_MAIN }
        if (snap.taskId != taskId ||
            snap.hostEpoch != projection.hostEpoch ||
            snap.grantEpoch != projection.grantEpoch ||
            snap.route != currentRoute ||
            snap.surfaceEpoch != projection.surfaceEpoch ||
            snap.actionEpoch != session.actionEpoch()
        ) {
            snapshot = null
            return null to failure(requestId, "STALE_ELEMENT", "snapshot is not bound to the current grant, task, route or surface; observe again")
        }
        val node = if (token.startsWith("${snap.id}:")) snap.elements[token] else null
        if (node == null) {
            return null to failure(requestId, "STALE_ELEMENT", "element token is stale; observe again")
        }
        val identity = actionPlatform.foregroundIdentity()
        if (identity == null || identity.packageName != snap.packageName || identity.windowId != snap.windowId) {
            snapshot = null
            return null to failure(requestId, "WINDOW_CHANGED", "window changed; observe again")
        }
        val latest = session.tick()
        if (!latest.isActive || latest.grantEpoch != projection.grantEpoch) {
            snapshot = null
            return null to failure(
                requestId,
                if (latest.state == ControlProjection.STATE_PAUSED) "CONTROL_PAUSED" else "CONTROL_EXPIRED",
                "control grant changed",
            )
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
        if (projection.owner == ControlProjection.OWNER_LIVE) {
            val view = LiveElementView(
                role = node.role,
                label = node.text ?: node.description.orEmpty(),
                editable = node.editable,
                clickable = node.clickable,
                password = node.password,
                enabled = node.enabled,
                actions = node.actions.ifEmpty { listOf("click") },
            )
            if (!LiveFormPolicy.elementUsable(LiveFormPolicy.classify(view))) {
                return failure(requestId, "USER_ACTION_REQUIRED", "该控件需要人工操作，实时协助不会点击")
            }
        }
        cancellation(requestId)?.let { return it }
        val pkg = identityPackageForSnapshot().orEmpty()
        reportActing(pkg)
        val ok = actionPlatform.click(node)
        snapshot = null
        return if (ok) {
            reportStep(pkg)
            success(requestId, JsonObject().apply { addProperty("clicked", true) })
        } else failure(requestId, "USER_ACTION_REQUIRED", "系统未接受点击，请重新观察或人工接管")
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
        if (projection.owner == ControlProjection.OWNER_LIVE &&
            text.contains('\n') && !node.role.contains("multi", ignoreCase = true)
        ) {
            return failure(requestId, "IMPLICIT_SUBMIT_RISK", "单行字段不允许换行提交")
        }
        cancellation(requestId)?.let { return it }
        val pkg = identityPackageForSnapshot().orEmpty()
        reportActing(pkg)
        val ok = actionPlatform.setText(node, text)
        snapshot = null
        return if (ok) {
            reportStep(pkg)
            success(requestId, JsonObject().apply {
                addProperty("replaced", true)
                addProperty("length", text.length)
            })
        } else failure(requestId, "USER_ACTION_REQUIRED", "系统未接受文本输入，请重新观察或人工接管")
    }

    private fun scroll(
        requestId: String,
        projection: ControlProjection,
        taskId: Long,
        args: JsonObject,
    ): ControlResponse {
        val direction = args.get("direction")?.takeIf { it.isJsonPrimitive }?.asString.orEmpty()
        if (direction !in directions) return failure(requestId, "TOOL_ERROR", "invalid direction")
        val snap = snapshot ?: return failure(requestId, "STALE_ELEMENT", "observe the window first")
        var node: WindowNode? = null
        val token = args.get("element_token")?.takeIf { it.isJsonPrimitive }?.asString
        if (!token.isNullOrBlank()) {
            val result = validateToken(requestId, projection, taskId, token)
            if (result.second != null) return result.second!!
            node = result.first
        } else {
            val currentRoute = projection.route.ifBlank { ControlProjection.ROUTE_MAIN }
            if (snap.taskId != taskId ||
                snap.hostEpoch != projection.hostEpoch ||
                snap.grantEpoch != projection.grantEpoch ||
                snap.route != currentRoute ||
                snap.surfaceEpoch != projection.surfaceEpoch ||
                snap.actionEpoch != session.actionEpoch()
            ) {
                snapshot = null
                return failure(requestId, "STALE_ELEMENT", "snapshot is stale for current grant, route or surface; observe again")
            }
            val identity = actionPlatform.foregroundIdentity()
            if (identity == null || identity.packageName != snap.packageName || identity.windowId != snap.windowId) {
                snapshot = null
                return failure(requestId, "WINDOW_CHANGED", "window changed; observe again")
            }
        }
        cancellation(requestId)?.let { return it }
        val pkg = identityPackageForSnapshot().orEmpty()
        reportActing(pkg)
        val ok = actionPlatform.scroll(node, direction)
        snapshot = null
        return if (ok) {
            reportStep(pkg)
            success(requestId, JsonObject().apply { addProperty("scrolled", direction) })
        } else failure(requestId, "USER_ACTION_REQUIRED", "无法滚动目标窗口，请重新观察")
    }

    private fun swipe(
        requestId: String,
        projection: ControlProjection,
        taskId: Long,
        args: JsonObject,
    ): ControlResponse {
        val direction = args.get("direction")?.takeIf { it.isJsonPrimitive }?.asString.orEmpty()
        if (direction !in directions) return failure(requestId, "TOOL_ERROR", "invalid direction")
        val snap = snapshot ?: return failure(requestId, "STALE_ELEMENT", "observe the window first")
        val currentRoute = projection.route.ifBlank { ControlProjection.ROUTE_MAIN }
        if (snap.taskId != taskId ||
            snap.hostEpoch != projection.hostEpoch ||
            snap.grantEpoch != projection.grantEpoch ||
            snap.route != currentRoute ||
            snap.surfaceEpoch != projection.surfaceEpoch ||
            snap.actionEpoch != session.actionEpoch()
        ) {
            snapshot = null
            return failure(requestId, "STALE_ELEMENT", "snapshot is stale for current grant, route or surface; observe again")
        }
        val identity = actionPlatform.foregroundIdentity()
        if (identity == null || identity.packageName != snap.packageName || identity.windowId != snap.windowId) {
            snapshot = null
            return failure(requestId, "WINDOW_CHANGED", "window changed; observe again")
        }
        cancellation(requestId)?.let { return it }
        val pkg = identityPackageForSnapshot().orEmpty()
        reportActing(pkg)
        val ok = actionPlatform.swipe(direction)
        snapshot = null
        return if (ok) {
            reportStep(pkg)
            success(requestId, JsonObject().apply { addProperty("swiped", direction) })
        } else if (currentRoute == ControlProjection.ROUTE_BACKGROUND) {
            failure(requestId, "ROUTE_UNAVAILABLE", "后台屏不能使用主屏全局滑动作为替代")
        } else {
            failure(requestId, "USER_ACTION_REQUIRED", "无法在当前授权窗口内滑动")
        }
    }

    private fun back(
        requestId: String,
        projection: ControlProjection,
        taskId: Long,
    ): ControlResponse {
        val snap = snapshot
        val identity = actionPlatform.foregroundIdentity()
            ?: return failure(requestId, "USER_ACTION_REQUIRED", "没有授权前台窗口")
        if (ControlPolicy.isSelfBlocked(identity.packageName)) {
            yieldHostForControl(projection)
            return failure(
                requestId,
                "WINDOW_CHANGED",
                "Xgrass 已离开前台。再次观察当前窗口，或对允许的应用调用 launch_app。",
            )
        }
        if (!ControlPolicy.allows(projection, identity.packageName)) {
            return failure(requestId, "APP_NOT_ALLOWED", "当前前台窗口不在授权范围内")
        }
        if (snap != null && snap.packageName != identity.packageName) {
            snapshot = null
            return failure(requestId, "WINDOW_CHANGED", "窗口已变化，请重新观察")
        }
        cancellation(requestId)?.let { return it }
        val latest = session.tick()
        if (!latest.isActive || latest.grantEpoch != projection.grantEpoch) {
            return failure(
                requestId,
                if (latest.state == ControlProjection.STATE_PAUSED) "CONTROL_PAUSED" else "CONTROL_EXPIRED",
                "control grant changed",
            )
        }
        reportActing(identity.packageName)
        val ok = actionPlatform.back()
        snapshot = null
        return if (ok) {
            reportStep(identity.packageName)
            success(requestId, JsonObject().apply { addProperty("back", true) })
        } else if (projection.route == ControlProjection.ROUTE_BACKGROUND) {
            failure(requestId, "ROUTE_UNAVAILABLE", "后台屏不能使用主屏全局返回作为替代")
        } else {
            failure(requestId, "USER_ACTION_REQUIRED", "系统未接受返回操作")
        }
    }

    private fun home(
        requestId: String,
        projection: ControlProjection,
    ): ControlResponse {
        if (projection.route == ControlProjection.ROUTE_BACKGROUND) {
            return failure(requestId, "ROUTE_UNAVAILABLE", "后台屏不能使用主屏 Home")
        }
        cancellation(requestId)?.let { return it }
        val latest = session.tick()
        if (!latest.isActive || latest.grantEpoch != projection.grantEpoch) {
            return failure(
                requestId,
                if (latest.state == ControlProjection.STATE_PAUSED) "CONTROL_PAUSED" else "CONTROL_EXPIRED",
                "control grant changed",
            )
        }
        snapshot = null
        runCatching { yieldHost() }
        val ok = actionPlatform.home()
        return if (ok) {
            success(requestId, JsonObject().apply { addProperty("home", true) })
        } else {
            failure(requestId, "USER_ACTION_REQUIRED", "系统未接受 Home 操作")
        }
    }

    private fun yieldHostForControl(projection: ControlProjection) {
        if (projection.route == ControlProjection.ROUTE_BACKGROUND) return
        snapshot = null
        runCatching { yieldHost() }
        actionPlatform.home()
    }

    private fun identityPackageForSnapshot(): String? = snapshot?.packageName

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
        const val OCR_TIMEOUT_MS = 4_000L
    }
}

package com.xgrass.chat.cua

import android.accessibilityservice.AccessibilityService
import android.app.UiAutomation
import android.graphics.Bitmap
import android.os.Build
import android.os.Looper
import android.view.Display
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo
import com.google.gson.JsonArray
import com.google.gson.JsonObject
import java.io.ByteArrayOutputStream
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

/**
 * Privileged UiAutomation helper used by the Shizuku UserService and the
 * wireless-debug agent. It is never constructed in the main app process:
 * creating UiAutomation from a normal APK is undefined and treated as
 * unavailable.
 */
class PrivilegedUiCore(
    private val backend: String,
    private val clock: () -> Long = { android.os.SystemClock.elapsedRealtime() },
) {
    private val lock = Any()
    private val epoch = AtomicLong(0)
    private val automation = AtomicReference<UiAutomation?>(null)
    private val nodes = LinkedHashMap<String, AccessibilityNodeInfo>()

    fun connect(): Boolean = synchronized(lock) {
        if (automation.get() != null) return true
        val created = createUiAutomation() ?: return false
        automation.set(created)
        epoch.incrementAndGet()
        true
    }

    fun disconnect() {
        synchronized(lock) {
            recycleNodesLocked()
            val current = automation.getAndSet(null)
            if (current != null) {
                runCatching {
                    current.javaClass.getMethod("disconnect").invoke(current)
                }
            }
        }
    }

    fun isReady(): Boolean = automation.get() != null

    fun backendEpoch(): Long = epoch.get()

    fun execute(raw: String): String {
        val request = PrivilegedUiProtocol.parseRequest(raw)
            ?: return PrivilegedUiProtocol.encodeError("INVALID_ARGUMENTS", "invalid privileged request")
        if (request.backend.isNotBlank() && request.backend != backend) {
            return PrivilegedUiProtocol.encodeError("BACKEND_MISMATCH", "helper backend does not match")
        }
        if (request.op == PrivilegedUiProtocol.OP_DISCONNECT) {
            disconnect()
            return PrivilegedUiProtocol.encodeOk()
        }
        if (!isReady() && request.op != PrivilegedUiProtocol.OP_PING) {
            return PrivilegedUiProtocol.encodeError("BACKEND_UNAVAILABLE", "privileged helper is not connected")
        }
        if (request.op != PrivilegedUiProtocol.OP_PING &&
            request.op != PrivilegedUiProtocol.OP_CAPABILITIES &&
            request.backendEpoch != epoch.get()
        ) {
            return PrivilegedUiProtocol.encodeError("BACKEND_MISMATCH", "helper epoch does not match")
        }
        return synchronized(lock) {
            when (request.op) {
                PrivilegedUiProtocol.OP_PING -> PrivilegedUiProtocol.encodeOk(
                    JsonObject().apply {
                        addProperty("ready", isReady())
                        addProperty("backendEpoch", epoch.get())
                    },
                )
                PrivilegedUiProtocol.OP_CAPABILITIES -> PrivilegedUiProtocol.encodeOk(
                    ControlCapabilities(
                        observe = true, launchApp = true, click = true, typeText = true,
                        scroll = true, swipe = false, back = true, windowFrame = true,
                    ).toJson(),
                )
                PrivilegedUiProtocol.OP_FOREGROUND -> encodeIdentity(request.displayId)
                PrivilegedUiProtocol.OP_OBSERVE -> encodeObserve(request.displayId)
                PrivilegedUiProtocol.OP_CLICK -> perform(request.ref, AccessibilityNodeInfo.ACTION_CLICK)
                PrivilegedUiProtocol.OP_SET_TEXT -> setText(request.ref, request.text)
                PrivilegedUiProtocol.OP_SCROLL -> scroll(request.ref, request.direction)
                PrivilegedUiProtocol.OP_SWIPE -> PrivilegedUiProtocol.encodeError("CONTROL_NOT_GRANTED", "swipe is not exposed on privileged backends")
                PrivilegedUiProtocol.OP_BACK -> performGlobal(AccessibilityService.GLOBAL_ACTION_BACK)
                PrivilegedUiProtocol.OP_LAUNCH -> PrivilegedUiProtocol.encodeError("USER_ACTION_REQUIRED", "privileged launch uses a typed start request; helper declined")
                PrivilegedUiProtocol.OP_APPS -> PrivilegedUiProtocol.encodeOk(JsonObject().apply { add("apps", JsonArray()) })
                PrivilegedUiProtocol.OP_FRAME -> encodeFrame(request.windowId)
                else -> PrivilegedUiProtocol.encodeError("INVALID_ARGUMENTS", "unknown op")
            }
        }
    }

    private fun encodeIdentity(displayId: Int): String {
        val ident = foregroundLocked(displayId)
            ?: return PrivilegedUiProtocol.encodeError("USER_ACTION_REQUIRED", "no foreground window")
        return PrivilegedUiProtocol.encodeOk(JsonObject().apply {
            addProperty("packageName", ident.packageName)
            addProperty("windowId", ident.windowId)
        })
    }

    private fun encodeObserve(displayId: Int): String {
        recycleNodesLocked()
        val ua = automation.get() ?: return PrivilegedUiProtocol.encodeError("BACKEND_UNAVAILABLE", "helper disconnected")
        val window = preferredWindow(ua, displayId)
            ?: return PrivilegedUiProtocol.encodeError("USER_ACTION_REQUIRED", "no readable window")
        val pkg = window.root?.packageName?.toString().orEmpty()
        if (pkg.isEmpty() || !ControlPolicy.isEligiblePackage(pkg)) {
            return PrivilegedUiProtocol.encodeError("APP_NOT_ALLOWED", "window is not eligible")
        }
        val rootInfo = window.root ?: return PrivilegedUiProtocol.encodeError("WINDOW_CHANGED", "empty window")
        val tree = dumpNode(rootInfo, pkg, window.id, 1, 0)
        val info = WindowInfo(pkg, window.id, tree.first, tree.second, listOf(0, 0, 0, 0))
        return PrivilegedUiProtocol.encodeOk(PrivilegedUiProtocol.encodeWindow(info, emptyMap()))
    }

    private fun perform(ref: String?, action: Int): String {
        val node = nodes[ref] ?: return PrivilegedUiProtocol.encodeError("STALE_ELEMENT", "node is gone")
        val ok = runCatching { node.performAction(action) }.getOrDefault(false)
        return if (ok) PrivilegedUiProtocol.encodeOk() else PrivilegedUiProtocol.encodeError("TOOL_ERROR", "action was not accepted")
    }

    private fun setText(ref: String?, text: String?): String {
        if (text == null) return PrivilegedUiProtocol.encodeError("INVALID_ARGUMENTS", "missing text")
        val node = nodes[ref] ?: return PrivilegedUiProtocol.encodeError("STALE_ELEMENT", "node is gone")
        if (node.isPassword) return PrivilegedUiProtocol.encodeError("SENSITIVE_UI", "password field")
        val args = android.os.Bundle().apply {
            putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text)
        }
        val ok = runCatching { node.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, args) }.getOrDefault(false)
        return if (ok) PrivilegedUiProtocol.encodeOk(JsonObject().apply { addProperty("length", text.length) })
        else PrivilegedUiProtocol.encodeError("TOOL_ERROR", "setText was not accepted")
    }

    private fun scroll(ref: String?, direction: String?): String {
        val action = when (direction) {
            "up", "left" -> AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD
            "down", "right" -> AccessibilityNodeInfo.ACTION_SCROLL_FORWARD
            else -> return PrivilegedUiProtocol.encodeError("INVALID_ARGUMENTS", "direction")
        }
        if (ref.isNullOrBlank()) {
            val ua = automation.get() ?: return PrivilegedUiProtocol.encodeError("BACKEND_UNAVAILABLE", "helper disconnected")
            val root = ua.rootInActiveWindow
                ?: return PrivilegedUiProtocol.encodeError("WINDOW_CHANGED", "no root")
            val ok = runCatching { root.performAction(action) }.getOrDefault(false)
            runCatching { root.recycle() }
            return if (ok) PrivilegedUiProtocol.encodeOk() else PrivilegedUiProtocol.encodeError("TOOL_ERROR", "scroll failed")
        }
        return perform(ref, action)
    }

    private fun performGlobal(action: Int): String {
        val ua = automation.get() ?: return PrivilegedUiProtocol.encodeError("BACKEND_UNAVAILABLE", "helper disconnected")
        val ok = runCatching { ua.performGlobalAction(action) }.getOrDefault(false)
        return if (ok) PrivilegedUiProtocol.encodeOk() else PrivilegedUiProtocol.encodeError("TOOL_ERROR", "global action failed")
    }

    private fun encodeFrame(windowId: Int?): String {
        if (windowId == null) return PrivilegedUiProtocol.encodeError("INVALID_ARGUMENTS", "windowId")
        val ua = automation.get() ?: return PrivilegedUiProtocol.encodeError("BACKEND_UNAVAILABLE", "helper disconnected")
        val bitmap = runCatching { ua.takeScreenshot() }.getOrNull()
            ?: return PrivilegedUiProtocol.encodeError("API_UNSUPPORTED", "window frame unavailable")
        return try {
            val out = ByteArrayOutputStream()
            bitmap.compress(Bitmap.CompressFormat.JPEG, 70, out)
            PrivilegedUiProtocol.encodeOk(JsonObject().apply {
                addProperty("width", bitmap.width)
                addProperty("height", bitmap.height)
                addProperty("jpegBase64", android.util.Base64.encodeToString(out.toByteArray(), android.util.Base64.NO_WRAP))
            })
        } finally {
            bitmap.recycle()
        }
    }

    private fun foregroundLocked(displayId: Int): WindowIdentity? {
        val ua = automation.get() ?: return null
        val window = preferredWindow(ua, displayId) ?: return null
        val pkg = window.root?.packageName?.toString() ?: return null
        return WindowIdentity(pkg, window.id)
    }

    private fun preferredWindow(ua: UiAutomation, displayId: Int): AccessibilityWindowInfo? {
        val windows = if (Build.VERSION.SDK_INT >= 30) {
            runCatching { ua.windowsOnAllDisplays[displayId] }.getOrNull().orEmpty()
        } else {
            runCatching { ua.windows }.getOrNull().orEmpty()
        }
        return windows.firstOrNull { it.type == AccessibilityWindowInfo.TYPE_APPLICATION && it.isActive }
            ?: windows.firstOrNull { it.type == AccessibilityWindowInfo.TYPE_APPLICATION }
    }

    private fun dumpNode(
        node: AccessibilityNodeInfo,
        pkg: String,
        windowId: Int,
        next: Int,
        depth: Int,
    ): Pair<WindowNode, Boolean> {
        var seq = next
        var truncated = false
        fun walk(current: AccessibilityNodeInfo, depth: Int): WindowNode {
            val ref = "n$seq"
            seq += 1
            nodes[ref] = AccessibilityNodeInfo.obtain(current)
            val children = ArrayList<WindowNode>()
            if (depth < 12 && nodes.size < 250) {
                for (i in 0 until current.childCount) {
                    val child = current.getChild(i) ?: continue
                    try {
                        children += walk(child, depth + 1)
                    } finally {
                        runCatching { child.recycle() }
                    }
                }
            } else {
                truncated = true
            }
            val password = runCatching { current.isPassword }.getOrDefault(false)
            val editable = runCatching { current.isEditable }.getOrDefault(false)
            val clickable = runCatching { current.isClickable }.getOrDefault(false)
            val scrollable = runCatching { current.isScrollable }.getOrDefault(false)
            val bounds = android.graphics.Rect().also { runCatching { current.getBoundsInScreen(it) } }
            return WindowNode(
                handle = PrivilegedNodeHandle(
                    backend = backend,
                    backendEpoch = epoch.get(),
                    displayId = Display.DEFAULT_DISPLAY,
                    packageName = pkg,
                    windowId = windowId,
                    ref = ref,
                    expiresAtElapsed = clock() + 30_000L,
                    allowedActions = buildSet {
                        if (clickable) add("click")
                        if (editable) add("setText")
                        if (scrollable) add("scroll")
                    },
                ),
                role = current.className?.toString()?.substringAfterLast('.') ?: "View",
                text = if (password) null else current.text?.toString(),
                description = if (password) null else current.contentDescription?.toString(),
                editable = editable,
                clickable = clickable,
                scrollable = scrollable,
                enabled = runCatching { current.isEnabled }.getOrDefault(true),
                password = password,
                bounds = listOf(bounds.left, bounds.top, bounds.right, bounds.bottom),
                actions = buildList {
                    if (clickable) add("click")
                    if (editable) add("setText")
                    if (scrollable) add("scroll")
                },
                children = children,
            )
        }
        val tree = walk(node, depth)
        return tree to truncated
    }

    private fun recycleNodesLocked() {
        nodes.values.forEach { runCatching { it.recycle() } }
        nodes.clear()
    }

    companion object {
        /**
         * Create UiAutomation from a privileged (shell) process via hidden
         * UiAutomationConnection. Returns null in a normal app process.
         */
        fun createUiAutomation(): UiAutomation? = runCatching {
            val connectionClass = Class.forName("android.app.UiAutomationConnection")
            val connection = connectionClass.getDeclaredConstructor().newInstance()
            val iface = Class.forName("android.app.IUiAutomationConnection")
            val ctor = UiAutomation::class.java.getDeclaredConstructor(Looper::class.java, iface)
            ctor.isAccessible = true
            val looper = Looper.getMainLooper() ?: return@runCatching null
            val ua = ctor.newInstance(looper, connection) as UiAutomation
            val connect = ua.javaClass.methods.firstOrNull { it.name == "connect" && it.parameterCount == 0 }
            connect?.invoke(ua)
            ua
        }.getOrNull()
    }
}

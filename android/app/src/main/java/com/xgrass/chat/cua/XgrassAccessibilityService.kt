package com.xgrass.chat.cua

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.app.Activity
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Path
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.view.Display
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo
import com.xgrass.chat.MainActivity
import com.xgrass.chat.XgrassApplication
import java.io.ByteArrayOutputStream
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/**
 * Accessibility executor bound only by the Android system (never exported to
 * apps). With no active grant it never reads or caches a window tree. It
 * performs only the narrow action set validated by ControlExecutor.
 */
class XgrassAccessibilityService : AccessibilityService(), ControlPlatform {
    private val connected = AtomicBoolean(false)
    /** Screenshot decode/scale/compress runs here, never on the main thread. */
    private val captureExecutor: ExecutorService = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "xgrass-window-capture").apply { isDaemon = true }
    }

    private val container get() = (application as XgrassApplication).container

    override fun onServiceConnected() {
        super.onServiceConnected()
        connected.set(true)
        instance.set(this)
        runCatching {
            container.controlExecutor.invalidateForGrantChange()
            container.controlSession.refreshAccessibility(true)
            container.dispatchControlProjection()
            if (container.voiceCallIsActive()) container.ensureVoicePhoneControl()
        }
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        // Never read event text or window content here. Just invalidate the
        // snapshot cache when the window identity or content may have changed.
        if (!connected.get()) return
        val grant = container.controlSession.state.value
        if (grant.state != ControlProjection.STATE_ACTIVE &&
            grant.state != ControlProjection.STATE_PAUSED
        ) {
            return
        }
        container.controlExecutor.invalidateWindow()
    }

    override fun onInterrupt() = Unit

    override fun onUnbind(intent: Intent?): Boolean {
        teardown()
        return super.onUnbind(intent)
    }

    override fun onDestroy() {
        teardown()
        runCatching { captureExecutor.shutdownNow() }
        super.onDestroy()
    }

    private fun teardown() {
        connected.set(false)
        instance.compareAndSet(this, null)
        runCatching {
            container.controlSession.refreshAccessibility(false)
            container.controlExecutor.invalidateForGrantChange()
            container.dispatchControlProjection()
        }
    }

    // ------------------------------------------------------------ ControlPlatform

    override fun accessibilityBound(): Boolean = connected.get() && instance.get() === this

    override fun foregroundIdentity(): WindowIdentity? = foregroundIdentityOnDisplay(Display.DEFAULT_DISPLAY)

    override fun readActiveWindow(): WindowInfo? = readActiveWindowOnDisplay(Display.DEFAULT_DISPLAY)

    fun foregroundIdentityOnDisplay(displayId: Int): WindowIdentity? {
        if (!accessibilityBound()) return null
        val active = preferredWindow(displayId)
        val root = active?.root ?: if (displayId == Display.DEFAULT_DISPLAY) {
            runCatching { rootInActiveWindow }.getOrNull()
        } else {
            null
        } ?: return null
        if (!windowMatchesDisplay(active, root, displayId)) return null
        val pkg = root.packageName?.toString().orEmpty()
        val windowId = active?.id ?: root.windowId
        if (pkg.isBlank() || windowId == null) return null
        return WindowIdentity(pkg, windowId)
    }

    fun readActiveWindowOnDisplay(displayId: Int): WindowInfo? {
        if (!accessibilityBound()) return null
        val active = preferredWindow(displayId)
        val root = active?.root ?: if (displayId == Display.DEFAULT_DISPLAY) {
            runCatching { rootInActiveWindow }.getOrNull()
        } else {
            null
        } ?: return null
        if (!windowMatchesDisplay(active, root, displayId)) return null
        val pkg = root.packageName?.toString().orEmpty()
        val windowId = active?.id ?: root.windowId
        if (pkg.isBlank() || windowId == null) return null
        val counter = intArrayOf(0)
        var truncated = false
        val rootNode = convertNode(root, 0, counter) { truncated = true }
        val bounds = Rect()
        runCatching {
            if (active != null) active.getBoundsInScreen(bounds) else root.getBoundsInScreen(bounds)
        }
        val screenBounds = if (bounds.width() > 0 && bounds.height() > 0) {
            listOf(bounds.left, bounds.top, bounds.right, bounds.bottom)
        } else emptyList()
        return WindowInfo(pkg, windowId, rootNode, truncated, screenBounds)
    }

    fun scrollOnDisplay(node: WindowNode?, direction: String, displayId: Int): Boolean {
        val identity = foregroundIdentityOnDisplay(displayId) ?: return false
        if (!container.controlSession.packageGranted(identity.packageName)) return false
        val handle = node?.handle as? AccessibilityNodeInfo ?: return false
        if (!actionAllowedForNode(node)) return false
        val action = when (direction) {
            "down" -> AccessibilityNodeInfo.ACTION_SCROLL_FORWARD
            "up" -> AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD
            else -> return false
        }
        return runCatching { handle.performAction(action) }.getOrDefault(false)
    }

    fun dismissOnDisplay(displayId: Int): Boolean {
        val identity = foregroundIdentityOnDisplay(displayId) ?: return false
        if (!container.controlSession.packageGranted(identity.packageName)) return false
        val active = preferredWindow(displayId) ?: return false
        val root = active.root ?: return false
        return runCatching { root.performAction(AccessibilityNodeInfo.ACTION_DISMISS) }.getOrDefault(false)
    }

    private fun preferredWindow(displayId: Int): AccessibilityWindowInfo? {
        val all = runCatching { windows }.getOrNull().orEmpty()
        val filtered = all.filter { windowMatchesDisplay(it, it.root, displayId) }
        return filtered.firstOrNull { it.isActive } ?: filtered.firstOrNull()
    }

    private fun windowMatchesDisplay(
        window: AccessibilityWindowInfo?,
        root: AccessibilityNodeInfo?,
        displayId: Int,
    ): Boolean {
        if (Build.VERSION.SDK_INT < 30) return displayId == Display.DEFAULT_DISPLAY
        val actual = runCatching { window?.displayId }.getOrNull()
            ?: runCatching { root?.window?.displayId }.getOrNull()
            ?: return displayId == Display.DEFAULT_DISPLAY
        return actual == displayId
    }

    private fun convertNode(
        node: AccessibilityNodeInfo,
        depth: Int,
        counter: IntArray,
        onTruncated: () -> Unit,
    ): WindowNode? {
        if (depth > MAX_TREE_DEPTH || counter[0] >= MAX_TREE_NODES) {
            onTruncated()
            return null
        }
        counter[0] += 1
        val password = runCatching { node.isPassword }.getOrDefault(false)
        val text = if (password) null else node.text?.toString()
        val description = if (password) null else node.contentDescription?.toString()
        val rect = Rect()
        runCatching { node.getBoundsInScreen(rect) }
        val children = ArrayList<WindowNode>()
        val count = node.childCount.coerceAtMost(MAX_TREE_NODES - counter[0])
        for (index in 0 until count) {
            val child = runCatching { node.getChild(index) }.getOrNull() ?: continue
            convertNode(child, depth + 1, counter, onTruncated)?.let { children.add(it) }
        }
        return WindowNode(
            handle = node,
            role = node.className?.toString()?.substringAfterLast('.').orEmpty().ifBlank { "View" },
            text = text,
            description = description,
            editable = runCatching { node.isEditable }.getOrDefault(false),
            clickable = runCatching { node.isClickable }.getOrDefault(false),
            scrollable = runCatching { node.isScrollable }.getOrDefault(false),
            enabled = runCatching { node.isEnabled }.getOrDefault(true),
            password = password,
            bounds = listOf(rect.left, rect.top, rect.right, rect.bottom),
            children = children,
        )
    }

    private fun actionAllowedForNode(node: WindowNode): Boolean {
        val handle = node.handle as? AccessibilityNodeInfo ?: return false
        val pkg = handle.packageName?.toString() ?: return false
        return container.controlSession.packageGranted(pkg)
    }

    override fun click(node: WindowNode): Boolean {
        if (!actionAllowedForNode(node)) return false
        if (node.password) return false
        val handle = node.handle as? AccessibilityNodeInfo ?: return false
        return runCatching { handle.performAction(AccessibilityNodeInfo.ACTION_CLICK) }.getOrDefault(false)
    }

    override fun setText(node: WindowNode, text: String): Boolean {
        if (!actionAllowedForNode(node)) return false
        if (node.password || !node.editable) return false
        val handle = node.handle as? AccessibilityNodeInfo ?: return false
        if (runCatching { handle.isPassword }.getOrDefault(true)) return false
        val args = Bundle().apply {
            putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text)
        }
        return runCatching { handle.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, args) }
            .getOrDefault(false)
    }

    override fun scroll(node: WindowNode?, direction: String): Boolean {
        val identity = foregroundIdentity() ?: return false
        if (!container.controlSession.packageGranted(identity.packageName)) return false
        val handle = node?.handle as? AccessibilityNodeInfo
        if (handle != null && actionAllowedForNode(node)) {
            val action = when (direction) {
                "down" -> AccessibilityNodeInfo.ACTION_SCROLL_FORWARD
                "up" -> AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD
                "right", "left" -> return swipe(direction)
                else -> return false
            }
            val ok = runCatching { handle.performAction(action) }.getOrDefault(false)
            if (ok) return true
        }
        return swipe(direction)
    }

    override fun swipe(direction: String): Boolean {
        if (!accessibilityBound()) return false
        if (container.controlSession.state.value.route == ControlProjection.ROUTE_BACKGROUND) return false
        val active = preferredWindow(Display.DEFAULT_DISPLAY) ?: return false
        val root = active.root ?: return false
        val pkg = root.packageName?.toString().orEmpty()
        if (!container.controlSession.packageGranted(pkg)) return false
        val rect = Rect()
        runCatching { root.getBoundsInScreen(rect) }
        if (rect.width() <= 0 || rect.height() <= 0) return false
        val insetX = (rect.width() * 0.25f).coerceAtLeast(1f)
        val insetY = (rect.height() * 0.25f).coerceAtLeast(1f)
        val cx = rect.exactCenterX()
        val cy = rect.exactCenterY()
        val path = Path()
        when (direction) {
            "down" -> { path.moveTo(cx, rect.bottom - insetY); path.lineTo(cx, rect.top + insetY) }
            "up" -> { path.moveTo(cx, rect.top + insetY); path.lineTo(cx, rect.bottom - insetY) }
            "right" -> { path.moveTo(rect.left + insetX, cy); path.lineTo(rect.right - insetX, cy) }
            "left" -> { path.moveTo(rect.right - insetX, cy); path.lineTo(rect.left + insetX, cy) }
            else -> return false
        }
        val gesture = GestureDescription.Builder()
            .addStroke(GestureDescription.StrokeDescription(path, 0L, 220L))
            .build()
        return runCatching { dispatchGesture(gesture, null, null) }.getOrDefault(false)
    }

    override fun back(): Boolean {
        if (container.controlSession.state.value.route == ControlProjection.ROUTE_BACKGROUND) return false
        val identity = foregroundIdentity() ?: return false
        if (!container.controlSession.packageGranted(identity.packageName)) {
            return false
        }
        return runCatching { performGlobalAction(GLOBAL_ACTION_BACK) }.getOrDefault(false)
    }

    override fun home(): Boolean {
        if (container.controlSession.state.value.route == ControlProjection.ROUTE_BACKGROUND) return false
        if (!accessibilityBound()) return false
        return runCatching { performGlobalAction(GLOBAL_ACTION_HOME) }.getOrDefault(false)
    }

    override fun launchPackage(packageName: String): LaunchOutcome {
        if (!ControlPolicy.isEligiblePackage(packageName)) return LaunchOutcome.FAILED
        val intent = runCatching { packageManager.getLaunchIntentForPackage(packageName) }.getOrNull()
            ?: return LaunchOutcome.FAILED
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED)
        return try {
            val activity = MainActivity.current()?.takeIf { !it.isFinishing }
            if (activity != null) activity.startActivity(intent) else startActivity(intent)
            LaunchOutcome.LAUNCHED
        } catch (_: SecurityException) {
            LaunchOutcome.BLOCKED_BACKGROUND
        } catch (_: Throwable) {
            LaunchOutcome.FAILED
        }
    }

    override fun launchableApps(): List<AppEntry> {
        val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        val activities = runCatching {
            if (Build.VERSION.SDK_INT >= 33) {
                packageManager.queryIntentActivities(intent, android.content.pm.PackageManager.ResolveInfoFlags.of(0))
            } else {
                @Suppress("DEPRECATION")
                packageManager.queryIntentActivities(intent, 0)
            }
        }.getOrDefault(emptyList())
        return activities.mapNotNull { info ->
            val pkg = info.activityInfo?.packageName ?: return@mapNotNull null
            if (!ControlPolicy.isEligiblePackage(pkg)) return@mapNotNull null
            val label = runCatching { info.loadLabel(packageManager)?.toString() }.getOrNull().orEmpty().ifBlank { pkg }
            AppEntry(pkg, label)
        }.distinctBy { it.packageName }.sortedBy { it.label.lowercase() }
    }

    override fun apiLevel(): Int = Build.VERSION.SDK_INT

    private fun windowBounds(windowId: Int): List<Int> {
        val rect = Rect()
        val active = runCatching { windows.firstOrNull { it.id == windowId } }.getOrNull()
        runCatching { active?.getBoundsInScreen(rect) }
        return if (rect.width() > 0 && rect.height() > 0) {
            listOf(rect.left, rect.top, rect.right, rect.bottom)
        } else emptyList()
    }

    override fun takeWindowFrame(windowId: Int, isCancelled: () -> Boolean): WindowFrame? {
        if (Build.VERSION.SDK_INT < 34) return null
        if (isCancelled()) return null
        val latch = CountDownLatch(1)
        val frameRef = AtomicReference<WindowFrame?>(null)
        val bounds = windowBounds(windowId)
        val result = runCatching {
            takeScreenshotOfWindow(windowId, captureExecutor, object : TakeScreenshotCallback {
                override fun onSuccess(screenshot: ScreenshotResult) {
                    try {
                        val buffer = screenshot.hardwareBuffer
                        val wrapped = Bitmap.wrapHardwareBuffer(buffer, screenshot.colorSpace)
                        try {
                            val source = wrapped ?: return
                            var scale = 1.0
                            val maxDim = maxOf(source.width, source.height)
                            if (maxDim > MAX_SCREENSHOT_DIM) {
                                scale = MAX_SCREENSHOT_DIM.toDouble() / maxDim.toDouble()
                            }
                            val sw = (source.width * scale).toInt().coerceAtLeast(1)
                            val sh = (source.height * scale).toInt().coerceAtLeast(1)
                            val scaled = if (sw == source.width && sh == source.height) {
                                source
                            } else {
                                Bitmap.createScaledBitmap(source, sw, sh, true)
                            }
                            var qualityBitmap = scaled
                            var bytes: ByteArray
                            var attempts = 0
                            while (true) {
                                val out = ByteArrayOutputStream()
                                qualityBitmap.compress(Bitmap.CompressFormat.JPEG, 82, out)
                                bytes = out.toByteArray()
                                if (bytes.size <= MAX_SCREENSHOT_BYTES || attempts >= 3) break
                                val nextW = (qualityBitmap.width * 0.75).toInt().coerceAtLeast(1)
                                val nextH = (qualityBitmap.height * 0.75).toInt().coerceAtLeast(1)
                                val next = Bitmap.createScaledBitmap(qualityBitmap, nextW, nextH, true)
                                if (next !== qualityBitmap) qualityBitmap.recycle()
                                qualityBitmap = next
                                attempts += 1
                            }
                            val finalWidth = qualityBitmap.width
                            val finalHeight = qualityBitmap.height
                            if (qualityBitmap !== scaled) qualityBitmap.recycle()
                            if (scaled !== source) scaled.recycle()
                            if (bytes.size <= MAX_SCREENSHOT_BYTES) {
                                frameRef.set(
                                    WindowFrame(
                                        bytes = bytes,
                                        width = finalWidth,
                                        height = finalHeight,
                                        windowBounds = bounds,
                                    ),
                                )
                            }
                        } finally {
                            if (wrapped != null) runCatching { wrapped.recycle() }
                            runCatching { buffer.close() }
                        }
                    } catch (_: Throwable) {
                        // Return no frame; caller reports capture_failed.
                    } finally {
                        latch.countDown()
                    }
                }

                override fun onFailure(errorCode: Int) {
                    latch.countDown()
                }
            })
        }
        if (result.isFailure) return null
        // Wait in short slices so request cancellation/timeout does not pin
        // the worker thread for the full capture timeout. A late callback still
        // closes its hardware buffer and is discarded because frameRef is ignored.
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
        while (System.nanoTime() < deadline) {
            if (latch.await(50, TimeUnit.MILLISECONDS)) {
                if (isCancelled()) return null
                return frameRef.get()
            }
            if (isCancelled()) return null
        }
        return null
    }

    companion object {
        val instance = AtomicReference<XgrassAccessibilityService?>(null)
        private const val MAX_TREE_NODES = 700
        private const val MAX_TREE_DEPTH = 10
        private const val MAX_SCREENSHOT_DIM = 1024
        private const val MAX_SCREENSHOT_BYTES = 1_500_000

        fun isConnected(): Boolean = instance.get() != null
    }
}

package com.xgrass.chat.cua

import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.PixelFormat
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.ImageReader
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.view.WindowManager
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import rikka.shizuku.Shizuku
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.concurrent.atomic.AtomicReference

data class ShellResult(val exitCode: Int, val stdout: String = "", val stderr: String = "")

interface PrivilegedShell {
    fun isAvailable(): Boolean
    fun permissionGranted(): Boolean = isAvailable()
    fun requestPermission(): Boolean = false
    fun exec(command: List<String>, timeoutMs: Long = 8_000L): ShellResult
    fun disconnect() {}
}

interface AdbConnector : PrivilegedShell {
    fun pair(port: Int, code: String): Boolean
    fun connect(port: Int): Boolean
}

interface VirtualDisplayHandle {
    val displayId: Int
    fun latestFrame(): WindowFrame?
    fun release()
}

fun interface VirtualDisplayFactory {
    fun create(): VirtualDisplayHandle?
}

object UnavailableShell : PrivilegedShell, AdbConnector {
    override fun isAvailable(): Boolean = false
    override fun exec(command: List<String>, timeoutMs: Long): ShellResult =
        ShellResult(1, stderr = "channel_unavailable")
    override fun pair(port: Int, code: String): Boolean = false
    override fun connect(port: Int): Boolean = false
}

data class BackgroundScreenState(
    val channel: String = CHANNEL_NONE,
    val phase: String = PHASE_DISCONNECTED,
    val displayId: Int? = null,
    val surfaceEpoch: Long = 0L,
    val reason: String? = null,
    val shizukuInstalled: Boolean = false,
    val shizukuGranted: Boolean = false,
    val apiSupported: Boolean = false,
) {
    val isReady: Boolean
        get() = phase == PHASE_READY && displayId != null
    val channelConnected: Boolean
        get() = phase == PHASE_CONNECTED || phase == PHASE_OCCUPYING || phase == PHASE_READY

    companion object {
        const val CHANNEL_NONE = "none"
        const val CHANNEL_SHIZUKU = "shizuku"
        const val CHANNEL_ADB = "adb"
        const val PHASE_DISCONNECTED = "disconnected"
        const val PHASE_PAIRING = "pairing"
        const val PHASE_CONNECTING = "connecting"
        const val PHASE_CONNECTED = "connected"
        const val PHASE_OCCUPYING = "occupying"
        const val PHASE_READY = "ready"
        const val PHASE_FAILED = "failed"
        const val PHASE_UNSUPPORTED = "unsupported"
    }
}

sealed interface ChannelResult {
    data object Ok : ChannelResult
    data object Pending : ChannelResult
    data class Failed(val code: String, val message: String) : ChannelResult
}

sealed interface OccupyResult {
    data class Occupied(val displayId: Int, val surfaceEpoch: Long) : OccupyResult
    data class Failed(val code: String, val message: String) : OccupyResult
}

/**
 * Optional Android 14+ background virtual screen. Privileged input is only
 * accepted from an explicit Shizuku or local wireless-debug channel. The
 * session never falls back to the main display.
 */
class BackgroundScreenSession(
    private val apiLevel: () -> Int,
    private val shizuku: PrivilegedShell = UnavailableShell,
    private val adb: AdbConnector = UnavailableShell,
    private val displayFactory: VirtualDisplayFactory = VirtualDisplayFactory { null },
    private val platformFactory: (Int, () -> WindowFrame?) -> ControlPlatform? = { _, _ -> null },
) {
    private val lock = Any()
    private val _state = MutableStateFlow(BackgroundScreenState(apiSupported = apiLevel() >= 34))
    val state: StateFlow<BackgroundScreenState> = _state
    private var display: VirtualDisplayHandle? = null
    private var livePlatform: ControlPlatform? = null

    fun refresh() {
        synchronized(lock) {
            val current = _state.value
            val supported = apiLevel() >= 34
            _state.value = current.copy(
                apiSupported = supported,
                shizukuInstalled = shizuku.isAvailable(),
                shizukuGranted = shizuku.permissionGranted(),
                phase = if (!supported && current.channel != BackgroundScreenState.CHANNEL_NONE) {
                    BackgroundScreenState.PHASE_UNSUPPORTED
                } else {
                    current.phase
                },
                reason = if (!supported && current.channel != BackgroundScreenState.CHANNEL_NONE) {
                    "api_unsupported"
                } else {
                    current.reason
                },
            )
        }
    }

    fun selectChannel(channel: String): ChannelResult {
        val normalized = channel.trim().lowercase()
        if (normalized != BackgroundScreenState.CHANNEL_SHIZUKU &&
            normalized != BackgroundScreenState.CHANNEL_ADB &&
            normalized != BackgroundScreenState.CHANNEL_NONE
        ) {
            return ChannelResult.Failed("INVALID_CHANNEL", "未知的后台屏通道")
        }
        synchronized(lock) {
            if (_state.value.phase == BackgroundScreenState.PHASE_READY ||
                _state.value.phase == BackgroundScreenState.PHASE_OCCUPYING
            ) {
                return ChannelResult.Failed("CHANNEL_BUSY", "请先停止当前后台屏控制再切换通道")
            }
            releaseLocked("channel_changed")
            val supported = apiLevel() >= 34
            _state.value = BackgroundScreenState(
                channel = normalized,
                phase = when {
                    normalized == BackgroundScreenState.CHANNEL_NONE -> BackgroundScreenState.PHASE_DISCONNECTED
                    !supported -> BackgroundScreenState.PHASE_UNSUPPORTED
                    else -> BackgroundScreenState.PHASE_DISCONNECTED
                },
                apiSupported = supported,
                shizukuInstalled = shizuku.isAvailable(),
                shizukuGranted = shizuku.permissionGranted(),
                reason = if (!supported && normalized != BackgroundScreenState.CHANNEL_NONE) {
                    "api_unsupported"
                } else {
                    null
                },
            )
        }
        return ChannelResult.Ok
    }

    fun connectShizuku(): ChannelResult {
        synchronized(lock) {
            if (apiLevel() < 34) {
                _state.value = _state.value.copy(
                    channel = BackgroundScreenState.CHANNEL_SHIZUKU,
                    phase = BackgroundScreenState.PHASE_UNSUPPORTED,
                    reason = "api_unsupported",
                )
                return ChannelResult.Failed("API_UNSUPPORTED", "当前系统低于 Android 14，不支持后台屏。")
            }
            _state.value = _state.value.copy(
                channel = BackgroundScreenState.CHANNEL_SHIZUKU,
                phase = BackgroundScreenState.PHASE_CONNECTING,
                reason = null,
                shizukuInstalled = shizuku.isAvailable(),
                shizukuGranted = shizuku.permissionGranted(),
            )
            if (!shizuku.isAvailable()) {
                _state.value = _state.value.copy(
                    phase = BackgroundScreenState.PHASE_FAILED,
                    reason = "shizuku_unavailable",
                )
                return ChannelResult.Failed("ROUTE_UNAVAILABLE", "未检测到 Shizuku。安装并启动后再试；不会改用主屏。")
            }
            if (!shizuku.permissionGranted()) {
                val requested = shizuku.requestPermission()
                _state.value = _state.value.copy(
                    phase = if (requested) BackgroundScreenState.PHASE_CONNECTING else BackgroundScreenState.PHASE_FAILED,
                    reason = if (requested) "shizuku_permission" else "shizuku_denied",
                )
                return if (requested) ChannelResult.Pending else ChannelResult.Failed(
                    "ROUTE_UNAVAILABLE",
                    "Shizuku 未授权。请在 Shizuku 中允许 Xgrass 后再试；不会改用主屏。",
                )
            }
            _state.value = _state.value.copy(
                phase = BackgroundScreenState.PHASE_CONNECTED,
                shizukuGranted = true,
                reason = null,
            )
        }
        return ChannelResult.Ok
    }

    fun pairAdb(port: Int, code: String): ChannelResult {
        val trimmed = code.trim()
        if (port !in 1..65535 || !trimmed.matches(Regex("\\d{6}"))) {
            return ChannelResult.Failed("INVALID_PAIRING", "请输入无线调试配对端口和 6 位配对码。")
        }
        synchronized(lock) {
            if (apiLevel() < 34) {
                _state.value = _state.value.copy(
                    channel = BackgroundScreenState.CHANNEL_ADB,
                    phase = BackgroundScreenState.PHASE_UNSUPPORTED,
                    reason = "api_unsupported",
                )
                return ChannelResult.Failed("API_UNSUPPORTED", "当前系统低于 Android 14，不支持后台屏。")
            }
            _state.value = _state.value.copy(
                channel = BackgroundScreenState.CHANNEL_ADB,
                phase = BackgroundScreenState.PHASE_PAIRING,
                reason = null,
            )
            val ok = adb.pair(port, trimmed)
            _state.value = _state.value.copy(
                phase = if (ok) BackgroundScreenState.PHASE_DISCONNECTED else BackgroundScreenState.PHASE_FAILED,
                reason = if (ok) null else "adb_pair_failed",
            )
            return if (ok) ChannelResult.Ok else ChannelResult.Failed(
                "ROUTE_UNAVAILABLE",
                "无线调试配对失败。请在系统开发者选项中核对端口和配对码；不会改用主屏。",
            )
        }
    }

    fun connectAdb(port: Int): ChannelResult {
        if (port !in 1..65535) {
            return ChannelResult.Failed("INVALID_PORT", "请输入无线调试连接端口。")
        }
        synchronized(lock) {
            if (apiLevel() < 34) {
                _state.value = _state.value.copy(
                    channel = BackgroundScreenState.CHANNEL_ADB,
                    phase = BackgroundScreenState.PHASE_UNSUPPORTED,
                    reason = "api_unsupported",
                )
                return ChannelResult.Failed("API_UNSUPPORTED", "当前系统低于 Android 14，不支持后台屏。")
            }
            _state.value = _state.value.copy(
                channel = BackgroundScreenState.CHANNEL_ADB,
                phase = BackgroundScreenState.PHASE_CONNECTING,
                reason = null,
            )
            val ok = adb.connect(port)
            _state.value = _state.value.copy(
                phase = if (ok) BackgroundScreenState.PHASE_CONNECTED else BackgroundScreenState.PHASE_FAILED,
                reason = if (ok) null else "adb_connect_failed",
            )
            return if (ok) ChannelResult.Ok else ChannelResult.Failed(
                "ROUTE_UNAVAILABLE",
                "无法连接本机无线调试。请确认已配对并输入连接端口；不会改用主屏。",
            )
        }
    }

    fun occupy(packages: Collection<String>): OccupyResult {
        synchronized(lock) {
            if (apiLevel() < 34) {
                return OccupyResult.Failed("API_UNSUPPORTED", "当前系统低于 Android 14，不支持后台屏。")
            }
            val current = _state.value
            if (current.phase != BackgroundScreenState.PHASE_CONNECTED &&
                current.phase != BackgroundScreenState.PHASE_READY
            ) {
                return OccupyResult.Failed("ROUTE_UNAVAILABLE", "后台屏通道未连接，不会改用主屏。")
            }
            val systemWide = packages.any { it.trim() == ControlPolicy.ALL_PACKAGES_TOKEN }
            val allowed = if (systemWide) {
                listOf(ControlPolicy.ALL_PACKAGES_TOKEN)
            } else {
                packages.map { it.trim() }.filter { ControlPolicy.isEligiblePackage(it) }
            }
            if (allowed.isEmpty()) {
                return OccupyResult.Failed("NO_APPS_SELECTED", "请至少选择一个允许控制的应用。")
            }
            _state.value = current.copy(phase = BackgroundScreenState.PHASE_OCCUPYING, reason = null)
            releaseDisplayLocked()
            val created = displayFactory.create()
            if (created == null || created.displayId <= 0) {
                _state.value = current.copy(
                    phase = BackgroundScreenState.PHASE_FAILED,
                    displayId = null,
                    reason = "display_create_failed",
                )
                return OccupyResult.Failed("ROUTE_UNAVAILABLE", "无法创建后台虚拟屏，不会改用主屏。")
            }
            if (!systemWide) {
                val shell = activeShellLocked()
                val launch = shell.exec(
                    listOf(
                        "am", "start", "--display", created.displayId.toString(),
                        "-a", "android.intent.action.MAIN",
                        "-c", "android.intent.category.LAUNCHER",
                        allowed.first(),
                    ),
                )
                if (launch.exitCode != 0) {
                    created.release()
                    _state.value = current.copy(
                        phase = BackgroundScreenState.PHASE_FAILED,
                        displayId = null,
                        reason = "launch_failed",
                    )
                    return OccupyResult.Failed(
                        "ROUTE_UNAVAILABLE",
                        "无法在后台屏启动应用，不会改用主屏。",
                    )
                }
            }
            display = created
            val epoch = current.surfaceEpoch + 1L
            livePlatform = platformFactory(created.displayId) { created.latestFrame() }
            _state.value = current.copy(
                phase = BackgroundScreenState.PHASE_READY,
                displayId = created.displayId,
                surfaceEpoch = epoch,
                reason = null,
            )
            return OccupyResult.Occupied(created.displayId, epoch)
        }
    }

    fun release(reason: String) {
        synchronized(lock) { releaseLocked(reason) }
    }

    fun isReady(): Boolean = synchronized(lock) { _state.value.isReady }

    fun displayId(): Int? = synchronized(lock) { _state.value.displayId }

    fun latestFrame(): WindowFrame? = synchronized(lock) { display?.latestFrame() }

    fun controlPlatform(): ControlPlatform? = synchronized(lock) {
        if (!_state.value.isReady) null else livePlatform
    }

    fun onShizukuPermissionResult(granted: Boolean) {
        synchronized(lock) {
            if (_state.value.channel != BackgroundScreenState.CHANNEL_SHIZUKU) return
            _state.value = _state.value.copy(
                shizukuGranted = granted,
                phase = if (granted) BackgroundScreenState.PHASE_CONNECTED else BackgroundScreenState.PHASE_FAILED,
                reason = if (granted) null else "shizuku_denied",
            )
        }
    }

    private fun activeShellLocked(): PrivilegedShell =
        if (_state.value.channel == BackgroundScreenState.CHANNEL_ADB) adb else shizuku

    private fun releaseLocked(reason: String) {
        releaseDisplayLocked()
        val current = _state.value
        if (current.channel == BackgroundScreenState.CHANNEL_ADB) adb.disconnect()
        _state.value = current.copy(
            phase = when {
                current.channel == BackgroundScreenState.CHANNEL_NONE -> BackgroundScreenState.PHASE_DISCONNECTED
                !current.apiSupported -> BackgroundScreenState.PHASE_UNSUPPORTED
                else -> BackgroundScreenState.PHASE_DISCONNECTED
            },
            displayId = null,
            reason = reason,
        )
    }

    private fun releaseDisplayLocked() {
        livePlatform = null
        runCatching { display?.release() }
        display = null
    }

}

/**
 * Accessibility-backed actions restricted to a single display. Global main
 * display gestures and BACK are never used as a substitute.
 */
class AccessibilityDisplayPlatform(
    private val displayId: Int,
    private val frameProvider: () -> WindowFrame? = { null },
) : ControlPlatform {
    private fun service(): XgrassAccessibilityService? = XgrassAccessibilityService.instance.get()

    override fun accessibilityBound(): Boolean = service()?.accessibilityBound() == true
    override fun foregroundIdentity(): WindowIdentity? = service()?.foregroundIdentityOnDisplay(displayId)
    override fun readActiveWindow(): WindowInfo? = service()?.readActiveWindowOnDisplay(displayId)
    override fun click(node: WindowNode): Boolean = service()?.click(node) == true
    override fun setText(node: WindowNode, text: String): Boolean = service()?.setText(node, text) == true
    override fun scroll(node: WindowNode?, direction: String): Boolean =
        service()?.scrollOnDisplay(node, direction, displayId) == true
    override fun swipe(direction: String): Boolean = false
    override fun back(): Boolean = service()?.dismissOnDisplay(displayId) == true
    override fun launchPackage(packageName: String): LaunchOutcome = LaunchOutcome.FAILED
    override fun launchableApps(): List<AppEntry> = service()?.launchableApps().orEmpty()
    override fun apiLevel(): Int = service()?.apiLevel() ?: Build.VERSION.SDK_INT
    override fun takeWindowFrame(windowId: Int, isCancelled: () -> Boolean): WindowFrame? {
        val captured = service()?.takeWindowFrame(windowId, isCancelled)
        if (captured != null) return captured
        if (isCancelled()) return null
        return frameProvider()
    }
}

class AndroidShizukuShell : PrivilegedShell {
    override fun isAvailable(): Boolean = runCatching { Shizuku.pingBinder() }.getOrDefault(false)

    override fun permissionGranted(): Boolean = runCatching {
        isAvailable() && Shizuku.checkSelfPermission() == PackageManager.PERMISSION_GRANTED
    }.getOrDefault(false)

    override fun requestPermission(): Boolean = runCatching {
        if (!isAvailable()) return false
        if (permissionGranted()) return true
        Shizuku.requestPermission(REQUEST_CODE)
        true
    }.getOrDefault(false)

    override fun exec(command: List<String>, timeoutMs: Long): ShellResult {
        if (!permissionGranted()) return ShellResult(1, stderr = "shizuku_unavailable")
        val remote = newProcess(command) ?: return ShellResult(1, stderr = "shizuku_process")
        return try {
            val stdout = runCatching {
                (remote.javaClass.getMethod("getInputStream").invoke(remote) as? java.io.InputStream)
                    ?.bufferedReader()?.readText().orEmpty()
            }.getOrDefault("")
            val stderr = runCatching {
                (remote.javaClass.getMethod("getErrorStream").invoke(remote) as? java.io.InputStream)
                    ?.bufferedReader()?.readText().orEmpty()
            }.getOrDefault("")
            val code = runCatching {
                val wait = remote.javaClass.methods.firstOrNull { it.name == "waitFor" && it.parameterCount == 0 }
                (wait?.invoke(remote) as? Int) ?: 1
            }.getOrDefault(1)
            ShellResult(code, stdout, stderr)
        } finally {
            runCatching { remote.javaClass.getMethod("destroy").invoke(remote) }
        }
    }

    private fun newProcess(command: List<String>): Any? = runCatching {
        val method = Shizuku::class.java.getDeclaredMethod(
            "newProcess",
            Array<String>::class.java,
            Array<String>::class.java,
            String::class.java,
        )
        method.isAccessible = true
        method.invoke(null, command.toTypedArray(), null, null)
    }.getOrNull()

    companion object {
        const val REQUEST_CODE = 9001
    }
}

class AndroidAdbShell internal constructor(
    private val wireless: AdbWirelessClient,
) : AdbConnector {
    constructor(storeDir: File) : this(AdbWirelessEndpoint(File(storeDir, "adb-wireless")))

    override fun isAvailable(): Boolean = wireless.isConnected()
    override fun permissionGranted(): Boolean = isAvailable()

    override fun pair(port: Int, code: String): Boolean {
        if (!AdbPairing.pairingInputsValid(port, code)) return false
        return runCatching { wireless.pair(AdbPairing.LOCAL_HOST, port, code) }.getOrDefault(false)
    }

    override fun connect(port: Int): Boolean {
        if (port !in 1..65535) return false
        return runCatching { wireless.connect(AdbPairing.LOCAL_HOST, port) }.getOrDefault(false)
    }

    override fun exec(command: List<String>, timeoutMs: Long): ShellResult {
        return runCatching { wireless.exec(command, timeoutMs) }.getOrElse {
            ShellResult(1, stderr = "adb_exec_failed")
        }
    }

    override fun disconnect() {
        wireless.disconnect()
    }
}

class AndroidVirtualDisplayFactory(private val context: Context) : VirtualDisplayFactory {
    override fun create(): VirtualDisplayHandle? {
        if (Build.VERSION.SDK_INT < 34) return null
        val metrics = defaultBackgroundDisplaySize(context)
        val w = metrics.first
        val h = metrics.second
        val dpi = metrics.third
        val reader = ImageReader.newInstance(w, h, PixelFormat.RGBA_8888, 2)
        val thread = HandlerThread("xgrass-bg-display").apply { start() }
        val handler = Handler(thread.looper)
        val latest = AtomicReference<WindowFrame?>(null)
        reader.setOnImageAvailableListener({ source ->
            val image = runCatching { source.acquireLatestImage() }.getOrNull() ?: return@setOnImageAvailableListener
            try {
                val plane = image.planes.firstOrNull() ?: return@setOnImageAvailableListener
                val buffer = plane.buffer
                val pixelStride = plane.pixelStride
                val rowStride = plane.rowStride
                val rowPadding = rowStride - pixelStride * w
                val bitmapWidth = w + if (pixelStride == 0) 0 else rowPadding / pixelStride
                val bitmap = Bitmap.createBitmap(bitmapWidth.coerceAtLeast(w), h, Bitmap.Config.ARGB_8888)
                buffer.rewind()
                bitmap.copyPixelsFromBuffer(buffer)
                val cropped = if (bitmap.width == w) bitmap else Bitmap.createBitmap(bitmap, 0, 0, w, h)
                val out = ByteArrayOutputStream()
                cropped.compress(Bitmap.CompressFormat.JPEG, 70, out)
                latest.set(WindowFrame(out.toByteArray(), w, h, listOf(0, 0, w, h)))
                if (cropped !== bitmap) cropped.recycle()
                bitmap.recycle()
            } catch (_: Throwable) {
                // Drop the frame; preview reports capture_failed without touching main.
            } finally {
                runCatching { image.close() }
            }
        }, handler)
        val flags = DisplayManager.VIRTUAL_DISPLAY_FLAG_PUBLIC or
            DisplayManager.VIRTUAL_DISPLAY_FLAG_PRESENTATION
        val dm = context.getSystemService(Context.DISPLAY_SERVICE) as DisplayManager
        val virtual = runCatching {
            dm.createVirtualDisplay("xgrass-bg", w, h, dpi, reader.surface, flags)
        }.getOrNull()
        if (virtual == null) {
            runCatching { reader.close() }
            runCatching { thread.quitSafely() }
            return null
        }
        return object : VirtualDisplayHandle {
            override val displayId: Int = virtual.display.displayId
            override fun latestFrame(): WindowFrame? = latest.get()
            override fun release() {
                runCatching { virtual.release() }
                runCatching { reader.close() }
                runCatching { thread.quitSafely() }
                latest.set(null)
            }
        }
    }
}

fun defaultBackgroundDisplaySize(context: Context): Triple<Int, Int, Int> {
    val wm = context.getSystemService(Context.WINDOW_SERVICE) as WindowManager
    val bounds = if (Build.VERSION.SDK_INT >= 30) {
        wm.currentWindowMetrics.bounds
    } else {
        val display = wm.defaultDisplay
        val size = android.graphics.Point()
        @Suppress("DEPRECATION")
        display.getRealSize(size)
        android.graphics.Rect(0, 0, size.x, size.y)
    }
    val width = bounds.width().coerceAtLeast(320)
    val height = bounds.height().coerceAtLeast(640)
    val dpi = context.resources.displayMetrics.densityDpi.coerceAtLeast(160)
    return Triple(width, height, dpi)
}

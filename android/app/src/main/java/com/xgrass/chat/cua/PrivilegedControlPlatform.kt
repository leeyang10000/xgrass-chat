package com.xgrass.chat.cua

import android.os.Build

/**
 * Short-lived node reference issued by a privileged auxiliary executor. The
 * auxiliary side must verify backend, epoch, display, package, window, expiry
 * and allowed action scope again before acting. References never cross into
 * model prompts, logs or persistent storage.
 */
data class PrivilegedNodeHandle(
    val backend: String,
    val backendEpoch: Long,
    val displayId: Int,
    val packageName: String,
    val windowId: Int,
    val ref: String,
    val expiresAtElapsed: Long,
    val allowedActions: Set<String>,
)

/**
 * Typed, bounded channel implemented by a verified auxiliary executor
 * (Shizuku UserService / local wireless-debug agent). It exposes no arbitrary
 * shell command, clipboard relay or remote-host parameter. Implementations
 * must not write window trees to shared storage and must destroy the helper
 * session on disconnect.
 *
 * Production supplies a typed Shizuku UserService or a loopback wireless-debug
 * helper. Tests inject [InMemoryPrivilegedTransport]. Missing capability is
 * reported as BACKEND_UNAVAILABLE; these backends never fake accessibility.
 */
interface PrivilegedControlTransport {
    val backend: String
    fun isReady(): Boolean
    fun backendEpoch(): Long
    fun capabilities(): ControlCapabilities
    fun foregroundIdentity(displayId: Int, epoch: Long): WindowIdentity?
    fun readActiveWindow(displayId: Int, epoch: Long): WindowInfo?
    fun click(node: WindowNode, displayId: Int, epoch: Long): Boolean
    fun setText(node: WindowNode, text: String, displayId: Int, epoch: Long): Boolean
    fun scroll(node: WindowNode?, direction: String, displayId: Int, epoch: Long): Boolean
    fun swipe(direction: String, displayId: Int, epoch: Long): Boolean
    fun back(displayId: Int, epoch: Long): Boolean
    fun launchPackage(packageName: String, displayId: Int, epoch: Long): LaunchOutcome
    fun launchableApps(): List<AppEntry>
    fun takeWindowFrame(windowId: Int, displayId: Int, epoch: Long, isCancelled: () -> Boolean): WindowFrame?
    fun disconnect()
}

class UnavailablePrivilegedTransport(override val backend: String) : PrivilegedControlTransport {
    override fun isReady(): Boolean = false
    override fun backendEpoch(): Long = 0L
    override fun capabilities(): ControlCapabilities = ControlCapabilities(
        observe = false, click = false, typeText = false, scroll = false, swipe = false, back = false,
    )
    override fun foregroundIdentity(displayId: Int, epoch: Long): WindowIdentity? = null
    override fun readActiveWindow(displayId: Int, epoch: Long): WindowInfo? = null
    override fun click(node: WindowNode, displayId: Int, epoch: Long): Boolean = false
    override fun setText(node: WindowNode, text: String, displayId: Int, epoch: Long): Boolean = false
    override fun scroll(node: WindowNode?, direction: String, displayId: Int, epoch: Long): Boolean = false
    override fun swipe(direction: String, displayId: Int, epoch: Long): Boolean = false
    override fun back(displayId: Int, epoch: Long): Boolean = false
    override fun launchPackage(packageName: String, displayId: Int, epoch: Long): LaunchOutcome =
        LaunchOutcome.FAILED
    override fun launchableApps(): List<AppEntry> = emptyList()
    override fun takeWindowFrame(
        windowId: Int,
        displayId: Int,
        epoch: Long,
        isCancelled: () -> Boolean,
    ): WindowFrame? = null
    override fun disconnect() {}
}

/**
 * Shared main-screen platform for Shizuku and local wireless ADB. It requires
 * an explicitly bound channel epoch, validates short-lived handles locally and
 * delegates fixed typed operations only. It never touches the accessibility
 * service and never falls back to another backend or screen.
 */
open class PrivilegedControlPlatform(
    protected val expectedBackend: String,
    private val transport: PrivilegedControlTransport = UnavailablePrivilegedTransport(expectedBackend),
    private val clock: () -> Long,
    private val handleTtlMs: Long = 30_000L,
    private val apiLevelProvider: () -> Int = { Build.VERSION.SDK_INT },
) : ControlPlatform {
    private val lock = Any()
    private var boundEpoch: Long? = null
    private var displayId: Int = 0

    /** Bind the exact authorized channel epoch before grant activation. */
    fun bind(epoch: Long, display: Int = 0) {
        synchronized(lock) {
            boundEpoch = epoch
            displayId = display
        }
    }

    fun unbind() {
        synchronized(lock) {
            boundEpoch = null
        }
    }

    fun backendEpoch(): Long = transport.backendEpoch()

    fun capabilities(): ControlCapabilities = transport.capabilities()

    fun disconnect() {
        synchronized(lock) { boundEpoch = null }
        runCatching { transport.disconnect() }
    }

    override fun backendKind(): String = expectedBackend

    /** Real accessibility binding is never claimed by privileged backends. */
    override fun accessibilityBound(): Boolean = false

    override fun ready(): Boolean {
        if (transport.backend !in ControlProjection.BACKENDS) return false
        if (transport.backend != expectedBackend) return false
        if (!transport.isReady()) return false
        val epoch = transport.backendEpoch()
        if (epoch <= 0L) return false
        val bound = synchronized(lock) { boundEpoch }
        return bound == null || bound == epoch
    }

    private fun epoch(): Long = transport.backendEpoch()

    private fun currentDisplay(): Int = synchronized(lock) { displayId }

    private fun validHandle(node: WindowNode?, action: String): PrivilegedNodeHandle? {
        val handle = node?.handle as? PrivilegedNodeHandle ?: return null
        val now = clock()
        val epoch = epoch()
        val display = currentDisplay()
        if (handle.backend != expectedBackend) return null
        if (handle.backendEpoch != epoch) return null
        if (handle.displayId != display) return null
        if (handle.expiresAtElapsed < now) return null
        if (action !in handle.allowedActions) return null
        if (handle.ref.isBlank() || handle.packageName.isBlank()) return null
        return handle
    }

    private fun identityMatches(handle: PrivilegedNodeHandle): Boolean {
        val identity = runCatching { transport.foregroundIdentity(handle.displayId, epoch()) }.getOrNull()
        return identity != null &&
            identity.packageName == handle.packageName &&
            identity.windowId == handle.windowId
    }

    override fun foregroundIdentity(): WindowIdentity? {
        if (!ready()) return null
        return runCatching { transport.foregroundIdentity(currentDisplay(), epoch()) }.getOrNull()
    }

    override fun readActiveWindow(): WindowInfo? {
        if (!ready()) return null
        return runCatching { transport.readActiveWindow(currentDisplay(), epoch()) }.getOrNull()
    }

    override fun click(node: WindowNode): Boolean {
        if (!ready()) return false
        val handle = validHandle(node, "click") ?: return false
        if (!identityMatches(handle)) return false
        return runCatching { transport.click(node, handle.displayId, epoch()) }.getOrDefault(false)
    }

    override fun setText(node: WindowNode, text: String): Boolean {
        if (!ready()) return false
        if (text.length > 20_000) return false
        val handle = validHandle(node, "setText") ?: return false
        if (!identityMatches(handle)) return false
        return runCatching { transport.setText(node, text, handle.displayId, epoch()) }.getOrDefault(false)
    }

    override fun scroll(node: WindowNode?, direction: String): Boolean {
        if (!ready()) return false
        if (direction !in setOf("up", "down", "left", "right")) return false
        val active = foregroundIdentity() ?: return false
        if (node != null) {
            val handle = validHandle(node, "scroll") ?: return false
            if (handle.packageName != active.packageName || handle.windowId != active.windowId) return false
        }
        return runCatching { transport.scroll(node, direction, currentDisplay(), epoch()) }.getOrDefault(false)
    }

    override fun swipe(direction: String): Boolean {
        if (!ready()) return false
        if (direction !in setOf("up", "down", "left", "right")) return false
        return runCatching { transport.swipe(direction, currentDisplay(), epoch()) }.getOrDefault(false)
    }

    override fun back(): Boolean {
        if (!ready()) return false
        return runCatching { transport.back(currentDisplay(), epoch()) }.getOrDefault(false)
    }

    override fun launchPackage(packageName: String): LaunchOutcome {
        if (!ready()) return LaunchOutcome.FAILED
        if (!ControlPolicy.isEligiblePackage(packageName)) return LaunchOutcome.FAILED
        return runCatching { transport.launchPackage(packageName, currentDisplay(), epoch()) }
            .getOrDefault(LaunchOutcome.FAILED)
    }

    override fun launchableApps(): List<AppEntry> {
        if (!ready()) return emptyList()
        return runCatching { transport.launchableApps() }.getOrDefault(emptyList())
    }

    override fun apiLevel(): Int = apiLevelProvider()

    override fun takeWindowFrame(windowId: Int, isCancelled: () -> Boolean): WindowFrame? {
        if (!ready()) return null
        if (!transport.capabilities().windowFrame) return null
        return runCatching {
            transport.takeWindowFrame(windowId, currentDisplay(), epoch(), isCancelled)
        }.getOrNull()
    }
}

class ShizukuControlPlatform(
    transport: PrivilegedControlTransport,
    clock: () -> Long,
    handleTtlMs: Long = 30_000L,
) : PrivilegedControlPlatform(
    expectedBackend = ControlProjection.BACKEND_SHIZUKU,
    transport = transport,
    clock = clock,
    handleTtlMs = handleTtlMs,
)

class AdbControlPlatform(
    transport: PrivilegedControlTransport,
    clock: () -> Long,
    handleTtlMs: Long = 30_000L,
) : PrivilegedControlPlatform(
    expectedBackend = ControlProjection.BACKEND_WIRELESS_ADB,
    transport = transport,
    clock = clock,
    handleTtlMs = handleTtlMs,
)

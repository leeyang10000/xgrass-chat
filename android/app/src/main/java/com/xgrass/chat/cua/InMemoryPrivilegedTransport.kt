package com.xgrass.chat.cua

import java.util.concurrent.atomic.AtomicLong

/**
 * Test/harness privileged transport. It never claims accessibility binding,
 * never falls back to another backend, and supports Unicode setText so JVM
 * tests can prove Shizuku/ADB independence from the Xgrass accessibility
 * service. Production never uses this class.
 */
class InMemoryPrivilegedTransport(
    override val backend: String,
    private val clock: () -> Long,
    private val handleTtlMs: Long = 30_000L,
    private val apiLevel: Int = 34,
) : PrivilegedControlTransport {
    private val lock = Any()
    private var ready = false
    private val epoch = AtomicLong(0L)
    private var identity: WindowIdentity? = null
    private var window: WindowInfo? = null
    private val nodes = LinkedHashMap<String, WindowNode>()
    private val apps = ArrayList<AppEntry>()
    var lastSetText: Pair<String, String>? = null
        private set
    var lastClickRef: String? = null
        private set
    var lastScroll: String? = null
        private set
    var reads = 0
        private set
    var writes = 0
        private set
    var disconnected = false
        private set

    fun connect(packageName: String, windowId: Int, root: WindowNode, label: String = packageName) {
        synchronized(lock) {
            disconnected = false
            ready = true
            epoch.incrementAndGet()
            identity = WindowIdentity(packageName, windowId)
            apps.clear()
            apps += AppEntry(packageName, label)
            installWindowLocked(packageName, windowId, root)
        }
    }

    fun updateWindow(packageName: String, windowId: Int, root: WindowNode) {
        synchronized(lock) {
            identity = WindowIdentity(packageName, windowId)
            installWindowLocked(packageName, windowId, root)
        }
    }

    fun markUnavailable() {
        synchronized(lock) {
            ready = false
            nodes.clear()
            window = null
        }
    }

    override fun isReady(): Boolean = synchronized(lock) { ready && !disconnected }

    override fun backendEpoch(): Long = epoch.get()

    override fun capabilities(): ControlCapabilities = ControlCapabilities(
        observe = true,
        launchApp = true,
        click = true,
        typeText = true,
        scroll = true,
        swipe = false,
        back = true,
        windowFrame = true,
        localOcr = false,
    )

    override fun foregroundIdentity(displayId: Int, epoch: Long): WindowIdentity? = synchronized(lock) {
        if (!ready || disconnected || epoch != this.epoch.get()) return null
        identity
    }

    override fun readActiveWindow(displayId: Int, epoch: Long): WindowInfo? = synchronized(lock) {
        if (!ready || disconnected || epoch != this.epoch.get()) return null
        reads += 1
        window
    }

    override fun click(node: WindowNode, displayId: Int, epoch: Long): Boolean = synchronized(lock) {
        val handle = node.handle as? PrivilegedNodeHandle ?: return false
        if (!ready || disconnected || epoch != this.epoch.get()) return false
        if (handle.ref !in nodes) return false
        lastClickRef = handle.ref
        writes += 1
        true
    }

    override fun setText(node: WindowNode, text: String, displayId: Int, epoch: Long): Boolean = synchronized(lock) {
        val handle = node.handle as? PrivilegedNodeHandle ?: return false
        if (!ready || disconnected || epoch != this.epoch.get()) return false
        val current = nodes[handle.ref] ?: return false
        if (!current.editable || current.password) return false
        lastSetText = handle.ref to text
        writes += 1
        val updated = current.copy(text = text)
        nodes[handle.ref] = updated
        val ident = identity ?: return false
        val rebuilt = rebuild(window?.root, handle.ref, updated)
        window = WindowInfo(ident.packageName, ident.windowId, rebuilt, window?.truncated == true, window?.bounds.orEmpty())
        true
    }

    override fun scroll(node: WindowNode?, direction: String, displayId: Int, epoch: Long): Boolean = synchronized(lock) {
        if (!ready || disconnected || epoch != this.epoch.get()) return false
        lastScroll = direction
        writes += 1
        true
    }

    override fun swipe(direction: String, displayId: Int, epoch: Long): Boolean = false

    override fun back(displayId: Int, epoch: Long): Boolean = synchronized(lock) {
        if (!ready || disconnected || epoch != this.epoch.get()) return false
        writes += 1
        true
    }

    override fun launchPackage(packageName: String, displayId: Int, epoch: Long): LaunchOutcome = synchronized(lock) {
        if (!ready || disconnected || epoch != this.epoch.get()) return LaunchOutcome.FAILED
        if (apps.none { it.packageName == packageName }) return LaunchOutcome.FAILED
        identity = WindowIdentity(packageName, identity?.windowId ?: 1)
        LaunchOutcome.LAUNCHED
    }

    override fun launchableApps(): List<AppEntry> = synchronized(lock) { apps.toList() }

    override fun takeWindowFrame(
        windowId: Int,
        displayId: Int,
        epoch: Long,
        isCancelled: () -> Boolean,
    ): WindowFrame? = synchronized(lock) {
        if (!ready || disconnected || epoch != this.epoch.get()) return null
        if (isCancelled()) return null
        val ident = identity ?: return null
        if (ident.windowId != windowId) return null
        WindowFrame(byteArrayOf(0xFF.toByte(), 0xD8.toByte(), 0xFF.toByte()), 32, 32, listOf(0, 0, 32, 32))
    }

    override fun disconnect() {
        synchronized(lock) {
            disconnected = true
            ready = false
            nodes.clear()
            window = null
        }
    }

    fun apiLevel(): Int = apiLevel

    private fun installWindowLocked(packageName: String, windowId: Int, root: WindowNode) {
        nodes.clear()
        val stamped = stamp(root, packageName, windowId, 1)
        window = WindowInfo(packageName, windowId, stamped, false, listOf(0, 0, 1080, 2400))
    }

    private fun stamp(node: WindowNode, packageName: String, windowId: Int, next: Int): WindowNode {
        var seq = next
        fun walk(current: WindowNode): WindowNode {
            val ref = "n$seq"
            seq += 1
            val handle = PrivilegedNodeHandle(
                backend = backend,
                backendEpoch = epoch.get(),
                displayId = 0,
                packageName = packageName,
                windowId = windowId,
                ref = ref,
                expiresAtElapsed = clock() + handleTtlMs,
                allowedActions = buildSet {
                    if (current.clickable) add("click")
                    if (current.editable) add("setText")
                    if (current.scrollable) add("scroll")
                },
            )
            val children = current.children.map { walk(it) }
            val stamped = current.copy(handle = handle, children = children)
            nodes[ref] = stamped
            return stamped
        }
        return walk(node)
    }

    private fun rebuild(root: WindowNode?, ref: String, replacement: WindowNode): WindowNode? {
        if (root == null) return null
        val handle = root.handle as? PrivilegedNodeHandle
        if (handle?.ref == ref) return replacement.copy(children = root.children)
        return root.copy(children = root.children.mapNotNull { rebuild(it, ref, replacement) })
    }
}

package com.xgrass.chat.cua

import android.content.Context
import com.google.gson.JsonObject
import java.util.concurrent.atomic.AtomicLong

/**
 * Local wireless-debug privileged transport. It only talks to loopback ADB
 * and sends typed JSON to a helper process; it never accepts a remote host
 * or an arbitrary shell string from the model.
 */
class AdbPrivilegedTransport(
    private val context: Context,
    private val adb: AdbConnector,
    private val clock: () -> Long,
    private val handleTtlMs: Long = 30_000L,
) : PrivilegedControlTransport {
    override val backend: String = ControlProjection.BACKEND_WIRELESS_ADB
    private val epoch = AtomicLong(0)
    @Volatile private var connected = false

    fun attach(): Boolean {
        if (!adb.isAvailable()) return false
        connected = true
        epoch.incrementAndGet()
        return true
    }

    override fun isReady(): Boolean = connected && adb.isAvailable() && epoch.get() > 0L

    override fun backendEpoch(): Long = epoch.get()

    override fun capabilities(): ControlCapabilities = ControlCapabilities(
        observe = true, launchApp = false, click = true, typeText = true,
        scroll = true, swipe = false, back = true, windowFrame = true,
    )

    override fun foregroundIdentity(displayId: Int, epoch: Long): WindowIdentity? {
        val data = invoke(PrivilegedUiProtocol.OP_FOREGROUND, epoch, displayId)?.data ?: return null
        val pkg = data.get("packageName")?.asString ?: return null
        val windowId = data.get("windowId")?.asInt ?: return null
        return WindowIdentity(pkg, windowId)
    }

    override fun readActiveWindow(displayId: Int, epoch: Long): WindowInfo? {
        val data = invoke(PrivilegedUiProtocol.OP_OBSERVE, epoch, displayId)?.data ?: return null
        return PrivilegedUiProtocol.decodeWindow(data, backend, epoch, displayId, clock, handleTtlMs)
    }

    override fun click(node: WindowNode, displayId: Int, epoch: Long): Boolean {
        val ref = (node.handle as? PrivilegedNodeHandle)?.ref ?: return false
        return invoke(PrivilegedUiProtocol.OP_CLICK, epoch, displayId, ref = ref)?.ok == true
    }

    override fun setText(node: WindowNode, text: String, displayId: Int, epoch: Long): Boolean {
        val ref = (node.handle as? PrivilegedNodeHandle)?.ref ?: return false
        return invoke(PrivilegedUiProtocol.OP_SET_TEXT, epoch, displayId, ref = ref, text = text)?.ok == true
    }

    override fun scroll(node: WindowNode?, direction: String, displayId: Int, epoch: Long): Boolean {
        val ref = (node?.handle as? PrivilegedNodeHandle)?.ref
        return invoke(PrivilegedUiProtocol.OP_SCROLL, epoch, displayId, ref = ref, direction = direction)?.ok == true
    }

    override fun swipe(direction: String, displayId: Int, epoch: Long): Boolean = false

    override fun back(displayId: Int, epoch: Long): Boolean =
        invoke(PrivilegedUiProtocol.OP_BACK, epoch, displayId)?.ok == true

    override fun launchPackage(packageName: String, displayId: Int, epoch: Long): LaunchOutcome =
        LaunchOutcome.FAILED

    override fun launchableApps(): List<AppEntry> = emptyList()

    override fun takeWindowFrame(
        windowId: Int,
        displayId: Int,
        epoch: Long,
        isCancelled: () -> Boolean,
    ): WindowFrame? {
        if (isCancelled()) return null
        val data = invoke(PrivilegedUiProtocol.OP_FRAME, epoch, displayId, windowId = windowId)?.data ?: return null
        val encoded = data.get("jpegBase64")?.asString ?: return null
        val bytes = runCatching { android.util.Base64.decode(encoded, android.util.Base64.DEFAULT) }.getOrNull()
            ?: return null
        val width = data.get("width")?.asInt ?: 0
        val height = data.get("height")?.asInt ?: 0
        return WindowFrame(bytes, width, height, listOf(0, 0, width, height))
    }

    override fun disconnect() {
        connected = false
        adb.disconnect()
    }

    private fun invoke(
        op: String,
        epoch: Long,
        displayId: Int,
        ref: String? = null,
        text: String? = null,
        direction: String? = null,
        windowId: Int? = null,
    ): PrivilegedResponse? {
        if (!isReady() || epoch != this.epoch.get()) return null
        val payload = PrivilegedUiProtocol.encodeRequest(
            op, backend, epoch, displayId, ref, text, direction, windowId = windowId,
        )
        // Typed helper invocation: the JSON is the only argument, never concatenated
        // with user text into a shell command line.
        val apk = context.packageCodePath
        val result = adb.exec(
            listOf(
                "app_process",
                "-Djava.class.path=$apk",
                "/system/bin",
                "com.xgrass.chat.cua.PrivilegedUiAgent",
                payload,
            ),
            timeoutMs = 8_000L,
        )
        if (result.exitCode != 0) return null
        val line = result.stdout.lineSequence().firstOrNull { it.trim().startsWith("{") } ?: return null
        return PrivilegedUiProtocol.parseResponse(line)
    }
}

/** CLI entry used by wireless-debug `app_process`. Not invoked from the UI process. */
class PrivilegedUiAgent {
    companion object {
        @JvmStatic
        fun main(args: Array<String>) {
            val payload = args.firstOrNull()?.trim().orEmpty()
            val core = PrivilegedUiCore(ControlProjection.BACKEND_WIRELESS_ADB)
            if (!core.connect()) {
                println(PrivilegedUiProtocol.encodeError("BACKEND_UNAVAILABLE", "UiAutomation unavailable"))
                return
            }
            try {
                println(core.execute(payload))
            } finally {
                core.disconnect()
            }
        }
    }
}

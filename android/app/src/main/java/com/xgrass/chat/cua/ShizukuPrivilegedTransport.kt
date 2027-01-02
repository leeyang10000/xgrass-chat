package com.xgrass.chat.cua

import android.content.ComponentName
import android.content.Context
import android.content.ServiceConnection
import android.content.pm.PackageManager
import android.os.IBinder
import com.google.gson.JsonObject
import rikka.shizuku.Shizuku
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

/**
 * Binds a typed Shizuku UserService. Binder death, permission loss and
 * disconnect destroy the helper and bump no fallback backend.
 */
class ShizukuPrivilegedTransport(
    private val context: Context,
    private val clock: () -> Long,
    private val handleTtlMs: Long = 30_000L,
) : PrivilegedControlTransport {
    override val backend: String = ControlProjection.BACKEND_SHIZUKU
    private val lock = Any()
    private val control = AtomicReference<IPrivilegedControl?>(null)
    private val epoch = AtomicLong(0)
    private var bound = false
    private val death = IBinder.DeathRecipient { disconnect() }

    override fun isReady(): Boolean = synchronized(lock) {
        Shizuku.pingBinder() &&
            Shizuku.checkSelfPermission() == PackageManager.PERMISSION_GRANTED &&
            control.get() != null
    }

    override fun backendEpoch(): Long = epoch.get()

    override fun capabilities(): ControlCapabilities = ControlCapabilities(
        observe = true, launchApp = false, click = true, typeText = true,
        scroll = true, swipe = false, back = true, windowFrame = true,
    )

    fun connect(): Boolean {
        if (isReady()) return true
        if (!Shizuku.pingBinder()) return false
        if (Shizuku.checkSelfPermission() != PackageManager.PERMISSION_GRANTED) {
            runCatching { Shizuku.requestPermission(AndroidShizukuShell.REQUEST_CODE) }
            return false
        }
        val latch = CountDownLatch(1)
        val args = Shizuku.UserServiceArgs(ComponentName(context, PrivilegedControlUserService::class.java))
            .daemon(false)
            .processNameSuffix("priv")
            .debuggable(false)
            .version(1)
        val connection = object : ServiceConnection {
            override fun onServiceConnected(name: ComponentName?, service: IBinder?) {
                val stub = IPrivilegedControl.Stub.asInterface(service)
                control.set(stub)
                runCatching { service?.linkToDeath(death, 0) }
                epoch.incrementAndGet()
                bound = true
                latch.countDown()
            }

            override fun onServiceDisconnected(name: ComponentName?) {
                disconnect()
            }
        }
        return runCatching {
            Shizuku.bindUserService(args, connection)
            latch.await(8, TimeUnit.SECONDS) && control.get() != null
        }.getOrDefault(false)
    }

    override fun foregroundIdentity(displayId: Int, epoch: Long): WindowIdentity? {
        val data = call(
            PrivilegedUiProtocol.encodeRequest(
                PrivilegedUiProtocol.OP_FOREGROUND, backend, epoch, displayId,
            ),
        )?.data ?: return null
        val pkg = data.get("packageName")?.asString ?: return null
        val windowId = data.get("windowId")?.asInt ?: return null
        return WindowIdentity(pkg, windowId)
    }

    override fun readActiveWindow(displayId: Int, epoch: Long): WindowInfo? {
        val data = call(
            PrivilegedUiProtocol.encodeRequest(
                PrivilegedUiProtocol.OP_OBSERVE, backend, epoch, displayId,
            ),
        )?.data ?: return null
        return PrivilegedUiProtocol.decodeWindow(data, backend, epoch, displayId, clock, handleTtlMs)
    }

    override fun click(node: WindowNode, displayId: Int, epoch: Long): Boolean {
        val ref = (node.handle as? PrivilegedNodeHandle)?.ref ?: return false
        return call(
            PrivilegedUiProtocol.encodeRequest(
                PrivilegedUiProtocol.OP_CLICK, backend, epoch, displayId, ref = ref,
            ),
        )?.ok == true
    }

    override fun setText(node: WindowNode, text: String, displayId: Int, epoch: Long): Boolean {
        val ref = (node.handle as? PrivilegedNodeHandle)?.ref ?: return false
        return call(
            PrivilegedUiProtocol.encodeRequest(
                PrivilegedUiProtocol.OP_SET_TEXT, backend, epoch, displayId, ref = ref, text = text,
            ),
        )?.ok == true
    }

    override fun scroll(node: WindowNode?, direction: String, displayId: Int, epoch: Long): Boolean {
        val ref = (node?.handle as? PrivilegedNodeHandle)?.ref
        return call(
            PrivilegedUiProtocol.encodeRequest(
                PrivilegedUiProtocol.OP_SCROLL, backend, epoch, displayId, ref = ref, direction = direction,
            ),
        )?.ok == true
    }

    override fun swipe(direction: String, displayId: Int, epoch: Long): Boolean = false

    override fun back(displayId: Int, epoch: Long): Boolean =
        call(PrivilegedUiProtocol.encodeRequest(PrivilegedUiProtocol.OP_BACK, backend, epoch, displayId))?.ok == true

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
        val data = call(
            PrivilegedUiProtocol.encodeRequest(
                PrivilegedUiProtocol.OP_FRAME, backend, epoch, displayId, windowId = windowId,
            ),
        )?.data ?: return null
        val encoded = data.get("jpegBase64")?.asString ?: return null
        val bytes = runCatching { android.util.Base64.decode(encoded, android.util.Base64.DEFAULT) }.getOrNull()
            ?: return null
        val width = data.get("width")?.asInt ?: 0
        val height = data.get("height")?.asInt ?: 0
        return WindowFrame(bytes, width, height, listOf(0, 0, width, height))
    }

    override fun disconnect() {
        synchronized(lock) {
            runCatching { control.get()?.disconnect() }
            control.set(null)
            bound = false
        }
    }

    private fun call(request: String): PrivilegedResponse? {
        val remote = control.get() ?: return null
        val raw = runCatching { remote.execute(request) }.getOrNull() ?: return null
        return PrivilegedUiProtocol.parseResponse(raw)
    }
}

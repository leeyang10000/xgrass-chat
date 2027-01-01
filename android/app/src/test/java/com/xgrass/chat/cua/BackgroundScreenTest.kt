package com.xgrass.chat.cua

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class BackgroundScreenTest {
    private class FakeShell : PrivilegedShell, AdbConnector {
        var available = true
        var granted = true
        var permissionRequested = false
        var lastCommand: List<String> = emptyList()
        var exitCode = 0
        var connected = false
        var pairOk = true
        var connectOk = true

        override fun isAvailable(): Boolean = available
        override fun permissionGranted(): Boolean = granted
        override fun requestPermission(): Boolean {
            permissionRequested = true
            return available
        }
        override fun exec(command: List<String>, timeoutMs: Long): ShellResult {
            lastCommand = command
            return ShellResult(exitCode, stdout = "ok")
        }
        override fun pair(port: Int, code: String): Boolean = pairOk && port in 1..65535 && code.length == 6
        override fun connect(port: Int): Boolean {
            connected = connectOk && port in 1..65535
            return connected
        }
        override fun disconnect() {
            connected = false
        }
    }

    private class FakeDisplay(override val displayId: Int = 42) : VirtualDisplayHandle {
        var released = false
        var frame: WindowFrame? = WindowFrame(byteArrayOf(9, 8, 7), 100, 200)
        override fun latestFrame(): WindowFrame? = frame
        override fun release() {
            released = true
            frame = null
        }
    }

    private fun session(
        api: Int = 34,
        shizuku: FakeShell = FakeShell(),
        adb: FakeShell = FakeShell(),
        display: FakeDisplay? = FakeDisplay(),
        platform: ControlPlatform? = object : ControlPlatform {
            override fun accessibilityBound() = true
            override fun foregroundIdentity() = WindowIdentity("com.example.a", 11)
            override fun readActiveWindow() = null
            override fun click(node: WindowNode) = true
            override fun setText(node: WindowNode, text: String) = true
            override fun scroll(node: WindowNode?, direction: String) = true
            override fun swipe(direction: String) = false
            override fun back() = false
            override fun launchPackage(packageName: String) = LaunchOutcome.FAILED
            override fun launchableApps() = emptyList<AppEntry>()
            override fun apiLevel() = 34
            override fun takeWindowFrame(windowId: Int, isCancelled: () -> Boolean) = display?.latestFrame()
        },
    ): Triple<BackgroundScreenSession, FakeShell, FakeDisplay?> {
        val created = arrayOfNulls<FakeDisplay>(1)
        val session = BackgroundScreenSession(
            apiLevel = { api },
            shizuku = shizuku,
            adb = adb,
            displayFactory = VirtualDisplayFactory {
                created[0] = display
                display
            },
            platformFactory = { _, _ -> platform },
        )
        return Triple(session, shizuku, display)
    }

    @Test
    fun apiBelow34IsUnsupportedAndNeverOccupies() {
        val (session, _, display) = session(api = 33)
        session.selectChannel(BackgroundScreenState.CHANNEL_SHIZUKU)
        assertEquals(BackgroundScreenState.PHASE_UNSUPPORTED, session.state.value.phase)
        val connect = session.connectShizuku()
        assertTrue(connect is ChannelResult.Failed)
        assertEquals("API_UNSUPPORTED", (connect as ChannelResult.Failed).code)
        val occupy = session.occupy(listOf("com.example.a"))
        assertEquals("API_UNSUPPORTED", (occupy as OccupyResult.Failed).code)
        assertNull(session.controlPlatform())
        assertFalse(display?.released == true && session.displayId() != null)
    }

    @Test
    fun shizukuOccupyLaunchesOnVirtualDisplayAndNeverUsesMain() {
        val shizuku = FakeShell()
        val display = FakeDisplay(7)
        val (session, _, _) = session(shizuku = shizuku, display = display)
        assertTrue(session.connectShizuku() is ChannelResult.Ok)
        val occupied = session.occupy(listOf("com.example.a"))
        assertTrue(occupied is OccupyResult.Occupied)
        assertEquals(7, (occupied as OccupyResult.Occupied).displayId)
        assertEquals(listOf("am", "start", "--display", "7", "-a", "android.intent.action.MAIN", "-c", "android.intent.category.LAUNCHER", "com.example.a"), shizuku.lastCommand)
        assertTrue(session.isReady())
        assertNotNull(session.controlPlatform())
        assertEquals(byteArrayOf(9, 8, 7).toList(), session.latestFrame()?.bytes?.toList())
        session.release("stop")
        assertTrue(display.released)
        assertFalse(session.isReady())
        assertNull(session.controlPlatform())
    }

    @Test
    fun occupyFailureDoesNotExposeAPlatform() {
        val shizuku = FakeShell().apply { exitCode = 1 }
        val display = FakeDisplay(8)
        val (session, _, _) = session(shizuku = shizuku, display = display)
        session.connectShizuku()
        val failed = session.occupy(listOf("com.example.a"))
        assertEquals("ROUTE_UNAVAILABLE", (failed as OccupyResult.Failed).code)
        assertTrue(display.released)
        assertNull(session.controlPlatform())
        assertFalse(session.isReady())
    }

    @Test
    fun adbPairAndConnectThenOccupy() {
        val adb = FakeShell()
        val display = FakeDisplay(9)
        val (session, _, _) = session(adb = adb, display = display)
        session.selectChannel(BackgroundScreenState.CHANNEL_ADB)
        assertTrue(session.pairAdb(37123, "123456") is ChannelResult.Ok)
        assertTrue(session.connectAdb(41234) is ChannelResult.Ok)
        val occupied = session.occupy(listOf("com.example.a"))
        assertTrue(occupied is OccupyResult.Occupied)
        assertEquals("9", adb.lastCommand[3])
        session.release("manual")
        assertFalse(adb.connected)
    }

    @Test
    fun missingChannelStaysUnavailable() {
        val (session, _, _) = session()
        val occupy = session.occupy(listOf("com.example.a"))
        assertEquals("ROUTE_UNAVAILABLE", (occupy as OccupyResult.Failed).code)
        assertNull(session.controlPlatform())
    }
}

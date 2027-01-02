package com.xgrass.chat.cua

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PrivilegedControlPlatformTest {
    private fun field(text: String = "项目名"): WindowNode = WindowNode(
        role = "EditText",
        text = text,
        editable = true,
        clickable = true,
        actions = listOf("setText"),
        bounds = listOf(0, 0, 200, 40),
    )

    @Test
    fun shizukuAndAdbNeverClaimAccessibilityAndRoundTripChinese() {
        for (backend in listOf(ControlProjection.BACKEND_SHIZUKU, ControlProjection.BACKEND_WIRELESS_ADB)) {
            val transport = InMemoryPrivilegedTransport(backend, clock = { 5_000L })
            transport.connect("com.android.chrome", 21, field())
            val platform = if (backend == ControlProjection.BACKEND_SHIZUKU) {
                ShizukuControlPlatform(transport, clock = { 5_000L })
            } else {
                AdbControlPlatform(transport, clock = { 5_000L })
            }
            platform.bind(transport.backendEpoch())
            assertFalse(platform.accessibilityBound())
            assertTrue(platform.ready())
            val window = platform.readActiveWindow()
            assertNotNull(window)
            val node = window!!.root!!
            assertTrue(platform.setText(node, "Xgrass 聊天"))
            assertTrue(LiveProofChinese.matches("Xgrass 聊天", transport.lastSetText!!.second))
            val observed = platform.readActiveWindow()!!.root!!.text
            assertEquals("Xgrass 聊天", observed)
            transport.disconnect()
            assertFalse(platform.ready())
        }
    }

    @Test
    fun disconnectStopsWritesAndDoesNotFallBack() {
        val transport = InMemoryPrivilegedTransport(ControlProjection.BACKEND_SHIZUKU, clock = { 1L })
        transport.connect("com.android.chrome", 3, field())
        val platform = ShizukuControlPlatform(transport, clock = { 1L })
        platform.bind(transport.backendEpoch())
        val node = platform.readActiveWindow()!!.root!!
        platform.disconnect()
        assertFalse(platform.setText(node, "不应写入"))
        assertNull(transport.lastSetText)
        assertTrue(transport.disconnected)
    }
}

private object LiveProofChinese {
    fun matches(written: String, observed: String): Boolean =
        com.xgrass.chat.live.LiveProof.chineseRoundTrip(written, observed)
}

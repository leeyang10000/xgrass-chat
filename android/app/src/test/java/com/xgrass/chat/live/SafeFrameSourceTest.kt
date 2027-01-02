package com.xgrass.chat.live

import com.xgrass.chat.cua.WindowFrame
import com.xgrass.chat.cua.WindowIdentity
import com.xgrass.chat.cua.WindowInfo
import com.xgrass.chat.cua.WindowNode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SafeFrameSourceTest {
    private fun candidate(
        pkg: String = "com.android.chrome",
        origin: String? = "https://example.com",
        fullScreen: Boolean = false,
        overlay: Boolean = false,
        keyboard: Boolean = false,
        password: Boolean = false,
        grantedPackage: String = "com.android.chrome",
        grantedOrigin: String? = "https://example.com",
    ) = CaptureCandidate(
        frame = WindowFrame(byteArrayOf(1, 2, 3, 4), 100, 200, listOf(0, 0, 100, 200)),
        identity = WindowIdentity(pkg, 7),
        window = WindowInfo(
            pkg, 7,
            WindowNode(
                role = "FrameLayout",
                children = listOf(
                    WindowNode(role = "EditText", text = "项目名", editable = true, password = password),
                ),
            ),
        ),
        grantedPackage = grantedPackage,
        grantedOrigin = grantedOrigin,
        currentOrigin = origin,
        capturedAtElapsed = 1_000L,
        fullScreenShare = fullScreen,
        overlayVisible = overlay,
        keyboardVisible = keyboard,
    )

    @Test
    fun dropsFullscreenWrongPackageSensitiveAndChrome() {
        val source = SafeFrameSource(clock = { 1_000L })
        assertTrue(source.evaluate(candidate()) is FrameDecision.Allow)
        assertEquals("fullscreen_share", (source.evaluate(candidate(fullScreen = true)) as FrameDecision.Drop).reason)
        assertEquals("chrome_occlusion", (source.evaluate(candidate(overlay = true)) as FrameDecision.Drop).reason)
        assertEquals("chrome_occlusion", (source.evaluate(candidate(keyboard = true)) as FrameDecision.Drop).reason)
        assertEquals("package_mismatch", (source.evaluate(candidate(pkg = "com.other.app")) as FrameDecision.Drop).reason)
        assertEquals("origin_mismatch", (source.evaluate(candidate(origin = "https://other.example")) as FrameDecision.Drop).reason)
        assertEquals("sensitive_ui", (source.evaluate(candidate(password = true)) as FrameDecision.Drop).reason)
    }

    @Test
    fun systemGrantAllowsAnyEligiblePackageAndStillBlocksHost() {
        val source = SafeFrameSource(clock = { 1_000L })
        val allowed = source.evaluate(
            candidate(pkg = "com.android.settings", origin = null, grantedPackage = "*", grantedOrigin = null),
        )
        assertTrue(allowed is FrameDecision.Allow)
        assertEquals(
            "blocked_package",
            (source.evaluate(
                candidate(pkg = "com.xgrass.chat", origin = null, grantedPackage = "*", grantedOrigin = null),
            ) as FrameDecision.Drop).reason,
        )
    }

    @Test
    fun schedulerKeepsNewestFrameAndDropsStale() {
        var now = 1_000L
        val scheduler = FrameScheduler(clock = { now }, minIntervalMs = 1_000L)
        val first = SafeFrame(byteArrayOf(1), 10, 10, 1, now, 0, "pkg", 1, 0, listOf(0, 0, 10, 10))
        val second = first.copy(frameSeq = 2, bytes = byteArrayOf(2))
        scheduler.offer(first)
        assertEquals(1L, scheduler.poll()?.frameSeq)
        scheduler.offer(second)
        assertNull(scheduler.poll())
        now = 2_100L
        assertEquals(2L, scheduler.poll()?.frameSeq)
        scheduler.forceNext()
        scheduler.offer(second.copy(frameSeq = 3))
        assertEquals(3L, scheduler.poll()?.frameSeq)
    }
}

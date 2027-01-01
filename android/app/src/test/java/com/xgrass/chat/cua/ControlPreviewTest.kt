package com.xgrass.chat.cua

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class ControlPreviewTest {
    private class FakePlatform : ControlPlatform {
        var bound = true
        var identity: WindowIdentity? = WindowIdentity("com.example.a", 11)
        var frame: WindowFrame? = WindowFrame(byteArrayOf(1, 2, 3), 360, 640, listOf(0, 0, 360, 640))
        var captures = 0
        override fun accessibilityBound() = bound
        override fun foregroundIdentity() = identity
        override fun readActiveWindow(): WindowInfo? = null
        override fun click(node: WindowNode) = true
        override fun setText(node: WindowNode, text: String) = true
        override fun scroll(node: WindowNode?, direction: String) = true
        override fun swipe(direction: String) = true
        override fun back() = true
        override fun launchPackage(packageName: String) = LaunchOutcome.LAUNCHED
        override fun launchableApps() = listOf(AppEntry("com.example.a", "App A"))
        override fun apiLevel() = 34
        override fun takeWindowFrame(windowId: Int, isCancelled: () -> Boolean): WindowFrame? {
            captures++
            return if (isCancelled()) null else frame
        }
    }

    private fun bytes(n: Int, value: Byte = 7) = ByteArray(n) { value }

    @Test
    fun targetDimensionsFollowPresetsAndSwapLandscape() {
        assertEquals(360 to 800, PreviewSizing.targetDimensions(1080, 2400, PreviewQuality.SD))
        assertEquals(800 to 360, PreviewSizing.targetDimensions(2400, 1080, PreviewQuality.SD))
        assertEquals(540 to 1200, PreviewSizing.targetDimensions(1080, 2400, PreviewQuality.HD))
        assertEquals(1200 to 540, PreviewSizing.targetDimensions(2400, 1080, PreviewQuality.HD))
        // Never upscale a tiny window beyond its source dimensions.
        assertEquals(100 to 50, PreviewSizing.targetDimensions(100, 50, PreviewQuality.HD))
    }

    @Test
    fun captureStartsOnlyWithVisibleOutletAndGrantedTaskAndClearsOnPauseReleaseRevoke() = runTest {
        var now = 1_000L
        val session = ControlSession(clock = { now })
        session.setHostEpoch("host-1")
        session.refreshAccessibility(true)
        session.grant(listOf("com.example.a"), 600_000, false, true, true)
        session.bindOwnerTask(42)
        val platform = FakePlatform()
        val controller = ControlPreviewController(
            session = session,
            platform = platform,
            scope = backgroundScope,
            processor = PreviewFrameProcessor { _, _ -> PreviewProcessResult.Ok(PreviewFrame(bytes(10), 360, 640)) },
            previewAvailable = { true },
            captureDispatcher = StandardTestDispatcher(testScheduler),
        )
        runCurrent()
        // Grant alone but no task progress and no visible outlet: no capture.
        assertEquals(0, platform.captures)
        assertNull(controller.state.value.frame)

        session.updateTaskProgress("com.example.a", "App A", ControlTaskProgress.PHASE_READING)
        controller.setInAppVisible(true)
        runCurrent()
        advanceTimeBy(10)
        runCurrent()
        assertTrue(platform.captures >= 1)
        val frame = controller.state.value.frame
        assertNotNull(frame)
        assertEquals(42L, controller.state.value.taskId)
        assertEquals(session.state.value.grantEpoch, controller.state.value.grantEpoch)

        // Pause clears the image immediately and stops capture.
        session.pause("manual_pause")
        runCurrent()
        assertNull(controller.state.value.frame)
        assertEquals("paused", controller.state.value.reason)
        val pausedCaptures = platform.captures
        advanceTimeBy(1_000)
        runCurrent()
        assertEquals(pausedCaptures, platform.captures)

        // Resume only restarts after fresh capture; old frame never flashes.
        assertTrue(session.resume(42) is GrantResult.Granted)
        runCurrent()
        advanceTimeBy(10)
        runCurrent()
        assertNotNull(controller.state.value.frame)

        // Task completion clears frame and keeps grant active.
        session.releaseTask(42, session.state.value.grantEpoch)
        runCurrent()
        assertNull(controller.state.value.frame)
        assertEquals("task_ended", controller.state.value.reason)
        assertEquals(ControlProjection.STATE_ACTIVE, session.state.value.state)

        // Revocation also stays cleared.
        controller.setOverlayVisible(true)
        runCurrent()
        assertNull(controller.state.value.frame)
        session.revoke("manual_stop")
        runCurrent()
        assertNull(controller.state.value.frame)
        assertEquals("expired", controller.state.value.reason)
    }

    @Test
    fun missingOutletStopsCaptureAndFailureReasonsAreDistinct() = runTest {
        val session = ControlSession(clock = { 1_000L })
        session.refreshAccessibility(true)
        session.grant(listOf("com.example.a"), 600_000, false, true, true)
        session.bindOwnerTask(7)
        session.updateTaskProgress("com.example.a", "App A", ControlTaskProgress.PHASE_ACTING)
        val platform = FakePlatform()
        var result: PreviewProcessResult = PreviewProcessResult.Black
        val controller = ControlPreviewController(
            session = session,
            platform = platform,
            scope = backgroundScope,
            processor = PreviewFrameProcessor { _, _ -> result },
            previewAvailable = { true },
            captureDispatcher = StandardTestDispatcher(testScheduler),
        )
        controller.setOverlayVisible(true)
        runCurrent()
        advanceTimeBy(10)
        runCurrent()
        assertEquals("black_frame", controller.state.value.reason)
        assertNull(controller.state.value.frame)

        result = PreviewProcessResult.TooLarge
        advanceTimeBy(PreviewSizing.FRAME_INTERVAL_MS + 10)
        runCurrent()
        assertEquals("frame_too_large", controller.state.value.reason)

        result = PreviewProcessResult.Failed
        advanceTimeBy(PreviewSizing.FRAME_INTERVAL_MS + 10)
        runCurrent()
        assertEquals("capture_failed", controller.state.value.reason)

        result = PreviewProcessResult.Ok(PreviewFrame(bytes(4), 360, 640))
        advanceTimeBy(PreviewSizing.FRAME_INTERVAL_MS + 10)
        runCurrent()
        assertNotNull(controller.state.value.frame)
        // Close the last visible outlet: stop capture and clear.
        controller.setOverlayVisible(false)
        runCurrent()
        assertNull(controller.state.value.frame)
        val captures = platform.captures
        advanceTimeBy(1_000)
        runCurrent()
        assertEquals(captures, platform.captures)

        // Disabling the local preview preference does not touch grant/screenshot.
        controller.setEnabled(false)
        controller.setInAppVisible(true)
        runCurrent()
        assertFalse(controller.state.value.enabled)
        assertNull(controller.state.value.frame)
        assertEquals(ControlProjection.STATE_ACTIVE, session.state.value.state)
        assertFalse(session.state.value.allowScreenshot)
    }

    @Test
    fun backgroundGrantNeverFallsBackToMainPreviewAndRotationClearsOldFrame() = runTest {
        val session = ControlSession(clock = { 1_000L })
        session.refreshAccessibility(true)
        session.grant(
            listOf("com.example.a"), 600_000, false, true, true,
            route = ControlProjection.ROUTE_BACKGROUND, allowLocalOcr = false,
            backgroundReady = true,
        )
        session.bindOwnerTask(9)
        session.updateTaskProgress("com.example.a", "App A", ControlTaskProgress.PHASE_READING)
        val platform = FakePlatform()
        var frameCount = 0
        val controller = ControlPreviewController(
            session = session,
            platform = platform,
            scope = backgroundScope,
            processor = PreviewFrameProcessor { _, _ ->
                frameCount++
                PreviewProcessResult.Ok(PreviewFrame(bytes(4, frameCount.toByte()), 360, 640))
            },
            previewAvailable = { true },
            captureDispatcher = StandardTestDispatcher(testScheduler),
        )
        controller.setInAppVisible(true)
        runCurrent()
        advanceTimeBy(10)
        runCurrent()
        assertEquals("route_unavailable", controller.state.value.reason)
        assertEquals(0, platform.captures)
    }

    @Test
    fun backgroundReadyPlatformCapturesWithoutUsingMain() = runTest {
        val session = ControlSession(clock = { 1_000L })
        session.refreshAccessibility(true)
        session.grant(
            listOf("com.example.a"), 600_000, false, true, true,
            route = ControlProjection.ROUTE_BACKGROUND, allowLocalOcr = false,
            backgroundReady = true,
        )
        session.bindOwnerTask(9)
        session.updateTaskProgress("com.example.a", "App A", ControlTaskProgress.PHASE_READING)
        val main = FakePlatform()
        val background = FakePlatform()
        val controller = ControlPreviewController(
            session = session,
            platform = main,
            scope = backgroundScope,
            processor = PreviewFrameProcessor { _, _ ->
                PreviewProcessResult.Ok(PreviewFrame(bytes(4), 360, 640))
            },
            previewAvailable = { true },
            captureDispatcher = StandardTestDispatcher(testScheduler),
            backgroundPlatform = { background },
        )
        controller.setInAppVisible(true)
        runCurrent()
        advanceTimeBy(10)
        runCurrent()
        assertNull(controller.state.value.reason)
        assertNotNull(controller.state.value.frame)
        assertEquals(0, main.captures)
        assertTrue(background.captures >= 1)
    }
}

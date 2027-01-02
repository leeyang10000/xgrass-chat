package com.xgrass.chat.data

import kotlin.coroutines.CoroutineContext
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test

class TtsPlayerTest {
    private val api = HarnessApi("http://127.0.0.1:9", "xg_test", allowLoopbackHttp = true)

    // Never runs queued work, so playback stays in flight for the whole test.
    private val scope = CoroutineScope(SupervisorJob() + object : CoroutineDispatcher() {
        override fun dispatch(context: CoroutineContext, block: Runnable) = Unit
    })

    @After
    fun tearDown() {
        TtsPlayer.watchScreenLock { false }
        TtsPlayer.interrupt()
        scope.cancel()
    }

    @Test
    fun interruptReturnsPlaybackToIdle() {
        TtsPlayer.playClip(api, "c1", scope)
        assertEquals(TtsPlayback(activeKey = "clip:c1", busy = true), TtsPlayer.playback.value)
        TtsPlayer.interrupt()
        assertEquals(TtsPlayback(), TtsPlayer.playback.value)
    }

    @Test
    fun automaticPlaybackIsSkippedWhileLocked() {
        TtsPlayer.watchScreenLock { true }
        TtsPlayer.playClip(api, "c1", scope)
        TtsPlayer.speak(api, "hello", scope, key = "a1", auto = true)
        assertEquals(TtsPlayback(), TtsPlayer.playback.value)

        TtsPlayer.watchScreenLock { false }
        TtsPlayer.playClip(api, "c2", scope)
        assertEquals("clip:c2", TtsPlayer.playback.value.activeKey)
    }
}

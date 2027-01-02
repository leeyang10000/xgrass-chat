package com.xgrass.chat.voice

import com.xgrass.chat.data.WorkerSummaryCard
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.ChatState
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceCallSessionTest {
    private class FakePlatform : VoiceCallPlatform {
        var callbacks: VoiceCallPlatform.Callbacks? = null
        var listening = false
        var bargeIn = false
        var speakerEnabled = true
        var shutdown = false
        val spoken = mutableListOf<String>()
        val stoppedSpeak = mutableListOf<Int>()

        override fun attach(callbacks: VoiceCallPlatform.Callbacks) {
            this.callbacks = callbacks
        }
        override fun available(): Boolean = true
        override fun startListening(language: String) { listening = true }
        override fun stopListening() { listening = false }
        override fun speak(text: String, utteranceId: String) { spoken += text }
        override fun stopSpeaking() { stoppedSpeak += spoken.size }
        override fun setBargeInEnabled(enabled: Boolean) {
            bargeIn = enabled
            if (enabled) listening = false
        }
        override fun setSpeakerOn(on: Boolean) { speakerEnabled = on }
        override fun shutdown() { shutdown = true; listening = false }
    }

    @Test
    fun startRejectsWhenLiveAssistIsActive() {
        withSession(liveActive = { true }) { session, _ ->
            assertEquals("live_active", session.start())
            assertFalse(session.state.value.active)
        }
    }

    @Test
    fun asrFinalSendsAndSpeaksCompleteSentence() {
        val chat = MutableStateFlow(ChatState())
        val sent = mutableListOf<String>()
        withSession(
            sendUtterance = { sent += it; true },
            chat = chat,
        ) { session, platform ->
            assertNull(session.start())
            assertTrue(session.state.value.active)
            assertTrue(platform.listening)

            platform.callbacks!!.onAsrFinal("打开微信")
            assertEquals(listOf("打开微信"), sent)
            assertEquals("打开微信", session.state.value.userCaption)
            assertEquals(VoiceCallPhase.Waiting, session.state.value.phase)

            chat.value = ChatState(
                busy = true,
                entries = listOf(
                    AssistantEntry(id = "a1", timestamp = 1L, text = "正在打开微信。", live = true),
                ),
            )
            assertEquals(emptyList<String>(), platform.spoken)
            assertEquals(VoiceCallPhase.Waiting, session.state.value.phase)

            chat.value = ChatState(
                entries = listOf(
                    AssistantEntry(id = "a1", timestamp = 1L, text = "正在打开微信。", finalized = true),
                ),
            )
            assertEquals(listOf("正在打开微信。"), platform.spoken)
            assertEquals(VoiceCallPhase.Speaking, session.state.value.phase)
            assertFalse(platform.listening)
            assertTrue(platform.bargeIn)

            platform.callbacks!!.onTtsDone("vc-1")
            assertTrue(platform.listening)
            assertFalse(platform.bargeIn)
        }
    }

    @Test
    fun speakingUserBargeInStopsTtsAndIgnoresRestOfReply() {
        val chat = MutableStateFlow(ChatState())
        val sent = mutableListOf<String>()
        withSession(
            sendUtterance = { sent += it; true },
            chat = chat,
        ) { session, platform ->
            assertNull(session.start())
            session.setTaskId(1)
            platform.callbacks!!.onAsrFinal("打开微信")
            chat.value = ChatState(
                entries = listOf(
                    AssistantEntry(id = "a1", timestamp = 1L, text = "正在打开微信。", finalized = true),
                ),
            )
            assertEquals(listOf("正在打开微信。"), platform.spoken)
            assertEquals(VoiceCallPhase.Speaking, session.state.value.phase)
            assertTrue(platform.bargeIn)
            assertFalse(platform.listening)

            platform.callbacks!!.onAsrBeginning()
            assertEquals(1, platform.stoppedSpeak.size)
            assertEquals(VoiceCallPhase.Hearing, session.state.value.phase)
            assertTrue(platform.listening)
            assertFalse(platform.bargeIn)

            platform.callbacks!!.onAsrReady()
            assertEquals(VoiceCallPhase.Hearing, session.state.value.phase)

            chat.value = ChatState(
                entries = listOf(
                    AssistantEntry(
                        id = "a1",
                        timestamp = 1L,
                        text = "正在打开微信。已经点进去了。",
                        finalized = true,
                    ),
                ),
            )
            assertEquals(listOf("正在打开微信。"), platform.spoken)
            assertEquals(VoiceCallPhase.Hearing, session.state.value.phase)

            platform.callbacks!!.onTtsDone("vc-1")
            assertEquals(VoiceCallPhase.Hearing, session.state.value.phase)
            assertTrue(platform.listening)

            platform.callbacks!!.onAsrFinal("停下")
            assertEquals(listOf("打开微信", "停下"), sent)
            assertEquals(VoiceCallPhase.Waiting, session.state.value.phase)

            chat.value = ChatState(
                entries = listOf(
                    AssistantEntry(
                        id = "a1",
                        timestamp = 1L,
                        text = "正在打开微信。已经点进去了。",
                        finalized = true,
                    ),
                    AssistantEntry(id = "a2", timestamp = 2L, text = "好，已停下。", finalized = true),
                ),
            )
            assertEquals(listOf("正在打开微信。", "好，已停下。"), platform.spoken)
        }
    }

    @Test
    fun muteStopsListeningAndHangupShutsDown() {
        withSession { session, platform ->
            assertNull(session.start())
            session.setMicMuted(true)
            assertEquals(VoiceCallPhase.Muted, session.state.value.phase)
            assertFalse(platform.listening)
            session.stop()
            assertFalse(session.state.value.active)
            assertTrue(platform.shutdown)
            assertFalse(platform.speakerEnabled)
        }
    }

    @Test
    fun hideUiKeepsCallAlive() {
        withSession { session, _ ->
            assertNull(session.start())
            session.hideUi()
            assertTrue(session.state.value.active)
            assertFalse(session.state.value.uiOpen)
            session.showUi()
            assertTrue(session.state.value.uiOpen)
        }
    }

    @Test
    fun staysConnectingUntilWorkerTaskExists() {
        withSession { session, platform ->
            assertNull(session.start())
            assertEquals(VoiceCallPhase.Connecting, session.state.value.phase)
            assertNull(session.state.value.taskId)
            platform.callbacks!!.onAsrReady()
            assertEquals(VoiceCallPhase.Connecting, session.state.value.phase)
            session.setTaskId(12)
            assertEquals(12, session.state.value.taskId)
            assertEquals(VoiceCallPhase.Waiting, session.state.value.phase)
        }
    }

    @Test
    fun failKeepsUiOpenAndStopsCall() {
        withSession { session, platform ->
            assertNull(session.start())
            session.setTaskId(3)
            session.fail("task_failed")
            assertFalse(session.state.value.active)
            assertTrue(session.state.value.uiOpen)
            assertEquals("task_failed", session.state.value.error)
            assertEquals(VoiceCallPhase.Error, session.state.value.phase)
            assertTrue(platform.shutdown)
            assertFalse(platform.listening)
        }
    }

    @Test
    fun doesNotSpeakThinkingThenRepeatReady() {
        val chat = MutableStateFlow(ChatState())
        withSession(chat = chat) { session, platform ->
            assertNull(session.start())
            session.setTaskId(1)
            chat.value = ChatState(
                busy = true,
                entries = listOf(
                    AssistantEntry(id = "a1", timestamp = 1L, text = "已就绪请说。", live = true),
                ),
            )
            assertEquals(emptyList<String>(), platform.spoken)
            chat.value = ChatState(
                busy = true,
                entries = listOf(
                    AssistantEntry(
                        id = "a1",
                        timestamp = 1L,
                        text = "已就绪请说。用户现在发起了语音通话，我先确认已经就绪，再等用户说话。已就绪请说。",
                        live = true,
                    ),
                ),
            )
            assertEquals(emptyList<String>(), platform.spoken)
            chat.value = ChatState(
                entries = listOf(
                    AssistantEntry(
                        id = "a1",
                        timestamp = 1L,
                        text = "已就绪请说。用户现在发起了语音通话，我先确认已经就绪，再等用户说话。已就绪请说。",
                        thinking = "用户现在发起了语音通话，我先确认已经就绪，再等用户说话。",
                        finalized = true,
                    ),
                ),
            )
            assertEquals(listOf("已就绪请说。"), platform.spoken)
            chat.value = ChatState(
                entries = listOf(
                    AssistantEntry(
                        id = "a1",
                        timestamp = 1L,
                        text = "已就绪请说。",
                        finalized = true,
                    ),
                    AssistantEntry(
                        id = "task-summary-1",
                        timestamp = 2L,
                        text = "",
                        finalized = true,
                        workerSummary = WorkerSummaryCard(summary = "已就绪请说。"),
                    ),
                ),
            )
            assertEquals(listOf("已就绪请说。"), platform.spoken)
        }
    }

    @Test
    fun sameMessageNewIdDoesNotSpeakTwice() {
        val chat = MutableStateFlow(ChatState())
        withSession(chat = chat) { session, platform ->
            assertNull(session.start())
            session.setTaskId(1)
            chat.value = ChatState(
                entries = listOf(
                    AssistantEntry(id = "a1", timestamp = 1L, text = "已经回到桌面，可以继续操作。", finalized = true),
                ),
            )
            assertEquals(listOf("已经回到桌面，可以继续操作。"), platform.spoken)
            chat.value = ChatState(
                entries = listOf(
                    AssistantEntry(id = "a1", timestamp = 1L, text = "已经回到桌面，可以继续操作。", finalized = true),
                    AssistantEntry(
                        id = "task-summary-1",
                        timestamp = 2L,
                        text = "",
                        finalized = true,
                        workerSummary = WorkerSummaryCard(summary = "已经回到桌面，可以继续操作。"),
                    ),
                ),
            )
            assertEquals(listOf("已经回到桌面，可以继续操作。"), platform.spoken)
        }
    }

    @Test
    fun transientAsrErrorDuringTtsDoesNotEndCall() {
        val chat = MutableStateFlow(ChatState())
        withSession(chat = chat) { session, platform ->
            assertNull(session.start())
            session.setTaskId(1)
            platform.callbacks!!.onAsrFinal("打开去哪儿")
            chat.value = ChatState(
                entries = listOf(
                    AssistantEntry(id = "a1", timestamp = 1L, text = "需要你点允许。", finalized = true),
                ),
            )
            assertEquals(VoiceCallPhase.Speaking, session.state.value.phase)
            assertFalse(platform.listening)
            assertTrue(platform.bargeIn)
            platform.callbacks!!.onAsrError("asr_unavailable", retry = false)
            assertTrue(session.state.value.active)
            assertEquals(VoiceCallPhase.Speaking, session.state.value.phase)
            assertNull(session.state.value.error)
            chat.value = ChatState(
                entries = listOf(
                    AssistantEntry(id = "a1", timestamp = 1L, text = "需要你点允许。", finalized = true),
                ),
            )
            platform.callbacks!!.onTtsDone("vc-1")
            assertTrue(platform.listening)
            assertEquals(VoiceCallPhase.Listening, session.state.value.phase)
            assertNull(session.state.value.error)
        }
    }

    @Test
    fun micDeniedStopsListening() {
        withSession { session, platform ->
            assertNull(session.start())
            session.setTaskId(1)
            platform.callbacks!!.onAsrError("mic_denied", retry = false)
            assertEquals("mic_denied", session.state.value.error)
            assertEquals(VoiceCallPhase.Error, session.state.value.phase)
            assertFalse(platform.listening)
        }
    }

    @Test
    fun hideUiPreservesTaskId() {
        withSession { session, _ ->
            assertNull(session.start())
            session.setTaskId(9)
            session.hideUi()
            assertEquals(9, session.state.value.taskId)
            assertTrue(session.state.value.active)
            assertFalse(session.state.value.uiOpen)
        }
    }

    private fun withSession(
        sendUtterance: (String) -> Boolean = { true },
        chat: MutableStateFlow<ChatState> = MutableStateFlow(ChatState()),
        liveActive: () -> Boolean = { false },
        sessionAlive: () -> Boolean = { true },
        body: (VoiceCallSession, FakePlatform) -> Unit,
    ) {
        val platform = FakePlatform()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
        val session = VoiceCallSession(
            platform = platform,
            sendUtterance = sendUtterance,
            chatState = chat,
            scope = scope,
            clock = { 1_000L },
            liveActive = liveActive,
            sessionAlive = sessionAlive,
        )
        try {
            body(session, platform)
        } finally {
            session.stop()
            scope.cancel()
        }
    }
}

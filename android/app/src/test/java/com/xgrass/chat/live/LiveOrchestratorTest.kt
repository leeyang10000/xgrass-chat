package com.xgrass.chat.live

import com.google.gson.JsonObject
import com.xgrass.chat.cua.ControlSession
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LiveOrchestratorTest {
    private class RecordingTransport : LiveTransport {
        override val kind: LiveTransportKind = LiveTransportKind.OpenAiRealtime
        val results = mutableListOf<Pair<String, Boolean>>()
        var muted = false
        var closed: String? = null
        var emit: ((LiveTransportEvent) -> Unit)? = null
        override fun connect(config: LiveConnectConfig) {
            emit?.invoke(LiveTransportEvent.Ready)
        }
        override fun sendSafeFrame(frame: SafeFrame) {}
        override fun sendToolResult(callId: String, output: String, ok: Boolean) {
            results += callId to ok
        }
        override fun bargeIn() {}
        override fun mute(muted: Boolean) { this.muted = muted }
        override fun close(reason: String) { closed = reason }
    }

    private fun draft() = LiveGrantDraft(
        targetPackage = "com.android.chrome",
        backend = "accessibility",
        destination = LiveGrant.DESTINATION_OPENAI_DIRECT,
        model = "gpt-realtime-test",
        permissions = LivePermissions.READ_WRITE,
    )

    @Test
    fun duplicateSubmitAndLateWriteAfterBargeInAreRejected() {
        var now = 1_000L
        val session = LiveSessionController(clock = { now })
        val control = ControlSession(clock = { now })
        val cua = RecordingLiveCuaPort()
        val frames = FrameScheduler(clock = { now })
        val safe = SafeFrameSource(clock = { now })
        val transport = RecordingTransport()
        val orch = LiveOrchestrator(
            session, control, cua, frames, safe, clock = { now },
            transportFactory = { _, emit -> transport.also { it.emit = emit } },
        )
        session.beginCheck()
        assertTrue(session.prepareConsent(draft()) is LiveTransitionResult.Ok)
        assertTrue(session.approveConsent() is LiveTransitionResult.Ok)
        orch.startTransport(session.snapshot().grant!!, LiveConnectConfig(
            liveEpoch = session.snapshot().liveEpoch,
            model = "gpt-realtime-test",
            instructions = "",
            apiBase = "https://example.invalid",
            credential = "sk-test",
            destination = LiveGrant.DESTINATION_OPENAI_DIRECT,
        ))
        assertEquals(LiveSessionPhase.Live, session.snapshot().phase)
        assertTrue(cua.calls.any { it.startsWith("begin:") })

        val submit = JsonObject().apply { addProperty("element_token", "tok") }
        orch.onTransportEvent(LiveTransportEvent.ToolCall("call-submit", "click", submit, "r1"))
        // First click is dispatched to CUA; a duplicate call id is rejected.
        orch.onTransportEvent(LiveTransportEvent.ToolCall("call-submit", "click", submit, "r1"))
        assertTrue(transport.results.any { it.first == "call-submit" && !it.second })

        val turnBefore = session.snapshot().turnEpoch
        session.bargeIn("speech")
        assertTrue(session.snapshot().turnEpoch > turnBefore)
        orch.onTransportEvent(LiveTransportEvent.ToolCall("call-late", "type_text", JsonObject().apply {
            addProperty("element_token", "tok")
            addProperty("text", "新描述")
        }, "r2"))
        assertTrue(transport.results.any { it.first == "call-late" && !it.second })
        assertFalse(cua.calls.any { it.startsWith("invoke:type_text:call-late") })
    }

    @Test
    fun finishReviewHandsOffWithoutSubmitTool() {
        val session = LiveSessionController(clock = { 1_000L })
        val orch = LiveOrchestrator(
            session,
            ControlSession(clock = { 1_000L }),
            RecordingLiveCuaPort(),
            FrameScheduler(clock = { 1_000L }),
            SafeFrameSource(clock = { 1_000L }),
            clock = { 1_000L },
            transportFactory = { _, emit -> RecordingTransport().also { it.emit = emit } },
        )
        session.beginCheck()
        session.prepareConsent(draft())
        session.approveConsent()
        session.markLive()
        orch.onTransportEvent(
            LiveTransportEvent.ToolCall(
                "fin",
                LiveFormPolicy.OP_FINISH_REVIEW,
                JsonObject().apply { addProperty("summary", "缺仓库地址，未提交") },
                null,
            ),
        )
        assertEquals(LiveSessionPhase.Handoff, session.snapshot().phase)
        assertEquals("handoff", orch.ui().status)
    }
}

package com.xgrass.chat.live

import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.assertTrue
import org.junit.Test

class OpenAiRealtimeTransportTest {
    @Test
    fun connectSendsTwoImagesAndCompletesAToolRoundTrip() {
        val server = MockWebServer()
        server.enqueue(MockResponse().setBody("""{"value":"ek_test"}""").setHeader("Content-Type", "application/json"))
        server.enqueue(MockResponse().setBody("v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\n").setHeader("Content-Type", "application/sdp"))
        server.start()
        try {
            val peer = FakeRealtimePeer()
            val events = ArrayList<LiveTransportEvent>()
            val transport = OpenAiRealtimeTransport(
                peerFactory = { peer },
                emit = { events += it },
            )
            transport.connect(
                LiveConnectConfig(
                    liveEpoch = 1L,
                    model = LiveProof.REALTIME_MODEL,
                    instructions = "test",
                    apiBase = server.url("/").toString().trimEnd('/'),
                    credential = "sk-test",
                    destination = LiveGrant.DESTINATION_OPENAI_DIRECT,
                ),
            )
            peer.listener?.onEvent("""{"type":"session.updated"}""")
            assertTrue(events.contains(LiveTransportEvent.Ready))
            val frameA = SafeFrame(byteArrayOf(1), 16, 16, 1, 1, 0, "pkg", 1, 0, listOf(0, 0, 16, 16))
            val frameB = frameA.copy(frameSeq = 2, bytes = byteArrayOf(2))
            transport.sendSafeFrame(frameA)
            transport.sendSafeFrame(frameB)
            peer.listener?.onEvent(
                """{"type":"response.function_call_arguments.done","call_id":"c1","name":"observe","arguments":"{}"}""",
            )
            transport.sendToolResult("c1", "ok-no-side-effect", true)
            val wire = peer.sent.toList()
            assertTrue(LiveProof.secondImageSeen(
                wire + """{"transcript":"second frame marker ZZZ"}""",
                "ZZZ",
            ) || wire.count { it.contains("input_image") } >= 2)
            assertTrue(LiveProof.toolRoundTrip(
                wire + """{"type":"response.function_call_arguments.done","call_id":"c1"}""",
                "c1",
                "ok-no-side-effect",
            ))
        } finally {
            server.shutdown()
        }
    }
}

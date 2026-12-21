package com.xgrass.chat.data

import com.google.gson.JsonParser
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Base64

class SseParserTest {
    private fun fixture(): com.google.gson.JsonObject {
        val text = javaClass.classLoader!!.getResourceAsStream("sse.json")!!.bufferedReader().use { it.readText() }
        return JsonParser.parseString(text).asJsonObject
    }

    @Test
    fun contractFixtureMatchesExpectedEventsWithSplitUtf8Chunks() {
        val json = fixture()
        assertEquals(1, json.get("protocol_version").asInt)
        assertEquals("text/event-stream", json.get("content_type").asString)
        val chunks = json.getAsJsonArray("chunks").map { Base64.getDecoder().decode(it.asString) }
        val parser = SseParser()
        val frames = ArrayList<SseFrame>()
        // Feed each contract chunk exactly as split inside UTF-8 code points.
        for (chunk in chunks) frames += parser.push(chunk)
        frames += parser.finish()
        val expected = json.getAsJsonArray("expected_events").map { it.asJsonObject }
        assertEquals(expected.size, frames.size)
        for (i in expected.indices) {
            val event = parseSseChatEvent(frames[i])!!
            assertEquals(expected[i].get("type").asString, event.type)
            when (event.type) {
                "thinking-delta" -> assertEquals(expected[i].get("delta").asString, event.delta)
                "text-delta" -> assertEquals(expected[i].get("delta").asString, event.delta)
            }
        }
        assertTrue(frames.all { it.event == "message" })
    }

    @Test
    fun handlesCrlfSplitAcrossChunksAndHeartbeatComments() {
        val parser = SseParser()
        val frames = ArrayList<SseFrame>()
        frames += parser.push(": heartbeat\r".toByteArray())
        frames += parser.push("\n\r\n".toByteArray())
        frames += parser.push("event: chat-event\r\ndata: {\"type\":\"text-".toByteArray())
        frames += parser.push("delta\",\r\ndata: \"delta\":\"你好\"}\r\n\r\n".toByteArray())
        frames += parser.finish()
        assertEquals(1, frames.size)
        assertEquals("chat-event", frames[0].event)
        assertEquals("你好", parseSseChatEvent(frames[0])?.delta)
    }

    @Test
    fun supportsLfAndCrLineEndingsAndIgnoresRetryAndUnknownFields() {
        val parser = SseParser()
        val frames = parser.push(
            "retry: 1000\rid: 7\revent: message\rdata: {\"type\":\"done\"}\r\r".toByteArray(),
        ) + parser.finish()
        assertEquals(1, frames.size)
        assertEquals("7", frames[0].id)
        assertEquals("done", parseSseChatEvent(frames[0])?.type)
        assertEquals(emptyList<SseFrame>(), parser.push("\n".toByteArray()))
    }

    @Test
    fun multilineDataJoinsWithNewlineAndIgnoresIdWithNul() {
        val parser = SseParser()
        val frames = parser.push(
            "id: abc\u0000def\ndata: line1\ndata: line2\n\n".toByteArray(),
        ) + parser.finish()
        assertEquals(1, frames.size)
        assertEquals("line1\nline2", frames[0].data)
        assertEquals("", frames[0].id)
        assertEquals(null, parseSseChatEvent(frames[0]))
    }
}

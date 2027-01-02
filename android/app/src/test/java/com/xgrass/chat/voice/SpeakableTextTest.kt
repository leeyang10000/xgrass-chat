package com.xgrass.chat.voice

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SpeakableTextTest {
    @Test
    fun stripsFencesLinksAndUrls() {
        val raw = """
            已打开设置。
            ```kotlin
            foo()
            ```
            点 [WLAN](https://example.com) 即可。https://skip.me
        """.trimIndent()
        val spoken = SpeakableText.of(raw)
        assertTrue(spoken.contains("已打开设置"))
        assertTrue(spoken.contains("WLAN"))
        assertTrue(!spoken.contains("foo()"))
        assertTrue(!spoken.contains("https://"))
        assertTrue(!spoken.contains("```"))
    }

    @Test
    fun liveKeepsIncompleteSentence() {
        val split = SpeakableText.takeCompleteSentences("正在打开设置", live = true)
        assertEquals("", split.complete)
        assertEquals("正在打开设置", split.remainder)
    }

    @Test
    fun liveFlushesFinishedSentence() {
        val split = SpeakableText.takeCompleteSentences("已打开设置。还在", live = true)
        assertEquals("已打开设置。", split.complete)
        assertEquals("还在", split.remainder)
    }

    @Test
    fun finalizedSpeaksRemainder() {
        val first = VoiceCallSpeakCursor.advance("", "已打开设置。还在处理", live = true)
        assertEquals("已打开设置。", first.chunk)
        val done = VoiceCallSpeakCursor.advance(first.spokenPrefix, "已打开设置。还在处理", live = false)
        assertEquals("还在处理", done.chunk)
        assertEquals("已打开设置。还在处理", done.spokenPrefix)
    }

    @Test
    fun rewrittenReplyResetsCursor() {
        val first = VoiceCallSpeakCursor.advance("", "第一步完成。", live = false)
        val next = VoiceCallSpeakCursor.advance(first.spokenPrefix, "改成这样。", live = false)
        assertEquals("改成这样。", next.chunk)
    }

    @Test
    fun sameMessageDoesNotSpeakTwice() {
        val first = VoiceCallSpeakCursor.advance("", "已经回到桌面，可以继续操作。", live = false)
        assertEquals("已经回到桌面，可以继续操作。", first.chunk)
        val again = VoiceCallSpeakCursor.advance(first.spokenPrefix, "已经回到桌面，可以继续操作。", live = false)
        assertEquals("", again.chunk)
        val restated = VoiceCallSpeakCursor.advance(
            first.spokenPrefix,
            "任务完成。已经回到桌面，可以继续操作。",
            live = false,
        )
        assertEquals("", restated.chunk)
    }

    @Test
    fun stripsThinkTagsAndDoesNotSpeakThem() {
        val spoken = SpeakableText.of("已就绪请说。<think>用户让我确认就绪，我应该短句回复。</think>已就绪请说。")
        assertEquals("已就绪请说。 已就绪请说。", spoken)
        val first = VoiceCallSpeakCursor.advance("", "已就绪请说。<think>用户让我确认就绪。</think>已就绪请说。", live = false)
        assertEquals("已就绪请说。", first.chunk)
        val again = VoiceCallSpeakCursor.advance(
            first.spokenPrefix,
            "已就绪请说。<think>用户让我确认就绪。</think>已就绪请说。",
            live = false,
        )
        assertEquals("", again.chunk)
    }

    @Test
    fun skipsThinkingLikeSentencesAndReadyRestatement() {
        val first = VoiceCallSpeakCursor.advance("", "已就绪请说。", live = true)
        assertEquals("已就绪请说。", first.chunk)
        val thinking = VoiceCallSpeakCursor.advance(
            first.spokenPrefix,
            "已就绪请说。让我思考一下用户的任务，我应该先确认就绪。已就绪请说。",
            live = true,
        )
        assertEquals("", thinking.chunk)
        val done = VoiceCallSpeakCursor.advance(
            first.spokenPrefix,
            "已就绪请说。",
            live = false,
        )
        assertEquals("", done.chunk)
    }

    @Test
    fun holdsSpeechWhileThinkingIsRunning() {
        val first = VoiceCallSpeakCursor.advance("", "已就绪请说。", live = true)
        val held = VoiceCallSpeakCursor.advance(
            first.spokenPrefix,
            "已就绪请说。后面还有一句。",
            live = true,
            thinking = "用户让我确认就绪",
            thinkingRunning = true,
        )
        assertEquals("", held.chunk)
        assertEquals(first.spokenPrefix, held.spokenPrefix)
    }

    @Test
    fun stripsThinkingFieldOverlapFromSpeakable() {
        val spoken = SpeakableText.of(
            "已就绪请说。用户让我确认就绪，我应该短句回复。已就绪请说。",
            thinking = "用户让我确认就绪，我应该短句回复。",
        )
        assertTrue(spoken.contains("已就绪请说"))
        assertTrue(!spoken.contains("短句回复"))
    }

    @Test
    fun voiceLineKeepsOnlyTheShortReadyReply() {
        val line = SpeakableText.voiceLine(
            "已就绪请说。用户现在发起了语音通话，我先确认已经就绪，再等用户说话。已就绪请说。",
            thinking = "用户现在发起了语音通话，我先确认已经就绪，再等用户说话。",
        )
        assertEquals("已就绪请说。", line)
        val untagged = SpeakableText.voiceLine(
            "已就绪请说。用户现在发起了语音通话，我先确认已经就绪，再等用户说话。已就绪请说。",
        )
        assertEquals("已就绪请说。", untagged)
    }
}

package com.xgrass.chat.voice

import com.xgrass.chat.data.WorkerSummaryCard
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.UserEntry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceCallTurnsTest {
    @Test
    fun hidesBootstrapAndKeepsEachRound() {
        val turns = VoiceCallTurns.from(
            listOf(
                UserEntry("u0", VoiceWorkerHost.BOOTSTRAP_ZH, 1L),
                AssistantEntry(id = "a0", timestamp = 2L, text = "已就绪，请说指令。", finalized = true),
                UserEntry("u1", "我已经登录好了", 3L),
                AssistantEntry(id = "a1", timestamp = 4L, text = "好的，开始搜西安景点。", finalized = true),
            ),
        )
        assertEquals(3, turns.size)
        assertFalse(turns[0].fromUser)
        assertEquals("已就绪，请说指令。", turns[0].text)
        assertTrue(turns[1].fromUser)
        assertEquals("我已经登录好了", turns[1].text)
        assertEquals("好的，开始搜西安景点。", turns[2].text)
    }

    @Test
    fun pendingCaptionAddsLiveUserTurn() {
        val turns = VoiceCallTurns.from(
            listOf(AssistantEntry(id = "a0", timestamp = 1L, text = "已就绪。", finalized = true)),
            liveUserCaption = "打开微信",
        )
        assertEquals(2, turns.size)
        assertTrue(turns.last().fromUser)
        assertTrue(turns.last().pending)
        assertEquals("打开微信", turns.last().text)
    }

    @Test
    fun hidesThinkTagsFromAssistantBubble() {
        val turns = VoiceCallTurns.from(
            listOf(
                AssistantEntry(
                    id = "a0",
                    timestamp = 1L,
                    text = "已就绪请说。<think>用户让我确认就绪。</think>",
                    thinking = "用户让我确认就绪。",
                    finalized = true,
                ),
            ),
        )
        assertEquals(listOf("已就绪请说。"), turns.map { it.text })
    }

    @Test
    fun workerSummaryFillsBlankAssistantText() {
        val turns = VoiceCallTurns.from(
            listOf(
                AssistantEntry(
                    id = "a1",
                    timestamp = 1L,
                    text = "",
                    finalized = true,
                    workerSummary = WorkerSummaryCard(summary = "已经回到桌面。"),
                ),
            ),
        )
        assertEquals(listOf("已经回到桌面。"), turns.map { it.text })
    }
}

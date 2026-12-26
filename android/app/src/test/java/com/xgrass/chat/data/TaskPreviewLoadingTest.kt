package com.xgrass.chat.data

import com.google.gson.JsonParser
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TaskPreviewLoadingTest {
    private fun obj(json: String) = JsonParser.parseString(json).asJsonObject

    @Test
    fun turnPreviewParsesDirectTurnPayload() {
        val raw = obj("""{"seq":42,"thinking":"plan","tools":[{"id":"t1","name":"bash","content":"secret"}]}""")
        val turn = TaskRepository.normalizePreviewTurn(raw, 42)
        assertEquals(42, turn.seq)
        assertEquals("plan", turn.thinking)
        assertEquals(1, turn.tools.size)
        assertEquals("bash", turn.tools.single().str("name"))
    }

    @Test
    fun turnPreviewFallsBackWhenServerIgnoresViewTurn() {
        val raw = obj(
            """{"messages":[{"role":"user","text":"q"},{"role":"assistant","seq":7,"thinking":"think","tools":[{"id":"a","name":"read"}]}]}""",
        )
        val turn = TaskRepository.normalizePreviewTurn(raw, 7)
        assertEquals(7, turn.seq)
        assertEquals("think", turn.thinking)
        assertEquals(1, turn.tools.size)
        val missing = TaskRepository.normalizePreviewTurn(raw, 99)
        assertEquals(99, missing.seq)
        assertTrue(missing.tools.isEmpty())
        assertEquals("", missing.thinking)
    }
}

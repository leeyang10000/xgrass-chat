package com.xgrass.chat.ui.components

import androidx.compose.ui.geometry.Offset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class MessageSelectionTest {
    @Test
    fun paragraphRangeStartsInPressedParagraphWithoutLineBreaks() {
        val text = "标题\n第一段\r\n第二段 𝟠 和中文\n末段"
        for (paragraph in listOf("标题", "第一段", "第二段 𝟠 和中文", "末段")) {
            val start = text.indexOf(paragraph)
            val at = start + paragraph.length - 1
            val range = messageParagraphRange(text, at)
            assertEquals(paragraph, text.substring(range.start, range.end))
        }
    }

    @Test
    fun nearestPrefersVerticallyCloserGlyph() {
        val layout = MessageSelectionLayout(
            text = "ab\ncd",
            glyphs = listOf(
                MessageGlyph(0, 0f, 0f, 10f, 10f),
                MessageGlyph(1, 10f, 0f, 20f, 10f),
                MessageGlyph(3, 0f, 20f, 10f, 30f),
                MessageGlyph(4, 10f, 20f, 20f, 30f),
            ),
        )
        val hit = layout.nearest(Offset(8f, 22f))
        assertEquals(3, hit?.offset)
        val range = layout.initialRange(Offset(12f, 24f))
        assertEquals("cd", layout.text.substring(range.start, range.end))
    }

    @Test
    fun linesUnionGlyphsOnTheSameRow() {
        val layout = MessageSelectionLayout(
            text = "abcd",
            glyphs = listOf(
                MessageGlyph(0, 0f, 0f, 10f, 12f),
                MessageGlyph(1, 10f, 1f, 20f, 13f),
                MessageGlyph(2, 0f, 20f, 10f, 32f),
                MessageGlyph(3, 10f, 21f, 22f, 33f),
            ),
        )
        val lines = layout.lines(MessageRange(0, 4))
        assertEquals(2, lines.size)
        assertEquals(0f, lines[0].left)
        assertEquals(20f, lines[0].right)
        assertEquals(22f, lines[1].right)
    }

    @Test
    fun composedCharacterRangeKeepsEmojiSurrogatePair() {
        val text = "第二段 𝟠 和中文"
        val at = text.indexOf("𝟠")
        val range = composedCharacterRange(text, at)
        assertEquals("𝟠", text.substring(range.start, range.end))
        assertTrue(range.length == 2)
    }
}

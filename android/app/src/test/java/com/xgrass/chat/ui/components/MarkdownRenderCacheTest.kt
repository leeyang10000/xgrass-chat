package com.xgrass.chat.ui.components

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MarkdownRenderCacheTest {
    @Test
    fun cacheReturnsCachedValueAndClearsOnSessionReset() {
        MarkdownRenderCache.clear()
        MarkdownRenderCache.put("k1", "rendered")
        assertEquals("rendered", MarkdownRenderCache.get("k1"))
        assertNull(MarkdownRenderCache.get("missing"))
        MarkdownRenderCache.clear()
        assertNull(MarkdownRenderCache.get("k1"))
    }

    @Test
    fun cacheEvictsLeastRecentlyUsedWhenByteBoundExceeded() {
        MarkdownRenderCache.clear()
        val big = "x".repeat(300_000) // ~600 KB estimated per entry
        for (index in 0 until 8) MarkdownRenderCache.put("key-$index", big + index)
        // 4 MiB cap fits at most six 600 KB entries; older entries are evicted.
        assertNull(MarkdownRenderCache.get("key-0"))
        assertTrue(MarkdownRenderCache.get("key-7") != null)
        assertFalse(MarkdownRenderCache.get("key-7")!!.isEmpty())
        MarkdownRenderCache.clear()
    }

    @Test
    fun streamedRowsKeepStaticFirstParseImmediateAndDebounceLaterUpdates() {
        assertEquals(0L, markdownParseDelayMs(hasRendered = false))
        assertEquals(8L, markdownParseDelayMs(hasRendered = true))
    }

    @Test
    fun splitChatMarkdownSeparatesFencesAndPreservesProseAndUnclosedTail() {
        val text = "intro\n```kotlin\nval a = 1\n\nval b = 2\n```\nmid\n~~~~\nstreaming tail"
        val segments = splitChatMarkdown(text)
        assertEquals(4, segments.size)
        val firstProse = segments[0] as ChatMarkdownSegment.Prose
        assertEquals("intro", firstProse.text)
        val code = segments[1] as ChatMarkdownSegment.Code
        assertEquals("kotlin", code.info)
        assertEquals("val a = 1\n\nval b = 2\n", code.code)
        assertTrue(code.closed)
        assertEquals("mid", (segments[2] as ChatMarkdownSegment.Prose).text)
        val tail = segments[3] as ChatMarkdownSegment.Code
        assertFalse(tail.closed)
        assertEquals("streaming tail", tail.code)
        assertTrue(splitChatMarkdown("plain text only").single() is ChatMarkdownSegment.Prose)
        assertTrue(splitChatMarkdown("").isEmpty())
    }

    @Test
    fun codeBlockStateKeepsPerBlockChoicesAcrossRecompositionKeys() {
        val state = ChatCodeBlockState()
        state.defaultCollapsed = true
        assertFalse(state.isExpanded("m1#0"))
        state.toggleExpanded("m1#0")
        assertTrue(state.isExpanded("m1#0"))
        assertFalse(state.isExpanded("m1#1"))
        // A new message key keeps its own expansion selection.
        assertFalse(state.isExpanded("m2#0"))
    }
}

package com.xgrass.chat.ui.components

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class MarkdownPreviewPluginTest {
    @Test
    fun collapsedFenceExpandsOnToggleWithoutChangingDefault() {
        val plugin = MarkdownPreviewPlugin(onOpenPreview = {}, defaultCollapsed = true)
        val key = fenceKey("kotlin", "fun main() {}\n")

        assertFalse(plugin.isExpanded(key))
        assertTrue(plugin.toggleExpanded(key))
        assertTrue(plugin.isExpanded(key))
        assertFalse(plugin.toggleExpanded(key))
        assertFalse(plugin.isExpanded(key))
    }

    @Test
    fun expandedDefaultAllowsPerBlockCollapseAndKeysSeparateFences() {
        val plugin = MarkdownPreviewPlugin(onOpenPreview = {}, defaultCollapsed = false)
        val first = fenceKey("bash", "echo one\n")
        val second = fenceKey("bash", "echo two\n")

        assertTrue(plugin.isExpanded(first))
        assertFalse(plugin.toggleExpanded(first))
        assertFalse(plugin.isExpanded(first))
        assertTrue(plugin.isExpanded(second))
    }

    @Test
    fun fenceKeyIncludesInfoAndCode() {
        assertNotEquals(fenceKey("kotlin", "a"), fenceKey("java", "a"))
        assertNotEquals(fenceKey("kotlin", "a"), fenceKey("kotlin", "b"))
        assertEquals(fenceKey("kotlin", "a"), fenceKey("kotlin", "a"))
    }

    @Test
    fun peekFenceLiteralKeepsOnlyFirstFourLines() {
        val code = (1..10).joinToString("\n") { "line $it" } + "\n"
        val peek = peekFenceLiteral(code)
        val lines = peek.split("\n")

        assertEquals(PEEK_LINES, lines.size)
        assertEquals(listOf("line 1", "line 2", "line 3", "line 4"), lines)
        assertFalse(peek.contains("line 5"))
    }

    @Test
    fun peekFenceLiteralTruncatesLongSingleLine() {
        val html = "<div>" + "x".repeat(400) + "</div>"
        val peek = peekFenceLiteral(html)

        assertEquals(PEEK_CHARS, peek.length)
        assertTrue(html.startsWith(peek))
    }

    @Test
    fun peekFenceLiteralKeepsShortFenceUnchanged() {
        assertEquals("val a = 1\nval b = 2", peekFenceLiteral("val a = 1\nval b = 2\n"))
    }

    @Test
    fun peekFenceLiteralDoesNotCharTruncateFiveLineFence() {
        val lines = List(5) { "x".repeat(80) }
        val peek = peekFenceLiteral(lines.joinToString("\n"))

        assertEquals(lines.take(PEEK_LINES).joinToString("\n"), peek)
        assertTrue(peek.length > PEEK_CHARS)
    }

    @Test
    fun expandingCollapsedFenceUsesFullCodeKey() {
        val plugin = MarkdownPreviewPlugin(onOpenPreview = {}, defaultCollapsed = true)
        val code = (1..10).joinToString("\n") { "line $it" } + "\n"
        val key = fenceKey("html", code)

        assertFalse(plugin.isExpanded(key))
        assertTrue(plugin.toggleExpanded(key))
        assertTrue(plugin.isExpanded(key))
        assertNotEquals(key, fenceKey("html", peekFenceLiteral(code)))
    }

    @Test
    fun expansionSurvivesRendererRecreationForThemeChanges() {
        val state = MarkdownPreviewState(defaultCollapsed = true)
        val code = "fun main() {}\n"
        val key = fenceKey("kotlin", code)
        val first = MarkdownPreviewPlugin(onOpenPreview = {}, defaultCollapsed = true, state = state)
        assertFalse(first.isExpanded(key))
        assertTrue(first.toggleExpanded(key))

        val recreated = MarkdownPreviewPlugin(
            onOpenPreview = {},
            defaultCollapsed = true,
            actionColor = 0xFF8A5A2B.toInt(),
            state = state,
        )
        assertTrue(recreated.isExpanded(key))
        assertFalse(recreated.toggleExpanded(key))
        assertFalse(state.isExpanded(key))
    }

    @Test
    fun duplicateFencesShareDeterministicKeyAndLongFenceKeepsFullKey() {
        val longCode = (1..600).joinToString("\n") { "val value$it = \"line-$it\"" } + "\n"
        val a = fenceKey("kotlin", longCode)
        val b = fenceKey("kotlin", longCode)
        assertEquals(a, b)
        assertEquals(longCode.length, longCode.length)
        assertTrue(peekFenceLiteral(longCode).lines().size <= PEEK_LINES)
        assertNotEquals(a, fenceKey("kotlin", peekFenceLiteral(longCode)))
    }

    @Test
    fun defaultExpandedStateDoesNotLeakBetweenInstances() {
        val key = fenceKey("kotlin", "same\n")
        val a = MarkdownPreviewPlugin(onOpenPreview = {}, defaultCollapsed = false)
        val b = MarkdownPreviewPlugin(onOpenPreview = {}, defaultCollapsed = false)
        assertFalse(a.toggleExpanded(key))
        assertTrue(b.isExpanded(key))
    }
}

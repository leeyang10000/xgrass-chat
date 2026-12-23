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
}

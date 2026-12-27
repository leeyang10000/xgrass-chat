package com.xgrass.chat.ui.apps

import com.google.gson.JsonParser
import com.xgrass.chat.data.AppsParser
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AppIconTest {
    @Test
    fun glyphAcceptsHarnessEmojiOnly() {
        assertEquals("🌐", appGlyph("🌐"))
        assertEquals("✅", appGlyph(" ✅ "))
        for (bad in listOf(null, "", "ui/icon.png", "https://x", "abc")) {
            assertNull(bad, appGlyph(bad))
        }
    }

    @Test
    fun summaryParsesHarnessIcon() {
        val withIcon = JsonParser.parseString("""{"key":"release:browser","id":"browser","name":"Browser","icon":"🌐"}""").asJsonObject
        assertEquals("🌐", AppsParser.parseSummary(withIcon).icon)
        val blank = JsonParser.parseString("""{"key":"release:x","id":"x","name":"X","icon":"  "}""").asJsonObject
        assertNull(AppsParser.parseSummary(blank).icon)
    }
}

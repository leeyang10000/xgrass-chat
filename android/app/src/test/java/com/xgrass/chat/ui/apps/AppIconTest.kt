package com.xgrass.chat.ui.apps

import com.google.gson.JsonParser
import com.xgrass.chat.data.AppsParser
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AppIconTest {
    private fun summary(extra: String = "") =
        JsonParser.parseString("""{"key":"release:browser","id":"browser","name":"Browser","icon":"🌐"$extra}""").asJsonObject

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

    @Test
    fun summaryParsesValidLogoRev() {
        assertEquals("a1.B_2-x", AppsParser.parseSummary(summary(",\"logo\":\"a1.B_2-x\"")).logo)
        val max = "a".repeat(64)
        assertEquals(max, AppsParser.parseSummary(summary(",\"logo\":\"$max\"")).logo)
        // The emoji stays available as the fallback next to a logo.
        assertEquals("🌐", AppsParser.parseSummary(summary(",\"logo\":\"r1\"")).icon)
    }

    @Test
    fun summaryWithoutLogoHasNone() {
        assertNull(AppsParser.parseSummary(summary()).logo)
        assertNull(AppsParser.parseSummary(summary(",\"logo\":null")).logo)
    }

    @Test
    fun summaryTreatsInvalidLogoAsNoLogo() {
        val tooLong = "a".repeat(65)
        for (bad in listOf("", " ", "a b", " r1", "a/b", "../x", "r1?x=1", "é", "r1\\n", tooLong)) {
            val escaped = bad.replace("\\", "\\\\")
            assertNull("rev '$bad'", AppsParser.parseSummary(summary(",\"logo\":\"$escaped\"")).logo)
        }
        // Non-string values are not a rev either.
        assertNull(AppsParser.parseSummary(summary(",\"logo\":{\"a\":1}")).logo)
    }

    @Test
    fun logoTargetNeedsValidKeyAndRev() {
        assertEquals(AppLogoTarget("release:browser", "r1"), appLogoTarget("release:browser", "r1"))
        assertEquals(AppLogoTarget("dev:12:my-app", "r1"), appLogoTarget("dev:12:my-app", "r1"))
        assertNull(appLogoTarget(null, "r1"))
        assertNull(appLogoTarget("release:browser", null))
        assertNull(appLogoTarget("release:browser", "bad rev"))
        assertNull(appLogoTarget("../etc", "r1"))
        assertNull(appLogoTarget("", "r1"))
    }

    @Test
    fun fallbackOrderIsLogoThenEmojiThenExtension() {
        assertEquals(AppIconFace.Logo, appIconFace("🌐", hasImage = true))
        assertEquals(AppIconFace.Logo, appIconFace(null, hasImage = true))
        assertEquals(AppIconFace.Emoji, appIconFace("🌐", hasImage = false))
        assertEquals(AppIconFace.Extension, appIconFace(null, hasImage = false))
        // A path/URL icon is not a glyph, so it falls through to the Extension icon.
        assertEquals(AppIconFace.Extension, appIconFace(appGlyph("ui/icon.png"), hasImage = false))
    }
}

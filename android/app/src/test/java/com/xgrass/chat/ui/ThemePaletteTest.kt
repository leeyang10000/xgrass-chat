package com.xgrass.chat.ui

import androidx.compose.ui.graphics.Color
import com.xgrass.chat.data.PaletteId
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ThemePaletteTest {
    private fun argb(hex: String): Color {
        val raw = hex.removePrefix("#")
        val value = raw.toLong(16)
        return if (raw.length == 8) Color(value) else Color(0xFF000000L or value)
    }

    @Test
    fun neutralLightMatchesWebCalibration() {
        val colors = buildColors(false, PaletteId.Neutral)
        assertEquals(argb("#FFFFFF"), colors.bg)
        assertEquals(argb("#0F1115"), colors.text)
        assertEquals(argb("#4176E6"), colors.blue)
        assertEquals(argb("#F1F3F5"), colors.bubble)
        assertEquals(argb("#F5F6F8"), colors.codeBg)
        assertEquals(argb("#07C160"), colors.brand)
    }

    @Test
    fun neutralDarkMatchesWebCalibration() {
        val colors = buildColors(true, PaletteId.Neutral)
        assertEquals(argb("#151517"), colors.bg)
        assertEquals(argb("#F4F5F7"), colors.text)
        assertEquals(argb("#7AAAFF"), colors.blue)
        assertEquals(argb("#2A2B2F"), colors.bubble)
        assertEquals(argb("#24262A"), colors.codeBg)
    }

    @Test
    fun warmLightAccentUsesWarmBrownNotNeutralBlue() {
        assertEquals("#8A5A2B", paletteTokens(false, PaletteId.Warm).blue)
        assertEquals(argb("#8A5A2B"), buildColors(false, PaletteId.Warm).blue)
        assertEquals("#E0B07A", paletteTokens(true, PaletteId.Warm).blue)
        assertEquals(argb("#E0B07A"), buildColors(true, PaletteId.Warm).blue)
    }

    @Test
    fun allTwelveCombinationsResolveDistinctSemanticPalettes() {
        val signatures = HashSet<String>()
        for (dark in listOf(false, true)) {
            for (palette in PaletteId.entries) {
                val t = paletteTokens(dark, palette)
                val fields = listOf(
                    t.bg, t.bgSoft, t.surface, t.surfaceStrong, t.text, t.secondary,
                    t.tertiary, t.caption, t.border, t.borderStrong, t.hover, t.bubble,
                    t.blue, t.blueStrong, t.blueSoft, t.blueBorder, t.green, t.amber,
                    t.red, t.codeBg,
                )
                assertTrue("blank token in $dark/$palette", fields.all { it.isNotBlank() })
                assertTrue("duplicate palette $dark/$palette", signatures.add(fields.joinToString("|")))
                val colors = buildColors(dark, palette)
                assertEquals(argb(t.bg), colors.bg)
                assertEquals(argb(t.surface), colors.surface)
                assertEquals(argb(t.text), colors.text)
                assertEquals(argb(t.blue), colors.blue)
                assertEquals(argb(t.bubble), colors.bubble)
                assertEquals(argb(t.codeBg), colors.codeBg)
                assertEquals(dark, colors.dark)
            }
        }
        assertEquals(12, signatures.size)
    }

    @Test
    fun nonDefaultPalettesInheritUnoverriddenLightAndDarkBaseTokens() {
        val lightBase = paletteTokens(false, PaletteId.Neutral)
        val darkBase = paletteTokens(true, PaletteId.Neutral)
        for (palette in listOf(PaletteId.Warm, PaletteId.Forest, PaletteId.Ocean, PaletteId.Dusk, PaletteId.Graphite)) {
            val light = paletteTokens(false, palette)
            assertEquals(lightBase.green, light.green)
            assertEquals(lightBase.amber, light.amber)
            assertEquals(lightBase.red, light.red)
            assertEquals(lightBase.overlay, light.overlay)
            assertNotEquals(lightBase.bg, light.bg)
            val dark = paletteTokens(true, palette)
            assertEquals(darkBase.green, dark.green)
            assertEquals(darkBase.amber, dark.amber)
            assertEquals(darkBase.red, dark.red)
            assertEquals(darkBase.overlay, dark.overlay)
            assertNotEquals(darkBase.bg, dark.bg)
        }
    }

    @Test
    fun allSixPalettesHaveBothThemesAndLegacyAliasesStayConsistent() {
        assertTrue(PaletteId.entries.size >= 6)
        val colors = buildColors(true, PaletteId.Graphite)
        assertEquals(colors.secondary, colors.muted)
        assertEquals(colors.surface, colors.inputBg)
        assertEquals(colors.red, colors.danger)
        assertEquals(colors.amber, colors.warn)
        assertTrue(colors.blue != colors.brand)
    }
}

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
    fun neutralLightMatchesWebTokens() {
        val colors = buildColors(false, PaletteId.Neutral)
        assertEquals(argb("#FFFFFF"), colors.bg)
        assertEquals(argb("#FAFAFA"), colors.bgSoft)
        assertEquals(argb("#0A0A0A"), colors.text)
        assertEquals(argb("#696969"), colors.secondary)
        assertEquals(argb("#E5E5E5"), colors.border)
        assertEquals(argb("#0969DA"), colors.blue)
        assertEquals(argb("#F0F0F0"), colors.bubble)
        assertEquals(argb("#F6F6F6"), colors.codeBg)
        assertEquals(argb("#171717"), colors.primary)
        assertEquals(argb("#FAFAFA"), colors.primaryForeground)
        assertEquals(argb("#E40014"), colors.red)
        assertEquals(argb("#147638"), colors.green)
        assertEquals(argb("#07C160"), colors.brand)
    }

    @Test
    fun neutralDarkMatchesWebTokens() {
        val colors = buildColors(true, PaletteId.Neutral)
        assertEquals(argb("#0A0A0A"), colors.bg)
        assertEquals(argb("#171717"), colors.bgSoft)
        assertEquals(argb("#F0F0F0"), colors.text)
        assertEquals(argb("#ACACAC"), colors.secondary)
        assertEquals(argb("#4493F8"), colors.blue)
        assertEquals(argb("#2C2C2C"), colors.bubble)
        assertEquals(argb("#1E1E1E"), colors.codeBg)
        assertEquals(argb("#E5E5E5"), colors.primary)
        assertEquals(argb("#171717"), colors.primaryForeground)
        assertEquals(argb("#FF6568"), colors.red)
        assertEquals(argb("#450A0A"), colors.onDanger)
    }

    @Test
    fun allPaletteWireIdsRoundTripAndUnknownFallsBackToNeutral() {
        assertEquals(PaletteId.Neutral, PaletteId.fromWire(null))
        assertEquals(PaletteId.Neutral, PaletteId.fromWire("nope"))
        for (palette in PaletteId.entries) {
            assertEquals(palette, PaletteId.fromWire(palette.wire))
        }
        assertEquals(6, PaletteId.entries.size)
    }

    @Test
    fun allTwelveCombinationsMatchStylesCssTokens() {
        // Every value copied from ui/src/styles.css html[data-palette] blocks
        // (bubble derived from --chat-user-mix over --bg/--text).
        data class Expect(val bg: String, val surface: String, val text: String, val blue: String, val bubble: String, val codeBg: String)

        val expected = mapOf(
            (false to PaletteId.Neutral) to Expect("#FFFFFF", "#FFFFFF", "#0A0A0A", "#0969DA", "#F0F0F0", "#F6F6F6"),
            (true to PaletteId.Neutral) to Expect("#0A0A0A", "#171717", "#F0F0F0", "#4493F8", "#2C2C2C", "#1E1E1E"),
            (false to PaletteId.Warm) to Expect("#F6EFDF", "#FFFCF4", "#251D14", "#8A5A2B", "#E9E2D3", "#F5EEDF"),
            (true to PaletteId.Warm) to Expect("#221B15", "#2B221A", "#F2E9DC", "#E0B07A", "#403932", "#2D241B"),
            (false to PaletteId.Forest) to Expect("#E9EFE4", "#FBFDF8", "#16201A", "#3F6B47", "#DCE3D8", "#EEF3E9"),
            (true to PaletteId.Forest) to Expect("#171F18", "#1D271E", "#E8F0E8", "#9ECBA4", "#353D36", "#20291F"),
            (false to PaletteId.Ocean) to Expect("#E4EEF2", "#FAFDFE", "#102026", "#2F6473", "#D7E2E6", "#EBF2F5"),
            (true to PaletteId.Ocean) to Expect("#131E23", "#18262C", "#E5F0F4", "#8CC8DC", "#323C41", "#1A262B"),
            (false to PaletteId.Dusk) to Expect("#F2E9EE", "#FDF9FB", "#241820", "#7C4A62", "#E6DCE2", "#F5EDF2"),
            (true to PaletteId.Dusk) to Expect("#211A20", "#281F26", "#F2E8F0", "#DDA6C6", "#3F383E", "#2B2229"),
            (false to PaletteId.Graphite) to Expect("#E7EAEF", "#FAFBFC", "#141A22", "#3C4658", "#DADEE3", "#EEF1F5"),
            (true to PaletteId.Graphite) to Expect("#171B20", "#1D232A", "#E9EEF4", "#9DB4D4", "#363A3F", "#1F262E"),
        )
        val signatures = HashSet<String>()
        for ((key, e) in expected) {
            val (dark, palette) = key
            val colors = buildColors(dark, palette)
            assertEquals("$dark/$palette bg", argb(e.bg), colors.bg)
            assertEquals("$dark/$palette surface", argb(e.surface), colors.surface)
            assertEquals("$dark/$palette text", argb(e.text), colors.text)
            assertEquals("$dark/$palette blue", argb(e.blue), colors.blue)
            assertEquals("$dark/$palette bubble", argb(e.bubble), colors.bubble)
            assertEquals("$dark/$palette codeBg", argb(e.codeBg), colors.codeBg)
            assertTrue(signatures.add(colors.bg.toString() + colors.text.toString() + colors.surface.toString()))
        }
        assertEquals(12, signatures.size)
    }

    @Test
    fun primaryButtonsStayOrcaInEveryPalette() {
        for (dark in listOf(false, true)) {
            val neutral = buildColors(dark, PaletteId.Neutral)
            for (palette in PaletteId.entries) {
                val colors = buildColors(dark, palette)
                assertEquals("$dark/$palette primary", neutral.primary, colors.primary)
                assertEquals("$dark/$palette primaryForeground", neutral.primaryForeground, colors.primaryForeground)
                assertEquals("$dark/$palette onDanger", neutral.onDanger, colors.onDanger)
                assertEquals(neutral.green, colors.green)
                assertEquals(neutral.amber, colors.amber)
                assertEquals(neutral.red, colors.red)
            }
        }
    }

    @Test
    fun warmAndForestPalettesTintCanvasAndBlueTokens() {
        assertNotEquals(paletteTokens(false, PaletteId.Neutral).bg, paletteTokens(false, PaletteId.Warm).bg)
        assertEquals("#8A5A2B", paletteTokens(false, PaletteId.Warm).blue)
        assertEquals("#E0B07A", paletteTokens(true, PaletteId.Warm).blue)
        assertEquals("#3F6B47", paletteTokens(false, PaletteId.Forest).blue)
        assertEquals("#9ECBA4", paletteTokens(true, PaletteId.Forest).blue)
    }

    @Test
    fun legacyAliasesStayConsistent() {
        val colors = buildColors(true, PaletteId.Graphite)
        assertEquals(colors.secondary, colors.muted)
        assertEquals(colors.surface, colors.inputBg)
        assertEquals(colors.red, colors.danger)
        assertEquals(colors.amber, colors.warn)
        assertTrue(colors.blue != colors.brand)
    }
}

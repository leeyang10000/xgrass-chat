package com.xgrass.chat.ui

import androidx.compose.ui.graphics.Color
import com.xgrass.chat.data.PaletteId
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ThemePaletteTest {
    private fun argb(hex: String): Color {
        val raw = hex.removePrefix("#")
        val value = raw.toLong(16)
        return if (raw.length == 8) Color(value) else Color(0xFF000000L or value)
    }

    @Test
    fun orcaLightMatchesWebTokens() {
        val colors = buildColors(false, PaletteId.Neutral)
        assertEquals(argb("#FFFFFF"), colors.bg)
        assertEquals(argb("#0A0A0A"), colors.text)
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
    fun orcaDarkMatchesWebTokens() {
        val colors = buildColors(true, PaletteId.Neutral)
        assertEquals(argb("#0A0A0A"), colors.bg)
        assertEquals(argb("#F0F0F0"), colors.text)
        assertEquals(argb("#4493F8"), colors.blue)
        assertEquals(argb("#2C2C2C"), colors.bubble)
        assertEquals(argb("#1E1E1E"), colors.codeBg)
        assertEquals(argb("#E5E5E5"), colors.primary)
        assertEquals(argb("#171717"), colors.primaryForeground)
        assertEquals(argb("#FF6568"), colors.red)
        assertEquals(argb("#450A0A"), colors.onDanger)
    }

    @Test
    fun retiredPalettesResolveToTheSingleNeutralCanvas() {
        val light = paletteTokens(false, PaletteId.Neutral)
        val dark = paletteTokens(true, PaletteId.Neutral)
        for (wire in listOf(null, "neutral", "warm", "forest", "ocean", "dusk", "graphite", "nope")) {
            assertEquals(PaletteId.Neutral, PaletteId.fromWire(wire))
        }
        assertTrue(light.bg != dark.bg)
    }

    @Test
    fun legacyAliasesStayConsistent() {
        val colors = buildColors(true, PaletteId.Neutral)
        assertEquals(colors.secondary, colors.muted)
        assertEquals(colors.surface, colors.inputBg)
        assertEquals(colors.red, colors.danger)
        assertEquals(colors.amber, colors.warn)
        assertTrue(colors.blue != colors.brand)
    }
}

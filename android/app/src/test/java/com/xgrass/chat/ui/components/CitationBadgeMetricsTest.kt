package com.xgrass.chat.ui.components

import org.junit.Assert.assertTrue
import org.junit.Test

class CitationBadgeMetricsTest {
    @Test
    fun chipWidthIncludesInnerPaddingSoDigitsStayDistinct() {
        val textSize = 12f
        val digitWidth = 4f
        val width = citationBadgeChipWidth(digitWidth, textSize)
        assertTrue(width >= digitWidth + textSize * CITATION_BADGE_PAD_EM * 2)
        assertTrue(width >= textSize * CITATION_BADGE_MIN_WIDTH_EM)
        val twoBadges = width * 2 + textSize * CITATION_BADGE_GAP_EM
        assertTrue(
            "adjacent 1 and 3 chips must be wider than concatenated digits",
            twoBadges > digitWidth * 2 + 2f,
        )
    }
}

package com.xgrass.chat.cua

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WindowOcrTest {
    @Test
    fun redactionMasksOtpPhoneEmailCardAndId() {
        assertEquals("[已脱敏手机号]", WindowOcr.redact("13800138000"))
        assertEquals("验证码 ******", WindowOcr.redact("验证码 123456"))
        assertEquals("mail [已脱敏邮箱]", WindowOcr.redact("mail a.b@example.com"))
        assertEquals("[已脱敏卡号]", WindowOcr.redact("6222 0202 0000 1234 567"))
        assertEquals("[已脱敏证件号]", WindowOcr.redact("11010519491231002X"))
        assertEquals("购物清单 牛奶", WindowOcr.redact("购物清单 牛奶"))
    }

    @Test
    fun sensitivePageDetectionIsExplicit() {
        assertTrue(WindowOcr.isSensitivePage(sequenceOf("请输入短信验证码")))
        assertTrue(WindowOcr.isSensitivePage(sequenceOf("Payment method")))
        assertFalse(WindowOcr.isSensitivePage(sequenceOf("购物清单", "牛奶")))
    }

    @Test
    fun mergeDeduplicatesAccessibilityTextAndOverlappingOcrBoxes() {
        val frame = WindowFrame(byteArrayOf(1), 100, 100, listOf(0, 0, 100, 100))
        val accessible = listOf("购物清单" to listOf(0, 0, 100, 20))
        val merged = WindowOcr.merge(
            accessible,
            listOf(
                OcrText("购物清单", listOf(2, 2, 90, 18)),
                OcrText("牛奶 13800138000", listOf(10, 30, 80, 45)),
                OcrText("牛奶 13800138000", listOf(10, 30, 80, 45)),
                OcrText("  ", listOf(0, 0, 1, 1)),
            ),
            frame,
            listOf(0, 0, 100, 100),
        )
        assertEquals(1, merged.size)
        assertEquals("牛奶 [已脱敏手机号]", merged[0].text)
    }

    @Test
    fun mergeDropsSmallerOcrBoxInsideLargerReading() {
        val frame = WindowFrame(byteArrayOf(1), 200, 100)
        val merged = WindowOcr.merge(
            emptyList(),
            listOf(
                OcrText("Total 42", listOf(10, 10, 100, 40)),
                OcrText("42", listOf(50, 15, 80, 35)),
                OcrText("Occluded", listOf(10, 60, 80, 80)),
            ),
            frame,
            listOf(0, 0, 200, 100),
        )
        // "42" is inside "Total 42"; the distinct lower line remains.
        assertEquals(listOf("Total 42", "Occluded"), merged.map { it.text })
    }

    @Test
    fun mapBoundsScalesAndHandlesRotation() {
        val portraitFrame = WindowFrame(byteArrayOf(1), 50, 100)
        val bounds = listOf(10, 20, 30, 40)
        assertEquals(
            listOf(20, 40, 60, 80),
            WindowOcr.mapBounds(bounds, portraitFrame, listOf(0, 0, 100, 200)),
        )
        // Rotated frame (landscape capture for a portrait window) maps the
        // box into portrait screen coordinates and clamps within the window.
        val landscapeFrame = WindowFrame(byteArrayOf(1), 100, 50)
        val rotated = WindowOcr.mapBounds(listOf(0, 0, 50, 25), landscapeFrame, listOf(0, 0, 100, 200))
        assertEquals(listOf(0, 100, 50, 200), rotated)
        // Unknown frame dimensions keep raw bounds.
        assertEquals(bounds, WindowOcr.mapBounds(bounds, WindowFrame(byteArrayOf(1), 0, 0), listOf(0, 0, 100, 200)))
    }
}

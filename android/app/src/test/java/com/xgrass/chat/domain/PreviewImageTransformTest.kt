package com.xgrass.chat.domain

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PreviewImageTransformTest {
    @Test
    fun pinchTracksSpanAndKeepsTheAnchorFixed() {
        val anchor = Offset(30f, -15f)
        val twice = PreviewImageTransform().pinch(1f, 80f, 160f, anchor)
        assertEquals(2f, twice.scale, 0f)
        assertEquals(Offset(-30f, 15f), twice.offset)
        val triple = twice.pinch(2f, 100f, 150f, anchor)
        assertEquals(3f, triple.scale, 0f)
        assertEquals(anchor, triple.offset + anchor * triple.scale)
        assertEquals(16f, triple.zoom(32f).scale, 0f)
        assertEquals(0.1f, triple.zoom(0.01f).scale, 0f)
        assertEquals(0.2f, triple.zoom(0.2f).scale, 0f)
        assertEquals(triple, triple.pinch(1f, 0f, 100f, anchor))
    }

    @Test
    fun pansEvenAtFitAndDoubleTapResets() {
        val moved = PreviewImageTransform().pan(Offset(40f, -10f)).pan(Offset(15f, 5f))
        assertEquals(Offset(55f, -5f), moved.offset)
        val twice = moved.doubleTap(Offset(55f, -5f))
        assertEquals(2f, twice.scale, 0f)
        assertEquals(moved.offset, twice.offset)
        assertEquals(PreviewImageTransform(), twice.doubleTap(Offset.Zero))
        assertEquals(PreviewImageTransform(), PreviewImageTransform(0.5f).doubleTap(Offset.Zero))
    }

    @Test
    fun maskHitTestingUsesFullAspectFitIncludingUpscalingAndPan() {
        val stage = Size(1600f, 900f)
        val fit = PreviewImageTransform()
        assertTrue(fit.contains(Offset(799f, 399f), Size(4000f, 2000f), stage))
        assertFalse(fit.contains(Offset(0f, 401f), Size(4000f, 2000f), stage))
        val small = Size(800f, 600f)
        assertTrue(fit.contains(Offset(599f, 449f), small, stage))
        assertFalse(fit.contains(Offset(601f, 0f), small, stage))
        assertTrue(fit.pan(Offset(100f, 0f)).contains(Offset(650f, 0f), small, stage))
    }
}

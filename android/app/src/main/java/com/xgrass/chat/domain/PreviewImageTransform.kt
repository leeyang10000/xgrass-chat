package com.xgrass.chat.domain

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import kotlin.math.abs
import kotlin.math.min

/** Offsets and zoom anchors are in stage pixels relative to its centre. */
internal data class PreviewImageTransform(val scale: Float = 1f, val offset: Offset = Offset.Zero) {
    fun zoom(target: Float, anchor: Offset = Offset.Zero): PreviewImageTransform {
        val next = target.coerceIn(MIN_SCALE, MAX_SCALE)
        val from = scale.coerceAtLeast(0.001f)
        return PreviewImageTransform(next, anchor + (offset - anchor) * (next / from))
    }

    fun pinch(base: Float, startSpan: Float, span: Float, anchor: Offset): PreviewImageTransform =
        if (startSpan > 0f) zoom(base * (span / startSpan), anchor) else this

    fun pan(travel: Offset) = copy(offset = offset + travel)

    fun doubleTap(anchor: Offset) =
        if (scale > 1.05f || scale < 0.95f) PreviewImageTransform() else zoom(2f, anchor)

    fun contains(point: Offset, image: Size, stage: Size): Boolean {
        if (image.isEmpty() || stage.isEmpty()) return false
        val fit = min(stage.width / image.width, stage.height / image.height)
        val delta = point - offset
        return abs(delta.x) <= image.width * fit * scale / 2 && abs(delta.y) <= image.height * fit * scale / 2
    }

    companion object {
        const val MIN_SCALE = 0.1f
        const val MAX_SCALE = 16f
        const val STEP = 1.25f
    }
}

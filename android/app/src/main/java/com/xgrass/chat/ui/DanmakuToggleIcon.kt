package com.xgrass.chat.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.dp

@Composable
internal fun DanmakuToggleIcon(
    on: Boolean,
    tint: Color,
    modifier: Modifier = Modifier,
) {
    Canvas(modifier.size(18.dp)) {
        fun x(value: Float) = value / 24f * size.width
        fun y(value: Float) = value / 24f * size.height
        val thick = 1.8.dp.toPx()
        val thin = 1.6.dp.toPx()
        drawRoundRect(
            color = tint,
            topLeft = Offset(x(3.5f), y(5f)),
            size = Size(x(17f), y(12.5f)),
            cornerRadius = CornerRadius(x(2f), y(2f)),
            style = Stroke(width = thick),
        )
        drawLine(tint, Offset(x(8f), y(20f)), Offset(x(16f), y(20f)), strokeWidth = thick, cap = StrokeCap.Round)
        if (on) {
            drawLine(tint, Offset(x(7f), y(9.2f)), Offset(x(14f), y(9.2f)), strokeWidth = thin, cap = StrokeCap.Round)
            drawLine(tint, Offset(x(7f), y(12.2f)), Offset(x(17f), y(12.2f)), strokeWidth = thin, cap = StrokeCap.Round)
            drawLine(tint, Offset(x(7f), y(15.2f)), Offset(x(12.5f), y(15.2f)), strokeWidth = thin, cap = StrokeCap.Round)
        } else {
            drawLine(tint, Offset(x(5f), y(18.5f)), Offset(x(19f), y(5.5f)), strokeWidth = thick, cap = StrokeCap.Round)
        }
    }
}

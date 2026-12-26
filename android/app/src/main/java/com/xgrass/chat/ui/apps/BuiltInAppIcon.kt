package com.xgrass.chat.ui.apps

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.xgrass.chat.data.AppSummary

enum class BuiltInAppKind(val id: String, val tile: Color) {
    Library("library", Color(0xFF2F6FB0)),
    Knowledge("knowledge", Color(0xFF6B5BD2)),
    Tasks("tasks", Color(0xFF2F8A55)),
    Browser("browser", Color(0xFFC47A1A)),
    Terminal("terminal", Color(0xFF3D4654));

    companion object {
        fun from(app: AppSummary): BuiltInAppKind? {
            if (!app.builtin) return null
            return entries.firstOrNull { it.id == app.id }
        }
    }
}

/** Unified vector mark for the five built-in apps; third-party apps keep the fallback. */
@Composable
fun BuiltInAppIcon(
    app: AppSummary,
    size: Dp = 40.dp,
    modifier: Modifier = Modifier,
) {
    val kind = BuiltInAppKind.from(app) ?: return
    Box(
        modifier = modifier
            .size(size)
            .background(kind.tile, RoundedCornerShape(size * 0.28f)),
        contentAlignment = Alignment.Center,
    ) {
        Canvas(Modifier.size(size * 0.62f)) {
            val w = this.size.width
            val h = this.size.height
            val stroke = Stroke(width = w * 0.085f, cap = StrokeCap.Round)
            val ink = Color.White
            fun line(x1: Float, y1: Float, x2: Float, y2: Float) {
                drawLine(ink, Offset(w * x1, h * y1), Offset(w * x2, h * y2), strokeWidth = stroke.width, cap = StrokeCap.Round)
            }
            when (kind) {
                BuiltInAppKind.Library -> {
                    line(0.16f, 0.46f, 0.84f, 0.46f)
                    line(0.16f, 0.46f, 0.16f, 0.82f)
                    line(0.16f, 0.82f, 0.84f, 0.82f)
                    line(0.84f, 0.82f, 0.84f, 0.46f)
                    drawRect(ink, Offset(w * 0.38f, h * 0.16f), Size(w * 0.32f, h * 0.34f), style = stroke)
                    line(0.3f, 0.28f, 0.48f, 0.36f)
                    line(0.3f, 0.38f, 0.44f, 0.44f)
                }
                BuiltInAppKind.Knowledge -> {
                    drawRoundRect(ink, Offset(w * 0.14f, h * 0.14f), Size(w * 0.62f, h * 0.16f), CornerRadius(w * 0.05f), style = stroke)
                    drawRoundRect(ink, Offset(w * 0.22f, h * 0.4f), Size(w * 0.62f, h * 0.16f), CornerRadius(w * 0.05f), style = stroke)
                    drawRoundRect(ink, Offset(w * 0.3f, h * 0.66f), Size(w * 0.56f, h * 0.16f), CornerRadius(w * 0.05f), style = stroke)
                }
                BuiltInAppKind.Tasks -> {
                    for (index in 0..2) {
                        val y = h * (0.22f + index * 0.28f)
                        line(0.12f, y, 0.2f, y + h * 0.08f)
                        line(0.2f, y + h * 0.08f, 0.32f, y - h * 0.08f)
                        line(0.46f, y, 0.88f, y)
                    }
                }
                BuiltInAppKind.Browser -> {
                    drawRoundRect(ink, Offset(w * 0.1f, h * 0.16f), Size(w * 0.8f, h * 0.68f), CornerRadius(w * 0.08f), style = stroke)
                    line(0.1f, 0.36f, 0.9f, 0.36f)
                    drawCircle(ink, radius = w * 0.035f, center = Offset(w * 0.22f, h * 0.26f))
                    drawCircle(ink, radius = w * 0.035f, center = Offset(w * 0.34f, h * 0.26f))
                    line(0.26f, 0.54f, 0.54f, 0.54f)
                    line(0.26f, 0.68f, 0.68f, 0.68f)
                }
                BuiltInAppKind.Terminal -> {
                    drawRoundRect(ink, Offset(w * 0.1f, h * 0.16f), Size(w * 0.8f, h * 0.68f), CornerRadius(w * 0.08f), style = stroke)
                    line(0.26f, 0.38f, 0.44f, 0.5f)
                    line(0.44f, 0.5f, 0.26f, 0.62f)
                    line(0.54f, 0.62f, 0.76f, 0.62f)
                }
            }
        }
    }
}

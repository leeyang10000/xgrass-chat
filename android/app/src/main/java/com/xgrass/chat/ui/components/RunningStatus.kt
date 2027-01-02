package com.xgrass.chat.ui.components

import android.provider.Settings
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.Canvas
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.runningStatusLabel
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.XType
import kotlinx.coroutines.delay

@Composable
internal fun RunningStatus(entry: AssistantEntry) {
    val locale = LocalAppLocale.current
    val context = LocalContext.current
    val reduceMotion = remember(context) {
        Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
    }
    var now by remember(entry.id) { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(entry.id, entry.live) {
        while (entry.live) {
            now = System.currentTimeMillis()
            delay(1000)
        }
    }
    val label = runningStatusLabel(entry, now, locale)
    Row(
        Modifier
            .fillMaxWidth()
            .padding(top = 8.dp)
            .heightIn(min = 28.dp)
            .semantics {
                liveRegion = LiveRegionMode.Polite
                contentDescription = label
            },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(7.dp),
    ) {
        RunningGlyph(reduceMotion)
        ShimmerLabel(label, reduceMotion)
    }
}

@Composable
private fun RunningGlyph(reduceMotion: Boolean) {
    val c = LocalXColors.current
    val spin = rememberInfiniteTransition(label = "running-glyph")
    val angle by spin.animateFloat(
        initialValue = 0f,
        targetValue = 360f,
        animationSpec = infiniteRepeatable(tween(760, easing = LinearEasing), RepeatMode.Restart),
        label = "running-glyph-spin",
    )
    Canvas(
        Modifier
            .size(13.dp)
            .graphicsLayer { rotationZ = if (reduceMotion) 0f else angle },
    ) {
        val stroke = Stroke(width = 1.4.dp.toPx(), cap = StrokeCap.Round)
        drawArc(
            color = c.blue.copy(alpha = 0.26f),
            startAngle = 0f,
            sweepAngle = 360f,
            useCenter = false,
            style = stroke,
        )
        drawArc(
            color = c.blue,
            startAngle = -90f,
            sweepAngle = 90f,
            useCenter = false,
            style = stroke,
        )
    }
}

@Composable
private fun ShimmerLabel(text: String, reduceMotion: Boolean) {
    val c = LocalXColors.current
    val scale = chatFontScale()
    val style = XType.base(12.5f * scale, 1.3f, fontFamily = FontFamily.Default).copy(
        fontFeatureSettings = "tnum",
        platformStyle = PlatformTextStyle(includeFontPadding = false),
    )
    if (reduceMotion) {
        Text(text, color = c.blue, style = style)
        return
    }
    val highlight = if (c.dark) c.blueStrong else c.blue
    val progress = remember { Animatable(0f) }
    LaunchedEffect(Unit) {
        delay(300)
        while (true) {
            progress.snapTo(0f)
            progress.animateTo(1f, tween(1000, easing = LinearEasing))
            delay(500)
        }
    }
    val shift = progress.value
    Box {
        Text(text, color = c.blue, style = style)
        Text(
            text,
            color = highlight,
            style = style,
            modifier = Modifier
                .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
                .drawWithContent {
                    drawContent()
                    val width = size.width.coerceAtLeast(1f)
                    val startX = -width + shift * 2f * width
                    drawRect(
                        brush = Brush.linearGradient(
                            colorStops = arrayOf(
                                0f to Color.Transparent,
                                0.4f to Color.Black,
                                0.6f to Color.Black,
                                1f to Color.Transparent,
                            ),
                            start = Offset(startX, size.height),
                            end = Offset(startX + width, 0f),
                        ),
                        blendMode = BlendMode.DstIn,
                    )
                },
        )
    }
}

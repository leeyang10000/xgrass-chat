package com.xgrass.chat.ui.components

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.windowInsetsBottomHeight
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.xgrass.chat.domain.HoldSpeak
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.XType

@Composable
internal fun HoldSpeakOverlay(
    cancelling: Boolean,
    level: Float,
    reduceMotion: Boolean,
    fillBottom: Boolean = true,
    modifier: Modifier = Modifier,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val hint = when {
        cancelling && en -> "Release to cancel"
        cancelling -> "松开取消"
        en -> "Release to send, swipe up to cancel"
        else -> "松开发送，上移取消"
    }
    val colors = if (cancelling) {
        listOf(c.red.copy(alpha = 0.72f), c.red.copy(alpha = 0.92f), c.red)
    } else {
        listOf(c.bg.copy(alpha = 0.78f), c.bg.copy(alpha = 0.9f), c.blue.copy(alpha = 0.96f), c.blue)
    }
    Column(
        modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp))
            .background(Brush.verticalGradient(colors))
            .semantics { contentDescription = hint },
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .height(HoldSpeak.overlayHeight.dp)
                .padding(start = 24.dp, end = 24.dp, top = 28.dp, bottom = 18.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Spacer(Modifier.weight(1f))
            Text(
                hint,
                color = Color.White.copy(alpha = if (cancelling) 1f else 0.92f),
                style = XType.body(),
                fontWeight = FontWeight.Medium,
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.weight(1f))
            HoldSpeakWaveform(level = if (reduceMotion) 0.35f else level, cancelling = cancelling, reduceMotion = reduceMotion)
        }
        if (fillBottom) {
            Spacer(Modifier.windowInsetsBottomHeight(WindowInsets.navigationBars))
        }
    }
}

@Composable
private fun HoldSpeakWaveform(level: Float, cancelling: Boolean, reduceMotion: Boolean) {
    var phase by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(reduceMotion) {
        if (reduceMotion) {
            phase = 0f
            return@LaunchedEffect
        }
        val origin = withFrameNanos { it }
        while (true) {
            val now = withFrameNanos { it }
            phase = ((now - origin) / 1_000_000_000.0 * 4.2).toFloat()
        }
    }
    val fill = Color.White.copy(alpha = if (cancelling) 0.7f else 0.94f)
    Canvas(
        Modifier
            .fillMaxWidth()
            .height(36.dp)
            .padding(horizontal = (UiMetrics.touchTarget - 24).dp),
    ) {
        val count = HoldSpeak.barCount(size.width / density)
        val heights = HoldSpeak.barHeights(if (reduceMotion) 0.35f else level, count, if (reduceMotion) 0f else phase)
        val pitch = size.width / maxOf(1, count)
        val barWidth = minOf(HoldSpeak.barWidth * density, pitch * 0.58f)
        val radius = CornerRadius(barWidth / 2f, barWidth / 2f)
        heights.forEachIndexed { index, heightDp ->
            val h = heightDp * density
            val x = index * pitch + (pitch - barWidth) / 2f
            val y = (size.height - h) / 2f
            drawRoundRect(
                color = fill,
                topLeft = Offset(x, y),
                size = Size(barWidth, maxOf(1f, h)),
                cornerRadius = radius,
            )
        }
    }
}

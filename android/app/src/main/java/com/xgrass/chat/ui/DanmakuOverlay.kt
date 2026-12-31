package com.xgrass.chat.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xgrass.chat.domain.DanmakuItem
import kotlin.math.roundToInt

private data class FlyingDanmaku(
    val key: Int,
    val item: DanmakuItem,
    val lane: Int,
)

private const val lanes = 8
private const val maxFlying = 48

@Composable
internal fun DanmakuOverlay(
    items: List<DanmakuItem>,
    timeSec: Double,
    playing: Boolean,
    enabled: Boolean,
    reduceMotion: Boolean,
    modifier: Modifier = Modifier,
) {
    var flying by remember { mutableStateOf(listOf<FlyingDanmaku>()) }
    var lastTime by remember { mutableStateOf(0.0) }
    var cursor by remember { mutableIntStateOf(0) }
    var seq by remember { mutableIntStateOf(0) }
    val laneUntil = remember { LongArray(lanes) }

    LaunchedEffect(enabled, items) {
        flying = emptyList()
        lastTime = timeSec
        cursor = 0
        laneUntil.fill(0)
    }

    LaunchedEffect(timeSec, enabled, playing, items, reduceMotion) {
        if (!enabled) {
            flying = emptyList()
            return@LaunchedEffect
        }
        if (timeSec + 0.35 < lastTime) {
            flying = emptyList()
            cursor = 0
            laneUntil.fill(0)
        }
        val from = lastTime
        val to = timeSec
        lastTime = timeSec
        if (to < from) return@LaunchedEffect
        val windowStart = maxOf(from, to - 0.45)
        while (cursor < items.size && items[cursor].time < windowStart) cursor += 1
        val spawned = ArrayList<FlyingDanmaku>()
        val now = System.currentTimeMillis()
        while (cursor < items.size && items[cursor].time <= to) {
            val item = items[cursor]
            cursor += 1
            if (reduceMotion && item.mode == "scroll") continue
            var lane = 0
            if (item.mode == "scroll") {
                var best = 0
                var bestAt = Long.MAX_VALUE
                for (index in 0 until lanes) {
                    val until = laneUntil[index]
                    if (until <= now) {
                        best = index
                        break
                    }
                    if (until < bestAt) {
                        best = index
                        bestAt = until
                    }
                }
                lane = best
                laneUntil[lane] = now + 900
            }
            seq += 1
            spawned.add(FlyingDanmaku(seq, item, lane))
            if (spawned.size >= 16) break
        }
        if (spawned.isNotEmpty()) {
            flying = (flying + spawned).takeLast(maxFlying)
        }
    }

    if (!enabled || flying.isEmpty()) return

    BoxWithConstraints(modifier.fillMaxSize()) {
        val widthPx = constraints.maxWidth.toFloat()
        val heightPx = constraints.maxHeight.toFloat()
        flying.forEach { row ->
            key(row.key) {
                keyDanmaku(row, playing, widthPx, heightPx) {
                    flying = flying.filterNot { it.key == row.key }
                }
            }
        }
    }
}

@Composable
private fun keyDanmaku(
    row: FlyingDanmaku,
    playing: Boolean,
    widthPx: Float,
    heightPx: Float,
    onEnd: () -> Unit,
) {
    val progress = remember(row.key) { Animatable(0f) }
    LaunchedEffect(row.key, playing) {
        if (!playing) return@LaunchedEffect
        val duration = if (row.item.mode == "scroll") 8000 else 4000
        val remain = ((1f - progress.value) * duration).toInt().coerceAtLeast(1)
        progress.animateTo(1f, tween(remain, easing = LinearEasing))
        onEnd()
    }
    val color = Color(0xFF000000L or row.item.color.toLong())
    val style = TextStyle(
        color = color,
        fontSize = 16.sp,
        fontWeight = FontWeight.SemiBold,
        shadow = Shadow(Color.Black, blurRadius = 4f),
    )
    when (row.item.mode) {
        "top", "bottom" -> {
            Box(
                Modifier
                    .fillMaxSize()
                    .padding(horizontal = 24.dp)
                    .padding(
                        top = if (row.item.mode == "top") 18.dp else 0.dp,
                        bottom = if (row.item.mode == "bottom") 72.dp else 0.dp,
                    ),
                contentAlignment = if (row.item.mode == "top") Alignment.TopCenter else Alignment.BottomCenter,
            ) {
                Text(row.item.text, style = style, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        else -> {
            val x = ((1f - progress.value) * (widthPx + 240f) - 240f)
            val y = heightPx * (0.08f + row.lane * 0.07f)
            Text(
                row.item.text,
                style = style,
                maxLines = 1,
                overflow = TextOverflow.Clip,
                modifier = Modifier.offset {
                    IntOffset(x.roundToInt(), y.roundToInt())
                },
            )
        }
    }
}

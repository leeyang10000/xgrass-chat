package com.xgrass.chat.ui.components

import android.os.Build
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.BlurEffect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.UiMetrics
import kotlin.math.roundToInt

private class ChatBackdrop(val layer: GraphicsLayer) {
    var origin by mutableStateOf(Offset.Zero)
}

private val LocalChatBackdrop = staticCompositionLocalOf<ChatBackdrop?> { null }

@Composable
internal fun ChatViewport(modifier: Modifier, hasMessages: Boolean, content: @Composable BoxScope.() -> Unit) {
    val backdrop = if (hasMessages && Build.VERSION.SDK_INT >= 31) {
        val layer = rememberGraphicsLayer()
        remember(layer) { ChatBackdrop(layer) }
    } else null
    CompositionLocalProvider(LocalChatBackdrop provides backdrop) {
        Box(modifier, content = content)
    }
}

@Composable
internal fun Modifier.transcriptSource(): Modifier {
    val backdrop = LocalChatBackdrop.current ?: return this
    return onGloballyPositioned { backdrop.origin = it.positionInRoot() }.drawWithContent {
        backdrop.layer.record { this@drawWithContent.drawContent() }
        drawLayer(backdrop.layer)
    }
}

internal enum class ChatSurface { Header, Footer, Composer }

/** Replay only the covered strip, never the controls or a bitmap of the whole window. */
@Composable
internal fun Modifier.chatSurface(surface: ChatSurface): Modifier {
    val backdrop = LocalChatBackdrop.current
    val canvas = LocalXColors.current.bg
    var origin by remember { mutableStateOf(Offset.Zero) }
    val positioned = if (backdrop == null) this else onGloballyPositioned { origin = it.positionInRoot() }
    return positioned.drawWithCache {
        val footer = surface == ChatSurface.Footer
        val composer = surface == ChatSurface.Composer
        val height = if (footer) minOf(size.height, UiMetrics.footerVeilHeight.dp.toPx()) else size.height
        val top = size.height - height
        val strip = IntSize(size.width.roundToInt(), height.roundToInt())
        val tint = canvas.copy(
            alpha = when {
                composer -> UiMetrics.composerFillOpacity
                footer -> UiMetrics.footerVeilOpacity
                else -> UiMetrics.veilOpacity
            },
        )
        val stop = UiMetrics.headerVeilStop
        fun fade(color: Color) = Brush.verticalGradient(
            0f to color, stop to color, 1f to color.copy(alpha = 0f),
            startY = if (footer) height else 0f, endY = if (footer) 0f else height,
        )
        val veil = fade(tint)
        val mask = fade(Color.Black)
        val blurred = backdrop?.let {
            val radius = if (composer) 6.dp.toPx() else 10.dp.toPx()
            obtainGraphicsLayer().apply { renderEffect = BlurEffect(radius, radius, TileMode.Clamp) }
        }
        onDrawBehind {
            if (strip.width == 0 || strip.height == 0) return@onDrawBehind
            translate(top = top) {
                if (blurred != null) {
                    val offset = backdrop.origin - origin
                    blurred.record(size = strip) {
                        drawRect(canvas)
                        translate(offset.x, offset.y - top) { drawLayer(backdrop.layer) }
                        drawRect(tint)
                        if (!composer) drawRect(mask, blendMode = BlendMode.DstIn)
                    }
                    drawLayer(blurred)
                } else if (composer) {
                    drawRect(tint)
                } else {
                    drawRect(veil, size = size.copy(height = height))
                }
            }
        }
    }
}

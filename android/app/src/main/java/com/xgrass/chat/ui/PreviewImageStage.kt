package com.xgrass.chat.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.FitScreen
import androidx.compose.material.icons.outlined.Remove
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.center
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import com.xgrass.chat.domain.PreviewImageTransform
import kotlin.math.roundToInt

@Composable
internal fun PreviewImageStage(
    imageSize: Size,
    toolsVisible: Boolean,
    onToggleTools: () -> Unit,
    onClose: () -> Unit,
    image: @Composable (Modifier) -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    var transform by remember(imageSize) { mutableStateOf(PreviewImageTransform()) }
    val toggle by rememberUpdatedState(onToggleTools)
    val close by rememberUpdatedState(onClose)
    val percent = "${(transform.scale * 100).roundToInt()}%"
    Box(Modifier.fillMaxSize()) {
        image(Modifier.fillMaxSize().graphicsLayer {
            scaleX = transform.scale
            scaleY = transform.scale
            translationX = transform.offset.x
            translationY = transform.offset.y
        })
        // Keep hit testing on the untransformed stage, including outside the panned image.
        Box(Modifier.fillMaxSize().semantics {
            stateDescription = percent
            onClick(if (en) "Toggle tools" else "切换工具栏") { toggle(); true }
        }.pointerInput(imageSize) {
            detectTapGestures(
                onDoubleTap = { transform = transform.doubleTap(it - size.toSize().center) },
                onTap = { point ->
                    val stage = size.toSize()
                    if (transform.contains(point - stage.center, imageSize, stage)) toggle() else close()
                },
            )
        }.pointerInput(imageSize) {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                var live = transform
                var start = down.position
                var dragging = false
                var span = 0f
                var base = live.scale
                var pinching = false
                while (true) {
                    val event = awaitPointerEvent()
                    val fingers = event.changes.filter { it.pressed }
                    if (fingers.isEmpty()) break
                    val first = fingers.first()
                    if (fingers.size >= 2) {
                        val second = fingers[1]
                        val distance = (second.position - first.position).getDistance()
                        if (!pinching) {
                            base = live.scale
                            span = distance
                            pinching = true
                        }
                        val anchor = (first.position + second.position) / 2f - size.toSize().center
                        live = live.pinch(base, span, distance, anchor)
                        transform = live
                        event.changes.forEach { it.consume() }
                    } else if (pinching) {
                        pinching = false
                        span = 0f
                        start = first.position
                        dragging = false
                    } else {
                        val travel = first.position - start
                        if (dragging || travel.getDistance() > viewConfiguration.touchSlop) {
                            live = live.pan(travel)
                            transform = live
                            dragging = true
                            start = first.position
                            first.consume()
                        }
                    }
                }
            }
        })
        if (toolsVisible) {
            Row(
                Modifier.align(Alignment.BottomCenter).safeDrawingPadding().padding(bottom = 16.dp)
                    .background(c.surface.copy(alpha = 0.96f), RoundedCornerShape(24.dp)),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(
                    onClick = { transform = transform.zoom(transform.scale / PreviewImageTransform.STEP) },
                    enabled = transform.scale > PreviewImageTransform.MIN_SCALE,
                ) {
                    Icon(Icons.Outlined.Remove, if (en) "Zoom out" else "缩小")
                }
                Text(percent, color = c.text, style = MaterialTheme.typography.bodyMedium)
                IconButton(
                    onClick = { transform = transform.zoom(transform.scale * PreviewImageTransform.STEP) },
                    enabled = transform.scale < PreviewImageTransform.MAX_SCALE,
                ) {
                    Icon(Icons.Outlined.Add, if (en) "Zoom in" else "放大")
                }
                IconButton(onClick = { transform = PreviewImageTransform() }) {
                    Icon(Icons.Outlined.FitScreen, if (en) "Fit to screen" else "适应屏幕")
                }
            }
        }
    }
}

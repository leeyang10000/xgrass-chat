package com.xgrass.chat.ui.components

import android.content.Intent
import android.widget.TextView
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CheckBox
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.XType
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

internal val LocalMessageTextRegistry = compositionLocalOf<MessageTextRegistry?> { null }

internal data class MessageSelectionRequest(
    val id: String,
    val point: Offset,
    val user: Boolean = false,
)

internal data class MessageRange(val start: Int, val length: Int) {
    val end: Int get() = start + length
    operator fun contains(offset: Int) = offset >= start && offset < end
}

internal data class MessageGlyph(
    val offset: Int,
    val left: Float,
    val top: Float,
    val right: Float,
    val bottom: Float,
) {
    val midX: Float get() = (left + right) / 2f
    val midY: Float get() = (top + bottom) / 2f
    val height: Float get() = bottom - top
}

internal data class MessageRect(
    val left: Float,
    val top: Float,
    val right: Float,
    val bottom: Float,
) {
    val midY: Float get() = (top + bottom) / 2f
    val height: Float get() = bottom - top
    fun union(other: MessageRect) = MessageRect(
        min(left, other.left),
        min(top, other.top),
        max(right, other.right),
        max(bottom, other.bottom),
    )
}

internal data class MessageTextReport(
    val text: String,
    val glyphs: List<MessageGlyph>,
)

internal class MessageTextRegistry {
    private val reports = mutableStateMapOf<Any, MessageTextReport>()

    fun report(id: Any, text: String, glyphs: List<MessageGlyph>) {
        reports[id] = MessageTextReport(text, glyphs)
    }

    fun remove(id: Any) {
        reports.remove(id)
    }

    fun clear() {
        reports.clear()
    }

    fun snapshot(): MessageSelectionLayout {
        val blocks = reports.values.sortedWith(
            compareBy(
                { it.glyphs.firstOrNull()?.top ?: Float.MAX_VALUE },
                { it.glyphs.firstOrNull()?.left ?: Float.MAX_VALUE },
            ),
        )
        val builder = StringBuilder()
        val glyphs = ArrayList<MessageGlyph>()
        for (block in blocks) {
            if (builder.isNotEmpty()) builder.append('\n')
            val base = builder.length
            builder.append(block.text)
            for (glyph in block.glyphs) {
                glyphs += glyph.copy(offset = glyph.offset + base)
            }
        }
        return MessageSelectionLayout(builder.toString(), glyphs)
    }
}

internal data class MessageSelectionLayout(
    val text: String,
    val glyphs: List<MessageGlyph>,
) {
    fun nearest(point: Offset): MessageGlyph? {
        fun distance(glyph: MessageGlyph): Float {
            val dx = max(0f, max(glyph.left - point.x, point.x - glyph.right))
            val dy = max(0f, max(glyph.top - point.y, point.y - glyph.bottom))
            return dx + dy * 30f
        }
        return glyphs.minByOrNull(::distance)
    }

    fun lines(range: MessageRange): List<MessageRect> {
        val lines = ArrayList<MessageRect>()
        for (glyph in glyphs) {
            if (glyph.offset !in range) continue
            val rect = MessageRect(glyph.left, glyph.top, glyph.right, glyph.bottom)
            val last = lines.lastOrNull()
            if (last != null && abs(last.midY - rect.midY) < min(last.height, rect.height) * 0.65f) {
                lines[lines.lastIndex] = last.union(rect)
            } else {
                lines += rect
            }
        }
        return lines
    }

    fun initialRange(point: Offset): MessageRange {
        val offset = nearest(point)?.offset ?: 0
        return messageParagraphRange(text, offset)
    }
}

internal fun messageParagraphRange(text: String, at: Int): MessageRange {
    if (text.isEmpty()) return MessageRange(0, 0)
    val index = at.coerceIn(0, text.lastIndex)
    val start = if (index == 0) {
        0
    } else {
        val found = text.lastIndexOf('\n', index - 1)
        if (found < 0) 0 else found + 1
    }
    var end = text.indexOf('\n', index).let { if (it < 0) text.length else it }
    while (end > start && (text[end - 1] == '\n' || text[end - 1] == '\r')) end -= 1
    return MessageRange(start, end - start)
}

internal fun composedCharacterRange(text: String, offset: Int): MessageRange {
    if (text.isEmpty()) return MessageRange(0, 0)
    if (offset >= text.length) return MessageRange(text.length, 0)
    val start = if (
        offset > 0 &&
        Character.isLowSurrogate(text[offset]) &&
        Character.isHighSurrogate(text[offset - 1])
    ) {
        offset - 1
    } else {
        offset
    }
    val end = start + Character.charCount(Character.codePointAt(text, start))
    return MessageRange(start, end - start)
}

internal fun TextLayoutResult.toMessageGlyphs(coords: LayoutCoordinates): List<MessageGlyph> {
    val text = layoutInput.text.text
    if (text.isEmpty() || !coords.isAttached) return emptyList()
    val glyphs = ArrayList<MessageGlyph>(text.length)
    var i = 0
    while (i < text.length) {
        val box = getBoundingBox(i)
        if (box.width > 0f) {
            val topLeft = coords.localToWindow(Offset(box.left, box.top))
            val bottomRight = coords.localToWindow(Offset(box.right, box.bottom))
            glyphs += MessageGlyph(i, topLeft.x, topLeft.y, bottomRight.x, bottomRight.y)
        }
        i += Character.charCount(Character.codePointAt(text, i))
    }
    return glyphs
}

internal fun TextView.messageGlyphsInWindow(): Pair<String, List<MessageGlyph>> {
    val layout = layout ?: return "" to emptyList()
    val content = text?.toString().orEmpty()
    if (content.isEmpty()) return "" to emptyList()
    val loc = IntArray(2)
    getLocationInWindow(loc)
    val dx = loc[0] + totalPaddingLeft - scrollX
    val dy = loc[1] + totalPaddingTop - scrollY
    val glyphs = ArrayList<MessageGlyph>(content.length)
    var i = 0
    while (i < content.length) {
        val end = i + Character.charCount(Character.codePointAt(content, i))
        val line = layout.getLineForOffset(i)
        val left = layout.getPrimaryHorizontal(i)
        val lineEnd = layout.getLineEnd(line)
        val right = if (end >= lineEnd) layout.getLineRight(line) else layout.getPrimaryHorizontal(end)
        if (right - left > 0f) {
            glyphs += MessageGlyph(
                offset = i,
                left = dx + left,
                top = dy + layout.getLineTop(line).toFloat(),
                right = dx + right,
                bottom = dy + layout.getLineBottom(line).toFloat(),
            )
        }
        i = end
    }
    return content to glyphs
}

@Composable
internal fun MessageTextLayoutReporter(
    id: Any,
    text: String,
    layout: TextLayoutResult?,
    coordinates: LayoutCoordinates?,
) {
    val registry = LocalMessageTextRegistry.current
    DisposableEffect(registry, id, text, layout, coordinates) {
        if (registry != null && layout != null && coordinates != null && coordinates.isAttached) {
            registry.report(id, text, layout.toMessageGlyphs(coordinates))
        }
        onDispose { registry?.remove(id) }
    }
}

@Composable
internal fun MessageSelectionOverlay(
    request: MessageSelectionRequest,
    registry: MessageTextRegistry,
    host: LayoutCoordinates,
    onDismiss: () -> Unit,
) {
    val layout = registry.snapshot()
    if (layout.glyphs.isEmpty()) {
        BackHandler(onBack = onDismiss)
        Box(
            Modifier
                .fillMaxSize()
                .clickable(
                    indication = null,
                    interactionSource = remember { MutableInteractionSource() },
                    onClick = onDismiss,
                ),
        )
        return
    }
    var selection by remember(request.id) { mutableStateOf<MessageRange?>(null) }
    var dragging by remember { mutableStateOf(false) }
    val range = selection ?: layout.initialRange(request.point)
    LaunchedEffect(request.id, layout.text) {
        if (selection == null) selection = range
    }
    val safeRange = if (range.end > layout.text.length) MessageRange(0, layout.text.length) else range
    val lines = layout.lines(safeRange)
    val first = lines.firstOrNull() ?: return
    val last = lines.lastOrNull() ?: return
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val clipboard = LocalClipboardManager.current
    val context = LocalContext.current
    val density = LocalDensity.current
    val highlight = (if (request.user) c.userBubbleForeground else c.blue).copy(alpha = if (c.dark) 0.32f else 0.22f)
    BackHandler(onBack = onDismiss)
    BoxWithConstraints(Modifier.fillMaxSize().zIndex(2f)) {
        Box(
            Modifier
                .fillMaxSize()
                .clickable(
                    indication = null,
                    interactionSource = remember { MutableInteractionSource() },
                    onClick = onDismiss,
                )
                .drawBehind {
                    for (line in lines) {
                        val topLeft = host.windowToLocal(Offset(line.left, line.top - 2.5f))
                        val bottomRight = host.windowToLocal(Offset(line.right, line.bottom + 2.5f))
                        drawRect(
                            color = highlight,
                            topLeft = topLeft,
                            size = Size(
                                (bottomRight.x - topLeft.x).coerceAtLeast(0f),
                                (bottomRight.y - topLeft.y).coerceAtLeast(0f),
                            ),
                        )
                    }
                },
        )
        SelectionHandle(
            rect = first,
            start = true,
            host = host,
            range = safeRange,
            layout = layout,
            onChange = { selection = it },
            onDragging = { dragging = it },
        )
        SelectionHandle(
            rect = last,
            start = false,
            host = host,
            range = safeRange,
            layout = layout,
            onChange = { selection = it },
            onDragging = { dragging = it },
        )
        if (!dragging) {
            val selected = layout.text.substring(safeRange.start, safeRange.end.coerceAtMost(layout.text.length))
            val barHeightPx = with(density) { 70.dp.toPx() }
            val barWidthPx = with(density) { ((if (en) 76 else 60) * 3 + 12).dp.toPx() }
            val firstTop = host.windowToLocal(Offset((first.left + first.right) / 2f, first.top)).y
            val lastBottom = host.windowToLocal(Offset((last.left + last.right) / 2f, last.bottom)).y
            val above = firstTop - 18f - barHeightPx / 2f
            val below = lastBottom + 18f + barHeightPx / 2f
            val viewportH = constraints.maxHeight.toFloat()
            val preferred = if (above - barHeightPx / 2f >= 0f) above else below
            val centerY = preferred.coerceIn(barHeightPx / 2f, (viewportH - barHeightPx / 2f).coerceAtLeast(barHeightPx / 2f))
            val centerX = constraints.maxWidth / 2f
            Row(
                Modifier
                    .align(Alignment.TopStart)
                    .offset {
                        IntOffset(
                            (centerX - barWidthPx / 2f).roundToInt(),
                            (centerY - barHeightPx / 2f).roundToInt(),
                        )
                    }
                    .shadow(12.dp, RoundedCornerShape(15.dp), clip = false)
                    .background(c.surfaceStrong, RoundedCornerShape(15.dp))
                    .border(0.5.dp, c.borderStrong, RoundedCornerShape(15.dp))
                    .padding(horizontal = 6.dp)
                    .height(70.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                SelectionToolbarAction(if (en) "Copy" else "复制", Icons.Outlined.ContentCopy, en) {
                    clipboard.setText(AnnotatedString(selected))
                    onDismiss()
                }
                SelectionToolbarAction(if (en) "Select all" else "全选", Icons.Outlined.CheckBox, en) {
                    selection = MessageRange(0, layout.text.length)
                }
                SelectionToolbarAction(if (en) "Share" else "分享", Icons.Outlined.Share, en) {
                    runCatching {
                        context.startActivity(
                            Intent.createChooser(
                                Intent(Intent.ACTION_SEND).apply {
                                    type = "text/plain"
                                    putExtra(Intent.EXTRA_TEXT, selected)
                                },
                                null,
                            ),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun SelectionToolbarAction(
    title: String,
    icon: ImageVector,
    english: Boolean,
    onClick: () -> Unit,
) {
    val c = LocalXColors.current
    Column(
        Modifier
            .width(if (english) 76.dp else 60.dp)
            .height(56.dp)
            .clickable(
                indication = null,
                interactionSource = remember { MutableInteractionSource() },
                onClick = onClick,
            ),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(5.dp, Alignment.CenterVertically),
    ) {
        Icon(icon, contentDescription = null, tint = c.text, modifier = Modifier.size(18.dp))
        Text(title, color = c.text, style = XType.base(14f, 1.2f, FontWeight.Medium), maxLines = 1)
    }
}

@Composable
private fun SelectionHandle(
    rect: MessageRect,
    start: Boolean,
    host: LayoutCoordinates,
    range: MessageRange,
    layout: MessageSelectionLayout,
    onChange: (MessageRange) -> Unit,
    onDragging: (Boolean) -> Unit,
) {
    val c = LocalXColors.current
    val density = LocalDensity.current
    val direction = if (start) -1f else 1f
    val anchor = host.windowToLocal(
        Offset(if (start) rect.left else rect.right, if (start) rect.top else rect.bottom),
    )
    var handleCoords by remember { mutableStateOf<LayoutCoordinates?>(null) }
    val hit = with(density) { 22.dp.toPx() }
    Box(
        Modifier
            .offset { IntOffset((anchor.x - hit).roundToInt(), (anchor.y - hit).roundToInt()) }
            .size(44.dp)
            .zIndex(3f)
            .onGloballyPositioned { handleCoords = it }
            .pointerInput(range, start, layout.text) {
                detectDragGestures(
                    onDragStart = { onDragging(true) },
                    onDragEnd = { onDragging(false) },
                    onDragCancel = { onDragging(false) },
                ) { change, _ ->
                    change.consume()
                    val window = handleCoords?.localToWindow(change.position) ?: return@detectDragGestures
                    val point = Offset(window.x, window.y - direction * 12f)
                    val glyph = layout.nearest(point) ?: return@detectDragGestures
                    val char = composedCharacterRange(layout.text, glyph.offset)
                    val offset = if (point.x < glyph.midX) char.start else char.end
                    val lower = if (start) offset else range.start
                    val upper = if (start) range.end else offset
                    if (lower < upper) onChange(MessageRange(lower, upper - lower))
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier
                .offset(y = with(density) { (-direction * rect.height / 2f).toDp() })
                .width(2.dp)
                .height(with(density) { (rect.height + 2f).toDp() })
                .background(c.blue),
        )
        Box(
            Modifier
                .align(if (start) Alignment.TopCenter else Alignment.BottomCenter)
                .offset(y = with(density) { (direction * 7f).toDp() })
                .size(16.dp)
                .background(c.blue, CircleShape),
        )
    }
}

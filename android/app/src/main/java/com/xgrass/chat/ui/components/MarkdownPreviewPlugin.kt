package com.xgrass.chat.ui.components

import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Shader
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.TextPaint
import android.text.style.CharacterStyle
import android.text.style.ClickableSpan
import android.text.style.ForegroundColorSpan
import android.text.style.LineBackgroundSpan
import android.view.View
import com.xgrass.chat.data.PreviewSource
import com.xgrass.chat.domain.MarkdownImageSrc
import com.xgrass.chat.domain.PreviewKindClassifier
import com.xgrass.chat.ui.PreviewRequest
import io.noties.markwon.AbstractMarkwonPlugin
import io.noties.markwon.MarkwonVisitor
import io.noties.markwon.RenderProps
import io.noties.markwon.core.CoreProps
import io.noties.markwon.image.ImageProps
import org.commonmark.node.FencedCodeBlock
import org.commonmark.node.Image
import org.commonmark.node.Link

/**
 * Markdown interaction parity with the desktop renderer:
 * - fenced code blocks show a clickable "预览" label that opens the fence body
 *   through [PreviewRequest] using `fencePreviewName(lang)`;
 * - Markdown images are clickable and resolve through [MarkdownImageSrc] to a
 *   node attachment path or a remote HTTP(S) image preview.
 */
internal fun fenceKey(info: String, code: String): String = "$info\u0000${code.hashCode()}"

internal const val PEEK_LINES = 4
internal const val PEEK_CHARS = 160
private const val FADE_LAST_LINE_CHARS = 40

/** Collapsed fences keep the opening lines instead of hiding the whole body. */
internal fun peekFenceLiteral(code: String): String {
    val trimmed = code.trimEnd('\n')
    // The extra segment records whether a fifth line exists without splitting
    // the whole fence body.
    val lines = trimmed.split('\n', limit = PEEK_LINES + 1)
    val peek = lines.take(PEEK_LINES).joinToString("\n")
    return if (lines.size <= PEEK_LINES) peek.take(PEEK_CHARS) else peek
}

/**
 * Expansion state survives renderer recreation on theme/palette changes so a
 * toggle is not lost when colors are re-bound.
 */
class MarkdownPreviewState(val defaultCollapsed: Boolean) {
    private val expandedKeys = mutableSetOf<String>()
    private val collapsedKeys = mutableSetOf<String>()

    fun isExpanded(key: String): Boolean =
        if (defaultCollapsed) key in expandedKeys else key !in collapsedKeys

    fun toggle(key: String): Boolean {
        val next = !isExpanded(key)
        if (defaultCollapsed) {
            if (next) expandedKeys.add(key) else expandedKeys.remove(key)
        } else {
            if (next) collapsedKeys.remove(key) else collapsedKeys.add(key)
        }
        return next
    }
}

class MarkdownPreviewPlugin(
    private val onOpenPreview: (PreviewRequest) -> Unit,
    private val defaultCollapsed: Boolean = true,
    private val actionColor: Int = Color.parseColor("#4176E6"),
    private val mutedColor: Int = Color.parseColor("#61666B"),
    private val codeBackground: Int = Color.parseColor("#F5F6F8"),
    private val borderColor: Int = Color.parseColor("#E9ECF2"),
    private val blockRadiusPx: Float = 28f,
    private val state: MarkdownPreviewState = MarkdownPreviewState(defaultCollapsed),
) : AbstractMarkwonPlugin() {

    /** Invoked after a fence toggle so the host can re-render bound markdown. */
    var onRedraw: (() -> Unit)? = null
    /** State change hook (Compose version invalidation). */
    var onStateChanged: (() -> Unit)? = null

    internal fun isExpanded(key: String): Boolean = state.isExpanded(key)

    internal fun toggleExpanded(key: String): Boolean = state.toggle(key)

    override fun configureVisitor(builder: MarkwonVisitor.Builder) {
        builder.on(FencedCodeBlock::class.java) { visitor, node ->
            visitFencedCodeBlock(visitor, node)
        }
        builder.on(Image::class.java) { visitor, node ->
            visitImage(visitor, node)
        }
    }

    private fun visitFencedCodeBlock(visitor: MarkwonVisitor, block: FencedCodeBlock) {
        val info = block.info.orEmpty()
        val code = block.literal.orEmpty()
        val key = fenceKey(info, code)
        val hasCode = code.isNotEmpty()
        val expanded = !hasCode || isExpanded(key)
        val en = java.util.Locale.getDefault().language == "en"
        visitor.blockStart(block)
        val start = visitor.length()
        val language = info.trim().lineSequence().firstOrNull()?.trim().orEmpty()
        val headerText = language.ifEmpty { if (en) "code" else "代码" }.take(24)
        val langStart = visitor.length()
        visitor.builder().append(headerText)
        visitor.builder().setSpan(
            ForegroundColorSpan(mutedColor),
            langStart,
            langStart + headerText.length,
            Spanned.SPAN_EXCLUSIVE_EXCLUSIVE,
        )
        if (hasCode) {
            visitor.builder().append("   ")
            val label = if (en) "Preview" else "预览"
            val labelStart = visitor.length()
            visitor.builder().append(label)
            visitor.builder().setSpan(
                ActionSpan(color = actionColor) {
                    val name = PreviewKindClassifier.fencePreviewName(info)
                    onOpenPreview(
                        PreviewRequest(
                            PreviewSource.InlineText(
                                displayName = name,
                                text = code.trimEnd('\n'),
                                mime = PreviewKindClassifier.mimeForExtension(name).ifBlank { "text/plain" },
                            ),
                        ),
                    )
                },
                labelStart,
                labelStart + label.length,
                Spanned.SPAN_EXCLUSIVE_EXCLUSIVE,
            )
            visitor.builder().append("  ")
            val toggleLabel = when {
                expanded -> if (en) "Collapse" else "折叠"
                else -> if (en) "Expand" else "展开"
            }
            val toggleStart = visitor.length()
            visitor.builder().append(toggleLabel)
            visitor.builder().setSpan(
                ActionSpan(color = actionColor) {
                    toggleExpanded(key)
                    onStateChanged?.invoke()
                    onRedraw?.invoke()
                },
                toggleStart,
                toggleStart + toggleLabel.length,
                Spanned.SPAN_EXCLUSIVE_EXCLUSIVE,
            )
            visitor.ensureNewLine()
        }
        val literal = if (expanded) code else peekFenceLiteral(code)
        val highlighted = visitor.configuration().syntaxHighlight().highlight(info, literal)
        visitor.builder()
            .append('\u00a0').append('\n')
            .append(if (expanded) highlighted else withLastLineFade(highlighted))
        visitor.ensureNewLine()
        visitor.builder().append('\u00a0')
        visitor.builder().setSpan(
            CodeBlockBackgroundSpan(codeBackground, borderColor, blockRadiusPx),
            start,
            visitor.length(),
            Spanned.SPAN_EXCLUSIVE_EXCLUSIVE,
        )
        CoreProps.CODE_BLOCK_INFO.set(visitor.renderProps(), info)
        visitor.setSpansForNodeOptional(block, start)
        visitor.blockEnd(block)
    }

    private fun visitImage(visitor: MarkwonVisitor, image: Image) {
        val configuration = visitor.configuration()
        val spanFactory = configuration.spansFactory().get(Image::class.java)
        if (spanFactory == null) {
            visitor.visitChildren(image)
            return
        }
        val start = visitor.length()
        visitor.visitChildren(image)
        if (start == visitor.length()) {
            visitor.builder().append('\uFFFC')
        }
        val destination = configuration.imageDestinationProcessor().process(image.destination)
        val props: RenderProps = visitor.renderProps()
        ImageProps.DESTINATION.set(props, destination)
        ImageProps.REPLACEMENT_TEXT_IS_LINK.set(props, image.parent is Link)
        ImageProps.IMAGE_SIZE.set(props, null)
        visitor.setSpans(start, spanFactory.getSpans(configuration, props))
        val end = visitor.length()
        val source = image.destination
        if (end > start && source.isNotBlank()) {
            visitor.builder().setSpan(
                ActionSpan(color = null) {
                    when (val resolved = MarkdownImageSrc.resolve(source)) {
                        is MarkdownImageSrc.Resolved.Local ->
                            onOpenPreview(PreviewRequest(PreviewSource.NodeFile(resolved.path)))
                        is MarkdownImageSrc.Resolved.Remote ->
                            onOpenPreview(PreviewRequest(PreviewSource.ExternalImage(resolved.url)))
                        null -> Unit
                    }
                },
                start,
                end,
                Spanned.SPAN_EXCLUSIVE_EXCLUSIVE,
            )
        }
    }
}

private class CodeBlockBackgroundSpan(
    private val background: Int,
    private val border: Int,
    private val radius: Float,
) : LineBackgroundSpan {
    override fun drawBackground(
        canvas: Canvas,
        paint: Paint,
        left: Int,
        right: Int,
        top: Int,
        baseline: Int,
        bottom: Int,
        text: CharSequence,
        start: Int,
        end: Int,
        lineNumber: Int,
    ) {
        if (right <= left) return
        val fill = Paint(paint).apply {
            color = background
            style = Paint.Style.FILL
        }
        val stroke = Paint(paint).apply {
            color = border
            style = Paint.Style.STROKE
            strokeWidth = 1f
        }
        val topF = top.toFloat() - 1f
        val bottomF = bottom.toFloat() + 1f
        canvas.drawRoundRect(
            left.toFloat(),
            topF,
            right.toFloat(),
            bottomF,
            radius,
            radius,
            fill,
        )
        canvas.drawRoundRect(
            left.toFloat() + 0.5f,
            topF + 0.5f,
            right.toFloat() - 0.5f,
            bottomF - 0.5f,
            radius,
            radius,
            stroke,
        )
    }
}

private fun withLastLineFade(highlighted: CharSequence): CharSequence {
    val length = highlighted.length
    if (length == 0) return highlighted
    val lastNewline = highlighted.lastIndexOf('\n')
    val start = if (lastNewline >= 0) {
        lastNewline + 1
    } else {
        (length - FADE_LAST_LINE_CHARS).coerceAtLeast(0)
    }
    if (start >= length) return highlighted
    return SpannableStringBuilder(highlighted).apply {
        setSpan(LastLineFadeSpan(), start, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
    }
}

private class LastLineFadeSpan : CharacterStyle() {
    override fun updateDrawState(tp: TextPaint) {
        tp.shader = LinearGradient(
            0f,
            0f,
            0f,
            tp.textSize,
            tp.color,
            Color.TRANSPARENT,
            Shader.TileMode.CLAMP,
        )
    }
}

private class ActionSpan(
    private val color: Int?,
    private val onClick: () -> Unit,
) : ClickableSpan() {
    override fun onClick(widget: View) {
        onClick()
    }

    override fun updateDrawState(ds: TextPaint) {
        val value = color ?: return
        ds.color = value
        ds.isUnderlineText = true
    }
}

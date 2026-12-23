package com.xgrass.chat.ui.components

import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Shader
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.TextPaint
import android.text.style.CharacterStyle
import android.text.style.ClickableSpan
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

internal class MarkdownPreviewPlugin(
    private val onOpenPreview: (PreviewRequest) -> Unit,
    private val defaultCollapsed: Boolean = true,
) : AbstractMarkwonPlugin() {

    // Per-instance expansion lives only in this plugin. It is intentionally not
    // written back to node appearance: the node setting only seeds new renders.
    private val expandedKeys = mutableSetOf<String>()
    private val collapsedKeys = mutableSetOf<String>()

    /** Invoked after a fence toggle so the host can re-run setMarkdown on its TextView. */
    var onRedraw: (() -> Unit)? = null

    internal fun isExpanded(key: String): Boolean =
        if (defaultCollapsed) key in expandedKeys else key !in collapsedKeys

    internal fun toggleExpanded(key: String): Boolean {
        val next = !isExpanded(key)
        if (defaultCollapsed) {
            if (next) expandedKeys.add(key) else expandedKeys.remove(key)
        } else {
            if (next) collapsedKeys.remove(key) else collapsedKeys.add(key)
        }
        return next
    }

    override fun configureVisitor(builder: MarkwonVisitor.Builder) {
        builder.on(FencedCodeBlock::class.java) { visitor, node ->
            visitFencedCodeBlock(visitor, node)
        }
        builder.on(Image::class.java) { visitor, node ->
            visitImage(visitor, node)
        }
    }

    private fun visitFencedCodeBlock(visitor: MarkwonVisitor, block: FencedCodeBlock) {
        val info = block.info
        val code = block.literal.orEmpty()
        val key = fenceKey(info.orEmpty(), code)
        val hasCode = code.isNotEmpty()
        val expanded = !hasCode || isExpanded(key)
        visitor.blockStart(block)
        val start = visitor.length()
        if (hasCode) {
            val label = "预览"
            val labelStart = visitor.length()
            visitor.builder().append(label)
            visitor.builder().setSpan(
                LaunchPreviewSpan(color = Color.parseColor("#2563EB")) {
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
            )
            visitor.builder().append("  ")
            val toggleLabel = if (expanded) "折叠" else "展开"
            val toggleStart = visitor.length()
            visitor.builder().append(toggleLabel)
            visitor.builder().setSpan(
                LaunchPreviewSpan(color = Color.parseColor("#2563EB")) {
                    toggleExpanded(key)
                    onRedraw?.invoke()
                },
                toggleStart,
                toggleStart + toggleLabel.length,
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
                LaunchPreviewSpan(color = null) {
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
            )
        }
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

private class LaunchPreviewSpan(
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

package com.xgrass.chat.ui.components

import android.graphics.Color
import android.text.TextPaint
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
internal class MarkdownPreviewPlugin(
    private val onOpenPreview: (PreviewRequest) -> Unit,
) : AbstractMarkwonPlugin() {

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
        visitor.blockStart(block)
        val start = visitor.length()
        if (code.isNotEmpty()) {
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
            visitor.ensureNewLine()
        }
        visitor.builder()
            .append('\u00a0').append('\n')
            .append(visitor.configuration().syntaxHighlight().highlight(info, code))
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

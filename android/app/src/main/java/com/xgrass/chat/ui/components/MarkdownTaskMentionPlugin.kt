package com.xgrass.chat.ui.components

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.text.TextPaint
import android.text.style.ClickableSpan
import android.text.style.ReplacementSpan
import android.view.View
import com.xgrass.chat.domain.TASK_MENTION_HREF_PREFIX
import io.noties.markwon.AbstractMarkwonPlugin
import io.noties.markwon.LinkResolverDef
import io.noties.markwon.MarkwonConfiguration
import io.noties.markwon.MarkwonSpansFactory
import io.noties.markwon.core.CoreProps
import kotlin.math.max
import org.commonmark.node.Link

/**
 * Turns `[任务 #13 · name](xgrass-task://13)` into a chip-styled clickable span
 * that opens the task overlay, matching Tauri's inline task mention.
 */
class MarkdownTaskMentionPlugin(
    private val textColor: Int,
    private val backgroundColor: Int,
    private val onOpenTask: (Int) -> Unit,
    private val citationTextColor: Int = textColor,
    private val citationBackgroundColor: Int = backgroundColor,
    private val onOpenCitation: (Int) -> Unit = {},
) : AbstractMarkwonPlugin() {

    override fun configureConfiguration(builder: MarkwonConfiguration.Builder) {
        val fallback = LinkResolverDef()
        builder.linkResolver { view, link ->
            val id = taskIdFromHref(link)
            val cite = citationNumberFromHref(link)
            when {
                id != null -> onOpenTask(id)
                cite != null -> onOpenCitation(cite)
                else -> fallback.resolve(view, link)
            }
        }
    }

    override fun configureSpansFactory(builder: MarkwonSpansFactory.Builder) {
        val origin = builder.getFactory(Link::class.java)
        builder.setFactory(Link::class.java) { configuration, props ->
            val href = CoreProps.LINK_DESTINATION.get(props).orEmpty()
            val id = taskIdFromHref(href)
            val cite = citationNumberFromHref(href)
            when {
                id != null -> TaskMentionClickSpan(id, textColor, backgroundColor, onOpenTask)
                cite != null -> arrayOf(
                    CitationBadgeReplacementSpan(cite, citationTextColor, citationBackgroundColor),
                    CitationBadgeClickSpan(cite, onOpenCitation),
                )
                else -> origin?.getSpans(configuration, props)
            }
        }
    }
}

const val CITATION_HREF_PREFIX = "xgrass-cite:"

private fun citationNumberFromHref(href: String): Int? {
    if (!href.startsWith(CITATION_HREF_PREFIX)) return null
    return href.removePrefix(CITATION_HREF_PREFIX).substringBefore('/').toIntOrNull()?.takeIf { it > 0 }
}

private fun taskIdFromHref(href: String): Int? {
    if (!href.startsWith(TASK_MENTION_HREF_PREFIX)) return null
    return href.removePrefix(TASK_MENTION_HREF_PREFIX).substringBefore('/').toIntOrNull()
}

private class TaskMentionClickSpan(
    private val taskId: Int,
    private val textColor: Int,
    private val backgroundColor: Int,
    private val onOpenTask: (Int) -> Unit,
) : ClickableSpan() {
    override fun onClick(widget: View) {
        onOpenTask(taskId)
    }

    override fun updateDrawState(ds: TextPaint) {
        ds.color = textColor
        ds.bgColor = backgroundColor
        ds.isFakeBoldText = true
        ds.isUnderlineText = false
    }
}

/** Horizontal padding as a fraction of text size; matches desktop coarse `.badge` `0.45em`. */
internal const val CITATION_BADGE_PAD_EM = 0.45f
internal const val CITATION_BADGE_MIN_WIDTH_EM = 1.5f
internal const val CITATION_BADGE_GAP_EM = 0.28f
internal const val CITATION_BADGE_RADIUS_EM = 0.25f
internal const val CITATION_BADGE_FONT_SCALE = 0.86f

internal fun citationBadgeChipWidth(textWidth: Float, textSize: Float): Float {
    val padX = textSize * CITATION_BADGE_PAD_EM
    return max(textSize * CITATION_BADGE_MIN_WIDTH_EM, textWidth + padX * 2f)
}

private class CitationBadgeClickSpan(
    private val number: Int,
    private val onOpenCitation: (Int) -> Unit,
) : ClickableSpan() {
    override fun onClick(widget: View) {
        onOpenCitation(number)
    }

    override fun updateDrawState(ds: TextPaint) {
        ds.isUnderlineText = false
        ds.bgColor = android.graphics.Color.TRANSPARENT
    }
}

private class CitationBadgeReplacementSpan(
    number: Int,
    private val textColor: Int,
    private val backgroundColor: Int,
) : ReplacementSpan() {
    private val label = number.toString()

    override fun getSize(
        paint: Paint,
        text: CharSequence?,
        start: Int,
        end: Int,
        fm: Paint.FontMetricsInt?,
    ): Int {
        val sized = Paint(paint).apply { textSize = paint.textSize * CITATION_BADGE_FONT_SCALE }
        if (fm != null) {
            val metrics = sized.fontMetricsInt
            fm.ascent = metrics.ascent
            fm.descent = metrics.descent
            fm.top = metrics.top
            fm.bottom = metrics.bottom
        }
        val chip = citationBadgeChipWidth(sized.measureText(label), sized.textSize)
        val gap = sized.textSize * CITATION_BADGE_GAP_EM
        return (chip + gap).toInt().coerceAtLeast(1)
    }

    override fun draw(
        canvas: Canvas,
        text: CharSequence?,
        start: Int,
        end: Int,
        x: Float,
        top: Int,
        y: Int,
        bottom: Int,
        paint: Paint,
    ) {
        val sized = Paint(paint).apply {
            textSize = paint.textSize * CITATION_BADGE_FONT_SCALE
            isFakeBoldText = false
        }
        val chip = citationBadgeChipWidth(sized.measureText(label), sized.textSize)
        val metrics = sized.fontMetrics
        val rect = RectF(x, y + metrics.ascent, x + chip, y + metrics.descent)
        val radius = sized.textSize * CITATION_BADGE_RADIUS_EM
        sized.color = backgroundColor
        sized.style = Paint.Style.FILL
        canvas.drawRoundRect(rect, radius, radius, sized)
        sized.color = textColor
        sized.textAlign = Paint.Align.CENTER
        canvas.drawText(label, x + chip / 2f, y.toFloat(), sized)
    }
}

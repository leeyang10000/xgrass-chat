package com.xgrass.chat.ui.components

import android.text.TextPaint
import android.text.style.ClickableSpan
import android.view.View
import com.xgrass.chat.domain.TASK_MENTION_HREF_PREFIX
import io.noties.markwon.AbstractMarkwonPlugin
import io.noties.markwon.LinkResolverDef
import io.noties.markwon.MarkwonConfiguration
import io.noties.markwon.MarkwonSpansFactory
import io.noties.markwon.core.CoreProps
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
                cite != null -> CitationBadgeSpan(cite, citationTextColor, citationBackgroundColor, onOpenCitation)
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

private class CitationBadgeSpan(
    private val number: Int,
    private val textColor: Int,
    private val backgroundColor: Int,
    private val onOpenCitation: (Int) -> Unit,
) : ClickableSpan() {
    override fun onClick(widget: View) {
        onOpenCitation(number)
    }

    override fun updateDrawState(ds: TextPaint) {
        ds.color = textColor
        ds.bgColor = backgroundColor
        ds.isFakeBoldText = false
        ds.isUnderlineText = false
        if (ds.textSize > 0f) ds.textSize *= 0.86f
    }
}

package com.xgrass.chat.ui.components

import android.content.Context
import android.graphics.Typeface
import android.os.Build
import android.text.TextPaint
import android.text.method.LinkMovementMethod
import android.text.style.MetricAffectingSpan
import android.util.TypedValue
import android.view.ViewTreeObserver
import android.widget.TextView
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.material.icons.outlined.CheckBox
import androidx.compose.material.icons.outlined.CheckBoxOutlineBlank
import androidx.compose.material.icons.outlined.RadioButtonChecked
import androidx.compose.material.icons.outlined.Map
import androidx.compose.material.icons.outlined.PanTool
import androidx.compose.material.icons.outlined.QuestionAnswer
import androidx.compose.material.icons.outlined.Memory
import com.xgrass.chat.domain.PreviewKindClassifier
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.ExpandMore
import androidx.compose.material.icons.outlined.RadioButtonUnchecked
import androidx.compose.material.icons.outlined.Schedule
import androidx.compose.material.icons.outlined.IndeterminateCheckBox
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import com.xgrass.chat.ui.LocalAppLocale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import com.xgrass.chat.XgrassApplication
import com.xgrass.chat.data.ApprovalAsk
import com.xgrass.chat.data.AttachmentRef
import com.xgrass.chat.data.PlanCard
import com.xgrass.chat.data.PlanReviewAsk
import com.xgrass.chat.data.PresentedFile
import com.xgrass.chat.data.QuestionAnswer
import com.xgrass.chat.data.QuestionAsk
import com.xgrass.chat.data.ScheduleRecord
import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.data.TaskReportCard
import com.xgrass.chat.data.TodoItem
import com.xgrass.chat.domain.ToolUi
import com.xgrass.chat.ui.LocalOpenPreview
import com.xgrass.chat.ui.LocalOpenTask
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.XButton
import com.xgrass.chat.ui.XTextField
import com.xgrass.chat.ui.XType
import io.noties.markwon.AbstractMarkwonPlugin
import io.noties.markwon.Markwon
import io.noties.markwon.core.MarkwonTheme
import io.noties.markwon.ext.strikethrough.StrikethroughPlugin
import io.noties.markwon.ext.tables.TablePlugin
import io.noties.markwon.ext.tables.TableTheme
import io.noties.markwon.ext.tasklist.TaskListPlugin
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.conflate

class MarkdownRenderer(
    val markwon: Markwon,
    val plugin: MarkdownPreviewPlugin,
    val styleKey: String,
    val version: androidx.compose.runtime.MutableIntState,
) {
    val renderLock = Any()
}

/** Byte-bounded LRU of immutable Markwon-rendered char sequences shared by chat transcripts. */
internal object MarkdownRenderCache {
    private class Entry(val value: CharSequence, val bytes: Int)
    private val map = object : LinkedHashMap<String, Entry>(64, 0.75f, true) {}
    private var bytes = 0L
    private const val MAX_BYTES = 4L * 1024 * 1024

    @Synchronized
    fun get(key: String): CharSequence? = map[key]?.value

    @Synchronized
    fun put(key: String, value: CharSequence) {
        val estimate = value.length * 2L + 128L
        // Image drawables and action spans bind to one view or renderer, never to the shared cache.
        if (value is android.text.Spanned && value.getSpans(0, value.length, android.text.style.ClickableSpan::class.java).isNotEmpty()) return
        bytes -= map.put(key, Entry(value, estimate.toInt()))?.bytes ?: 0
        bytes += estimate
        val iterator = map.entries.iterator()
        while (bytes > MAX_BYTES && iterator.hasNext()) {
            val entry = iterator.next()
            bytes -= entry.value.bytes
            iterator.remove()
        }
    }

    @Synchronized
    fun clear() {
        map.clear()
        bytes = 0
    }
}

@Composable
internal fun rememberMarkwon(): MarkdownRenderer {
    val context = LocalContext.current
    val colors = LocalXColors.current
    val container = remember {
        (context.applicationContext as? XgrassApplication)?.container
    }
    val nodeManager = container?.nodeManager
    val fallbackCollapsed = remember { MutableStateFlow(true) }
    val collapsedFlow = container?.settingsRepository?.codeBlockCollapsed ?: fallbackCollapsed
    val defaultCollapsed by collapsedFlow.collectAsState()
    val openPreview = LocalOpenPreview.current
    val openTask = LocalOpenTask.current
    val openCitation = LocalOpenCitation.current
    val openTaskRef = remember { java.util.concurrent.atomic.AtomicReference(openTask) }
    openTaskRef.set(openTask)
    val openCitationRef = remember { java.util.concurrent.atomic.AtomicReference(openCitation) }
    openCitationRef.set(openCitation)
    val expansionState = remember(defaultCollapsed) { MarkdownPreviewState(defaultCollapsed) }
    val version = remember(expansionState) { androidx.compose.runtime.mutableIntStateOf(0) }
    val styleKey = listOf(
        colors.dark, colors.blue, colors.blueSoft, colors.text, colors.secondary, colors.surface,
        colors.codeBg, colors.border, colors.borderStrong,
        colors.tertiary, colors.surfaceStrong, colors.bgSoft, defaultCollapsed,
    ).joinToString("|")
    return remember(
        nodeManager, openPreview, defaultCollapsed, context, expansionState,
        colors.dark, colors.blue, colors.blueSoft, colors.text, colors.secondary, colors.surface,
        colors.codeBg, colors.border, colors.borderStrong,
        colors.tertiary, colors.surfaceStrong, colors.bgSoft,
    ) {
        val builder = Markwon.builder(context)
            .usePlugin(StrikethroughPlugin.create())
            .usePlugin(
                TablePlugin.create(
                    TableTheme.buildWithDefaults(context)
                        .tableCellPadding((8f * context.resources.displayMetrics.density + 0.5f).toInt())
                        .tableBorderColor(colors.borderStrong.toArgb())
                        .tableBorderWidth(1)
                        .tableOddRowBackgroundColor(Color.Transparent.toArgb())
                        .tableEvenRowBackgroundColor(Color.Transparent.toArgb())
                        .tableHeaderRowBackgroundColor(colors.bgSoft.toArgb())
                        .build(),
                ),
            )
            .usePlugin(TaskListPlugin.create(context))
            .usePlugin(object : AbstractMarkwonPlugin() {
                override fun configureTheme(builder: MarkwonTheme.Builder) {
                    val density = context.resources.displayMetrics.density
                    builder
                        .linkColor(colors.blue.toArgb())
                        .isLinkUnderlined(false)
                        .codeTextColor(colors.text.toArgb())
                        .codeBackgroundColor(colors.codeBg.toArgb())
                        .codeBlockTextColor(colors.text.toArgb())
                        .codeBlockBackgroundColor(colors.codeBg.toArgb())
                        .blockQuoteColor(colors.borderStrong.toArgb())
                        .thematicBreakColor(colors.border.toArgb())
                        .listItemColor(colors.tertiary.toArgb())
                        .blockMargin((6f * density + 0.5f).toInt())
                        .headingBreakHeight((4f * density + 0.5f).toInt())
                        .headingTextSizeMultipliers(floatArrayOf(1.125f, 1.075f, 1.04f, 1f, 1f, 1f))
                }

                override fun configureSpansFactory(builder: io.noties.markwon.MarkwonSpansFactory.Builder) {
                    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.P) return
                    val strong = Typeface.create(Typeface.DEFAULT, 600, false)
                    builder.setFactory(org.commonmark.node.StrongEmphasis::class.java) { _, _ ->
                        object : MetricAffectingSpan() {
                            override fun updateDrawState(tp: TextPaint) { tp.typeface = strong }
                            override fun updateMeasureState(textPaint: TextPaint) { textPaint.typeface = strong }
                        }
                    }
                }
            })
        if (nodeManager != null) {
            for (plugin in MarkdownImages.plugins(nodeManager)) {
                builder.usePlugin(plugin)
            }
        }
        val previewPlugin = MarkdownPreviewPlugin(
            onOpenPreview = openPreview,
            defaultCollapsed = defaultCollapsed,
            actionColor = colors.blue.toArgb(),
            mutedColor = colors.tertiary.toArgb(),
            codeBackground = colors.codeBg.toArgb(),
            borderColor = colors.border.toArgb(),
            blockRadiusPx = 14f * context.resources.displayMetrics.density,
            state = expansionState,
        )
        previewPlugin.onStateChanged = { version.intValue += 1 }
        builder.usePlugin(previewPlugin)
        builder.usePlugin(
            MarkdownTaskMentionPlugin(
                textColor = colors.blue.toArgb(),
                backgroundColor = colors.blueSoft.toArgb(),
                onOpenTask = { id -> openTaskRef.get().invoke(id) },
                citationTextColor = colors.secondary.toArgb(),
                citationBackgroundColor = lerp(colors.surface, colors.text, 0.16f).toArgb(),
                onOpenCitation = { number -> openCitationRef.get()?.invoke(number) },
            ),
        )
        MarkdownRenderer(builder.build(), previewPlugin, styleKey, version)
    }
}

internal fun markdownParseDelayMs(hasRendered: Boolean): Long = if (hasRendered) 8L else 0L

@Composable
fun MarkdownText(
    text: String,
    modifier: Modifier = Modifier,
    selectable: Boolean = true,
    renderer: MarkdownRenderer? = null,
    compact: Boolean = false,
) {
    val activeRenderer = renderer ?: rememberMarkwon()
    val colors = LocalXColors.current
    val textColor = if (compact) colors.secondary else colors.text
    val spSize = (if (compact) 13f else UiMetrics.chatTextSize) * chatFontScale()
    val lineRatio = if (compact) 1.4f else UiMetrics.chatLineRatio
    val version = activeRenderer.version.intValue
    val registry = LocalMessageTextRegistry.current
    val nativeSelectable = selectable && registry == null
    val reportId = remember { Any() }
    var tvRef by remember { mutableStateOf<TextView?>(null) }
    val initialKey = "${activeRenderer.styleKey}|$spSize|$selectable|$version|$text"
    var rendered by remember(activeRenderer) { mutableStateOf<CharSequence?>(MarkdownRenderCache.get(initialKey)) }
    var hasRendered by remember(activeRenderer) { mutableStateOf(rendered != null) }
    val textState = androidx.compose.runtime.rememberUpdatedState(text)
    val versionState = androidx.compose.runtime.rememberUpdatedState(version)
    LaunchedEffect(activeRenderer, spSize, selectable) {
        snapshotFlow { textState.value to versionState.value }
            .conflate()
            .collectLatest { (currentText, currentVersion) ->
                val key = "${activeRenderer.styleKey}|$spSize|$selectable|$currentVersion|$currentText"
                val cached = MarkdownRenderCache.get(key)
                if (cached != null) {
                    rendered = cached
                    hasRendered = true
                    return@collectLatest
                }
                // Debounce streaming deltas; a static first render skips the extra delay.
                val waitMs = markdownParseDelayMs(hasRendered)
                if (waitMs > 0L) {
                    delay(waitMs)
                    val afterWait = MarkdownRenderCache.get(key)
                    if (afterWait != null) {
                        rendered = afterWait
                        hasRendered = true
                        return@collectLatest
                    }
                }
                val prepared = withContext(Dispatchers.Default) {
                    synchronized(activeRenderer.renderLock) { activeRenderer.markwon.toMarkdown(currentText) }
                }
                MarkdownRenderCache.put(key, prepared)
                rendered = prepared
                hasRendered = true
            }
    }
    val content: @Composable () -> Unit = {
        AndroidView(
            modifier = modifier.fillMaxWidth(),
            factory = { ctx ->
                TextView(ctx).apply {
                    setTextIsSelectable(nativeSelectable)
                    movementMethod = LinkMovementMethod.getInstance()
                    includeFontPadding = false
                    typeface = Typeface.DEFAULT
                    letterSpacing = 0f
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                        isFallbackLineSpacing = false
                    }
                }
            },
            update = { tv ->
                tvRef = tv
                if (tv.isTextSelectable != nativeSelectable) tv.setTextIsSelectable(nativeSelectable)
                val colorArgb = textColor.toArgb()
                if (tv.currentTextColor != colorArgb) tv.setTextColor(colorArgb)
                val linkArgb = colors.blue.toArgb()
                if (tv.linkTextColors.defaultColor != linkArgb) tv.setLinkTextColor(linkArgb)
                val textSizePx = TypedValue.applyDimension(
                    TypedValue.COMPLEX_UNIT_SP, spSize, tv.resources.displayMetrics,
                )
                if (kotlin.math.abs(tv.paint.textSize - textSizePx) > 0.01f) {
                    tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, spSize)
                }
                applyLineHeight(tv, lineRatio)
                val value = rendered
                if (tv.tag !== value) {
                    tv.tag = value
                    if (value is android.text.Spanned) {
                        activeRenderer.markwon.setParsedMarkdown(tv, value)
                    } else {
                        tv.text = value
                    }
                }
                if (registry != null) {
                    tv.post {
                        val (plain, glyphs) = tv.messageGlyphsInWindow()
                        if (plain.isNotEmpty()) registry.report(reportId, plain, glyphs)
                    }
                }
            },
        )
    }
    DisposableEffect(registry, reportId, tvRef, rendered) {
        val view = tvRef
        if (registry == null || view == null) {
            onDispose { registry?.remove(reportId) }
        } else {
            val listener = ViewTreeObserver.OnGlobalLayoutListener {
                val (plain, glyphs) = view.messageGlyphsInWindow()
                if (plain.isNotEmpty()) registry.report(reportId, plain, glyphs)
            }
            view.viewTreeObserver.addOnGlobalLayoutListener(listener)
            view.post { listener.onGlobalLayout() }
            onDispose {
                if (view.viewTreeObserver.isAlive) {
                    view.viewTreeObserver.removeOnGlobalLayoutListener(listener)
                }
                registry.remove(reportId)
            }
        }
    }
    if (nativeSelectable) SelectionContainer { content() } else content()
}

/** Set line height from measured font metrics, not Flutter's raw multiplier. */
internal fun applyLineHeight(tv: TextView, ratio: Float) {
    val paint = tv.paint
    val desired = paint.textSize * ratio
    val extra = (desired - paint.fontSpacing).coerceAtLeast(0f)
    if (kotlin.math.abs(tv.lineSpacingExtra - extra) > 0.01f || tv.lineSpacingMultiplier != 1f) {
        tv.setLineSpacing(extra, 1f)
    }
}

@Composable
fun MonospaceText(
    text: String,
    modifier: Modifier = Modifier,
    maxLines: Int = Int.MAX_VALUE,
    maxHeight: Dp? = null,
    selectable: Boolean = true,
) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(UiRadius.md)
    val body: @Composable () -> Unit = {
        Column(
            modifier
                .fillMaxWidth()
                .then(if (maxHeight != null) Modifier.heightIn(max = maxHeight) else Modifier)
                .background(c.codeBg, shape)
                .border(UiRadius.hairline, c.border, shape)
                .verticalScroll(rememberScrollState())
                .horizontalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 12.dp),
        ) {
            Text(
                text,
                style = XType.base(13f, 1.55f).copy(
                    fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace,
                    fontFeatureSettings = "calt 0, liga 0",
                    color = c.text,
                ),
                maxLines = maxLines,
                overflow = TextOverflow.Ellipsis,
                softWrap = maxLines == Int.MAX_VALUE,
            )
        }
    }
    if (selectable) SelectionContainer { body() } else body()
}

fun showAppToast(context: Context, message: String) {
    if (message.isBlank()) return
    Toast.makeText(context, message, Toast.LENGTH_SHORT).show()
}

@Composable
fun ErrorBanner(message: String?, modifier: Modifier = Modifier) {
    if (message.isNullOrBlank()) return
    XNoticeBanner(message, modifier, NoticeTone.Danger)
}

@Composable
fun NoticeBanner(message: String?, modifier: Modifier = Modifier) {
    if (message.isNullOrBlank()) return
    XNoticeBanner(message, modifier, NoticeTone.Info)
}

fun toolDisplayName(name: String): String = when (name) {
    "read", "read_file" -> "读取"
    "write", "write_file" -> "写入"
    "edit", "edit_file", "apply_patch", "patch" -> "编辑"
    "bash", "shell", "exec", "run_command", "terminal" -> "命令"
    "todo_write", "todo" -> "清单"
    "present", "present_file" -> "文件"
    "web_search", "web_fetch" -> "搜索"
    "dispatch_task", "send_subagent", "subagent" -> "任务"
    "ask_user_question" -> "提问"
    "exit_plan_mode" -> "计划"
    "read_image" -> "图片"
    "job" -> "任务"
    else -> name.ifEmpty { "工具" }
}

fun toolSubtitle(tool: ToolUi): String {
    val args = tool.args
    val candidate = listOf("path", "file_path", "command", "cmd", "pattern", "query", "url", "name", "title")
        .firstNotNullOfOrNull { key -> args.get(key)?.takeIf { it.isJsonPrimitive }?.asString?.takeIf { it.isNotBlank() } }
    if (!candidate.isNullOrBlank()) return candidate.lineSequence().first().take(120)
    if (tool.title != null) return tool.title
    val first = tool.content.lineSequence().firstOrNull()?.trim().orEmpty()
    return first.take(100)
}

fun taskStatusLabel(status: String): String = when (status) {
    "draft" -> "未开始"
    "pending" -> "等待中"
    "running", "working" -> "运行中"
    "waiting_user" -> "等待用户"
    "retrying" -> "重试中"
    "completed" -> "已完成"
    "failed" -> "失败"
    "interrupted" -> "已中断"
    "sleeping" -> "休眠"
    "deleted" -> "已删除"
    else -> status.ifEmpty { "未知" }
}

@Composable
internal fun localizedTaskStatus(status: String): String {
    if (LocalAppLocale.current != "en") return taskStatusLabel(status)
    return when (status) {
        "draft" -> "Not started"
        "pending" -> "Pending"
        "running", "working" -> "Running"
        "waiting_user" -> "Waiting"
        "retrying" -> "Retrying"
        "completed" -> "Completed"
        "failed" -> "Failed"
        "interrupted" -> "Interrupted"
        "sleeping" -> "Sleeping"
        "deleted" -> "Deleted"
        else -> status.ifBlank { "Unknown" }
    }
}

@Composable
fun ToolRow(tool: ToolUi) {
    Column(Modifier.fillMaxWidth()) { ProcessToolRow(tool) }
}

@Composable
fun TodoChecklist(todos: List<TodoItem>, modifier: Modifier = Modifier) {
    val c = LocalXColors.current
    Column(modifier.fillMaxWidth()) {
        for (item in todos) {
            val done = item.status == "completed"
            val active = item.status == "in_progress"
            val cancelled = item.status == "cancelled"
            val unknown = !done && !active && !cancelled && item.status != "pending"
            Row(
                Modifier.fillMaxWidth().padding(vertical = 3.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                val en = LocalAppLocale.current == "en"
                val icon = when {
                    done -> Icons.Outlined.CheckBox
                    active -> Icons.Outlined.IndeterminateCheckBox
                    cancelled -> Icons.Outlined.Close
                    else -> Icons.Outlined.CheckBoxOutlineBlank
                }
                val label = when {
                    done -> if (en) "Completed" else "已完成"
                    active -> if (en) "In progress" else "进行中"
                    cancelled -> if (en) "Cancelled" else "已取消"
                    unknown -> if (en) "Unknown status" else "未知状态"
                    else -> if (en) "Pending" else "待处理"
                }
                Icon(icon, label, tint = when { done -> c.green; unknown -> c.amber; else -> c.tertiary },
                    modifier = Modifier.align(Alignment.Top).padding(top = 2.dp).size(14.dp))
                Spacer(Modifier.width(5.dp))
                Text(
                    item.content,
                    color = if (done || cancelled) c.tertiary else c.text,
                    style = XType.caption(chatFontScale()),
                    textDecoration = if (cancelled) TextDecoration.LineThrough else null,
                )
            }
        }
    }
}

@Composable
fun ReminderCard(
    schedule: ScheduleRecord,
    occurrenceAt: Long?,
    prompt: String,
    onClick: (() -> Unit)? = null,
    modifier: Modifier = Modifier,
    chatStyle: Boolean = false,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val time = remember(occurrenceAt) {
        occurrenceAt?.let {
            java.text.SimpleDateFormat("HH:mm", java.util.Locale.getDefault()).format(java.util.Date(it))
        } ?: ""
    }
    if (!chatStyle) {
        Column(
            modifier
                .fillMaxWidth()
                .background(c.surface, RoundedCornerShape(UiRadius.md))
                .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
                .then(if (onClick != null) Modifier.clickable { onClick() } else Modifier)
                .padding(14.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(
                    Modifier
                        .background(c.amber.copy(alpha = 0.12f), RoundedCornerShape(UiRadius.xs))
                        .padding(horizontal = 6.dp, vertical = 2.dp),
                ) {
                    Text("提醒 · 已触发", color = c.amber, style = XType.micro(), fontWeight = FontWeight.Medium)
                }
                Spacer(Modifier.weight(1f))
                if (time.isNotEmpty()) Text(time, color = c.tertiary, style = XType.micro())
            }
            Spacer(Modifier.height(6.dp))
            Text(schedule.title.ifEmpty { "自动提醒" }, style = XType.title16(), color = c.text)
            val detail = listOf(schedule.frequency, schedule.timeZone).filter { it.isNotBlank() }.joinToString(" · ")
            if (detail.isNotBlank()) {
                Spacer(Modifier.height(2.dp))
                Text(detail, color = c.tertiary, style = XType.caption())
            }
            if (prompt.isNotBlank()) {
                Spacer(Modifier.height(6.dp))
                Text(prompt, color = c.text, style = XType.body(), maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
        }
        return
    }
    var expanded by rememberSaveable(schedule.id) { mutableStateOf(false) }
    val shape = RoundedCornerShape(16.dp)
    val scale = chatFontScale()
    val canExpand = schedule.nextAt != null || schedule.rrule.isNotBlank() || schedule.timeZone.isNotBlank()
    Column(modifier.fillMaxWidth().clip(shape).background(c.surface).border(UiRadius.hairline, c.border, shape)) {
        Row(
            Modifier.fillMaxWidth().then(if (onClick != null || canExpand) Modifier.clickable(role = Role.Button) {
                if (onClick != null) onClick() else expanded = !expanded
            } else Modifier).padding(14.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Icon(Icons.Outlined.Schedule, null, tint = c.amber, modifier = Modifier.size(18.dp))
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Text(schedule.title.ifEmpty { if (en) "Reminder" else "自动提醒" }, style = XType.title14(scale), color = c.text)
                if (prompt.isNotBlank()) Text(prompt, style = XType.base(13f * scale, 1.4f), color = c.secondary)
                val detail = occurrenceAt?.let(::formatScheduleTime) ?: schedule.frequency
                if (detail.isNotBlank()) Text(detail, color = c.tertiary, style = XType.micro(scale))
            }
            if (canExpand && onClick == null) {
                Icon(Icons.Outlined.ExpandMore, null, tint = c.tertiary, modifier = Modifier.size(18.dp).rotate(if (expanded) 180f else 0f))
            }
        }
        if (expanded && onClick == null) {
            Box(Modifier.fillMaxWidth().height(UiRadius.hairline).background(c.border))
            Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp)) {
                schedule.nextAt?.let { ReminderDetailRow(if (en) "Next" else "下次", formatScheduleTime(it)) }
                if (schedule.rrule.isNotBlank()) ReminderDetailRow(if (en) "Rule" else "规则", schedule.rrule)
                if (schedule.timeZone.isNotBlank()) ReminderDetailRow(if (en) "Time zone" else "时区", schedule.timeZone)
            }
        }
    }
}

@Composable
private fun ReminderDetailRow(label: String, value: String) {
    val c = LocalXColors.current
    Row(Modifier.fillMaxWidth().padding(vertical = 2.dp)) {
        Text(label, color = c.tertiary, style = XType.caption(), modifier = Modifier.width(64.dp))
        Text(value, color = c.text, style = XType.body(), modifier = Modifier.weight(1f))
    }
}

private fun formatScheduleTime(at: Long): String =
    java.text.DateFormat.getDateTimeInstance(
        java.text.DateFormat.MEDIUM,
        java.text.DateFormat.SHORT,
        java.util.Locale.getDefault(),
    ).format(java.util.Date(at))

@Composable
private fun CardOpenPill(label: String, onClick: () -> Unit) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(UiRadius.pill)
    Box(
        Modifier
            .heightIn(min = 27.dp)
            .clip(shape)
            .border(UiRadius.hairline, c.borderStrong, shape)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 11.dp, vertical = 4.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, color = c.secondary, style = XType.base(11.5f * chatFontScale(), 1.35f, FontWeight.Medium), maxLines = 1)
    }
}

@Composable
private fun ChatFileCardRow(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    iconTint: Color,
    iconBackground: Color,
    title: String,
    meta: String,
    actionLabel: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    action: (@Composable () -> Unit)? = null,
) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(UiRadius.md)
    Row(
        modifier
            .fillMaxWidth()
            .heightIn(min = 60.dp)
            .background(c.surface, shape)
            .border(UiRadius.hairline, c.border, shape)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier
                .size(40.dp)
                .background(iconBackground, RoundedCornerShape(UiRadius.sm))
                .border(UiRadius.hairline, iconTint.copy(alpha = 0.16f), RoundedCornerShape(UiRadius.sm)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(icon, contentDescription = null, tint = iconTint, modifier = Modifier.size(20.dp))
        }
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f)) {
            Text(
                title,
                color = c.text,
                style = XType.base(13.5f * chatFontScale(), 1.35f, FontWeight.Medium),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Spacer(Modifier.height(2.dp))
            Text(
                meta,
                color = c.tertiary,
                style = XType.base(11.5f * chatFontScale(), 1.35f),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Spacer(Modifier.width(8.dp))
        if (action != null) action() else {
            val cLocal = LocalXColors.current
            Box(
                Modifier
                    .heightIn(min = 27.dp)
                    .clip(RoundedCornerShape(UiRadius.pill))
                    .border(UiRadius.hairline, cLocal.borderStrong, RoundedCornerShape(UiRadius.pill))
                    .padding(horizontal = 11.dp, vertical = 4.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(actionLabel, color = cLocal.secondary, style = XType.base(11.5f * chatFontScale(), 1.35f, FontWeight.Medium), maxLines = 1)
            }
        }
    }
}

@Composable
fun AttachmentChip(attachment: AttachmentRef, onClick: () -> Unit) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val scale = chatFontScale()
    val shape = RoundedCornerShape(UiRadius.md)
    val name = attachment.name.ifBlank { attachment.path.substringAfterLast('/').substringAfterLast('\\') }
        .ifBlank { if (en) "Attachment" else "附件" }
    val type = PreviewKindClassifier.extensionOf(name).uppercase().ifBlank { if (en) "File" else "文件" }
    Row(
        Modifier.widthIn(min = 120.dp, max = 240.dp).heightIn(min = 48.dp).clip(shape).background(c.surface)
            .border(UiRadius.hairline, c.border, shape)
            .clickable(enabled = attachment.path.isNotBlank(), role = Role.Button, onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(Icons.Outlined.Description, null, tint = c.text, modifier = Modifier.size(16.dp))
        Column {
            Text(name, style = XType.base(13f * scale, 1.35f, FontWeight.Medium), color = c.text,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(listOfNotNull(type, attachment.size?.let(::formatSize)).joinToString(" · "), color = c.tertiary, style = XType.micro(scale))
        }
    }
}

fun formatSize(bytes: Long): String = when {
    bytes >= 1024 * 1024 -> "%.1f MB".format(bytes / 1024.0 / 1024.0)
    bytes >= 1024 -> "%.1f KB".format(bytes / 1024.0)
    else -> "$bytes B"
}

@Composable
fun TaskCardView(card: TaskCard, onClick: (Int) -> Unit) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val status = card.status
    val tint = when (status) {
        "failed", "interrupted" -> c.red
        "completed" -> c.green
        "draft" -> c.secondary
        else -> c.blue
    }
    val bg = when (status) {
        "failed", "interrupted" -> c.red.copy(alpha = if (c.dark) 0.16f else 0.10f)
        "completed" -> c.green.copy(alpha = if (c.dark) 0.16f else 0.10f)
        "draft" -> c.bubble
        else -> c.blueSoft
    }
    val label = card.title.ifBlank { card.task }
    val title = if (label.isNotBlank()) "#${card.taskId} $label" else "#${card.taskId}"
    val meta = listOf(
        card.subAgentName.ifBlank { if (en) "Sub-agent" else "子智能体" },
        localizedTaskStatus(status),
    ).filter { it.isNotBlank() }.joinToString(" · ")
    ChatFileCardRow(
        icon = Icons.Outlined.Memory,
        iconTint = tint,
        iconBackground = bg,
        title = title,
        meta = meta,
        actionLabel = if (en) "Open" else "打开",
        onClick = { onClick(card.taskId) },
    )
}
@Composable
fun TaskListPanelView(
    tasks: List<TaskCard>,
    expanded: Boolean,
    onToggle: () -> Unit,
    onOpenTask: (Int) -> Unit,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val runningCount = tasks.count { it.status == "running" || it.status == "pending" || it.status == "waiting_user" }
    Column(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 4.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Column(
            Modifier
                .widthIn(max = UiMetrics.composerMaxWidth.dp)
                .fillMaxWidth()
                .background(c.surface, RoundedCornerShape(UiRadius.md))
                .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md)),
        ) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .clickable { onToggle() }
                    .padding(horizontal = 14.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(if (en) "Tasks" else "任务列表", style = XType.base(14f * chatFontScale(), 1.45f, FontWeight.Medium), color = c.text, modifier = Modifier.weight(1f))
                Text(if (en) "$runningCount running" else "$runningCount 个运行中", color = c.tertiary, style = XType.caption(chatFontScale()))
                Spacer(Modifier.width(6.dp))
                Icon(
                    Icons.Outlined.ExpandMore,
                    contentDescription = null,
                    tint = c.tertiary,
                    modifier = Modifier.size(18.dp).rotate(if (expanded) 180f else 0f),
                )
            }
            if (expanded) {
                XCardRowDivider(insetStart = 14.dp)
                for (task in tasks) {
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .heightIn(min = 52.dp)
                            .clickable { onOpenTask(task.taskId) }
                            .padding(horizontal = 14.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        StatusDot(
                            when (task.status) {
                                "waiting_user" -> StatusTone.Warn
                                "draft" -> StatusTone.Idle
                                else -> StatusTone.Progress
                            },
                            size = 7,
                        )
                        Spacer(Modifier.width(10.dp))
                        Column(Modifier.weight(1f)) {
                            Text(
                                "#${task.taskId} ${task.title.ifBlank { task.task }}",
                                style = XType.base(14f, 1.45f),
                                color = c.text,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Text(
                                listOf(localizedTaskStatus(task.status), task.subAgentName).filter { it.isNotBlank() }.joinToString(" · "),
                                color = c.tertiary,
                                style = XType.micro(),
                            )
                        }
                        Icon(Icons.Outlined.ChevronRight, contentDescription = null, tint = c.tertiary, modifier = Modifier.size(18.dp))
                    }
                }
            }
        }
    }
}

@Composable
fun TaskStatusPill(status: String) {
    val c = LocalXColors.current
    val color = when (status) {
        "running" -> c.blue
        "completed" -> c.green
        "waiting_user" -> c.amber
        "failed", "interrupted" -> c.red
        else -> c.secondary
    }
    val bg = when (status) {
        "running" -> c.blueSoft
        "completed" -> c.green.copy(alpha = if (c.dark) 0.18f else 0.13f)
        "waiting_user" -> c.amber.copy(alpha = if (c.dark) 0.18f else 0.14f)
        "failed", "interrupted" -> c.red.copy(alpha = if (c.dark) 0.18f else 0.12f)
        else -> c.bubble
    }
    XStatusTag(localizedTaskStatus(status), color, bg)
}

@Composable
fun TaskReportCardView(report: TaskReportCard, onClick: (Int) -> Unit) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val shape = RoundedCornerShape(UiRadius.md)
    val status = report.status
    val tint = when (status) {
        "failed", "interrupted" -> c.red
        "completed" -> c.green
        "draft" -> c.secondary
        else -> c.blue
    }
    val bg = when (status) {
        "failed", "interrupted" -> c.red.copy(alpha = if (c.dark) 0.16f else 0.10f)
        "completed" -> c.green.copy(alpha = if (c.dark) 0.16f else 0.10f)
        "draft" -> c.bubble
        else -> c.blueSoft
    }
    val label = report.shortTitle?.trim().orEmpty().ifBlank { report.task }
    val title = if (label.isNotBlank()) "#${report.taskId} $label" else "#${report.taskId}"
    Column(
        Modifier
            .fillMaxWidth()
            .background(c.surface, shape)
            .border(UiRadius.hairline, c.border, shape),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .clickable(role = Role.Button) { onClick(report.taskId) }
                .padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                Modifier
                    .size(40.dp)
                    .background(bg, RoundedCornerShape(UiRadius.sm))
                    .border(UiRadius.hairline, tint.copy(alpha = 0.16f), RoundedCornerShape(UiRadius.sm)),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Outlined.Memory, contentDescription = null, tint = tint, modifier = Modifier.size(20.dp))
            }
            Spacer(Modifier.width(10.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    title,
                    color = c.text,
                    style = XType.base(13.5f * chatFontScale(), 1.35f, FontWeight.Medium),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Spacer(Modifier.height(2.dp))
                Text(
                    listOf(
                        report.subAgentName.ifBlank { if (en) "Sub-agent" else "子智能体" },
                        localizedTaskStatus(status),
                    ).filter { it.isNotBlank() }.joinToString(" · "),
                    color = if (status == "failed") c.red else c.tertiary,
                    style = XType.base(11.5f * chatFontScale(), 1.35f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Spacer(Modifier.width(8.dp))
            CardOpenPill(label = if (en) "Open" else "打开", onClick = { onClick(report.taskId) })
        }
    }
}
@Composable
fun PlanCardView(card: PlanCard, onOpen: (PlanCard) -> Unit) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    ChatFileCardRow(
        icon = Icons.Outlined.Description,
        iconTint = c.blue,
        iconBackground = c.blueSoft,
        title = card.title.ifEmpty { if (en) "Plan" else "计划" },
        meta = if (en) "Plan · Markdown" else "计划 · Markdown",
        actionLabel = if (en) "Open" else "打开",
        onClick = { onOpen(card) },
    )
}
@Composable
private fun presentedMeta(description: String?): String {
    val trimmed = description?.trim().orEmpty()
    if (trimmed.isNotEmpty()) return trimmed
    return if (LocalAppLocale.current == "en") "File" else "文件"
}

@Composable
fun PresentedFiles(
    list: List<PresentedFile>,
    chatStyle: Boolean = false,
    onOpen: (PresentedFile) -> Unit,
) {
    if (list.isEmpty()) return
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    if (!chatStyle) {
        Column(
            Modifier
                .fillMaxWidth()
                .background(c.surface, RoundedCornerShape(UiRadius.md))
                .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.md))
                .padding(horizontal = 6.dp, vertical = 4.dp),
        ) {
            for (file in list.distinctBy { it.path }) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(min = 52.dp)
                        .clickable { onOpen(file) }
                        .padding(horizontal = 8.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(Icons.Outlined.Description, contentDescription = null, tint = c.tertiary, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(10.dp))
                    Column(Modifier.weight(1f)) {
                        Text(
                            file.path.substringAfterLast('/').substringAfterLast('\\'),
                            style = XType.base(14f, 1.45f),
                            color = c.text,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        if (!file.description.isNullOrBlank()) {
                            Text(file.description, color = c.tertiary, style = XType.caption())
                        }
                    }
                    Icon(Icons.Outlined.ChevronRight, contentDescription = null, tint = c.tertiary, modifier = Modifier.size(18.dp))
                }
            }
        }
        return
    }
    val files = list.distinctBy { it.path }
    var expanded by remember { mutableStateOf(false) }
    val collapsible = files.size > 4
    val visible = if (collapsible && !expanded) files.take(4) else files
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (file in visible) {
            val name = file.path.substringAfterLast('/').substringAfterLast('\\').ifBlank { file.path }
            ChatFileCardRow(
                icon = Icons.Outlined.Description,
                iconTint = c.blue,
                iconBackground = c.blueSoft,
                title = name,
                meta = presentedMeta(file.description),
                actionLabel = if (en) "Open" else "打开",
                onClick = { onOpen(file) },
            )
        }
        if (collapsible) {
            Row(
                Modifier
                    .align(Alignment.CenterHorizontally)
                    .heightIn(min = 32.dp)
                    .clickable { expanded = !expanded }
                    .padding(horizontal = 10.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Text(
                    if (expanded) (if (en) "Collapse" else "收起") else (if (en) "All ${files.size} files" else "全部 ${files.size} 个文件"),
                    color = c.tertiary,
                    style = XType.caption(),
                )
                Icon(
                    if (expanded) Icons.Outlined.ExpandMore else Icons.Outlined.ChevronRight,
                    contentDescription = null,
                    tint = c.tertiary,
                    modifier = Modifier.size(14.dp),
                )
            }
        }
    }
}
@Composable
private fun promptModifier(border: Color, height: Dp = 420.dp): Modifier {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(UiRadius.lg)
    return Modifier.fillMaxWidth().padding(bottom = 8.dp).heightIn(max = height)
        .clip(shape).background(c.surface).border(UiRadius.hairline, border, shape)
        .verticalScroll(rememberScrollState()).padding(14.dp)
}

private class PromptSubmission(private val clearError: () -> Unit) {
    var pending by mutableStateOf(false)
        private set

    fun submit(action: () -> Unit) {
        if (pending) return
        clearError()
        pending = true
        action()
    }

    fun failed() { pending = false }
}

@Composable
private fun rememberPromptSubmission(requestId: String): PromptSubmission {
    val controller = (LocalContext.current.applicationContext as? XgrassApplication)?.container?.chatController
    val submission = remember(requestId, controller) { PromptSubmission { controller?.clearSubmitError() } }
    LaunchedEffect(submission) {
        controller?.stateFlow?.collect { if (it.submitError != null) submission.failed() }
    }
    return submission
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ApprovalCardView(
    ask: ApprovalAsk,
    onAnswer: (Boolean, Boolean) -> Unit,
    busy: Boolean,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val scale = chatFontScale()
    val submission = rememberPromptSubmission(ask.requestId)
    val enabled = !busy && !submission.pending
    fun answer(allowed: Boolean, always: Boolean = false) {
        if (!busy) submission.submit { onAnswer(allowed, always) }
    }
    Column(promptModifier(c.amber.copy(alpha = 0.4f)), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Icon(Icons.Outlined.PanTool, null, tint = c.amber, modifier = Modifier.size(18.dp))
            val tool = ask.toolName.ifEmpty { if (en) "Tool" else "工具" }
            Text(if (en) "Awaiting approval · $tool" else "等待审批 · $tool", style = XType.title14(scale), color = c.text)
        }
        if (ask.permissions.isNotBlank()) {
            Text(if (en) "Permissions: ${ask.permissions}" else "权限：${ask.permissions}", style = XType.caption(scale), color = c.secondary)
        }
        if (ask.justification.isNotBlank()) Text(ask.justification, style = XType.base(13f * scale, 1.4f), color = c.text)
        if (!ask.command.isNullOrBlank()) {
            SelectionContainer {
                Text(ask.command, style = XType.mono(12f, scale), color = c.text, modifier = Modifier.fillMaxWidth()
                    .background(c.codeBg, RoundedCornerShape(8.dp)).horizontalScroll(rememberScrollState()).padding(8.dp))
            }
        }
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
            verticalArrangement = Arrangement.spacedBy(8.dp)) {
            XButton(if (en) "Deny" else "拒绝", onClick = { answer(false) }, primary = false, enabled = enabled)
            if (ask.rememberable) {
                XButton(if (en) "Always allow" else "总是允许", onClick = { answer(true, true) }, primary = false, enabled = enabled)
            }
            XButton(if (en) "Allow" else "允许", onClick = { answer(true) }, enabled = enabled)
        }
    }
}

@Composable
fun QuestionCardView(ask: QuestionAsk, onSubmit: (List<QuestionAnswer>) -> Unit, onCancel: () -> Unit, busy: Boolean) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val scale = chatFontScale()
    var selections by remember(ask.requestId) { mutableStateOf(emptyMap<String, Set<String>>()) }
    val submission = rememberPromptSubmission(ask.requestId)
    val enabled = !busy && !submission.pending
    val answers = ask.questions.map { q ->
        QuestionAnswer(q.id, selections[q.id].orEmpty().toList())
    }
    val complete = answers.isNotEmpty() && answers.all { it.selected.isNotEmpty() }
    Column(promptModifier(c.blueBorder, 320.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Icon(Icons.Outlined.QuestionAnswer, null, tint = c.blue, modifier = Modifier.size(18.dp))
            Text(if (en) "Waiting for your answer" else "等待回答", color = c.blue, style = XType.title14(scale))
        }
        for (q in ask.questions) {
            Column(Modifier.fillMaxWidth().padding(horizontal = 10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                if (!q.header.isNullOrBlank()) Text(q.header, color = c.tertiary, style = XType.micro(scale), fontWeight = FontWeight.SemiBold)
                Text(q.question, style = XType.base(13f * scale, 1.4f, FontWeight.Medium), color = c.text)
                val selected = selections[q.id].orEmpty()
                for (opt in q.options) {
                    val checked = opt.label in selected
                    val shape = RoundedCornerShape(UiRadius.sm)
                    val toggle: () -> Unit = {
                        val next = when {
                            !q.multiSelect -> setOf(opt.label)
                            checked -> selected - opt.label
                            else -> selected + opt.label
                        }
                        selections = selections + (q.id to next)
                    }
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(shape).background(if (checked) c.blueSoft else c.bgSoft)
                            .then(if (checked) Modifier.border(UiRadius.hairline, c.blueBorder, shape) else Modifier)
                            .then(if (q.multiSelect) Modifier.toggleable(checked, enabled, Role.Checkbox) { toggle() }
                                else Modifier.selectable(checked, enabled, Role.RadioButton, onClick = toggle))
                            .padding(10.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        val icon = when {
                            q.multiSelect && checked -> Icons.Outlined.CheckBox
                            q.multiSelect -> Icons.Outlined.CheckBoxOutlineBlank
                            checked -> Icons.Outlined.RadioButtonChecked
                            else -> Icons.Outlined.RadioButtonUnchecked
                        }
                        Icon(icon, null, tint = if (checked) c.blue else c.tertiary, modifier = Modifier.size(18.dp))
                        Column {
                            Text(opt.label, style = XType.base(13f * scale, 1.4f), color = c.text)
                            if (!opt.description.isNullOrBlank()) Text(opt.description, color = c.tertiary, style = XType.micro(scale))
                        }
                    }
                }
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            XButton(if (en) "Cancel" else "取消", onClick = {
                if (!busy) submission.submit(onCancel)
            }, primary = false, enabled = enabled)
            XButton(if (en) "Submit" else "提交", onClick = {
                if (!busy && complete) submission.submit { onSubmit(answers) }
            }, enabled = enabled && complete)
        }
    }
}

@Composable
fun PlanReviewCardView(ask: PlanReviewAsk, onAnswer: (Boolean, String?) -> Unit, busy: Boolean) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    var feedback by rememberSaveable(ask.requestId) { mutableStateOf("") }
    val submission = rememberPromptSubmission(ask.requestId)
    val enabled = !busy && !submission.pending
    fun answer(approved: Boolean) {
        if (!busy) submission.submit { onAnswer(approved, feedback.trim().ifEmpty { null }) }
    }
    Column(promptModifier(c.borderStrong), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Icon(Icons.Outlined.Map, null, tint = c.text, modifier = Modifier.size(18.dp))
            val title = ask.title.ifBlank { if (en) "Plan" else "计划" }
            Text(if (en) "Plan review · $title" else "计划审核 · $title", color = c.text,
                style = XType.title14(chatFontScale()), modifier = Modifier.weight(1f))
        }
        Box(Modifier.fillMaxWidth().heightIn(max = 200.dp).clip(RoundedCornerShape(12.dp)).background(c.bgSoft)
            .verticalScroll(rememberScrollState()).padding(10.dp)) {
            ChatMarkdownText(ask.plan, "plan-review-${ask.requestId}")
        }
        XTextField(
            value = feedback,
            onValueChange = { feedback = it },
            placeholder = if (en) "Feedback (optional)" else "反馈（可选）",
            singleLine = false,
            enabled = enabled,
            modifier = Modifier.fillMaxWidth().heightIn(max = 96.dp),
        )
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
            XButton(if (en) "Reject" else "拒绝", onClick = { answer(false) }, primary = false, enabled = enabled)
            XButton(if (en) "Approve" else "批准", onClick = { answer(true) }, enabled = enabled)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun AttachmentWrap(
    namesAndSizes: List<Pair<String, Long?>>,
    onRemove: ((Int) -> Unit)? = null,
    onClick: ((Int) -> Unit)? = null,
) {
    if (namesAndSizes.isEmpty()) return
    val c = LocalXColors.current
    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        namesAndSizes.forEachIndexed { index, (name, size) ->
            Row(
                Modifier
                    .heightIn(min = 48.dp)
                    .background(c.bgSoft, RoundedCornerShape(UiRadius.sm))
                    .border(UiRadius.hairline, c.border, RoundedCornerShape(UiRadius.sm))
                    .clickable(enabled = onClick != null) { onClick?.invoke(index) },
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Row(
                    Modifier
                        .heightIn(min = 48.dp)
                        .padding(start = 10.dp, end = if (onRemove != null) 0.dp else 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        name,
                        style = XType.caption(),
                        color = c.text,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.widthIn(max = 140.dp),
                    )
                    if (size != null) {
                        Spacer(Modifier.width(6.dp))
                        Text(formatSize(size), style = XType.micro(), color = c.tertiary)
                    }
                }
                if (onRemove != null) {
                    XInlineIconButton(
                        icon = Icons.Outlined.Close,
                        contentDescription = "移除附件",
                        onClick = { onRemove(index) },
                        visualSize = 32.dp,
                        iconSize = 16.dp,
                        tint = c.tertiary,
                        touchSize = 48.dp,
                    )
                }
            }
        }
    }
}

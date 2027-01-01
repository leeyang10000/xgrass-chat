package com.xgrass.chat.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.xgrass.chat.data.PreviewSource
import com.xgrass.chat.domain.CitationAnswerScope
import com.xgrass.chat.domain.PreviewKindClassifier
import com.xgrass.chat.domain.projectCitationMarkdown
import com.xgrass.chat.ui.LocalAppLocale
import com.xgrass.chat.ui.LocalOpenPreview
import com.xgrass.chat.ui.LocalOpenTask
import com.xgrass.chat.ui.LocalXColors
import com.xgrass.chat.ui.PreviewRequest
import com.xgrass.chat.ui.UiMetrics
import com.xgrass.chat.ui.UiRadius
import com.xgrass.chat.ui.XColors
import com.xgrass.chat.ui.XType
import kotlinx.coroutines.delay

/** Chat-scoped code-block expansion choices survive scrolling and history prepends. */
class ChatCodeBlockState {
    var defaultCollapsed by mutableStateOf(true)
    private val expandedOverrides = mutableStateMapOf<String, Boolean>()

    fun isExpanded(key: String): Boolean = expandedOverrides[key] ?: !defaultCollapsed

    fun toggleExpanded(key: String) {
        expandedOverrides[key] = !isExpanded(key)
    }
}

val LocalChatCodeBlockState = compositionLocalOf<ChatCodeBlockState?> { null }
val LocalOpenCitation = compositionLocalOf<((Int) -> Unit)?> { null }

internal sealed interface ChatMarkdownSegment {
    data class Prose(val text: String) : ChatMarkdownSegment
    data class Code(val info: String, val code: String, val closed: Boolean) : ChatMarkdownSegment
}

private fun fenceOpen(line: String): Pair<Char, Int>? {
    var i = 0
    while (i < line.length && i < 3 && line[i] == ' ') i += 1
    if (i >= line.length) return null
    val ch = line[i]
    if (ch != '`' && ch != '~') return null
    var run = 0
    while (i + run < line.length && line[i + run] == ch) run += 1
    if (run < 3) return null
    return ch to run
}

/** Split chat markdown into prose and top-level fenced code blocks (unclosed fences stream at the tail). */
internal fun splitChatMarkdown(text: String): List<ChatMarkdownSegment> {
    if (text.isEmpty()) return emptyList()
    val lines = text.lines()
    val result = ArrayList<ChatMarkdownSegment>()
    val prose = StringBuilder()
    fun flushProse() {
        if (prose.isNotEmpty()) {
            result.add(ChatMarkdownSegment.Prose(prose.toString()))
            prose.clear()
        }
    }
    var index = 0
    while (index < lines.size) {
        val line = lines[index]
        val open = fenceOpen(line)
        if (open == null) {
            if (prose.isNotEmpty()) prose.append('\n')
            prose.append(line)
            index += 1
            continue
        }
        flushProse()
        val (marker, runLength) = open
        val info = line.substring(line.indexOf(marker) + runLength).trim()
        index += 1
        val codeLines = ArrayList<String>()
        var closed = false
        while (index < lines.size) {
            val current = lines[index]
            var trim = current.length
            while (trim > 0 && (current[trim - 1] == ' ' || current[trim - 1] == '\t')) trim -= 1
            val body = current.substring(0, trim)
            var lead = 0
            while (lead < body.length && lead < 3 && body[lead] == ' ') lead += 1
            var count = 0
            while (lead + count < body.length && body[lead + count] == marker) count += 1
            if (count >= runLength && body.length == lead + count) {
                closed = true
                index += 1
                break
            }
            codeLines.add(current)
            index += 1
        }
        val code = codeLines.joinToString("\n").let { if (closed) "$it\n" else it }
        result.add(ChatMarkdownSegment.Code(info = info, code = code, closed = closed))
    }
    flushProse()
    return result
}

internal fun isCollapsibleSummary(text: String): Boolean {
    val trimmed = text.trim()
    return trimmed.length > PEEK_CHARS || trimmed.lineSequence().drop(PEEK_LINES).any()
}

internal fun showsCodeFade(code: String): Boolean = code.lineSequence().drop(2).any()

/**
 * Optional [leading] sits on the same row as 展开/折叠 so a worker-summary
 * title is never pushed onto its own line above the toggle.
 */
@Composable
internal fun CollapsibleMarkdownText(
    text: String,
    messageKey: String,
    leading: (@Composable RowScope.() -> Unit)? = null,
    citationScope: CitationAnswerScope? = null,
    onOpenCitation: ((Int) -> Unit)? = null,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val collapsible = remember(text) { isCollapsibleSummary(text) }
    var expanded by rememberSaveable(messageKey) { mutableStateOf(false) }
    val collapsed = collapsible && !expanded
    val peek = with(LocalDensity.current) { XType.chatBody(chatFontScale()).lineHeight.toDp() * PEEK_LINES }
    Column(Modifier.fillMaxWidth()) {
        if (collapsible || leading != null) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 32.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (leading != null) {
                    leading()
                } else {
                    Spacer(Modifier.weight(1f))
                }
                if (collapsible) {
                    CodeToolbarAction(
                        label = if (collapsed) (if (en) "Expand" else "展开") else (if (en) "Collapse" else "折叠"),
                        contentDescription = if (collapsed) (if (en) "Expand summary" else "展开总结") else (if (en) "Collapse summary" else "折叠总结"),
                        onClick = { expanded = !expanded },
                    )
                }
            }
        }
        if (text.isNotBlank()) {
            Box(Modifier.fillMaxWidth().then(if (collapsed) Modifier.heightIn(max = peek).clipToBounds() else Modifier)) {
                ChatMarkdownText(text, messageKey, citationScope = citationScope, onOpenCitation = onOpenCitation)
                if (collapsed) {
                    Box(Modifier.matchParentSize().background(Brush.verticalGradient(
                        0.3f to c.surface.copy(alpha = 0f), 0.7f to c.surface.copy(alpha = 0.72f), 1f to c.surface,
                    )))
                }
            }
        }
    }
}

@Composable
fun ChatMarkdownText(
    text: String,
    messageKey: String,
    modifier: Modifier = Modifier,
    selectable: Boolean = true,
    compact: Boolean = false,
    tasks: List<com.xgrass.chat.domain.TaskMentionRef> = emptyList(),
    onOpenTask: ((Int) -> Unit)? = null,
    citationScope: CitationAnswerScope? = null,
    onOpenCitation: ((Int) -> Unit)? = null,
) {
    val inheritedOpenTask = LocalOpenTask.current
    CompositionLocalProvider(
        LocalOpenTask provides (onOpenTask ?: inheritedOpenTask),
        LocalOpenCitation provides onOpenCitation,
    ) {
        ChatMarkdownTextBody(
            text = text,
            messageKey = messageKey,
            modifier = modifier,
            selectable = selectable,
            compact = compact,
            tasks = tasks,
            citationScope = citationScope,
        )
    }
}

@Composable
private fun ChatMarkdownTextBody(
    text: String,
    messageKey: String,
    modifier: Modifier,
    selectable: Boolean,
    compact: Boolean,
    tasks: List<com.xgrass.chat.domain.TaskMentionRef>,
    citationScope: CitationAnswerScope?,
) {
    val segments = remember(text) { splitChatMarkdown(text) }
    val renderer = rememberMarkwon()
    val localState = remember(messageKey) { ChatCodeBlockState() }
    val state = if (compact) localState else LocalChatCodeBlockState.current ?: localState
    val onOpenPreview = LocalOpenPreview.current
    val locale = LocalAppLocale.current
    var codeIndex = 0
    Column(modifier, verticalArrangement = Arrangement.spacedBy(if (compact) 4.dp else 6.dp)) {
        for (segment in segments) {
            when (segment) {
                is ChatMarkdownSegment.Prose -> {
                    val projected = remember(segment.text, citationScope) {
                        if (citationScope == null) segment.text
                        else projectCitationMarkdown(segment.text, citationScope).markdown
                    }
                    val source = remember(projected, tasks, locale) {
                        if (tasks.isEmpty()) projected
                        else com.xgrass.chat.domain.withTaskMentionMarkdown(projected, tasks, locale)
                    }
                    MarkdownText(
                        text = source,
                        modifier = Modifier.fillMaxWidth(),
                        selectable = selectable,
                        renderer = renderer,
                        compact = compact,
                    )
                }
                is ChatMarkdownSegment.Code -> {
                    val key = "$messageKey#$codeIndex"
                    codeIndex += 1
                    ChatCodeBlockView(
                        info = segment.info,
                        rawCode = segment.code,
                        stateKey = key,
                        state = state,
                        onOpenPreview = onOpenPreview,
                        selectable = selectable,
                    )
                }
            }
        }
    }
}

/** LLM reply on a raised surface so it reads against the chat canvas. */
@Composable
fun AssistantMarkdownBubble(
    text: String,
    messageKey: String,
    modifier: Modifier = Modifier,
    selectable: Boolean = true,
    tasks: List<com.xgrass.chat.domain.TaskMentionRef> = emptyList(),
    onOpenTask: ((Int) -> Unit)? = null,
    citationScope: CitationAnswerScope? = null,
    onOpenCitation: ((Int) -> Unit)? = null,
) {
    val c = LocalXColors.current
    val shape = RoundedCornerShape(UiMetrics.userBubbleRadius.dp)
    ChatMarkdownText(
        text = text,
        messageKey = messageKey,
        selectable = selectable,
        tasks = tasks,
        onOpenTask = onOpenTask,
        citationScope = citationScope,
        onOpenCitation = onOpenCitation,
        modifier = modifier
            .fillMaxWidth()
            .background(c.surfaceStrong, shape)
            .padding(
                horizontal = UiMetrics.userBubblePaddingH.dp,
                vertical = UiMetrics.userBubblePaddingV.dp,
            ),
    )
}

private val knownLanguageFamilies = setOf(
    "kotlin", "kt", "kts", "java", "javascript", "js", "jsx", "typescript", "ts", "tsx",
    "c", "cpp", "c++", "h", "hpp", "cs", "csharp", "go", "golang", "rust", "rs", "swift",
    "scala", "dart", "php", "python", "py", "bash", "sh", "shell", "zsh", "powershell", "ps1",
    "pwsh", "json", "jsonc", "html", "xml", "svg", "css", "scss", "less", "sql", "yaml", "yml",
    "toml", "ini", "md", "markdown",
)

private object CodeKeywords {
    private val cLike = setOf(
        "class", "fun", "val", "var", "if", "else", "when", "for", "while", "do", "return", "break",
        "continue", "object", "interface", "data", "enum", "sealed", "package", "import", "try", "catch",
        "finally", "throw", "throws", "new", "public", "private", "protected", "internal", "static",
        "final", "abstract", "override", "open", "suspend", "async", "await", "yield", "const", "let",
        "function", "const", "null", "nil", "true", "false", "this", "super", "extends", "implements",
        "type", "typedef", "struct", "fn", "mut", "pub", "use", "mod", "impl", "trait", "match", "loop",
        "in", "is", "as", "def", "lambda", "with", "pass", "raise", "from", "global", "nonlocal", "and",
        "or", "not", "None", "True", "False", "elif", "except", "print", "self",
    )
    private val shell = setOf(
        "if", "then", "else", "elif", "fi", "for", "while", "do", "done", "case", "esac", "function",
        "in", "return", "exit", "export", "local", "readonly", "echo", "set", "unset", "source", "cd",
        "param", "begin", "end", "process", "foreach", "try", "catch", "finally", "throw",
    )
    private val sql = setOf(
        "select", "from", "where", "insert", "into", "values", "update", "set", "delete", "create",
        "table", "drop", "alter", "join", "left", "right", "inner", "outer", "on", "as", "and", "or",
        "not", "null", "is", "in", "like", "order", "by", "group", "having", "limit", "offset", "distinct",
        "union", "all", "case", "when", "then", "else", "end", "primary", "key", "foreign", "references",
        "index", "unique", "default", "constraint", "asc", "desc", "count", "sum", "avg", "min", "max",
    )
    private val yaml = setOf("true", "false", "null", "yes", "no", "on", "off")

    fun forFamily(family: String): Set<String> = when (family) {
        "python", "py" -> cLike
        "bash", "sh", "shell", "zsh", "powershell", "ps1", "pwsh" -> shell
        "sql" -> sql
        "yaml", "yml", "toml", "ini" -> yaml
        else -> cLike
    }
}

private fun languageFamily(info: String): String =
    info.trim().lowercase().substringBefore(' ').substringBefore('{').trim()

internal fun highlightCodeText(code: String, info: String, colors: XColors): AnnotatedString {
    val family = languageFamily(info)
    if (family.isEmpty() || family !in knownLanguageFamilies) return AnnotatedString(code)
    val keywordStyle = SpanStyle(color = colors.blueStrong, fontWeight = FontWeight.Medium)
    val stringStyle = SpanStyle(color = colors.green)
    val commentStyle = SpanStyle(color = colors.tertiary)
    val numberStyle = SpanStyle(color = colors.amber)
    val tagStyle = SpanStyle(color = colors.red)
    val keywords = CodeKeywords.forFamily(family)
    val hashComment = family in setOf("python", "py", "bash", "sh", "shell", "zsh", "powershell", "ps1", "pwsh", "yaml", "yml", "toml", "ini")
    val slashComment = !hashComment && family !in setOf("sql", "html", "xml", "svg")
    val dashComment = family == "sql"
    val htmlLike = family in setOf("html", "xml", "svg")
    val caseInsensitiveKeywords = family == "sql"
    return buildAnnotatedString {
        var i = 0
        val n = code.length
        var plainStart = 0
        fun flushPlain(until: Int) {
            if (until > plainStart) append(code.substring(plainStart, until))
        }
        fun span(start: Int, end: Int, style: SpanStyle) {
            flushPlain(start)
            pushStyle(style)
            append(code.substring(start, end))
            pop()
            plainStart = end
        }
        while (i < n) {
            val ch = code[i]
            if (ch == '\n') {
                i += 1
                continue
            }
            if (htmlLike && code.startsWith("<!--", i)) {
                val end = code.indexOf("-->", i + 4).let { if (it < 0) n else it + 3 }
                span(i, end, commentStyle)
                i = end
                continue
            }
            if (hashComment && ch == '#') {
                val end = code.indexOf('\n', i).let { if (it < 0) n else it }
                span(i, end, commentStyle)
                i = end
                continue
            }
            if (slashComment && code.startsWith("//", i)) {
                val end = code.indexOf('\n', i).let { if (it < 0) n else it }
                span(i, end, commentStyle)
                i = end
                continue
            }
            if (slashComment && code.startsWith("/*", i)) {
                val end = code.indexOf("*/", i + 2).let { if (it < 0) n else it + 2 }
                span(i, end, commentStyle)
                i = end
                continue
            }
            if (dashComment && code.startsWith("--", i)) {
                val end = code.indexOf('\n', i).let { if (it < 0) n else it }
                span(i, end, commentStyle)
                i = end
                continue
            }
            if (ch == '"' || ch == '\'' || ch == '`') {
                var j = i + 1
                while (j < n) {
                    val c = code[j]
                    if (c == '\\') {
                        j += 2
                        continue
                    }
                    if (c == ch) {
                        j += 1
                        break
                    }
                    if (c == '\n' && ch != '`') break
                    j += 1
                }
                span(i, j.coerceAtMost(n), stringStyle)
                i = j.coerceAtMost(n)
                continue
            }
            if (htmlLike && ch == '<') {
                val end = code.indexOf('>', i).let { if (it < 0) n else it + 1 }
                span(i, end, tagStyle)
                i = end
                continue
            }
            if (ch.isDigit()) {
                var j = i + 1
                while (j < n && (code[j].isLetterOrDigit() || code[j] == '.' || code[j] == '_')) j += 1
                span(i, j, numberStyle)
                i = j
                continue
            }
            if (ch.isLetter() || ch == '_' || ch == '$') {
                var j = i + 1
                while (j < n && (code[j].isLetterOrDigit() || code[j] == '_' || code[j] == '$')) j += 1
                val word = code.substring(i, j)
                val lookup = if (caseInsensitiveKeywords) word.lowercase() else word
                if (lookup in keywords) {
                    span(i, j, keywordStyle)
                }
                i = j
                continue
            }
            i += 1
        }
        flushPlain(n)
    }
}

/** Incremental highlighter cache: appended streaming lines only re-highlight the changed tail. */
private class StreamingCodeCache {
    private var previousCode = ""
    private var previousStyleKey = ""
    private var previous: AnnotatedString? = null

    fun update(code: String, info: String, colors: XColors, styleKey: String): AnnotatedString {
        if (styleKey == previousStyleKey && code.startsWith(previousCode) && previous != null) {
            if (code == previousCode) return previous!!
            val cut = previousCode.lastIndexOf('\n').let { if (it <= 0) 0 else it + 1 }
            val prefix = previous!!.subSequence(0, cut)
            val tail = highlightCodeText(code.substring(cut), info, colors)
            val merged = buildAnnotatedString {
                append(prefix as AnnotatedString)
                append(tail)
            }
            previousCode = code
            previous = merged
            return merged
        }
        val fresh = highlightCodeText(code, info, colors)
        previousCode = code
        previousStyleKey = styleKey
        previous = fresh
        return fresh
    }
}

@Composable
private fun ChatCodeBlockView(
    info: String,
    rawCode: String,
    stateKey: String,
    state: ChatCodeBlockState,
    onOpenPreview: (PreviewRequest) -> Unit,
    selectable: Boolean,
    modifier: Modifier = Modifier,
) {
    val c = LocalXColors.current
    val en = LocalAppLocale.current == "en"
    val clipboard = LocalClipboardManager.current
    val scale = chatFontScale()
    val fullCode = if (rawCode.endsWith("\n")) rawCode.dropLast(1) else rawCode
    val language = info.trim().lineSequence().firstOrNull()?.trim().orEmpty()
    val languageLabel = language.ifBlank { "text" }
    val expanded = state.isExpanded(stateKey)
    var copied by remember(stateKey) { mutableStateOf(false) }
    LaunchedEffect(copied) {
        if (copied) {
            delay(1400)
            copied = false
        }
    }
    val styleKey = "${c.dark}|${c.codeBg.value}|${c.blueStrong.value}|${c.green.value}|${c.amber.value}|${c.red.value}|${c.tertiary.value}|${languageFamily(language)}"
    val highlightCache = remember(stateKey) { StreamingCodeCache() }
    val highlighted = remember(fullCode, styleKey) {
        highlightCache.update(fullCode, language, c, styleKey)
    }
    val shape = RoundedCornerShape(UiRadius.md)
    val monoStyle = XType.mono(13f * scale).copy(color = c.text)
    Column(
        modifier
            .fillMaxWidth()
            .clip(shape)
            .background(c.codeBg)
            .border(UiRadius.hairline, c.border, shape),
    ) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                languageLabel,
                color = c.tertiary,
                style = XType.micro(scale),
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Row(
                modifier = Modifier.horizontalScroll(rememberScrollState()),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                CodeToolbarAction(
                    label = if (copied) (if (en) "Copied" else "已复制") else (if (en) "Copy" else "复制"),
                    contentDescription = if (copied) (if (en) "Copied" else "已复制") else (if (en) "Copy code" else "复制代码"),
                    onClick = {
                        if (!copied) {
                            clipboard.setText(AnnotatedString(fullCode))
                            copied = true
                        }
                    },
                )
                CodeToolbarAction(
                    label = if (en) "Preview" else "预览",
                    contentDescription = if (en) "Preview code" else "预览代码",
                    onClick = {
                        val name = PreviewKindClassifier.fencePreviewName(info)
                        onOpenPreview(
                            PreviewRequest(
                                PreviewSource.InlineText(
                                    displayName = name,
                                    text = fullCode,
                                    mime = PreviewKindClassifier.mimeForExtension(name).ifBlank { "text/plain" },
                                ),
                            ),
                        )
                    },
                )
                CodeToolbarAction(
                    label = if (expanded) (if (en) "Collapse" else "折叠") else (if (en) "Expand" else "展开"),
                    contentDescription = if (expanded) (if (en) "Collapse code block" else "折叠代码块") else (if (en) "Expand code block" else "展开代码块"),
                    onClick = { state.toggleExpanded(stateKey) },
                )
            }
        }
        Box(Modifier.fillMaxWidth().height(UiRadius.hairline).background(c.border))
        Box(Modifier.fillMaxWidth()) {
            val textModifier = Modifier.padding(
                start = 16.dp,
                end = 16.dp,
                top = 16.dp,
                bottom = if (!expanded) 8.dp else 16.dp,
            )
            var layout by remember(stateKey) { mutableStateOf<TextLayoutResult?>(null) }
            var coords by remember { mutableStateOf<LayoutCoordinates?>(null) }
            val overlaySelecting = LocalMessageTextRegistry.current != null
            MessageTextLayoutReporter("$stateKey#code", fullCode, layout, coords)
            val body: @Composable () -> Unit = {
                Text(
                    highlighted,
                    style = monoStyle,
                    softWrap = true,
                    maxLines = if (expanded) Int.MAX_VALUE else PEEK_LINES,
                    overflow = TextOverflow.Clip,
                    onTextLayout = { layout = it },
                    modifier = Modifier
                        .fillMaxWidth()
                        .then(textModifier)
                        .onGloballyPositioned { coords = it },
                )
            }
            if (selectable && !overlaySelecting) SelectionContainer { body() } else body()
            if (!expanded && showsCodeFade(fullCode)) {
                Box(Modifier.matchParentSize().background(Brush.verticalGradient(
                    0.4f to c.codeBg.copy(alpha = 0f), 0.72f to c.codeBg.copy(alpha = 0.72f), 1f to c.codeBg,
                )))
            }
        }
    }
}

@Composable
private fun CodeToolbarAction(
    label: String,
    contentDescription: String,
    onClick: () -> Unit,
) {
    val c = LocalXColors.current
    Box(
        Modifier
            .widthIn(min = 48.dp).heightIn(min = 48.dp)
            .clickable(role = Role.Button, onClick = onClick)
            .semantics { this.contentDescription = contentDescription }
            .padding(horizontal = 1.dp, vertical = 5.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            color = c.secondary,
            style = XType.base(11f * chatFontScale(), 18f / 11f, FontWeight.Medium),
            maxLines = 1,
        )
    }
}

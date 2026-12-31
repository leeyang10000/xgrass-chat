package com.xgrass.chat.domain

/** Projected Markdown with citation badges appended as `xgrass-cite:` links. */
data class CitationMarkdownProjection(
    val markdown: String,
    val visibleNumbers: List<Int> = emptyList(),
    val itemNumbers: Map<Int, List<Int>> = emptyMap(),
)

private val POSITIVE_LIST = Regex("^[1-9]\\d*(?:\\s*,\\s*[1-9]\\d*)*$")
private val TASK_GROUP = Regex("^[tT]([1-9]\\d*):(.+)$")
private val LIST_MARKER = Regex("^(\\s*)((?:[-+*])|(?:\\d{1,9}[.)]))(\\s+)(.*)$")
private val THEMATIC = Regex("^\\s*([-*_])(?:\\s*\\1){2,}\\s*$")

private fun parsePositiveList(raw: String): List<Int>? {
    val value = raw.trim()
    if (value.isEmpty()) return null
    val parts = value.split(',').map { it.trim() }
    if (parts.isEmpty()) return null
    val out = ArrayList<Int>()
    for (part in parts) {
        if (!Regex("^[1-9]\\d*$").matches(part)) return null
        val n = part.toIntOrNull() ?: return null
        if (!out.contains(n)) out.add(n)
    }
    return if (out.isEmpty()) null else out
}

/** Parse `t17:1,3;t24:1` or legacy `1,3`; returns display numbers in source order. */
fun resolveCiteBody(body: String, scope: CitationAnswerScope?, identity: Boolean = false): List<Int> {
    val raw = body.trim()
    if (raw.isEmpty()) return emptyList()
    val out = LinkedHashSet<Int>()
    fun add(display: Int?) { if (display != null && display > 0) out.add(display) }
    if (raw.contains(';') || raw.contains(':')) {
        for (part in raw.split(';')) {
            val group = part.trim()
            val m = TASK_GROUP.matchEntire(group) ?: return emptyList()
            val taskId = m.groupValues[1].toIntOrNull() ?: return emptyList()
            val indices = parsePositiveList(m.groupValues[2]) ?: return emptyList()
            for (index in indices) add(if (identity) index else scope?.resolveTask(taskId, index))
        }
    } else {
        val indices = parsePositiveList(raw) ?: return emptyList()
        for (index in indices) add(if (identity) index else scope?.resolveLegacy(index))
    }
    return out.toList()
}

private fun isAsciiWord(ch: Char): Boolean = ch.isLetterOrDigit() && ch.code < 128 || ch == '_'

private fun isInlineCitePrefix(text: String, openParen: Int): Boolean {
    if (openParen >= text.length || text[openParen] != '(') return false
    var i = openParen + 1
    while (i < text.length && text[i].isWhitespace()) i += 1
    return text.regionMatches(i, "cite:", 0, 5, ignoreCase = true)
}

/**
 * Scan one line of Markdown, remove valid citation markers and collect their
 * display numbers. Inline code, math, normal Markdown links and `arr[1]` are
 * preserved. With [identity] every well-formed numeric marker resolves to its
 * own number (used by copy stripping).
 */
private fun scanCitationLine(
    line: String,
    scope: CitationAnswerScope?,
    identity: Boolean,
): Pair<String, List<Int>> {
    val out = StringBuilder(line.length)
    val numbers = LinkedHashSet<Int>()
    var i = 0
    val n = line.length
    while (i < n) {
        val ch = line[i]
        // Inline code spans are always copied verbatim.
        if (ch == '`') {
            var run = 0
            while (i + run < n && line[i + run] == '`') run += 1
            val marker = "`".repeat(run)
            val end = line.indexOf(marker, i + run)
            if (end < 0) {
                out.append(line, i, n)
                break
            }
            out.append(line, i, end + run)
            i = end + run
            continue
        }
        // Inline/display math on a line stays literal.
        if (ch == '$') {
            val double = i + 1 < n && line[i + 1] == '$'
            val marker = if (double) "$$" else "$"
            val start = i + marker.length
            val end = line.indexOf(marker, start)
            if (end >= 0) {
                out.append(line, i, end + marker.length)
                i = end + marker.length
                continue
            }
        }
        if (ch == '\\' && i + 1 < n) {
            out.append(line, i, i + 2)
            i += 2
            continue
        }
        if (ch != '[') {
            out.append(ch)
            i += 1
            continue
        }
        val close = line.indexOf(']', i + 1)
        if (close < 0) {
            out.append(ch)
            i += 1
            continue
        }
        val inner = line.substring(i + 1, close)
        if (inner.contains('[') || inner.contains('\n')) {
            out.append(ch)
            i += 1
            continue
        }
        // Link form: [label](destination)
        if (close + 1 < n && line[close + 1] == '(') {
            val parenClose = line.indexOf(')', close + 2)
            if (isInlineCitePrefix(line, close + 1)) {
                if (parenClose < 0) {
                    // Streaming/incomplete citation: never leak `cite:` or a false badge.
                    if (inner.isNotBlank()) out.append(inner)
                    break
                }
                val dest = line.substring(close + 2, parenClose).trim()
                val body = dest.substring(5).trim()
                val resolved = resolveCiteBody(body, scope, identity)
                numbers.addAll(resolved)
                if (inner.isNotBlank()) out.append(inner)
                i = parenClose + 1
                continue
            }
            if (parenClose >= 0) {
                // Normal Markdown link: keep intact, never scan its label.
                out.append(line, i, parenClose + 1)
                i = parenClose + 1
                continue
            }
        }
        // Bare numeric marker: [1] / [1,3]
        val bare = parsePositiveList(inner)
        if (bare != null) {
            val before = if (i > 0) line[i - 1] else '\u0000'
            val after = if (close + 1 < n) line[close + 1] else '\u0000'
            if (!isAsciiWord(before) && after != '(') {
                val resolved = resolveCiteBody(inner, scope, identity)
                if (resolved.isNotEmpty()) {
                    numbers.addAll(resolved)
                    i = close + 1
                    continue
                }
            }
            out.append(line, i, close + 1)
            i = close + 1
            continue
        }
        // Full reference style: [Site][1] / [CoinGecko][1,3]
        if (close + 1 < n && line[close + 1] == '[') {
            val refClose = line.indexOf(']', close + 2)
            if (refClose >= 0) {
                val refInner = line.substring(close + 2, refClose)
                val refIndices = parsePositiveList(refInner)
                if (refIndices != null) {
                    val resolved = resolveCiteBody(refInner, scope, identity)
                    if (resolved.isNotEmpty()) {
                        numbers.addAll(resolved)
                        out.append(inner)
                        i = refClose + 1
                        continue
                    }
                    out.append(line, i, refClose + 1)
                    i = refClose + 1
                    continue
                }
            }
        }
        out.append(ch)
        i += 1
    }
    return out.toString() to numbers.toList()
}

private fun leadingColumns(line: String): Int {
    var cols = 0
    for (ch in line) {
        if (ch == ' ') cols += 1
        else if (ch == '\t') cols += 4
        else break
    }
    return cols
}

private fun startsNonParagraphBlock(trimmed: String): Boolean =
    Regex("^#{1,6}\\s").containsMatchIn(trimmed) ||
        trimmed.startsWith(">") ||
        trimmed.startsWith("|") ||
        trimmed.startsWith("```") ||
        trimmed.startsWith("~~~") ||
        THEMATIC.matches(trimmed)

data class CitationItemInfo(val markerLine: Int, val body: String, val numbers: List<Int>)

private data class ItemFrame(
    val id: Int,
    val indent: Int,
    val contentIndent: Int,
    val numbers: MutableSet<Int> = LinkedHashSet(),
    var lastDirectLine: Int? = null,
    var hasBody: Boolean = false,
)

/**
 * Project citation markers for one prose segment:
 * - only list items append badge links (after their last direct paragraph line);
 * - nested list items are tracked independently;
 * - non-list content has known markers stripped without badges;
 * - unresolved legacy markers remain literal.
 */
fun projectCitationMarkdown(text: String, scope: CitationAnswerScope): CitationMarkdownProjection {
    if (text.isEmpty()) return CitationMarkdownProjection(text)
    val lines = text.split('\n').toMutableList()
    val stack = ArrayList<ItemFrame>()
    val frames = ArrayList<ItemFrame>()
    var nextFrameId = 0
    var lastWasBlank = false
    var fence: String? = null

    for (lineIndex in lines.indices) {
        val original = lines[lineIndex]
        val fenceTrimmed = original.trimStart()
        val fenceMarker = when {
            fenceTrimmed.startsWith("```") -> "```"
            fenceTrimmed.startsWith("~~~") -> "~~~"
            else -> null
        }
        if (fence != null) {
            if (fenceMarker == fence) fence = null
            continue
        }
        if (fenceMarker != null) {
            fence = fenceMarker
            continue
        }
        if (original.isBlank()) {
            lastWasBlank = true
            continue
        }
        val trimmed = original.trimStart()
        val marker = LIST_MARKER.matchEntire(original)
        if (marker != null && !THEMATIC.matches(original)) {
            val indent = leadingColumns(original)
            while (stack.isNotEmpty() && indent <= stack.last().indent) stack.removeAt(stack.lastIndex)
            val markerToken = marker.groupValues[2]
            val spaces = marker.groupValues[3].length
            val contentIndent = indent + markerToken.length + minOf(spaces, 4)
            val content = marker.groupValues[4]
            val (clean, nums) = scanCitationLine(content, scope, identity = false)
            val frame = ItemFrame(nextFrameId++, indent, contentIndent)
            frame.numbers.addAll(nums)
            lines[lineIndex] = original.substring(0, original.length - content.length) + clean
            if (clean.isNotBlank()) {
                frame.hasBody = true
                frame.lastDirectLine = lineIndex
            }
            stack.add(frame)
            frames.add(frame)
            lastWasBlank = false
            continue
        }

        // Not a list marker line. Decide if it belongs to the current item.
        val indent = leadingColumns(original)
        var frame: ItemFrame? = null
        if (stack.isNotEmpty()) {
            val top = stack.last()
            if (indent >= top.contentIndent) {
                frame = top
            } else if (!lastWasBlank && !startsNonParagraphBlock(trimmed) && top.lastDirectLine != null) {
                // CommonMark lazy continuation of the item's paragraph.
                frame = top
            } else {
                stack.clear()
            }
        }
        if (frame != null && !startsNonParagraphBlock(trimmed)) {
            val (clean, nums) = scanCitationLine(original, scope, identity = false)
            frame.numbers.addAll(nums)
            lines[lineIndex] = clean
            if (clean.isNotBlank()) {
                frame.hasBody = true
                frame.lastDirectLine = lineIndex
            }
        } else {
            val (clean, _) = scanCitationLine(original, scope, identity = false)
            lines[lineIndex] = clean
        }
        lastWasBlank = false
    }

    val visible = LinkedHashSet<Int>()
    val itemNumbers = LinkedHashMap<Int, List<Int>>()
    for (frame in frames) {
        if (frame.numbers.isEmpty() || !frame.hasBody) continue
        val lineIndex = frame.lastDirectLine ?: continue
        val sorted = frame.numbers.sorted()
        itemNumbers[lineIndex] = sorted
        visible.addAll(sorted)
        val badges = sorted.joinToString(" ") { number -> "[$number](xgrass-cite:$number)" }
        lines[lineIndex] = lines[lineIndex].trimEnd() + " " + badges
    }
    return CitationMarkdownProjection(
        markdown = lines.joinToString("\n"),
        visibleNumbers = visible.sorted(),
        itemNumbers = itemNumbers.toMap(),
    )
}

/** Copy projection: remove citation protocols from Markdown while keeping code and links. */
fun stripCitationsForCopy(text: String): String {
    if (text.isEmpty()) return text
    var fence: String? = null
    val lines = text.split('\n')
    val out = ArrayList<String>(lines.size)
    for (line in lines) {
        val trimmed = line.trimStart()
        val marker = when {
            trimmed.startsWith("```") -> "```"
            trimmed.startsWith("~~~") -> "~~~"
            else -> null
        }
        if (fence != null) {
            out.add(line)
            if (marker == fence) fence = null
            continue
        }
        if (marker != null) {
            fence = marker
            out.add(line)
            continue
        }
        out.add(scanCitationLine(line, scope = null, identity = true).first)
    }
    return out.joinToString("\n")
}

/** Numbers rendered as list badges for one Markdown answer (used for entry visibility). */
fun visibleCitationNumbers(text: String, scope: CitationAnswerScope): List<Int> =
    projectCitationMarkdown(text, scope).visibleNumbers

/** Old-log fallback: unique-result citations from this worker round's tools or direct citations. */
fun fallbackEntryCitations(entry: AssistantEntry): List<com.xgrass.chat.data.Citation> {
    var merged = entry.citations
    for (tool in entry.tools) {
        if (tool.citations.isNotEmpty()) merged = mergeDirectCitations(merged, tool.citations)
    }
    return merged
}

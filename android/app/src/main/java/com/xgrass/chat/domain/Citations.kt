package com.xgrass.chat.domain

import com.xgrass.chat.data.Citation
import com.xgrass.chat.data.TaskReportCard
import com.xgrass.chat.data.WorkerSummaryCard

/** Identity of a source inside one answer: web by normalized URL, KB by document + page. */
fun citationKey(citation: Citation): String {
    if (citation.kind == "kb") {
        val document = (citation.docId ?: citation.filename ?: "").trim()
        if (document.isEmpty()) return ""
        return "kb:${document}:${citation.pageNo ?: 0}"
    }
    val url = (citation.url ?: "").trim()
    if (url.isEmpty()) return ""
    val hash = url.indexOf('#')
    return (if (hash >= 0) url.substring(0, hash) else url).lowercase()
}

/** Shared display numbering for one answer; mirrors desktop `buildAnswerCitations`. */
data class CitationAnswerScope(
    val citations: List<Citation> = emptyList(),
    val numberByKey: Map<String, Int> = emptyMap(),
    val byNumber: Map<Int, Citation> = emptyMap(),
    val taskIndex: Map<Int, Map<Int, Int>> = emptyMap(),
    val legacyIndex: Map<Int, Int> = emptyMap(),
    val web: List<Citation> = emptyList(),
    val kb: List<Citation> = emptyList(),
) {
    val isEmpty: Boolean get() = citations.isEmpty()
    val hasWeb: Boolean get() = web.isNotEmpty()
    val hasKb: Boolean get() = kb.isNotEmpty()

    fun resolveTask(taskId: Int, index: Int): Int? = taskIndex[taskId]?.get(index)
    fun resolveLegacy(index: Int): Int? = legacyIndex[index]
}

private data class SourceRecord(
    val key: String,
    var citation: Citation,
    val aliases: MutableList<Pair<Int?, Int>>,
    var display: Int? = null,
)

private fun mergeCitationFields(base: Citation, incoming: Citation): Citation = base.copy(
    title = base.title?.takeIf { it.isNotBlank() } ?: incoming.title,
    url = base.url?.takeIf { it.isNotBlank() } ?: incoming.url,
    snippet = base.snippet?.takeIf { it.isNotBlank() } ?: incoming.snippet,
    published = base.published?.takeIf { it.isNotBlank() } ?: incoming.published,
    host = base.host?.takeIf { it.isNotBlank() } ?: incoming.host,
    siteName = base.siteName?.takeIf { it.isNotBlank() } ?: incoming.siteName,
    image = base.image?.takeIf { it.isNotBlank() } ?: incoming.image,
    filename = base.filename?.takeIf { it.isNotBlank() } ?: incoming.filename,
    docId = base.docId?.takeIf { it.isNotBlank() } ?: incoming.docId,
    pageNo = base.pageNo ?: incoming.pageNo,
    titlePath = base.titlePath.ifEmpty { incoming.titlePath },
)

fun buildAnswerCitations(
    taskReports: List<TaskReportCard>,
    direct: List<Citation> = emptyList(),
): CitationAnswerScope {
    val grouped = LinkedHashMap<Int, MutableList<Citation>>()
    for (report in taskReports) {
        if (report.citations.isEmpty()) continue
        grouped.getOrPut(report.taskId) { ArrayList() }.addAll(report.citations)
    }
    val scopes = ArrayList<Pair<Int?, List<Citation>>>()
    for (taskId in grouped.keys.sorted()) {
        scopes.add(taskId to grouped.getValue(taskId).sortedBy { it.index })
    }
    if (scopes.isEmpty() && direct.isNotEmpty()) {
        scopes.add(null to direct.sortedBy { it.index })
    }
    val records = ArrayList<SourceRecord>()
    val byKey = HashMap<String, SourceRecord>()
    var sequence = 0
    for ((taskId, list) in scopes) {
        for (citation in list) {
            if (citation.index <= 0) continue
            val key = citationKey(citation).ifEmpty { "#${taskId ?: "legacy"}:${sequence++}:${citation.index}" }
            val alias = taskId to citation.index
            val existing = byKey[key]
            if (existing != null) {
                existing.aliases.add(alias)
                existing.citation = mergeCitationFields(existing.citation, citation)
            } else {
                val record = SourceRecord(key, citation.copy(), mutableListOf(alias))
                byKey[key] = record
                records.add(record)
            }
        }
    }
    val used = HashSet<Int>()
    val pending = ArrayList<SourceRecord>()
    var maxOriginal = 0
    for (record in records) {
        val original = record.citation.index
        if (original > maxOriginal) maxOriginal = original
        if (used.add(original)) record.display = original else pending.add(record)
    }
    var next = maxOriginal + 1
    for (record in pending) {
        while (used.contains(next)) next += 1
        record.display = next
        used.add(next)
        next += 1
    }
    val ordered = records.sortedBy { it.display ?: it.citation.index }
    val citations = ArrayList<Citation>()
    val numberByKey = HashMap<String, Int>()
    val byNumber = HashMap<Int, Citation>()
    val taskIndex = HashMap<Int, HashMap<Int, Int>>()
    val legacyCandidates = HashMap<Int, LinkedHashSet<Int>>()
    for (record in ordered) {
        val display = record.display ?: record.citation.index
        val citation = record.citation.copy(index = display)
        citations.add(citation)
        numberByKey[record.key] = display
        byNumber[display] = citation
        for ((taskId, original) in record.aliases) {
            if (taskId != null) {
                taskIndex.getOrPut(taskId) { HashMap() }[original] = display
            }
            legacyCandidates.getOrPut(original) { LinkedHashSet() }.add(display)
        }
    }
    val legacyIndex = HashMap<Int, Int>()
    for ((original, displays) in legacyCandidates) {
        if (displays.size == 1) legacyIndex[original] = displays.first()
    }
    return CitationAnswerScope(
        citations = citations,
        numberByKey = numberByKey,
        byNumber = byNumber,
        taskIndex = taskIndex,
        legacyIndex = legacyIndex,
        web = citations.filter { it.kind != "kb" },
        kb = citations.filter { it.kind == "kb" },
    )
}

fun buildAnswerCitations(direct: List<Citation>): CitationAnswerScope =
    buildAnswerCitations(emptyList(), direct)

/** Main answer scope: task reports first; direct turn citations only for old/plain answers. */
fun answerScopeForEntry(entry: AssistantEntry): CitationAnswerScope =
    buildAnswerCitations(entry.taskReports, entry.citations)

/** Worker summary scope: delivery snapshot first, current entry citations as old-log fallback. */
fun answerScopeForWorkerSummary(entry: AssistantEntry, summary: WorkerSummaryCard): CitationAnswerScope {
    if (summary.citations.isNotEmpty()) return buildAnswerCitations(summary.citations)
    return buildAnswerCitations(emptyList(), fallbackEntryCitations(entry))
}

fun mergeDirectCitations(current: List<Citation>, incoming: List<Citation>): List<Citation> {
    if (incoming.isEmpty()) return current
    val byIndex = LinkedHashMap<Int, Citation>()
    for (c in current) byIndex[c.index] = c
    for (c in incoming) {
        val existing = byIndex[c.index]
        byIndex[c.index] = if (existing == null) c else mergeCitationFields(existing, c)
    }
    return byIndex.values.sortedBy { it.index }
}

/** One page-level citation overlay request owned by the current chat/task screen. */
sealed interface CitationSheetRequest {
    val answerId: String
    val scope: CitationAnswerScope

    data class Single(
        override val answerId: String,
        val number: Int,
        override val scope: CitationAnswerScope,
    ) : CitationSheetRequest

    data class All(
        override val answerId: String,
        /** "web" or "kb". */
        val kind: String,
        override val scope: CitationAnswerScope,
    ) : CitationSheetRequest
}

/** First flexible-whitespace snippet match, mirroring desktop `snippetRange`. */
fun snippetRange(text: String, snippet: String?): IntRange? {
    val raw = snippet?.trim().orEmpty()
    if (raw.isEmpty() || text.isEmpty()) return null
    val segments = raw.split('…', '\u2026').map { it.trim() }.filter { it.length >= 6 }
    for (segment in segments) {
        val candidates = listOf(segment, segment.take(80), segment.take(40))
        for (candidate in candidates) {
            if (candidate.length < 6) continue
            val pattern = candidate.split(Regex("\\s+")).filter { it.isNotEmpty() }
                .joinToString("\\s+") { Regex.escape(it) }
            val match = runCatching { Regex(pattern).find(text) }.getOrNull() ?: continue
            return match.range
        }
    }
    return null
}

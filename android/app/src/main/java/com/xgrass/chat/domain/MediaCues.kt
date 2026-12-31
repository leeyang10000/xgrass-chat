package com.xgrass.chat.domain

data class MediaCue(
    val start: Double,
    val end: Double,
    val text: String,
)

data class CueTrack(
    val id: String,
    val kind: String,
    val label: String,
    val lang: String? = null,
)

data class LyricsWindow(
    val previous: String,
    val current: String,
    val next: String,
    val index: Int,
)

object MediaCues {
    private val vttTime = Regex("""^(?:(\d{2,}):)?(\d{2}):(\d{2})[.,](\d{1,3})$""")
    private val srtBlockTime =
        Regex("""(\d{2}):(\d{2}):(\d{2})[,.](\d{1,3})\s*-->\s*(\d{2}):(\d{2}):(\d{2})[,.](\d{1,3})""")
    private val lrcStamp = Regex("""\[(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?\]""")
    private val sidecarId = Regex("""^sidecar:(vtt|srt|lrc|xml|json)$""")
    private val tag = Regex("""</?[^>]+>""")

    fun parseCueTime(raw: String): Double? {
        val match = vttTime.matchEntire(raw.trim()) ?: return null
        val hours = match.groupValues[1].ifEmpty { "0" }.toIntOrNull() ?: return null
        val minutes = match.groupValues[2].toIntOrNull() ?: return null
        val seconds = match.groupValues[3].toIntOrNull() ?: return null
        val fraction = match.groupValues[4].padEnd(3, '0').take(3).toIntOrNull() ?: return null
        return hours * 3600.0 + minutes * 60.0 + seconds + fraction / 1000.0
    }

    fun parseWebVtt(source: String): List<MediaCue> {
        val cues = ArrayList<MediaCue>()
        val blocks = source.replace("\uFEFF", "").split(Regex("\n{2,}"))
        for (block in blocks) {
            val lines = block.split('\n').map { it.trimEnd() }
            val timeLine = lines.firstOrNull { it.contains("-->") } ?: continue
            val parts = timeLine.split("-->", limit = 2)
            if (parts.size < 2) continue
            val start = parseCueTime(parts[0]) ?: continue
            val endRaw = parts[1].trim().split(Regex("\\s+")).firstOrNull().orEmpty()
            val end = parseCueTime(endRaw) ?: continue
            val text = lines
                .drop(lines.indexOf(timeLine) + 1)
                .filter { it.trim().isNotEmpty() && !it.trim().matches(Regex("""^\d+$""")) }
                .joinToString("\n")
            pushCue(cues, start, end, text)
        }
        return cues
    }

    fun parseSrt(source: String): List<MediaCue> {
        val cues = ArrayList<MediaCue>()
        val blocks = source.replace("\uFEFF", "").split(Regex("\n{2,}"))
        for (block in blocks) {
            val match = srtBlockTime.find(block) ?: continue
            val start = clock(
                match.groupValues[1],
                match.groupValues[2],
                match.groupValues[3],
                match.groupValues[4],
            ) ?: continue
            val end = clock(
                match.groupValues[5],
                match.groupValues[6],
                match.groupValues[7],
                match.groupValues[8],
            ) ?: continue
            val after = block.substring((match.range.last + 1).coerceAtMost(block.length))
            pushCue(cues, start, end, after.trimStart())
        }
        return cues
    }

    fun parseLrc(source: String): List<MediaCue> {
        val pending = ArrayList<Pair<Double, String>>()
        for (raw in source.replace("\uFEFF", "").split('\n')) {
            val line = raw.trim()
            if (line.isEmpty() || line.startsWith("[ti:") || line.startsWith("[ar:") || line.startsWith("[al:")) {
                continue
            }
            val stamps = ArrayList<Double>()
            var last = 0
            for (match in lrcStamp.findAll(line)) {
                last = match.range.last + 1
                val minutes = match.groupValues[1].toIntOrNull() ?: continue
                val seconds = match.groupValues[2].toIntOrNull() ?: continue
                val fractionRaw = match.groupValues[3].ifEmpty { "0" }
                val fraction = if (fractionRaw.length <= 2) {
                    fractionRaw.padEnd(2, '0').toIntOrNull()?.div(100.0) ?: 0.0
                } else {
                    fractionRaw.padEnd(3, '0').take(3).toIntOrNull()?.div(1000.0) ?: 0.0
                }
                stamps.add(minutes * 60.0 + seconds + fraction)
            }
            val text = line.substring(last.coerceAtMost(line.length)).trim()
            if (text.isEmpty()) continue
            for (start in stamps) pending.add(start to text)
        }
        pending.sortBy { it.first }
        return pending.mapIndexed { index, item ->
            MediaCue(
                start = item.first,
                end = pending.getOrNull(index + 1)?.first ?: Double.POSITIVE_INFINITY,
                text = item.second,
            )
        }
    }

    fun parseCueSource(source: String, hint: String = ""): List<MediaCue> {
        val trimmed = source.trimStart()
        val lower = hint.lowercase()
        if (lower.contains("lrc") || Regex("""^\s*\[\d{1,3}:\d{2}""").containsMatchIn(trimmed)) {
            return parseLrc(source)
        }
        if (
            lower.contains("srt") ||
            Regex("""^\s*\d+\s*\n\d{2}:\d{2}:\d{2},""").containsMatchIn(source.replace("\uFEFF", ""))
        ) {
            return parseSrt(source)
        }
        if (lower.contains("uslt")) {
            if (Regex("""\[\d{1,3}:\d{2}""").containsMatchIn(source)) return parseLrc(source)
            val text = source.trim()
            return if (text.isEmpty()) emptyList() else listOf(
                MediaCue(0.0, Double.POSITIVE_INFINITY, text),
            )
        }
        if (lower.contains("vtt") || lower.contains("embedded:") || trimmed.startsWith("WEBVTT")) {
            return parseWebVtt(source)
        }
        if (srtBlockTime.containsMatchIn(source)) return parseSrt(source)
        if (source.contains("-->")) return parseWebVtt(source)
        return parseLrc(source)
    }

    fun activeCueIndex(cues: List<MediaCue>, time: Double): Int {
        if (!time.isFinite() || cues.isEmpty()) return -1
        var found = -1
        for (index in cues.indices) {
            val cue = cues[index]
            if (time + 1e-6 < cue.start) break
            if (time < cue.end) found = index
        }
        return found
    }

    fun lyricsWindow(cues: List<MediaCue>, time: Double): LyricsWindow {
        val index = activeCueIndex(cues, time)
        return LyricsWindow(
            previous = if (index > 0) cues[index - 1].text else "",
            current = if (index >= 0) cues[index].text else "",
            next = when {
                index >= 0 -> cues.getOrNull(index + 1)?.text.orEmpty()
                else -> cues.firstOrNull()?.text.orEmpty()
            },
            index = index,
        )
    }

    fun captionTracks(tracks: List<CueTrack>): List<CueTrack> =
        tracks.filter { it.kind != "danmaku" }

    fun danmakuTracks(tracks: List<CueTrack>): List<CueTrack> =
        tracks.filter { it.kind == "danmaku" }

    fun defaultCueTrack(tracks: List<CueTrack>): CueTrack? {
        val captions = captionTracks(tracks)
        return captions.firstOrNull { it.kind == "sidecar" } ?: captions.firstOrNull()
    }

    fun defaultDanmakuTrack(tracks: List<CueTrack>): CueTrack? = danmakuTracks(tracks).firstOrNull()

    fun sidecarExtOf(id: String): String? = sidecarId.matchEntire(id)?.groupValues?.get(1)

    fun isStaticLyrics(cues: List<MediaCue>): Boolean =
        cues.size == 1 && cues[0].start == 0.0 && !cues[0].end.isFinite()

    private fun clock(h: String, m: String, s: String, fraction: String): Double? {
        val hours = h.toIntOrNull() ?: return null
        val minutes = m.toIntOrNull() ?: return null
        val seconds = s.toIntOrNull() ?: return null
        val millis = fraction.padEnd(3, '0').take(3).toIntOrNull() ?: return null
        return hours * 3600.0 + minutes * 60.0 + seconds + millis / 1000.0
    }

    private fun pushCue(cues: MutableList<MediaCue>, start: Double, end: Double, text: String) {
        val cleaned = tag.replace(text, "").replace("\r", "").trim()
        if (cleaned.isEmpty() || !start.isFinite() || start < 0) return
        val stop = if (end.isFinite() && end > start) end else start + 0.01
        cues.add(MediaCue(start, stop, cleaned))
    }
}

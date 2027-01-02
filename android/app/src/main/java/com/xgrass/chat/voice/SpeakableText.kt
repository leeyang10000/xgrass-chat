package com.xgrass.chat.voice

/**
 * Turns assistant markdown into short spoken Chinese/English. Code, URLs,
 * images and thinking traces are dropped so TTS does not read them.
 */
object SpeakableText {
    private val FENCE = Regex("```[\\s\\S]*?```")
    private val INLINE_CODE = Regex("`([^`]*)`")
    private val IMAGE = Regex("!\\[[^\\]]*\\]\\([^)]*\\)")
    private val LINK = Regex("\\[([^\\]]+)\\]\\([^)]*\\)")
    private val URL = Regex("https?://\\S+")
    private val MARKUP = Regex("[*_~>#]+")
    private val SPACE = Regex("\\s+")
    private val SENTENCE = Regex(".*?[。！？!?；;]\\s*", RegexOption.DOT_MATCHES_ALL)
    private val THINK_BLOCK = Regex(
        "<think\\b[^>]*>[\\s\\S]*?</think\\s*>|<thinking\\b[^>]*>[\\s\\S]*?</thinking\\s*>|◁think▷[\\s\\S]*?◁/think▷",
        RegexOption.IGNORE_CASE,
    )
    private val THINK_OPEN = Regex("<think\\b[^>]*>|<thinking\\b[^>]*>|◁think▷", RegexOption.IGNORE_CASE)
    private val THINKING_LIKE = Regex(
        "让我(先)?(想|思考|分析)|我(需要|应该|得)(先)?(想|分析|确认)|" +
            "思考(过程|一下)|不要输出思考|这是语音通话任务|mcp__cua|" +
            "根据(用户|指令|任务)|首先，我|接下来我(会|将|要)",
    )

    fun of(raw: String, thinking: String = ""): String {
        var text = stripThinking(raw, thinking)
        text = FENCE.replace(text, " ")
        text = IMAGE.replace(text, " ")
        text = LINK.replace(text, "$1")
        text = INLINE_CODE.replace(text, "$1")
        text = URL.replace(text, " ")
        text = MARKUP.replace(text, " ")
        return SPACE.replace(text, " ").trim()
    }

    fun stripThinking(raw: String, thinking: String = ""): String {
        var text = THINK_BLOCK.replace(raw, " ")
        val open = THINK_OPEN.find(text)
        if (open != null) text = text.substring(0, open.range.first)
        val thought = SPACE.replace(thinking, " ").trim()
        if (thought.length >= 8) {
            text = text.replace(thought, " ")
        }
        return text
    }

    fun isThinkingLike(text: String): Boolean {
        val trimmed = SPACE.replace(text, " ").trim()
        if (trimmed.isEmpty()) return false
        if (THINK_OPEN.containsMatchIn(trimmed) || THINK_BLOCK.containsMatchIn(trimmed)) return true
        return THINKING_LIKE.containsMatchIn(trimmed)
    }

    data class SentenceSplit(val complete: String, val remainder: String)

    fun takeCompleteSentences(delta: String, live: Boolean, flushAt: Int = 48): SentenceSplit {
        val source = delta.trim()
        if (source.isEmpty()) return SentenceSplit("", "")
        if (!live) return SentenceSplit(source, "")
        val matches = SENTENCE.findAll(source).toList()
        if (matches.isEmpty()) {
            return if (source.length >= flushAt) SentenceSplit(source, "") else SentenceSplit("", source)
        }
        val complete = matches.joinToString("") { it.value }.trim()
        val remainder = source.removePrefix(matches.joinToString("") { it.value }).trim()
        return SentenceSplit(complete, remainder)
    }

    /** One spoken reply: drop traces, then keep the short answer (often last). */
    fun voiceLine(raw: String, thinking: String = ""): String {
        val speakable = of(raw, thinking)
        if (speakable.isEmpty()) return ""
        val sentences = sentences(speakable)
            .filterNot { isThinkingLike(it) }
            .filter { it.isNotBlank() }
        if (sentences.isEmpty()) return ""
        val repeated = sentences.map { speakKey(it) }
            .groupingBy { it }
            .eachCount()
            .filter { it.value >= 2 }
            .keys
        if (repeated.isNotEmpty()) {
            return sentences.first { speakKey(it) in repeated }
        }
        val unique = sentences.distinctBy { speakKey(it) }
        val compact = unique.joinToString("")
        if (compact.length <= 48) return compact
        return unique.firstOrNull { it.length <= 40 } ?: unique.first()
    }

    fun speakKey(text: String): String =
        of(text).replace(Regex("[。！？!?；;、,，.\\s]+"), "")

    fun alreadyHave(keys: Set<String>, key: String): Boolean {
        if (key.isEmpty()) return true
        return keys.any {
            it == key ||
                (key.length >= 6 && it.contains(key)) ||
                (it.length >= 6 && key.contains(it))
        }
    }

    fun sentences(text: String): List<String> {
        val source = text.trim()
        if (source.isEmpty()) return emptyList()
        val matches = SENTENCE.findAll(source).map { it.value.trim() }.filter { it.isNotEmpty() }.toList()
        if (matches.isEmpty()) return listOf(source)
        val remainder = source.removePrefix(matches.joinToString("")).trim()
        return if (remainder.isEmpty()) matches else matches + remainder
    }
}

/** Tracks how much of the latest assistant reply has already been spoken. */
object VoiceCallSpeakCursor {
    data class Advance(val spokenPrefix: String, val chunk: String)

    fun alreadySpoken(spoken: String, candidate: String): Boolean {
        val have = SpeakableText.of(spoken)
        val next = SpeakableText.of(candidate)
        if (have.isBlank() || next.isBlank()) return false
        if (have == next) return true
        if (have.startsWith(next) || next.startsWith(have)) return true
        return (have.length >= 6 && next.contains(have)) ||
            (next.length >= 6 && have.contains(next))
    }

    fun advance(
        spokenPrefix: String,
        currentRaw: String,
        live: Boolean,
        thinking: String = "",
        thinkingRunning: Boolean = false,
    ): Advance {
        if (thinkingRunning) return Advance(spokenPrefix, "")
        val speakable = SpeakableText.of(currentRaw, thinking)
        if (speakable.isEmpty()) return Advance(spokenPrefix, "")
        if (alreadySpoken(spokenPrefix, speakable) &&
            (speakable == spokenPrefix || spokenPrefix.startsWith(speakable) || spokenPrefix.contains(speakable))
        ) {
            return Advance(spokenPrefix.ifBlank { speakable }, "")
        }
        val aligned = when {
            spokenPrefix.isEmpty() -> ""
            speakable.startsWith(spokenPrefix) -> spokenPrefix
            spokenPrefix.startsWith(speakable) -> speakable
            else -> ""
        }
        val delta = if (aligned.isEmpty() && spokenPrefix.isNotEmpty() && speakable != spokenPrefix) {
            if (alreadySpoken(spokenPrefix, speakable)) "" else speakable
        } else {
            speakable.removePrefix(aligned)
        }
        val filtered = filterNew(spokenPrefix.ifBlank { aligned }, delta)
        if (filtered.isBlank()) return Advance(spokenPrefix.ifBlank { speakable }, "")
        if (!live) return Advance(speakable, filtered.trim())
        val split = SpeakableText.takeCompleteSentences(filtered, live = true)
        val chunk = filterNew(spokenPrefix.ifBlank { aligned }, split.complete)
        if (chunk.isBlank()) return Advance(spokenPrefix.ifBlank { aligned }, "")
        return Advance((aligned + chunk).trim(), chunk)
    }

    private fun filterNew(spokenPrefix: String, delta: String): String {
        if (delta.isBlank()) return ""
        val kept = StringBuilder()
        var have = spokenPrefix
        for (sentence in SpeakableText.sentences(delta)) {
            if (SpeakableText.isThinkingLike(sentence)) continue
            if (alreadySpoken(have, sentence)) continue
            kept.append(sentence)
            have = listOf(have, sentence).filter { it.isNotBlank() }.joinToString(" ")
        }
        return kept.toString().trim()
    }
}

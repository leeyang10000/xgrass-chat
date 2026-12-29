package com.xgrass.chat.domain

import com.xgrass.chat.data.Json
import com.xgrass.chat.data.WorkspaceEntry
import com.xgrass.chat.data.arr
import com.xgrass.chat.data.objects
import com.xgrass.chat.data.str
import com.xgrass.chat.data.strList

/** Built-in slash command that always takes priority over same-named skills. */
data class BuiltinSlashCommand(
    val name: String,
    val descriptionZh: String,
    val descriptionEn: String,
)

data class ModeCommand(val active: Boolean, val text: String)
data class CompactCommand(val usage: Boolean)
data class ComposerSkill(
    val name: String,
    val description: String,
    val disableModelInvocation: Boolean = false,
)

data class MentionQuery(val start: Int, val end: Int, val query: String)
data class StrippedMention(val text: String, val caret: Int)

/**
 * Pure composer helpers mirrored from desktop `skills.ts`, `mentions.ts`,
 * `quotes.ts` and `composerDraft.ts`. The mobile composer menus, gestures and
 * draft keys all go through these so iOS and Android behave identically.
 */
object ComposerCommands {
    val BUILTIN_SLASH_COMMANDS = listOf(
        BuiltinSlashCommand("plan", "进入 Plan 模式；可继续输入描述作为计划提示", "Enter Plan mode; add text to send it as the plan prompt"),
        BuiltinSlashCommand("agent", "退出 Plan 模式，回到 Agent", "Leave Plan mode and return to Agent"),
        BuiltinSlashCommand("compact", "立即压缩较早上下文释放模型空间（不能带参数）", "Compact older context now to free space (takes no arguments)"),
    )

    /** First-token query while the composer should show its `/` menu. */
    fun slashQuery(draft: String): String? {
        if (!draft.startsWith("/")) return null
        val tail = draft.substring(1)
        val token = tail.takeWhile { !it.isWhitespace() }
        if (token.contains('/')) return null
        return token
    }

    /** Strip a leading `/command` token and its following whitespace. */
    fun stripSlashToken(draft: String): String {
        if (!draft.startsWith("/")) return draft
        var index = 1
        while (index < draft.length && !draft[index].isWhitespace()) index += 1
        while (index < draft.length && draft[index].isWhitespace()) index += 1
        return draft.substring(index)
    }

    fun filterBuiltinCommands(query: String): List<BuiltinSlashCommand> {
        val needle = query.trim().lowercase()
        if (needle.isEmpty()) return BUILTIN_SLASH_COMMANDS
        return BUILTIN_SLASH_COMMANDS.filter { it.name.startsWith(needle) }
    }

    /** Skills shown in the `/` menu when `enableSkills` is on (TaskPreview). */
    fun filterSkills(skills: List<ComposerSkill>, query: String): List<ComposerSkill> {
        val needle = query.trim().lowercase()
        val usable = skills.filter { !it.disableModelInvocation }
        if (needle.isEmpty()) return usable
        return usable.filter { it.name.lowercase().startsWith(needle) }
    }

    fun parseModeCommand(draft: String): ModeCommand? {
        val trimmed = draft.trim()
        if (!trimmed.startsWith("/")) return null
        val head = trimmed.takeWhile { !it.isWhitespace() }
        val name = head.substring(1).lowercase()
        val rest = trimmed.substring(head.length).trim()
        if (name == "agent") return if (rest.isNotEmpty()) null else ModeCommand(active = false, text = "")
        if (name != "plan") return null
        if (rest.isEmpty()) return ModeCommand(active = true, text = "")
        if (rest.equals("off", ignoreCase = true)) return ModeCommand(active = false, text = "")
        return ModeCommand(active = true, text = rest)
    }

    fun parseCompactCommand(draft: String): CompactCommand? {
        val trimmed = draft.trim()
        if (!trimmed.startsWith("/")) return null
        val head = trimmed.takeWhile { !it.isWhitespace() }
        if (!head.substring(1).equals("compact", ignoreCase = true)) return null
        return CompactCommand(usage = trimmed.substring(head.length).trim().isNotEmpty())
    }

    fun isComposerCommand(draft: String): Boolean =
        parseModeCommand(draft) != null || parseCompactCommand(draft) != null

    /** The `@` token currently being typed at `caret`, if any. */
    fun mentionQuery(draft: String, caret: Int): MentionQuery? {
        if (caret <= 0 || caret > draft.length) return null
        var start = caret
        while (start > 0 && !draft[start - 1].isWhitespace()) start -= 1
        if (draft.getOrNull(start) != '@') return null
        if (start > 0 && !draft[start - 1].isWhitespace()) return null
        var end = caret
        while (end < draft.length && !draft[end].isWhitespace()) end += 1
        return MentionQuery(start, end, draft.substring(start + 1, caret))
    }

    /** Remove the active `@query` fragment before the pick becomes a chip. */
    fun stripMentionQuery(draft: String, range: MentionQuery): StrippedMention {
        val before = draft.substring(0, range.start)
        val after = draft.substring(range.end)
        var text = before + after
        var caret = range.start
        if (before.lastOrNull()?.isWhitespace() == true &&
            after.firstOrNull()?.isWhitespace() == true
        ) {
            text = before.dropLast(1) + after
            caret = (range.start - 1).coerceAtLeast(0)
        } else if (before.isEmpty()) {
            text = after.trimStart()
            caret = 0
        } else if (after.isEmpty()) {
            text = before.trimEnd()
            caret = text.length
        }
        return StrippedMention(text, caret)
    }

    /** One `> ` prefix per line, mirroring desktop `formatQuoteText`. */
    fun formatQuoteText(text: String): String =
        text.replace("\r\n", "\n").replace('\r', '\n').split("\n").joinToString("\n") { "> $it" }

    /** Prepend quote blocks to a draft body for the existing `text` wire field. */
    fun formatBodyWithQuotes(quotes: List<String>, body: String): String {
        val blocks = quotes.filter { it.trim().isNotEmpty() }.map(::formatQuoteText)
        if (blocks.isEmpty()) return body
        val prefix = blocks.joinToString("\n\n")
        return if (body.trim().isNotEmpty()) "$prefix\n\n${body.trim()}" else prefix
    }

    fun chatComposerDraftKey(nodeId: String): String = "chat:$nodeId"
    fun taskComposerDraftKey(nodeId: String, taskId: Long): String = "task:$nodeId:$taskId"

    fun encodeDraft(snapshot: ComposerDraftSnapshot): String {
        if (snapshot.isEmpty) return ""
        return Json.obj(
            "text" to snapshot.text,
            "mentions" to snapshot.mentions.map { Json.obj("path" to it.path, "kind" to it.kind) },
            "quotes" to snapshot.quotes,
        ).toString()
    }

    fun decodeDraft(raw: String): ComposerDraftSnapshot {
        if (raw.isBlank()) return ComposerDraftSnapshot()
        val obj = Json.parseObject(raw)
        if (obj != null && (obj.has("text") || obj.has("mentions") || obj.has("quotes"))) {
            val mentions = obj.arr("mentions").objects().mapNotNull { entry ->
                val path = entry.str("path")
                if (path.isBlank()) null else WorkspaceEntry(path, if (entry.str("kind", "file") == "dir") "dir" else "file")
            }
            return ComposerDraftSnapshot(obj.str("text"), mentions, obj.strList("quotes"))
        }
        return ComposerDraftSnapshot(text = raw)
    }
}

/** Persisted composer draft snapshot (text, mentions, quotes). */
data class ComposerDraftSnapshot(
    val text: String = "",
    val mentions: List<com.xgrass.chat.data.WorkspaceEntry> = emptyList(),
    val quotes: List<String> = emptyList(),
) {
    val isEmpty: Boolean get() = text.isEmpty() && mentions.isEmpty() && quotes.isEmpty()
}

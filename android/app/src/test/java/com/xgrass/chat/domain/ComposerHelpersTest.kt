package com.xgrass.chat.domain

import com.xgrass.chat.data.AttachmentRef
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ComposerHelpersTest {
    @Test
    fun slashMenuStaysOpenWhileDraftStartsWithACommandToken() {
        assertEquals("", ComposerCommands.slashQuery("/"))
        assertEquals("rev", ComposerCommands.slashQuery("/rev"))
        assertEquals("review", ComposerCommands.slashQuery("/review the diff"))
        assertEquals("plan", ComposerCommands.slashQuery("/plan 改一下2D版本的那个"))
        assertNull(ComposerCommands.slashQuery("/usr/bin"))
        assertNull(ComposerCommands.slashQuery("hello /rev"))
        assertNull(ComposerCommands.slashQuery("https://example.com"))
        assertEquals("改一下", ComposerCommands.stripSlashToken("/plan 改一下"))
        assertEquals("", ComposerCommands.stripSlashToken("/agent"))
    }

    @Test
    fun builtinCommandsFilterAndModeParsingMatchDesktop() {
        assertEquals(listOf("plan", "agent", "compact"), ComposerCommands.filterBuiltinCommands("").map { it.name })
        assertEquals(listOf("plan"), ComposerCommands.filterBuiltinCommands("pl").map { it.name })
        assertEquals(ModeCommand(active = true, text = ""), ComposerCommands.parseModeCommand("/plan"))
        assertEquals(ModeCommand(active = false, text = ""), ComposerCommands.parseModeCommand("/plan off"))
        assertEquals(ModeCommand(active = true, text = "fix it"), ComposerCommands.parseModeCommand("/plan fix it"))
        assertEquals(ModeCommand(active = false, text = ""), ComposerCommands.parseModeCommand("/agent"))
        assertNull(ComposerCommands.parseModeCommand("/agent extra"))
        assertNull(ComposerCommands.parseModeCommand("hello"))
        assertEquals(CompactCommand(usage = false), ComposerCommands.parseCompactCommand("/compact"))
        assertEquals(CompactCommand(usage = true), ComposerCommands.parseCompactCommand("/compact now"))
        assertNull(ComposerCommands.parseCompactCommand("/plan"))
        assertTrue(ComposerCommands.isComposerCommand("/plan hi"))
        assertFalse(ComposerCommands.isComposerCommand("plain text"))
    }

    @Test
    fun mentionQueryOnlyOpensAfterWhitespaceAndStopsAtSpace() {
        assertEquals(MentionQuery(0, 4, "src"), ComposerCommands.mentionQuery("@src", 4))
        assertEquals(MentionQuery(5, 12, "src/ma"), ComposerCommands.mentionQuery("look @src/ma", 12))
        assertEquals(MentionQuery(5, 12, "src"), ComposerCommands.mentionQuery("look @src/ma", 9))
        assertNull(ComposerCommands.mentionQuery("mail a@b.com", 12))
        assertNull(ComposerCommands.mentionQuery("look @src done", 14))
        assertNull(ComposerCommands.mentionQuery("", 0))
    }

    @Test
    fun strippingMentionCollapsesSpacesAndStartsOver() {
        val middle = ComposerCommands.mentionQuery("see @cr now", 7)!!
        assertEquals(StrippedMention("see now", 3), ComposerCommands.stripMentionQuery("see @cr now", middle))
        val start = ComposerCommands.mentionQuery("@src", 4)!!
        assertEquals(StrippedMention("", 0), ComposerCommands.stripMentionQuery("@src", start))
        val end = ComposerCommands.mentionQuery("look @src", 9)!!
        assertEquals(StrippedMention("look", 4), ComposerCommands.stripMentionQuery("look @src", end))
    }

    @Test
    fun quotesPrependBlockquotesBeforeDraftBody() {
        assertEquals("> one\n> two", ComposerCommands.formatQuoteText("one\r\ntwo"))
        assertEquals("plain", ComposerCommands.formatBodyWithQuotes(emptyList(), "plain"))
        assertEquals("> quoted", ComposerCommands.formatBodyWithQuotes(listOf("quoted"), "  "))
        assertEquals("> q1\n\n> q2\n\nbody", ComposerCommands.formatBodyWithQuotes(listOf("q1", "q2"), " body "))
    }

    @Test
    fun draftKeysAreIsolatedPerNodeAndTask() {
        assertEquals("chat:node-a", ComposerCommands.chatComposerDraftKey("node-a"))
        assertEquals("task:node-a:7", ComposerCommands.taskComposerDraftKey("node-a", 7))
    }

    @Test
    fun draftSnapshotRoundTripsJsonAndFallsBackToPlainText() {
        val snapshot = ComposerDraftSnapshot("hello", quotes = listOf("q"))
        val raw = ComposerCommands.encodeDraft(snapshot)
        assertEquals("hello", ComposerCommands.decodeDraft(raw).text)
        assertEquals(listOf("q"), ComposerCommands.decodeDraft(raw).quotes)
        assertEquals("plain leftover", ComposerCommands.decodeDraft("plain leftover").text)
        assertTrue(ComposerCommands.encodeDraft(ComposerDraftSnapshot()).isEmpty())
    }

    @Test
    fun filterSkillsDropsDisabledAndMatchesPrefix() {
        val skills = listOf(
            ComposerSkill("review", "Review the diff"),
            ComposerSkill("plan", "User-only skill", disableModelInvocation = true),
            ComposerSkill("release", "Ship it"),
        )
        assertEquals(listOf("review", "release"), ComposerCommands.filterSkills(skills, "").map { it.name })
        assertEquals(listOf("review"), ComposerCommands.filterSkills(skills, "rev").map { it.name })
    }

    @Test
    fun turnJumpListsUserTurns() {
        val items = turnJumpItems(
            listOf(
                UserEntry("u1", "hello", 1),
                AssistantEntry(id = "a1", timestamp = 2),
                UserEntry("u2", "  ", 3, attachments = listOf(AttachmentRef("a.png", "a.png", 1))),
            ),
        )
        assertEquals(listOf("u1", "u2"), items.map { it.id })
        assertEquals(listOf(1, 2), items.map { it.index })
        assertEquals("hello", items[0].preview)
        assertEquals("（附件）", items[1].preview)
    }
}

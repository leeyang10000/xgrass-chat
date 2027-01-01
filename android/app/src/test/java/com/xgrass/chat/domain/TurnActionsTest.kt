package com.xgrass.chat.domain

import com.xgrass.chat.data.Citation
import com.xgrass.chat.data.TaskReportCard
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TurnActionsTest {
    private fun user(id: String, text: String = "question") = UserEntry(id, text, 1L)
    private fun assistant(
        id: String,
        text: String = "",
        live: Boolean = false,
        finalized: Boolean = true,
        thinking: String = "",
        tools: List<ToolUi> = emptyList(),
        reports: List<TaskReportCard> = emptyList(),
        error: String? = null,
        stopReason: String = "stop",
        durationMs: Long = 0,
    ) = AssistantEntry(
        id = id,
        timestamp = 2L,
        thinking = thinking,
        text = text,
        tools = tools,
        taskReports = reports,
        error = error,
        stopReason = stopReason,
        durationMs = durationMs,
        live = live,
        finalized = finalized,
    )

    private fun report(taskId: Int = 7) = TaskReportCard(
        taskId = taskId, subAgentName = "worker", task = "do work", title = "Title",
        status = "completed", summary = "report summary",
    )

    @Test
    fun copyTextJoinsReplyAndTaskReportTitle() {
        val entry = assistant("a", text = "hello", reports = listOf(report()))
        val copied = entry.copyText()
        assertTrue(copied.contains("hello"))
        assertTrue(copied.contains("Title"))
        assertTrue(copied.contains("report summary"))
    }

    @Test
    fun adjacentTurnsAttachOneRowToEachLastBody() {
        val entries = listOf(
            user("u1"),
            assistant("a1", "first answer"),
            user("u2"),
            assistant("a2", "second answer"),
        )
        val footers = deriveTurnFooters(entries)
        assertEquals(setOf("a1", "a2"), footers.keys)
        assertEquals("first answer", footers.getValue("a1").text)
        assertEquals("second answer", footers.getValue("a2").text)
    }

    @Test
    fun streamingTurnHidesActionsButCompletedHistoricalTurnsKeepTheirs() {
        val entries = listOf(
            user("u1"),
            assistant("a1", "complete", finalized = true),
            user("u2"),
            assistant("a2", "still streaming", live = true, finalized = false),
        )
        val footers = deriveTurnFooters(entries)
        assertEquals(setOf("a1"), footers.keys)
        assertFalse(footers.containsKey("a2"))
    }

    @Test
    fun historyReplayWithoutFinalizedFlagStillWorks() {
        val entries = listOf(user("u"), assistant("a", "history body", finalized = false))
        val footers = deriveTurnFooters(entries)
        assertTrue(footers.containsKey("a"))
    }

    @Test
    fun multipleAssistantSegmentsInOneTurnAttachOnlyToLastBody() {
        val entries = listOf(
            user("u"),
            assistant("a1", "first segment"),
            assistant("a2", "second segment"),
        )
        val footers = deriveTurnFooters(entries)
        assertEquals(setOf("a2"), footers.keys)
        assertEquals("second segment", footers.getValue("a2").text)
    }

    @Test
    fun pureCardsToolsAndEmptyTextAreNeverTargets() {
        val entries = listOf(
            user("u1"),
            assistant("a1", text = "", tools = listOf(ToolUi("t", "bash", content = "ls"))),
            user("u2"),
            assistant("a2", text = ""),
        )
        assertTrue(deriveTurnFooters(entries).isEmpty())
    }

    @Test
    fun pureErrorHasNoActionsButAbortedTextRemainsCopyable() {
        val errorOnly = listOf(user("u1"), assistant("a1", error = "boom", stopReason = "error"))
        assertTrue(deriveTurnFooters(errorOnly).isEmpty())

        val aborted = listOf(
            user("u"),
            assistant("a", "partial useful answer", error = "aborted", stopReason = "aborted"),
        )
        val target = deriveTurnFooters(aborted).getValue("a")
        assertEquals("partial useful answer", target.text)
    }

    @Test
    fun trailingTaskReportReminderOrCompactDoesNotStealActions() {
        val entries = listOf(
            user("u"),
            assistant("body", "main answer"),
            assistant("report", "report summary", reports = listOf(report())),
            ReminderEntry("r", com.xgrass.chat.data.ScheduleRecord("s", "提醒", "p"), 1L, "p"),
            CompactEntry("c", 1L, count = 3, summary = "summary"),
        )
        val footers = deriveTurnFooters(entries)
        assertEquals(setOf("body"), footers.keys)
        assertEquals("main answer", footers.getValue("body").text)
        assertFalse(footers.containsKey("report"))
    }

    @Test
    fun reportOnlyTurnHasCopyAndTimestampEvenWithALiveSibling() {
        val entries = listOf(user("u"), assistant("report", reports = listOf(report())), assistant("live", live = true))
        val footer = deriveTurnFooters(entries).values.single()
        assertEquals("Title\n\nreport summary", footer.text)
        assertEquals(2L, footer.timestamp)
    }

    @Test
    fun paginatedHalfTurnStillHasSingleTarget() {
        // Older page starts mid-turn (no user message), current page continues it.
        val entries = listOf(
            assistant("a1", "older half"),
            assistant("a2", "newer half"),
            user("u2"),
            assistant("a3", "next turn"),
        )
        val footers = deriveTurnFooters(entries)
        assertEquals(setOf("a2", "a3"), footers.keys)
        assertEquals(2, footers.size)
    }

    @Test
    fun footnoteUsesOnlyMeasuredDurationAndRealToolSteps() {
        val entries = listOf(
            user("u"),
            assistant(
                "a",
                "answer",
                durationMs = 2540,
                thinking = "plan",
                tools = listOf(
                    ToolUi("t1", "bash"),
                    ToolUi("t2", "read"),
                    ToolUi("t3", "job"),
                ),
            ),
        )
        val target = deriveTurnFooters(entries).getValue("a")
        assertEquals(2540L, target.durationMs)
        assertEquals(2, target.toolSteps)
        assertTrue(target.hasProcess)
        assertEquals("2.5 秒 · 2 步", turnFootnoteLabel(target.durationMs, target.toolSteps, "zh"))
        assertEquals("2.5s · 2 steps", turnFootnoteLabel(target.durationMs, target.toolSteps, "en"))
    }

    @Test
    fun noMeasuredDataProducesEmptyFootnoteLabel() {
        assertEquals("", turnFootnoteLabel(0, 0, "zh"))
        assertNull(deriveTurnFooters(listOf(user("u"), assistant("a", "", live = false))).getValueOrNull("a"))
    }

    @Test
    fun formatDurationNeverEstimatesFromText() {
        assertEquals("", formatTurnDuration(0))
        assertEquals("850 毫秒", formatTurnDuration(850))
        assertEquals("1.2 秒", formatTurnDuration(1200))
        assertEquals("1 分 5 秒", formatTurnDuration(65_000))
        assertEquals("1m 5s", formatTurnDuration(65_000, "en"))
    }

    @Test
    fun lastTurnStartsAtTheLatestUserPrompt() {
        val entries = listOf(
            user("u1"),
            assistant("a1", "first"),
            user("u2"),
            assistant("a2", "second"),
            assistant("a3", "same turn"),
        )
        assertEquals(2, lastTurnStartIndex(entries))
        assertEquals(0, lastTurnStartIndex(listOf(assistant("a", "orphan"))))
        assertEquals(0, lastTurnStartIndex(emptyList()))
        assertEquals(0, lastTurnStartIndex(listOf(user("u"), assistant("a", "reply"))))
        assertEquals(
            2,
            lastTurnStartIndex(
                listOf(
                    user("u1"),
                    CompactEntry("c", 1L, count = 3),
                    user("u2"),
                    assistant("a", "after compact"),
                ),
            ),
        )
    }

    @Test
    fun lastUserEntryIndexDistinguishesStaleAssistants() {
        val entries = listOf(
            user("u1"),
            assistant("a1", "old reply"),
            user("u2"),
            assistant("a2", "current reply"),
            ReminderEntry("r", com.xgrass.chat.data.ScheduleRecord("s", "提醒", "p"), 1L, "p"),
            CompactEntry("c", 1L, count = 1, summary = "summary"),
        )
        assertEquals(2, lastUserEntryIndex(entries))
        assertTrue(entries.indices.filter { it < lastUserEntryIndex(entries) }.contains(1))
        assertEquals(-1, lastUserEntryIndex(listOf(assistant("a", "orphan"))))
        assertEquals(-1, lastUserEntryIndex(emptyList()))
    }

    @Test
    fun lastTurnHiddenOnlyWhenTheRoundLeavesTheViewport() {
        assertFalse(
            lastTurnHidden(
                turnStart = 2,
                lastIndex = 3,
                viewportStart = 0,
                viewportEnd = 700,
                visible = listOf(
                    TimelineItemBounds(index = 2, offset = -80, size = 200),
                    TimelineItemBounds(index = 3, offset = 120, size = 900),
                ),
            ),
        )
        assertFalse(
            lastTurnHidden(
                turnStart = 2,
                lastIndex = 3,
                viewportStart = 0,
                viewportEnd = 700,
                visible = listOf(TimelineItemBounds(index = 2, offset = 600, size = 120)),
            ),
        )
        assertTrue(
            lastTurnHidden(
                turnStart = 2,
                lastIndex = 3,
                viewportStart = 0,
                viewportEnd = 700,
                visible = listOf(TimelineItemBounds(index = 0, offset = 0, size = 200)),
            ),
        )
        assertTrue(
            lastTurnHidden(
                turnStart = 2,
                lastIndex = 3,
                viewportStart = 0,
                viewportEnd = 700,
                visible = listOf(TimelineItemBounds(index = 3, offset = 700, size = 400)),
            ),
        )
    }

    private fun <K, V> Map<K, V>.getValueOrNull(key: K): V? = this[key]


    @Test
    fun footerCopyStripsCitationProtocolsButKeepsBodyAndOtherMarkdown() {
        val entry = assistant(
            id = "a",
            text = "- Fact [](cite:t17:1,3) and `arr[1]`.\n- No source.",
            reports = listOf(
                TaskReportCard(
                    taskId = 17,
                    title = "Report",
                    summary = "- Point [](cite:t17:2)",
                    citations = listOf(Citation(1, "web", url = "https://a.test/1")),
                ),
            ),
        )
        val footer = deriveTurnFooters(listOf(user("u"), entry)).getValue("a")
        assertEquals(
            "- Fact  and `arr[1]`.\n- No source.",
            footer.text.lines().take(2).joinToString("\n"),
        )
        assertFalse(footer.text.contains("cite:"))
        assertEquals(true, footer.text.contains("Report"))
        assertEquals(true, footer.text.contains("- Point"))
    }
}

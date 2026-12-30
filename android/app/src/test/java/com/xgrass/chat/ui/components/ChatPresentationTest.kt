package com.xgrass.chat.ui.components

import com.google.gson.JsonObject
import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.domain.AssistantEntry
import com.xgrass.chat.domain.JobEntry
import com.xgrass.chat.domain.ProcessCountBuckets
import com.xgrass.chat.domain.ToolUi
import com.xgrass.chat.domain.liveRunningTitle
import com.xgrass.chat.domain.runningStatusDuration
import com.xgrass.chat.domain.runningStatusLabel
import com.xgrass.chat.ui.TimelineRowKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ChatPresentationTest {
    private val entry = AssistantEntry("turn", 1L)

    @Test
    fun bodyAndTaskCardsDetermineSpacingEvenWhenTheyHaveProcessSteps() {
        val thought = entry.copy(thinking = "thinking")
        assertEquals(TimelineRowKind.AssistantProcess, rowKind(thought))
        assertEquals(TimelineRowKind.AssistantBody, rowKind(thought.copy(text = "answer")))
        assertEquals(TimelineRowKind.TaskOrReport, rowKind(thought.copy(taskCards = listOf(TaskCard(taskId = 4)))))
        assertEquals(TimelineRowKind.AssistantProcess, rowKind(JobEntry("job", "build", "running", null, 0)))
    }

    @Test
    fun liveProcessUsesRunningToolsAndSettledStatusUsesStopReason() {
        val live = entry.copy(live = true, thinkingRunning = true, tools = listOf(ToolUi("1", "read")))
        assertEquals("Thinking", processStatus(live, "en"))
        assertEquals("正在执行", processStatus(live.copy(tools = listOf(ToolUi("2", "bash", running = true))), "zh"))
        assertEquals("已暂停", processStatus(entry.copy(stopReason = "interrupted", error = "stopped"), "zh"))
        assertEquals("正在处理", processStatus(entry.copy(live = true, stopReason = "interrupted"), "zh"))
        assertEquals("Completed 500ms", processStatus(entry.copy(durationMs = 500), "en"))
        assertEquals("已完成 12s", processStatus(entry.copy(durationMs = 12_000), "zh"))
        assertEquals("Failed", processStatus(entry.copy(error = "failed"), "en"))
        assertEquals("last", thinkingPreview("first\nlast\n  ", running = true))
        assertEquals("first", thinkingPreview("first\nlast\n", running = false))
    }

    @Test
    fun liveTailMatchesTauriThinkingStatus() {
        val live = entry.copy(live = true, timestamp = 1_000L)
        assertEquals("正在思考", liveRunningTitle(live, "zh"))
        assertEquals("Analyzing request", liveRunningTitle(live, "en"))
        assertEquals("正在运行", liveRunningTitle(live.copy(tools = listOf(ToolUi("1", "bash", running = true))), "zh"))
        assertEquals(
            "已访问网页，正在思考下一步",
            liveRunningTitle(live.copy(tools = listOf(ToolUi("2", "web_fetch"))), "zh"),
        )
        assertEquals("正在思考 2s ···", runningStatusLabel(live, now = 3_000L, locale = "zh"))
        assertEquals("1s", runningStatusDuration(startedAt = 5_000L, now = 5_200L))
    }

    @Test
    fun liveAndMergedHistoryCountsUseTheSameCategories() {
        val names = listOf("read_image", "read_file", "apply_patch", "pwsh", "web_fetch", "job")
        val live = entry.copy(thinking = "thinking", tools = names.map { ToolUi(it, it) })
        val buckets = ProcessCountBuckets(thoughts = 1, reads = 2, edits = 1, commands = 1, tools = 1)
        val history = entry.copy(processCounts = buckets, processSummary = buckets.formatted())
        assertEquals("+ 1 command, 1 edit, 1 thought, 2 reads, 1 tool", processCounts(live, true))
        assertEquals("+ 1 条命令，1 次修改，1 次思考，2 次读取，1 个工具", processCounts(history, false))
        assertEquals("+ 1 command, 1 edit, 1 thought, 2 reads, 1 tool", processCounts(history, true))
        assertEquals("", processCounts(entry, false))
    }

    @Test
    fun processStepPrefersDescriptionAndDisplaysPortableFileNames() {
        val args = JsonObject().apply {
            addProperty("description", "Compile app")
            addProperty("command", "gradle build\nnext")
            addProperty("filePath", "C:\\src\\app.kt")
        }
        val command = ToolUi("1", "bash", args = args)
        assertEquals("Compile app", processToolSummary(command))
        assertEquals("Editing app.kt", processToolTitle(command.copy(name = "edit", running = true), true))
        assertEquals("app.kt", processToolSummary(command.copy(name = "write")))
    }

    @Test
    fun collapseThresholdsMatchVisibleContent() {
        assertFalse(composerShowsExpand(2, false))
        assertTrue(composerShowsExpand(3, false))
        assertTrue(composerShowsExpand(1, true))
        assertFalse(isCollapsibleSummary("one\ntwo\nthree\nfour\n"))
        assertTrue(isCollapsibleSummary("one\ntwo\nthree\nfour\nfive"))
        assertFalse(isCollapsibleSummary("x".repeat(160)))
        assertTrue(isCollapsibleSummary("x".repeat(161)))
        assertFalse(showsCodeFade("one\ntwo"))
        assertTrue(showsCodeFade("one\ntwo\nthree"))
        val code = splitChatMarkdown("```txt\r\nhello\r\n```\r\n").single() as ChatMarkdownSegment.Code
        assertTrue(code.closed)
        assertEquals("hello\n", code.code)
    }

    @Test
    fun thumbnailsScaleDownBeforeDecodingEvenForPanoramas() {
        assertEquals(1, thumbnailSampleSize(80, 80, 132))
        assertEquals(8, thumbnailSampleSize(4000, 3000, 400))
        assertEquals(32, thumbnailSampleSize(200, 8192, 256))
    }
}

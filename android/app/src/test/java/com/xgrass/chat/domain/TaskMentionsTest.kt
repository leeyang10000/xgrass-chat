package com.xgrass.chat.domain

import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.data.TaskReportCard
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TaskMentionsTest {
    private val researcher = TaskMentionRef(
        taskId = 13,
        subAgentName = "researcher",
        task = "look up prices",
        status = "running",
        subAgentId = 2,
    )

    @Test
    fun splitHighlightsTaskHashAndAgentName() {
        val parts = splitTaskMentions("已派发 任务 #13 去查价", listOf(researcher))
        assertEquals(3, parts.size)
        assertEquals(TaskMentionPart.Text("已派发 "), parts[0])
        assertTrue(parts[1] is TaskMentionPart.Task)
        assertEquals("researcher", (parts[1] as TaskMentionPart.Task).task.subAgentName)
        assertEquals(TaskMentionPart.Text(" 去查价"), parts[2])
        val english = splitTaskMentions("See Task #13 next.", listOf(researcher))
        assertTrue(english[1] is TaskMentionPart.Task)
    }

    @Test
    fun trailingAgentNameIsConsumedSoTheChipIsNotDuplicated() {
        val parts = splitTaskMentions("已创建 任务 #13 · researcher，正在处理。", listOf(researcher))
        assertEquals(3, parts.size)
        assertEquals(TaskMentionPart.Text("已创建 "), parts[0])
        assertTrue(parts[1] is TaskMentionPart.Task)
        assertEquals(TaskMentionPart.Text("，正在处理。"), parts[2])
        val bullet = splitTaskMentions("已创建 任务 #13 • researcher。", listOf(researcher))
        assertEquals(TaskMentionPart.Text("。"), bullet[2])
    }

    @Test
    fun bareHashOnlyMatchesAKnownTask() {
        val parts = splitTaskMentions("follow #13 not #99 or ##13", listOf(researcher))
        val tasks = parts.filterIsInstance<TaskMentionPart.Task>()
        assertEquals(1, tasks.size)
        assertEquals(13, tasks[0].task.taskId)
    }

    @Test
    fun mentionedIdsCoverCardsAndReports() {
        val tasks = taskMentionsFromEntry(
            listOf(
                TaskCard(
                    taskId = 13,
                    subAgentId = 2,
                    subAgentName = "researcher",
                    classId = 1,
                    className = "general",
                    task = "look up",
                    status = "running",
                ),
            ),
            listOf(
                TaskReportCard(
                    taskId = 8,
                    subAgentName = "writer",
                    task = "draft",
                    summary = "done",
                    status = "completed",
                ),
            ),
        )
        assertEquals(listOf(13, 8), tasks.map { it.taskId })
        assertEquals(setOf(13), mentionedTaskIds("已创建 任务 #13", tasks))
    }

    @Test
    fun withTaskMentionMarkdownKeepsInlineCode() {
        val source = "任务 #13 · researcher 成品在 `guji.html`，已完成。"
        val md = withTaskMentionMarkdown(source, listOf(researcher), "zh")
        assertTrue(md.contains("[任务 #13 · researcher](xgrass-task://13)"))
        assertTrue(md.contains("`guji.html`"))
        assertEquals(source, withTaskMentionMarkdown(source, emptyList(), "zh"))
    }

    @Test
    fun mentionLabelUsesMiddleDotAndAgentName() {
        assertEquals("任务 #13 · researcher", taskMentionLabel(researcher, "zh"))
        assertEquals("Task #13 · researcher", taskMentionLabel(researcher, "en"))
        assertEquals("任务 #4", taskMentionLabel(TaskMentionRef(taskId = 4), "zh"))
    }

    @Test
    fun processDurationMatchesTauriWallClock() {
        assertEquals("", formatProcessDuration(0))
        assertEquals("500ms", formatProcessDuration(500))
        assertEquals("12s", formatProcessDuration(12_000))
        assertEquals("1m 5s", formatProcessDuration(65_000))
    }
}

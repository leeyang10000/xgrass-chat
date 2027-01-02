package com.xgrass.chat.ui.components

import com.google.gson.JsonObject
import com.google.gson.JsonParser
import com.xgrass.chat.data.ChatEvent
import com.xgrass.chat.data.CreatedTask
import com.xgrass.chat.data.HarnessError
import com.xgrass.chat.data.TaskCard
import com.xgrass.chat.data.TaskListPage
import com.xgrass.chat.data.TaskPreviewPayload
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class DrawerNewTaskTest {
    private val draft = TaskCard(taskId = 17, subAgentId = 3, title = "新任务", status = "draft")
    private val done = TaskCard(taskId = 12, task = "ship", status = "completed")

    private fun event(json: String): ChatEvent = ChatEvent.parse(JsonParser.parseString(json).asJsonObject)!!

    private fun agentEvent(fields: String) = event("""{"type":"subagent","agent":{"taskId":17,$fields}}""")

    @Test
    fun draftIsIdleAndNotCountedAsRunning() {
        assertEquals(DrawerTaskMark.Idle, drawerTaskMark("draft"))
        assertEquals(DrawerTaskMark.Running, drawerTaskMark("running"))
        assertEquals(DrawerTaskMark.Cancelled, drawerTaskMark("interrupted"))
        assertEquals("未开始", drawerTaskStatus("draft", en = false))
        assertEquals("Not started", drawerTaskStatus("draft", en = true))
        assertEquals("Waiting for you", drawerTaskStatus("waiting_user", en = true))
        assertEquals("Completed", drawerTaskStatus("completed", en = true))

        val tasks = listOf(draft, done)
        val summary = deriveDrawerTaskSummary(tasks, "", en = false, remoteTotal = 2)
        assertEquals(0, summary.running)
        assertEquals(2, summary.total)
        assertEquals(listOf(17), deriveDrawerTaskSummary(tasks, "not started", en = true, remoteTotal = 2).tasks.map { it.taskId })
        assertEquals(listOf(17), deriveDrawerTaskSummary(tasks, "未开始", en = false, remoteTotal = 2).tasks.map { it.taskId })
    }

    @Test
    fun rowTitlePrefersShortTitleThenFirstLine() {
        assertEquals("#17 新任务", drawerTaskTitle(draft))
        assertEquals("#12 Short", drawerTaskTitle(done.copy(title = "Short")))
        assertEquals("#12 one", drawerTaskTitle(done.copy(task = "\n one \ntwo")))
        assertEquals("#12", drawerTaskTitle(done.copy(task = "")))
    }

    @Test
    fun rowMetaAndSummaryMatchDesktopSidebar() {
        val zone = java.time.ZoneOffset.ofHours(8)
        val card = TaskCard.fromJson(JsonParser.parseString(
            """{"taskId":17,"subAgentName":"task","status":"completed","createdAt":"2027-01-02T16:44:54.441817+00:00"}""",
        ).asJsonObject)
        assertEquals("task · 已完成 · 1/3 00:44", drawerTaskMeta(card, en = false, zone = zone))
        assertEquals("Not started", drawerTaskMeta(draft, en = true, zone = zone))
        assertEquals("12/3 00:44", drawerTaskTime("1796229894000", zone))
        assertNull(drawerTaskTime("soon", zone))
        assertEquals("17 项", drawerSummaryLabel(0, 17, en = false))
        assertEquals("2 in progress", drawerSummaryLabel(2, 17, en = true))
    }

    @Test
    fun copyIsLocalized() {
        assertEquals("新建任务", newTaskLabel(false))
        assertEquals("New task", newTaskLabel(true))
        assertEquals("新任务", newTaskPlaceholder(false))
        assertEquals("New task", newTaskPlaceholder(true))
        assertEquals("新建任务失败", newTaskFailedLabel(false))
        assertEquals("Couldn't create task", newTaskFailedLabel(true))
    }

    @Test
    fun createdTaskIsInsertedOnceInNewestFirstOrder() {
        assertEquals(listOf(draft, done), mergeDrawerTask(listOf(done), draft))
        assertEquals(listOf(draft), mergeDrawerTask(emptyList(), draft))
        val renamed = draft.copy(title = "again")
        assertEquals(listOf(renamed, done), mergeDrawerTask(listOf(draft, done), renamed))
        val middle = draft.copy(taskId = 14)
        assertEquals(listOf(17, 14, 12), mergeDrawerTask(listOf(draft, done), middle).map { it.taskId })

        assertEquals(31, drawerTotalAfterCreate(listOf(done), 30, CreatedTask(draft)))
        assertEquals(30, drawerTotalAfterCreate(listOf(done), 30, CreatedTask(draft, reused = true)))
        assertEquals(30, drawerTotalAfterCreate(listOf(draft, done), 30, CreatedTask(draft)))
        assertEquals(1, drawerTotalAfterCreate(emptyList(), 0, CreatedTask(draft, reused = true)))
    }

    @Test
    fun refreshedFirstPageKeepsOlderRowsAndTheirCursor() {
        val older = TaskCard(taskId = 5, status = "completed")
        val current = TaskListPage(listOf(draft, done, older), hasMore = true, beforeId = 5, total = 40)
        val started = draft.copy(task = "写周报", title = "写周报", status = "running")
        val fresh = TaskListPage(listOf(started, done), hasMore = true, beforeId = 12, total = 40)
        val merged = mergeRefreshedDrawerPage(current, fresh)
        assertEquals(listOf(started, done, older), merged.tasks)
        assertEquals(5, merged.beforeId)
        assertTrue(merged.hasMore)

        val complete = mergeRefreshedDrawerPage(current, TaskListPage(listOf(started), beforeId = 17, total = 1))
        assertEquals(listOf(started), complete.tasks)
        assertFalse(complete.hasMore)

        val fromEmpty = mergeRefreshedDrawerPage(TaskListPage(), TaskListPage(listOf(done), beforeId = 12, total = 1))
        assertEquals(listOf(done), fromEmpty.tasks)
        assertEquals(12, fromEmpty.beforeId)
    }

    @Test
    fun createOutcomesRespectConnectionAndCancellation() = runBlocking {
        val opened = ArrayList<Int>()
        var failures = 0
        var current = true
        suspend fun run(create: suspend () -> CreatedTask) = createDrawerTask(
            create = create,
            isCurrent = { current },
            onCreated = { opened.add(it.task.taskId) },
            onFailed = { failures++ },
        )

        run { CreatedTask(draft) }
        assertEquals(listOf(17), opened)

        run { throw HarnessError("missing", status = 404) }
        assertEquals(1, failures)

        run { throw HarnessError("stale", stale = true) }
        assertEquals(1, failures)

        try {
            run { throw CancellationException("cancelled") }
            fail("cancellation must propagate")
        } catch (_: CancellationException) {
        }
        assertEquals(1, failures)

        run { current = false; CreatedTask(draft) }
        current = true
        run { current = false; throw HarnessError("late") }
        assertEquals(listOf(17), opened)
        assertEquals(1, failures)
    }

    @Test
    fun liveEventsStartAWatchedDraft() {
        val watch = DrawerDraftWatch()
        val tasks = listOf(draft, done)
        watch.observe(tasks)
        assertFalse(watch.isEmpty)

        assertNull(watch.onEvent(tasks, agentEvent("\"event\":\"mode\",\"status\":\"sleeping\",\"active\":true")))
        assertNull(watch.onEvent(tasks, agentEvent("\"event\":\"mode\",\"status\":\"draft\",\"active\":true")))
        assertNull(watch.onEvent(tasks, event("""{"type":"subagent","agent":{"taskId":12,"event":"turn-start","status":"working"}}""")))

        val update = requireNotNull(watch.onEvent(tasks, agentEvent("\"event\":\"message\",\"status\":\"working\",\"subAgentId\":4,\"childId\":\"s1\",\"text\":\"写周报\\n汇总本周\"")))
        assertTrue(update.refresh)
        val row = update.tasks.first()
        assertEquals("running", row.status)
        assertEquals("写周报", row.title)
        assertEquals("写周报\n汇总本周", row.task)
        assertEquals(4, row.subAgentId)
        assertEquals("s1", row.sessionId)
        assertEquals(1, deriveDrawerTaskSummary(update.tasks, "", en = false, remoteTotal = 2).running)

        assertNull(watch.onEvent(update.tasks, agentEvent("\"event\":\"text-delta\",\"status\":\"working\",\"text\":\"a\"")))
        val settled = requireNotNull(watch.onEvent(update.tasks, event("""{"type":"subagent-settled","agent":{"taskId":17,"stopReason":"completed"}}""")))
        assertTrue(settled.refresh)
        assertSame(update.tasks, settled.tasks)
    }

    @Test
    fun startWithoutTextIsFilledByTheFollowingMessage() {
        val watch = DrawerDraftWatch()
        watch.observe(listOf(draft))
        val announced = requireNotNull(watch.onEvent(listOf(draft), agentEvent("\"status\":\"working\"")))
        assertEquals("running", announced.tasks.single().status)
        assertEquals("新任务", announced.tasks.single().title)
        val filled = requireNotNull(watch.onEvent(announced.tasks, agentEvent("\"event\":\"message\",\"status\":\"working\",\"text\":\"fix lint\"")))
        assertEquals("fix lint", filled.tasks.single().title)
    }

    @Test
    fun unconfirmedStartSurvivesAnEarlyRefetch() {
        val watch = DrawerDraftWatch()
        watch.observe(listOf(draft))
        assertNull(watch.onSent(listOf(draft, done), 12, "again"))
        val local = requireNotNull(watch.onSent(listOf(draft), 17, "fix lint")).tasks

        val (early, pending) = watch.reconcile(listOf(draft))
        assertTrue(pending)
        assertEquals(local, early)

        val confirmed = draft.copy(task = "fix lint", title = "Fix lint", status = "running")
        val (late, stillPending) = watch.reconcile(listOf(confirmed))
        assertFalse(stillPending)
        assertEquals(listOf(confirmed), late)

        watch.onSent(listOf(draft), 17, "fix lint")
        assertEquals(listOf(draft) to false, watch.reconcile(listOf(draft), giveUp = true))
    }

    @Test
    fun draftsOutsideTheFirstPageUseMetadata() {
        val watch = DrawerDraftWatch()
        val tasks = listOf(draft, done)
        watch.observe(tasks)
        assertEquals(listOf(17), watch.uncovered(tasks, TaskListPage(listOf(done))))
        assertTrue(watch.uncovered(tasks, TaskListPage(tasks)).isEmpty())

        val meta = TaskPreviewPayload.fromJson(JsonObject())
            .copy(taskId = 17, taskText = "fix lint", title = "Fix", status = "running", subAgentName = "agent-4")
        val row = mergeDrawerTaskMeta(draft, meta, 4)
        assertEquals("Fix", row.title)
        assertEquals("running", row.status)
        assertEquals(4, row.subAgentId)
        assertEquals(draft, mergeDrawerTaskMeta(draft, meta.copy(taskId = 1), 4))
    }
}

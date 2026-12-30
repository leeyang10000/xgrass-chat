package com.xgrass.chat.domain

import com.google.gson.JsonParser
import com.xgrass.chat.data.ChatEvent
import com.xgrass.chat.data.HistoryPayload
import com.xgrass.chat.data.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ChatReducerTest {
    private fun event(json: String): ChatEvent = ChatEvent.parse(JsonParser.parseString(json).asJsonObject)!!

    private fun history(json: String): HistoryPayload = HistoryPayload.fromJson(JsonParser.parseString(json).asJsonObject)

    @Test
    fun mapsHistoryUsersAssistantsToolsPlansTasksCompactAndReminders() {
        val payload = history(
            """
            {
              "messages": [
                {"role":"compact","timestamp":1000,"count":12,"summary":"早先摘要"},
                {"role":"user","text":"整理周报","timestamp":2000,"plan":true,"attachments":[{"name":"记录.md","path":"/workspace/记录.md","size":42}]},
                {"role":"assistant","text":"","thinking":"先读文件","timestamp":3000,
                 "tools":[
                   {"id":"t1","name":"read","args":{"path":"周报.md"},"content":"...","details":null},
                   {"id":"t2","name":"todo_write","args":{},"content":"ok","details":{"todos":[{"id":"1","content":"读取记录","status":"completed"},{"id":"2","content":"合并条目","status":"in_progress"}]}},
                   {"id":"t3","name":"exit_plan_mode","args":{},"content":"ok","details":{"title":"整理周报","path":"/workspace/.xgrass-chat/plans/x.md","plan":"1. 读取工作记录"}},
                   {"id":"t4","name":"dispatch_task","args":{},"content":"ok","details":{"taskCards":[{"taskId":42,"subAgentId":2,"subAgentName":"资料整理助手","classId":1,"className":"文档整理","task":"汇总周报","status":"running"}]}}
                 ],"stopReason":"stop"},
                {"role":"assistant","text":"已完成。[1]","thinking":"","timestamp":4000,"tools":[],"stopReason":"stop"},
                {"role":"assistant","key":"report","text":"汇总结果","thinking":"","timestamp":5000,"tools":[],"stopReason":"stop",
                 "taskReport":{"taskId":41,"subAgentId":3,"subAgentName":"检查来源","task":"检查来源","title":"检查来源","summary":"共找到三份工作记录。","status":"completed"}},
                {"role":"user","text":"提醒内容","timestamp":6000,"reminder":{"scheduleId":"s1","title":"喝水","occurrenceAt":6000,"prompt":"该喝水了"}}
              ],
              "schedules": [{"id":"s1","title":"喝水","prompt":"该喝水了","rrule":"FREQ=DAILY","target":"this_session","frequency":"每天 09:00","timeZone":"Asia/Shanghai","createdAt":1,"updatedAt":1}]
            }
            """.trimIndent(),
        )
        val state = ChatReducer.fromHistory(payload, generation = 3)
        assertEquals(3, state.streamGeneration)
        assertTrue(state.entries[0] is CompactEntry)
        val user = state.entries[1] as UserEntry
        assertEquals("整理周报", user.text)
        assertTrue(user.plan)
        assertEquals("/workspace/记录.md", user.attachments.single().path)
        val assistant = state.entries[2] as AssistantEntry
        assertEquals(4, assistant.tools.size)
        assertEquals("先读文件", assistant.thinking)
        assertEquals("已完成。[1]", assistant.text)
        assertEquals("整理周报", assistant.planCards.single().title)
        assertEquals("已计划", "已计划".let { if (assistant.planCards.isNotEmpty()) it else "" })
        val todos = assistant.tools.first { it.name == "todo_write" }.todos
        assertEquals(2, todos.size)
        assertEquals("in_progress", todos[1].status)
        val card = assistant.taskCards.single()
        assertEquals(42, card.taskId)
        assertEquals("running", card.status)
        val report = state.entries[3] as AssistantEntry
        assertEquals(41, report.taskReports.single().taskId)
        assertEquals("", report.text)
        assertTrue(state.entries[4] is ReminderEntry)
        assertEquals("该喝水了", (state.entries[4] as ReminderEntry).prompt)
        assertEquals(1, state.schedules.size)
    }

    @Test
    fun streamConcatsChineseDeltasAndHandlesToolsApprovalsAndPlanReview() {
        var state = ChatState(streamGeneration = 1)
        state = ChatReducer.reduce(state, event("""{"type":"turn-start","turn":1}"""))
        assertTrue(state.busy)
        state = ChatReducer.reduce(state, event("""{"type":"thinking-start"}"""))
        state = ChatReducer.reduce(state, event("""{"type":"thinking-delta","delta":"先想"}"""))
        state = ChatReducer.reduce(state, event("""{"type":"thinking-delta","delta":"一步"}"""))
        state = ChatReducer.reduce(state, event("""{"type":"thinking-end"}"""))
        state = ChatReducer.reduce(state, event("""{"type":"text-delta","delta":"你"}"""))
        state = ChatReducer.reduce(state, event("""{"type":"text-delta","delta":"好"}"""))
        val live = state.entries.last() as AssistantEntry
        assertEquals("先想一步", live.thinking)
        assertEquals("你好", live.text)

        state = ChatReducer.reduce(state, event("""{"type":"tool-start","tool_call_id":"c1","tool_name":"read","args":{"path":"计划.md"}}"""))
        state = ChatReducer.reduce(state, event("""{"type":"tool-update","tool_call_id":"c1","tool_name":"read","args":{},"text":"读取中"}"""))
        state = ChatReducer.reduce(state, event("""{"type":"tool-end","tool_call_id":"c1","tool_name":"read","content":"# 计划","is_error":false,"details":{"todos":[{"id":"1","content":"核对节点","status":"completed"}]}}"""))
        val afterTool = state.entries.last() as AssistantEntry
        assertFalse(afterTool.tools.single().running)
        assertEquals("# 计划", afterTool.tools.single().content)
        assertEquals(1, state.todos.size)

        state = ChatReducer.reduce(state, event("""{"type":"approval-ask","request_id":"r1","tool_name":"bash","permissions":"execute","justification":"运行测试","command":"pnpm test","rememberable":true}"""))
        assertEquals("r1", state.approvals.single().requestId)
        assertEquals("pnpm test", state.approvals.single().command)
        state = ChatReducer.reduce(state, event("""{"type":"approval-dismiss","request_id":"r1"}"""))
        assertTrue(state.approvals.isEmpty())

        state = ChatReducer.reduce(state, event("""{"type":"question-ask","request_id":"q1","questions":[{"id":"fmt","question":"保存为什么格式？","options":[{"label":"Markdown"},{"label":"纯文本"}],"multi_select":false}]}"""))
        assertEquals("保存为什么格式？", state.questions.single().questions.single().question)
        state = ChatReducer.reduce(state, event("""{"type":"plan-review-ask","request_id":"p1","plan":"1. 读取工作记录\n2. 汇总","title":"整理周报"}"""))
        assertEquals("整理周报", state.planReviews.single().title)
        state = ChatReducer.reduce(state, event("""{"type":"mode","active":true,"pending":false}"""))
        assertTrue(state.planModeActive)
        state = ChatReducer.reduce(state, event("""{"type":"context","pressure_tokens":1200,"context_window":10000}"""))
        assertEquals(12, state.contextPercent)
    }

    @Test
    fun liveSnapshotHydratesAndDoneSettlesWithoutDuplicatingCompletedReplies() {
        var state = ChatReducer.reduce(ChatState(streamGeneration = 2), event("""{"type":"user","id":"u1","text":"看看工作区"}"""))
        assertEquals("u1", (state.entries.single() as UserEntry).serverId)
        // Duplicate user event from reconnect/history merge is ignored.
        state = ChatReducer.reduce(state, event("""{"type":"user","id":"u1","text":"看看工作区"}"""))
        assertEquals(1, state.entries.size)

        state = ChatReducer.reduce(
            state,
            event(
                """
                {"type":"live-snapshot","busy":true,"thinking":"检查中","text":"工作区里有两个文件","tools":[{"tool_call_id":"t1","tool_name":"read","args":{"path":"周报.md"},"content":"...","running":false}],
                 "approvals":[{"request_id":"a1","tool_name":"bash","permissions":"execute","justification":"运行","command":"ls"}],
                 "questions":[],"plan_reviews":[]}
                """.trimIndent(),
            ),
        )
        assertTrue(state.busy)
        assertEquals("a1", state.approvals.single().requestId)
        val hydrated = state.entries.last() as AssistantEntry
        assertTrue(hydrated.live)
        assertEquals("检查中", hydrated.thinking)
        assertEquals("工作区里有两个文件", hydrated.text)
        assertEquals(1, hydrated.tools.size)

        state = ChatReducer.reduce(state, event("""{"type":"done","duration_ms":1500,"pressure_tokens":300,"context_window":2000}"""))
        assertFalse(state.busy)
        assertTrue(state.approvals.isEmpty())
        val settled = state.entries.last() as AssistantEntry
        assertFalse(settled.live)
        assertEquals("stop", settled.stopReason)
        assertEquals(15, state.contextPercent)

        // Idle snapshot leaves transcript and approvals untouched.
        val idle = ChatReducer.reduce(state, event("""{"type":"live-snapshot","busy":false,"thinking":"","text":"","tools":[],"approvals":[],"questions":[],"plan_reviews":[]}"""))
        assertEquals(state.entries, idle.entries)
    }

    @Test
    fun optimisticUserMessageIsStampedByServerEventAndInterjectTurnSettlesPreviousLiveRow() {
        var state = ChatState(entries = listOf(UserEntry("local-1", "hi", 1)), streamGeneration = 1)
        state = ChatReducer.reduce(state, event("""{"type":"user","id":"u9","text":"hi"}"""))
        val user = state.entries.single() as UserEntry
        assertEquals("u9", user.serverId)
        state = ChatReducer.reduce(state, event("""{"type":"turn-start","turn":1}"""))
        state = ChatReducer.reduce(state, event("""{"type":"text-delta","delta":"first"}"""))
        state = ChatReducer.reduce(state, event("""{"type":"user","id":"u10","text":"补充要求"}"""))
        state = ChatReducer.reduce(state, event("""{"type":"turn-start","turn":2}"""))
        val assistants = state.entries.filterIsInstance<AssistantEntry>()
        assertEquals(2, assistants.size)
        assertFalse(assistants[0].live)
        assertTrue(assistants[0].finalized)
        assertTrue(assistants[1].live)
        assertEquals("first", assistants[0].text)
    }

    @Test
    fun userEventSettlesPreviousLiveThinkingRow() {
        var state = ChatState(streamGeneration = 1)
        state = ChatReducer.reduce(state, event("""{"type":"turn-start","turn":1}"""))
        state = ChatReducer.reduce(state, event("""{"type":"thinking-delta","delta":"old"}"""))
        state = ChatReducer.reduce(state, event("""{"type":"user","id":"u2","text":"next"}"""))
        val first = state.entries.filterIsInstance<AssistantEntry>().single()
        assertFalse(first.live)
        assertTrue(first.finalized)
        assertFalse(first.thinkingRunning)

        state = ChatReducer.reduce(state, event("""{"type":"thinking-start"}"""))
        val assistants = state.entries.filterIsInstance<AssistantEntry>()
        assertEquals(2, assistants.size)
        assertTrue(state.entries[1] is UserEntry)
        assertTrue(assistants[1].live)
        assertTrue(assistants[1].thinkingRunning)
        assertFalse(assistants[1].finalized)
    }

    @Test
    fun taskEventsUpdateCardsReportsAndRunningList() {
        var state = ChatReducer.reduce(
            ChatState(streamGeneration = 1),
            event("""{"type":"tool-end","tool_call_id":"d1","tool_name":"dispatch_task","content":"","is_error":false,"details":{"taskCard":{"taskId":42,"subAgentId":2,"subAgentName":"资料整理助手","classId":1,"className":"文档整理","task":"汇总周报","status":"running"}}}"""),
        )
        assertEquals(1, state.runningTasks.size)
        assertEquals(42, state.runningTasks.single().taskId)

        state = ChatReducer.reduce(state, event("""{"type":"subagent","agent":{"taskId":42,"name":"资料整理助手","status":"sleeping","event":"waiting-user","questions":[{"id":"q1","question":"保留日期吗？"}]}}"""))
        assertEquals("waiting_user", state.runningTasks.single().status)

        // Concurrent second task on the same stream stays isolated by taskId.
        state = ChatReducer.reduce(state, event("""{"type":"subagent","agent":{"taskId":43,"name":"检查来源","status":"working","event":"turn-start"}}"""))
        assertEquals(2, state.runningTasks.size)

        state = ChatReducer.reduce(state, event("""{"type":"subagent-settled","agent":{"taskId":42,"stopReason":"completed"}}"""))
        assertEquals(listOf(43), state.runningTasks.map { it.taskId })
        // History card remains available after leaving the running list.
        assertTrue(state.allTasks.any { it.taskId == 42 && it.status == "completed" })

        state = ChatReducer.reduce(
            state,
            event("""{"type":"subagent-report","summary":"共找到三份。","files":[{"path":"/workspace/汇总.md"}],"task_id":41,"task_report":{"taskId":41,"subAgentName":"检查来源","task":"检查来源","title":"检查来源","summary":"共找到三份。","status":"completed"}}"""),
        )
        val reportEntry = state.entries.last() as AssistantEntry
        assertEquals(41, reportEntry.taskReports.single().taskId)
        assertEquals("/workspace/汇总.md", reportEntry.presented.single().path)
        assertTrue(state.allTasks.any { it.taskId == 41 && it.status == "completed" })
    }

    @Test
    fun scheduleTriggerAddsReminderCardAndSchedules() {
        var state = ChatReducer.reduce(
            ChatState(streamGeneration = 1),
            event("""{"type":"schedule-trigger","occurrence_at":1790000000000,"schedule":{"id":"s1","title":"喝水","prompt":"该喝水了。","rrule":"FREQ=DAILY","target":"this_session","frequency":"每天 09:00","timeZone":"Asia/Shanghai"}}"""),
        )
        val reminder = state.entries.last() as ReminderEntry
        assertEquals("喝水", reminder.schedule.title)
        assertEquals("该喝水了。", reminder.prompt)
        assertEquals(1, state.schedules.size)
    }

    @Test
    fun composerDraftFillsTheLeadComposerWithoutAddingATurn() {
        val state = ChatReducer.reduce(
            ChatState(streamGeneration = 1),
            event("""{"type":"composer-draft","text":"  请根据需求创建一个自动化任务。  "}"""),
        )
        assertEquals("请根据需求创建一个自动化任务。", state.draft)
        assertTrue(state.entries.isEmpty())
        assertFalse(state.busy)
    }

    @Test
    fun consecutiveAssistantsAddProcessBucketsEvenWhenOutlineSeqsExist() {
        val payload = history(
            """
            {"messages":[
              {"role":"assistant","seq":1,"text":"a","timestamp":1,"process":{"thoughts":1,"reads":1,"pending":true}},
              {"role":"assistant","seq":2,"text":"b","timestamp":2,"process":{"commands":1,"pending":true}}
            ]}
            """.trimIndent(),
        )
        val state = ChatReducer.fromHistory(payload, generation = 1)
        val assistant = state.entries.filterIsInstance<AssistantEntry>().single()
        assertEquals(listOf(1, 2), assistant.processSeqs)
        assertEquals(1, assistant.processCounts.thoughts)
        assertEquals(1, assistant.processCounts.reads)
        assertEquals(1, assistant.processCounts.commands)
        assertEquals("+ 1 条命令，1 次思考，1 次读取", assistant.processSummary)
        assertEquals("a\nb", assistant.text)
        assertEquals(listOf("a", "b"), assistant.replyParts)
    }

    @Test
    fun trailingStopReportFoldsIntoDispatchTurnLikeTauri() {
        val payload = history(
            """
            {"messages":[
              {"role":"user","text":"go","timestamp":1},
              {"role":"assistant","text":"已创建 任务 #14 · cards，正在处理「修复BGM」。","timestamp":2,
               "tools":[{"id":"t1","name":"dispatch_task","args":{},"content":"ok",
                 "details":{"taskCards":[{"taskId":14,"subAgentName":"cards","task":"修复BGM","status":"running"}]}}]},
              {"role":"assistant","text":"任务 #14 已被停止。","timestamp":3,
               "taskReport":{"taskId":14,"subAgentName":"cards","task":"修复BGM","title":"修复BGM","summary":"stopped","status":"interrupted"}}
            ]}
            """.trimIndent(),
        )
        val state = ChatReducer.fromHistory(payload, generation = 1)
        val assistants = state.entries.filterIsInstance<AssistantEntry>()
        assertEquals(1, assistants.size)
        assertEquals("已创建 任务 #14 · cards，正在处理「修复BGM」。", assistants[0].text)
        assertEquals(14, assistants[0].taskCards.single().taskId)
        assertEquals(14, assistants[0].taskReports.single().taskId)
    }

    @Test
    fun reportLongTextThenShortAnswerKeepsOnlyTheShortBody() {
        val payload = history(
            """
            {"messages":[
              {"role":"assistant","text":"现在是早上。","timestamp":1},
              {"role":"assistant","text":"devicePixel 下的 320-1440 尺寸；Safari 音频解锁。","timestamp":2,
               "taskReport":{"taskId":13,"subAgentName":"cards","task":"fix","title":"fix",
                 "summary":"devicePixel 下的 320-1440 尺寸；Safari 音频解锁。","status":"completed"},
               "tools":[{"id":"p1","name":"present","args":{},"content":"ok",
                 "details":{"files":[{"path":"guji.html","description":"单文件"}]}}]},
              {"role":"assistant","text":"任务 #13 · cards 已完成，角色说话气泡不再排在底部输入框上方。","timestamp":3}
            ]}
            """.trimIndent(),
        )
        val assistants = ChatReducer.fromHistory(payload, generation = 1).entries.filterIsInstance<AssistantEntry>()
        assertEquals(2, assistants.size)
        assertEquals("现在是早上。", assistants[0].text)
        assertTrue(assistants[0].taskReports.isEmpty())
        assertEquals("任务 #13 · cards 已完成，角色说话气泡不再排在底部输入框上方。", assistants[1].text)
        assertEquals(13, assistants[1].taskReports.single().taskId)
        assertEquals("guji.html", assistants[1].presented.single().path)
        assertTrue(assistants[1].tools.none { it.name == "present" })
        assertFalse(assistants[1].text.contains("devicePixel"))
    }

    @Test
    fun reportOnlyThenShortAnswerFoldsIntoTheStopTurn() {
        val payload = history(
            """
            {"messages":[
              {"role":"assistant","text":"已创建 任务 #14","timestamp":1,
               "tools":[{"id":"d","name":"dispatch_task","details":{"taskCards":[{"taskId":14,"task":"fix","status":"running"}]}}]},
              {"role":"assistant","text":"","timestamp":2,
               "taskReport":{"taskId":14,"title":"fix","summary":"done","status":"interrupted"}},
              {"role":"assistant","text":"任务 #14 已被停止。","timestamp":3}
            ]}
            """.trimIndent(),
        )
        val assistants = ChatReducer.fromHistory(payload, generation = 1).entries.filterIsInstance<AssistantEntry>()
        assertEquals(2, assistants.size)
        assertEquals("已创建 任务 #14", assistants[0].text)
        assertEquals("任务 #14 已被停止。", assistants[1].text)
        assertEquals(14, assistants[1].taskReports.single().taskId)
    }
}

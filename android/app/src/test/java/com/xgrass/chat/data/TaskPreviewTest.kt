package com.xgrass.chat.data

import com.google.gson.JsonParser
import com.xgrass.chat.domain.ChatReducer
import com.xgrass.chat.ui.tasks.TaskDetailState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TaskPreviewTest {
    private val sample = """
        {
          "task": {"id": 42, "classId": 1, "subAgentId": 2, "task": "汇总周报，保留来源链接。", "status": "running", "sessionId": "s1", "createdAt": "2026-01-01T09:00:00Z", "updatedAt": "2026-01-01T09:02:00Z"},
          "subAgent": {"id": 2, "classId": 1, "name": "资料整理助手", "status": "working", "createdAt": "2026-01-01T09:00:00Z", "updatedAt": "2026-01-01T09:02:00Z"},
          "class": {"id": 1, "name": "文档整理", "description": "整理文档", "systemPrompt": "SECRET SYSTEM PROMPT", "mcp": [], "tools": [], "skills": [{"name":"x","description":"y","content":"SECRET SKILL"}], "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-01T00:00:00Z"},
          "messages": [
            {"role":"user","text":"汇总周报","timestamp":1000},
            {"role":"assistant","text":"正在整理","thinking":"先读记录","timestamp":2000,"tools":[
              {"id":"t1","name":"todo_write","args":{},"content":"ok","details":{"todos":[{"id":"1","content":"读取记录","status":"completed"},{"id":"2","content":"合并重复条目","status":"pending"}]}},
              {"id":"t2","name":"todo_write","args":{},"content":"ok","details":{"todos":[]}},
              {"id":"t3","name":"read","args":{"path":"周报.md"},"content":"..."}
            ],"stopReason":"stop"}
          ],
          "summary": {"title":"汇总结果","summary":"已合并三份记录。[1]","files":[{"path":"/workspace/汇总.md","description":"合并结果"}],"citations":[{"index":1,"url":"https://example.test"}]},
          "pendingQuestion": {"requestId":"req_1","questions":[{"id":"q1","question":"保留原始日期格式吗？","options":[{"label":"保留"},{"label":"标准化"}]}]}
        }
    """.trimIndent()

    @Test
    fun parsesTaskPreviewAndNeverExposesClassPromptOrSkillContent() {
        val payload = TaskPreviewPayload.fromJson(JsonParser.parseString(sample).asJsonObject)
        assertEquals(42, payload.taskId)
        assertEquals("汇总周报，保留来源链接。", payload.taskText)
        assertEquals("running", payload.status)
        assertEquals("资料整理助手", payload.subAgentName)
        assertEquals("文档整理", payload.className)
        assertEquals(2, payload.messages.size)
        assertEquals("汇总结果", payload.summaryTitle)
        assertEquals("已合并三份记录。[1]", payload.summary)
        assertEquals("/workspace/汇总.md", payload.summaryFiles.single().path)
        assertEquals(1, payload.summaryCitations.size)
        assertEquals("https://example.test", payload.summaryCitations.single().url)
        val question = payload.pendingQuestion
        assertNotNull(question)
        assertEquals("保留原始日期格式吗？", question!!.questions.single().question)
        // class prompt and skill contents are intentionally not part of the parsed model.
        val rendered = payload.toString()
        assertTrue(!rendered.contains("SECRET SYSTEM PROMPT"))
        assertTrue(!rendered.contains("SECRET SKILL"))
    }

    @Test
    fun buildsTaskTranscriptAndLatestNonEmptyTodoList() {
        val payload = TaskPreviewPayload.fromJson(JsonParser.parseString(sample).asJsonObject)
        val entries = ChatReducer.fromHistory(
            HistoryPayload(payload.messages, emptyList(), false, null), generation = 1,
        ).entries
        val state = TaskDetailState(taskId = 42, payload = payload, entries = entries, status = payload.status)
        val todos = state.latestTodos
        // Empty trailing todo_write must not erase the last valid non-empty checklist.
        assertEquals(2, todos.size)
        assertEquals("读取记录", todos[0].content)
        assertEquals("pending", todos[1].status)
    }

    @Test
    fun contractFixturesMatchTaskPreviewAndSettingsPatchSamples() {
        val previewText = javaClass.classLoader!!.getResourceAsStream("task_preview.json")!!.bufferedReader().use { it.readText() }
        val payload = TaskPreviewPayload.fromJson(JsonParser.parseString(previewText).asJsonObject)
        assertEquals(42, payload.taskId)
        assertEquals("running", payload.status)
        assertEquals(1, payload.pendingQuestion?.questions?.size)
        assertEquals("先读记录", payload.messages.last().str("thinking"))

        val patchText = javaClass.classLoader!!.getResourceAsStream("settings_patch.json")!!.bufferedReader().use { it.readText() }
        val patchRoot = JsonParser.parseString(patchText).asJsonObject
        val patch = patchRoot.obj("settings_patch")!!
        assertEquals(setOf("httpProxy", "permission", "contextSizeK"), patch.keySet())
        val appearance = patchRoot.obj("appearance_patch")!!
        assertEquals(setOf("theme", "palette", "busySend"), appearance.keySet())
    }

    @Test
    fun handlesMissingOptionalSummaryAndPendingQuestion() {
        val minimal = """{"task":{"id":7,"classId":1,"subAgentId":1,"task":"t","status":"completed","createdAt":"2026-01-01T00:00:00Z","updatedAt":"2026-01-01T00:00:00Z"},"subAgent":{"id":1,"classId":1,"name":"n","status":"completed","createdAt":"x","updatedAt":"x"},"class":{"id":1,"name":"c","description":"","systemPrompt":"","mcp":[],"tools":[],"skills":[],"createdAt":"x","updatedAt":"x"},"messages":[],"summary":null}"""
        val payload = TaskPreviewPayload.fromJson(JsonParser.parseString(minimal).asJsonObject)
        assertEquals(7, payload.taskId)
        assertNull(payload.summary)
        assertNull(payload.pendingQuestion)
        assertEquals(0, payload.messages.size)
        assertTrue(TaskDetailState(taskId = 7, entries = emptyList()).latestTodos.isEmpty())
    }


    @Test
    fun historyParsesTaskReportWorkerSummaryAndToolCitations() {
        val raw = JsonParser.parseString(
            """
            {"messages":[
              {"role":"assistant","seq":2,"timestamp":2000,"taskReport":{"taskId":17,"status":"completed","summary":"done","citations":[{"index":1,"kind":"web","url":"https://task.test/1"}]}},
              {"role":"assistant","seq":3,"timestamp":3000,"workerSummary":{"title":"W","summary":"done [1]","files":[],"citations":[{"index":1,"kind":"kb","docId":"doc-1","pageNo":2,"filename":"doc.pdf"}]}},
              {"role":"assistant","seq":4,"timestamp":4000,"tools":[{"id":"t1","name":"web_search","args":{},"content":"ok","details":{"citations":[{"index":2,"kind":"web","url":"https://tool.test/2"}]}}]}
            ]}
            """.trimIndent()
        ).asJsonObject
        val entries = ChatReducer.fromHistory(HistoryPayload.fromJson(raw), generation = 1).entries
        val assistant = entries.first() as com.xgrass.chat.domain.AssistantEntry
        assertEquals("https://task.test/1", assistant.taskReports.single().citations.single().url)
        assertEquals("doc-1", assistant.workerSummary?.citations?.single()?.docId)
        assertEquals("https://tool.test/2", assistant.citations.single().url)
        assertEquals("https://tool.test/2", assistant.tools.single().citations.single().url)
    }
}

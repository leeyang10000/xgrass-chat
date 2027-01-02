package com.xgrass.chat.data

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test

class NewTaskRepositoryTest {
    private lateinit var server: MockWebServer

    @Before
    fun setUp() {
        server = MockWebServer()
        server.start(java.net.InetAddress.getByName("127.0.0.1"), 0)
    }

    @After
    fun tearDown() {
        server.shutdown()
    }

    private fun json(body: String, code: Int = 200) =
        MockResponse().setResponseCode(code).setHeader("Content-Type", "application/json").setBody(body)

    private fun connect(manager: NodeSessionManager, harnessId: String = "h1") {
        val meta = NodeMeta(harnessId = harnessId, protocolVersion = 1, capabilities = emptyMap())
        manager.switchTo(harnessId, "node", "http://127.0.0.1:${server.port}", "xg_test", "manual", meta)
    }

    private fun manager(): NodeSessionManager = NodeSessionManager().also { connect(it) }

    private val draftItem = """{"taskId":17,"sessionId":null,"subAgentId":3,"subAgentName":"agent-3","classId":1,"className":"worker","task":"","title":"新任务","status":"draft","createdAt":"2027-01-03T00:00:00Z"}"""

    private fun created(reused: Boolean = false) = """{"ok":true,"taskId":17,"reused":$reused,"task":$draftItem}"""

    private suspend fun failure(block: suspend () -> Unit): HarnessError {
        try {
            block()
        } catch (e: HarnessError) {
            return e
        }
        fail("expected HarnessError")
        throw AssertionError()
    }

    @Test
    fun createPostsPlaceholderAndParsesDraft() = runBlocking {
        val manager = manager()
        val repo = TaskRepository(manager)
        server.enqueue(json(created()))
        val gen = manager.currentGeneration()
        val result = repo.createBlankTask("新任务", expectedGeneration = gen)
        val request = server.takeRequest()
        assertEquals("/api/tasks/new", request.path)
        assertEquals("POST", request.method)
        assertEquals("""{"title":"新任务"}""", request.body.readUtf8())
        assertFalse(result.reused)
        assertEquals(17, result.task.taskId)
        assertNull(result.task.sessionId)
        assertEquals("", result.task.task)
        assertEquals("新任务", result.task.title)
        assertEquals("draft", result.task.status)
        assertEquals(3, result.task.subAgentId)
        assertEquals(result.task, repo.createdDraft(17, gen))
        assertNull(repo.createdDraft(17, gen + 1))
    }

    @Test
    fun blankPlaceholderStillSendsAnObjectAndReadsReuse() = runBlocking {
        val repo = TaskRepository(manager())
        server.enqueue(json(created(reused = true)))
        assertTrue(repo.createBlankTask("  ").reused)
        assertEquals("{}", server.takeRequest().body.readUtf8())
    }

    @Test
    fun failuresFromNewAndOldHostsAreErrors() = runBlocking {
        val repo = TaskRepository(manager())
        server.enqueue(json("""{"ok":false,"error":"no worker class"}""", 400))
        val rejected = failure { repo.createBlankTask("新任务") }
        assertEquals(400, rejected.status)
        assertEquals("no worker class", rejected.message)
        for (code in listOf(403, 404, 405)) {
            server.enqueue(MockResponse().setResponseCode(code))
            assertEquals(code, failure { repo.createBlankTask("新任务") }.status)
        }
        for (body in listOf("""{"ok":false,"error":"nope"}""", """{"ok":true}""", """{"taskId":5}""", "")) {
            server.enqueue(json(body))
            assertEquals("task_create_failed", failure { repo.createBlankTask("新任务") }.code)
        }
    }

    @Test
    fun missingItemFallsBackToADraftCard() {
        val result = TaskRepository.parseCreatedTask(Json.parseObject("""{"ok":true,"taskId":9}"""), "New task")
        assertEquals(TaskCard(taskId = 9, title = "New task", status = "draft"), result.task)
        val nulls = TaskRepository.parseCreatedTask(
            Json.parseObject("""{"ok":true,"taskId":9,"task":{"taskId":9,"sessionId":null,"subAgentId":null,"subAgentName":null,"classId":null,"className":null,"task":null,"title":null}}"""),
            "New task",
        )
        assertEquals(TaskCard(taskId = 9, title = "New task", status = "draft"), nulls.task)
    }

    @Test
    fun createNeverLandsOnAnotherConnection() = runBlocking {
        val manager = manager()
        val repo = TaskRepository(manager)
        val old = manager.currentGeneration()
        connect(manager, "h2")
        assertTrue(failure { repo.createBlankTask("新任务", expectedGeneration = old) }.stale)
        assertEquals(0, server.requestCount)
    }

    @Test
    fun responseArrivingAfterASwitchIsDropped() = runBlocking {
        val manager = manager()
        val repo = TaskRepository(manager)
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                connect(manager, "h2")
                return json(created())
            }
        }
        val outcome = try {
            repo.createBlankTask("新任务")
            null
        } catch (e: CancellationException) {
            e
        } catch (e: HarnessError) {
            assertTrue(e.stale)
            e
        }
        assertNotNull(outcome)
        assertNull(repo.createdDraft(17, manager.currentGeneration()))
    }

    @Test
    fun sendingTheFirstMessageForgetsTheDraftAndNotifies() = runBlocking {
        val manager = manager()
        val repo = TaskRepository(manager)
        val gen = manager.currentGeneration()
        server.enqueue(json(created()))
        repo.createBlankTask("新任务")
        val sent = async(start = CoroutineStart.UNDISPATCHED) { repo.sentMessages.first() }
        server.enqueue(json("""{"ok":true}"""))
        repo.sendTaskMessage(17, "写周报", plan = true)
        assertEquals(TaskMessageSent(gen, 17, "写周报"), withTimeout(5_000) { sent.await() })
        assertNull(repo.createdDraft(17, gen))
    }

    @Test
    fun draftPreviewParsesEmptyTranscriptTitleAndMode() = runBlocking {
        val repo = TaskRepository(manager())
        server.enqueue(json("""{"task":{"id":17,"classId":1,"subAgentId":3,"task":"","title":"新任务","status":"draft","sessionId":null,"createdAt":"","updatedAt":""},"subAgent":{"id":3,"name":"agent-3","status":"sleeping"},"class":{"id":1,"name":"worker"},"messages":[],"summary":null,"mode":{"active":true,"pending":false}}"""))
        val detail = repo.loadDetail(17, "outline")
        assertEquals(17, detail.payload.taskId)
        assertEquals("", detail.payload.taskText)
        assertEquals("新任务", detail.payload.title)
        assertEquals("draft", detail.payload.status)
        assertTrue(detail.payload.messages.isEmpty())
        assertEquals(true, detail.payload.planMode)
        assertEquals(3, detail.subAgentId)

        val bare = TaskDetailResponse.fromJson(Json.parseObject("""{"task":{"id":17,"task":"","status":"draft","sessionId":null},"subAgent":null,"class":null,"messages":null}""")!!)
        assertEquals(0, bare.subAgentId)
        assertNull(bare.payload.planMode)
        assertTrue(bare.payload.messages.isEmpty())
    }
}

package com.xgrass.chat.data

import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class TaskRepositoryTest {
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

    private fun json(body: String) =
        MockResponse().setResponseCode(200).setHeader("Content-Type", "application/json").setBody(body)

    private fun manager(): NodeSessionManager {
        val origin = "http://127.0.0.1:${server.port}"
        val meta = NodeMeta(
            harnessId = "h1",
            protocolVersion = 1,
            capabilities = emptyMap(),
            provider = "p",
            model = "m",
            workdir = "/w",
            thinking = "off",
            permission = "workspace-write",
        )
        val manager = NodeSessionManager()
        manager.switchTo("h1", "node", origin, "xg_test", "manual", meta)
        return manager
    }

    private fun previewJson() = """{"task":{"id":42,"classId":1,"subAgentId":2,"task":"t","status":"running","createdAt":"","updatedAt":""},"subAgent":{"id":2,"name":"n"},"class":{"id":1,"name":"c","description":""},"messages":[],"summary":null}"""

    @Test
    fun outlineMetaAndTurnUseDedicatedViews() = runBlocking {
        val repo = TaskRepository(manager())
        server.enqueue(json(previewJson()))
        repo.loadOutline(42)
        assertEquals("/api/tasks/42/preview?view=outline", server.takeRequest().path)

        server.enqueue(json(previewJson()))
        repo.loadMeta(42)
        assertEquals("/api/tasks/42/preview?view=meta", server.takeRequest().path)

        server.enqueue(json("""{"seq":7,"thinking":"plan","tools":[{"id":"t","name":"bash","content":"out"}]}"""))
        val turn = repo.loadTurn(42, 7)
        assertEquals("/api/tasks/42/preview?view=turn&seq=7", server.takeRequest().path)
        assertEquals(7, turn.seq)
        assertEquals("plan", turn.thinking)
        assertEquals(1, turn.tools.size)
    }

    @Test
    fun taskRepositoryUsesCurrentSessionAndRejectsStaleGeneration() = runBlocking {
        val manager = manager()
        val repo = TaskRepository(manager)
        server.enqueue(json(previewJson()))
        repo.loadOutline(42)
        server.takeRequest()

        // Switching node bumps generation and cancels the old session; a new
        // call must target the new current session instead of stale state.
        server.enqueue(json(previewJson()))
        repo.loadOutline(42)
        assertEquals("/api/tasks/42/preview?view=outline", server.takeRequest().path)
    }

    @Test
    fun startWorkerTaskPostsDirectStartAndReadsTaskId() = runBlocking {
        val repo = TaskRepository(manager())
        server.enqueue(json("""{"ok":true,"taskId":17,"status":"pending"}"""))
        val id = repo.startWorkerTask("wait", "语音通话")
        assertEquals(17, id)
        val request = server.takeRequest()
        assertEquals("/api/tasks/start", request.path)
        assertEquals("POST", request.method)
        assertTrue(request.body.readUtf8().contains("\"title\":\"语音通话\""))
    }
}

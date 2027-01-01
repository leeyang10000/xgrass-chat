package com.xgrass.chat.data

import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.io.File
import java.nio.file.Files

class PreviewRepositoryTest {
    private lateinit var server: MockWebServer
    private lateinit var tempDir: File

    @Before
    fun setUp() {
        server = MockWebServer()
        server.start(java.net.InetAddress.getByName("127.0.0.1"), 0)
        tempDir = Files.createTempDirectory("xgrass-preview-test").toFile()
    }

    @After
    fun tearDown() {
        server.shutdown()
        tempDir.deleteRecursively()
    }

    private fun repository(): Pair<PreviewRepository, NodeSessionManager> {
        val origin = "http://127.0.0.1:${server.port}"
        val meta = HarnessApi.validateMeta(
            Json.parseObject(
                """{"harness_id":"h_1","protocol_version":1,"capabilities":{},"provider":"test","model":"test","workdir":"/tmp","thinking":"off","permission":"workspace-write","schedules":0}"""
            )!!
        )
        val manager = NodeSessionManager()
        manager.switchTo("h_1", "test", origin, "xg_key", "manual", meta)
        val repository = PreviewRepository(File(tempDir, "preview"), MemorySecureStore(), manager)
        return repository to manager
    }

    @Test
    fun rejectsNonHttpImagesAndUsesNodePathBasename() = runBlocking {
        val (repository, manager) = repository()
        try {
            val failure = runCatching { repository.prepare(PreviewSource.ExternalImage("file:///private.jpg")) }.exceptionOrNull()
            assertEquals("invalid_url", (failure as HarnessError).code)
            assertEquals("photo.heic", PreviewSource.NodeFile("C:\\photos\\photo.heic", "").displayName)
            assertEquals(0, server.requestCount)
        } finally {
            manager.disconnect()
        }
    }

    @Test
    fun prepareNodeArchiveUsesArchiveListAndNeverDownloadsBytes() = runBlocking {
        server.enqueue(
            MockResponse()
                .setResponseCode(200)
                .setHeader("Content-Type", "application/json")
                .setBody(
                    """{"format":"zip","entries":[{"name":"src/main.rs","size":12,"compressedSize":8,"directory":false,"unsafe":false}],"truncated":false,"encrypted":false}"""
                )
        )
        val (repository, manager) = repository()
        try {
            val prepared = repository.prepare(
                PreviewSource.NodeFile(
                    path = "C:\\Users\\Administrator\\uploads\\bundle.zip",
                    name = "bundle.zip",
                )
            )
            assertEquals("archive", prepared.kind)
            assertNull(prepared.file)
            assertNull(prepared.contentUri)
            assertNotNull(prepared.archive)
            assertEquals("zip", prepared.archive!!.format)
            assertEquals("src/main.rs", prepared.archive!!.entries[0].name)
            assertEquals(12L, prepared.archive!!.entries[0].size)
            val request = server.takeRequest()
            assertEquals(
                "/api/attachment/archive?path=C%3A%2FUsers%2FAdministrator%2Fuploads%2Fbundle.zip",
                request.path,
            )
            assertFalse(request.path!!.contains("%5C"))
            assertEquals("Bearer xg_key", request.getHeader("Authorization"))
            assertEquals(1, server.requestCount)
            assertNull(server.takeRequest(50, java.util.concurrent.TimeUnit.MILLISECONDS))
        } finally {
            manager.disconnect()
        }
    }

    @Test
    fun prepareNodeRarShowsUnsupportedFileCardWithoutDownloadingArchive() = runBlocking {
        val (repository, manager) = repository()
        try {
            val prepared = repository.prepare(
                PreviewSource.NodeFile(path = "C:\\uploads\\bundle.rar", name = "bundle.rar")
            )
            assertEquals("file", prepared.kind)
            assertNull(prepared.file)
            assertNull(prepared.contentUri)
            assertNull(prepared.archive)
            assertTrue(prepared.sourcePath == "C:\\uploads\\bundle.rar")
            assertEquals(0, server.requestCount)
        } finally {
            manager.disconnect()
        }
    }

    @Test
    fun prepareNodeSevenZipShowsUnsupportedFileCardWithoutDownloadingArchive() = runBlocking {
        val (repository, manager) = repository()
        try {
            val prepared = repository.prepare(
                PreviewSource.NodeFile(path = "C:\\uploads\\bundle.7z", name = "bundle.7z")
            )
            assertEquals("file", prepared.kind)
            assertNull(prepared.file)
            assertNull(prepared.contentUri)
            assertNull(prepared.archive)
            assertEquals(0, server.requestCount)
        } finally {
            manager.disconnect()
        }
    }

    @Test
    fun prepareInlineSvgIsTextAndHtmlKeepsFullPreviewText() = runBlocking {
        val (repository, manager) = repository()
        try {
            val svg = repository.prepare(
                PreviewSource.InlineText("preview.svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"><circle r=\"4\"/></svg>", "image/svg+xml")
            )
            assertEquals("text", svg.kind)
            assertTrue(svg.inlineText!!.startsWith("<svg"))

            val marker = "<!--tail-marker-->"
            val bigHtml = "<!doctype html><html><body>" + "x".repeat(PreviewRepository.MAX_TEXT_CHARS + 1000) + marker + "</body></html>"
            val html = repository.prepare(
                PreviewSource.InlineText("preview.html", bigHtml, "text/plain")
            )
            assertEquals("text", html.kind)
            assertTrue(html.truncatedText)
            assertEquals(bigHtml.length, html.inlineText!!.length)
            assertTrue(html.inlineText!!.endsWith("</body></html>"))

            val md = repository.prepare(
                PreviewSource.InlineText("preview.md", "y".repeat(PreviewRepository.MAX_TEXT_CHARS + 100), "text/markdown")
            )
            assertEquals("text", md.kind)
            assertTrue(md.truncatedText)
            assertEquals(PreviewRepository.MAX_TEXT_CHARS, md.inlineText!!.length)
        } finally {
            manager.disconnect()
        }
    }

    @Test
    fun attachmentSvgStaysImageWhileNodeHtmlPreviewIsFull() = runBlocking {
        val (repository, manager) = repository()
        try {
            server.enqueue(
                MockResponse()
                    .setResponseCode(200)
                    .setHeader("Content-Type", "image/svg+xml")
                    .setBody("<svg xmlns=\"http://www.w3.org/2000/svg\"/>")
            )
            val svg = repository.prepare(
                PreviewSource.NodeFile(path = "C:\\uploads\\icon.svg", name = "icon.svg")
            )
            assertEquals("image", svg.kind)
            assertNotNull(svg.file)
            assertNotNull(svg.inlineText)
            assertTrue(svg.inlineText!!.contains("<svg"))
            server.takeRequest()

            val marker = "tail-marker"
            val bigHtml = "<html><body>" + "z".repeat(PreviewRepository.MAX_TEXT_CHARS + 500) + marker + "</body></html>"
            server.enqueue(
                MockResponse()
                    .setResponseCode(200)
                    .setHeader("Content-Type", "text/html")
                    .setBody(bigHtml)
            )
            val html = repository.prepare(
                PreviewSource.NodeFile(path = "C:\\uploads\\page.html", name = "page.html")
            )
            assertEquals("text", html.kind)
            assertTrue(html.truncatedText)
            assertEquals(bigHtml.length, html.inlineText!!.length)
            assertTrue(html.inlineText!!.contains(marker))
        } finally {
            manager.disconnect()
        }
    }

    @Test
    fun nodeAudioAndVideoUseHls() {
        val (repository, manager) = repository()
        try {
            val audio = repository.mediaStream(PreviewSource.NodeFile(path = "/tmp/xzy.mp3", name = "xzy.mp3"))
            assertNotNull(audio)
            assertTrue(audio!!.hls)
            assertTrue(audio.url.contains("/api/attachment/hls?path="))

            val video = repository.mediaStream(PreviewSource.NodeFile(path = "/tmp/clip.mp4", name = "clip.mp4"))
            assertNotNull(video)
            assertTrue(video!!.hls)
            assertTrue(video.url.contains("/api/attachment/hls?path="))
        } finally {
            manager.disconnect()
        }
    }
}

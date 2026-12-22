package com.xgrass.chat.data

import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import java.io.IOException

class MarkdownImageLoaderTest {
    private lateinit var nodeServer: MockWebServer
    private lateinit var remoteServer: MockWebServer

    @Before
    fun setUp() {
        nodeServer = MockWebServer()
        nodeServer.start(java.net.InetAddress.getByName("127.0.0.1"), 0)
        remoteServer = MockWebServer()
        remoteServer.start(java.net.InetAddress.getByName("127.0.0.1"), 0)
    }

    @After
    fun tearDown() {
        nodeServer.shutdown()
        remoteServer.shutdown()
    }

    private fun loader(): MarkdownImageLoader {
        val origin = "http://127.0.0.1:${nodeServer.port}"
        val meta = HarnessApi.validateMeta(
            Json.parseObject(
                """{"harness_id":"h_1","protocol_version":1,"capabilities":{},"provider":"test","model":"test","workdir":"/tmp","thinking":"off","permission":"workspace-write","schedules":0}"""
            )!!,
        )
        val manager = NodeSessionManager()
        manager.switchTo("h_1", "test", origin, "xg_key", "manual", meta)
        return MarkdownImageLoader(manager)
    }

    @Test
    fun localImageFetchesAttachmentWithBearerAndNoQueryToken() {
        nodeServer.enqueue(
            MockResponse()
                .setResponseCode(200)
                .setHeader("Content-Type", "image/png")
                .setBody("png-bytes"),
        )
        val result = loader().load("/Users/me/作品/a.png")
        assertEquals("image/png", result.contentType)
        assertEquals("png-bytes", String(result.bytes))
        val req = nodeServer.takeRequest()
        assertTrue(req.path!!.startsWith("/api/attachment?path="))
        assertTrue(req.path!!.contains("%E4%BD%9C%E5%93%81") || req.path!!.contains("a.png"))
        assertFalse(req.path!!.contains("xg_key"))
        assertEquals("Bearer xg_key", req.getHeader("Authorization"))
        assertEquals(1, nodeServer.requestCount)
    }

    @Test
    fun windowsLocalImageNormalizesSlashesOnAttachmentQuery() {
        nodeServer.enqueue(
            MockResponse()
                .setResponseCode(200)
                .setHeader("Content-Type", "image/png")
                .setBody("x"),
        )
        loader().load("C:\\Users\\me\\shot.PNG")
        val req = nodeServer.takeRequest()
        assertEquals("/api/attachment?path=C%3A%2FUsers%2Fme%2Fshot.PNG", req.path)
        assertFalse(req.path!!.contains("%5C"))
        assertEquals("Bearer xg_key", req.getHeader("Authorization"))
    }

    @Test
    fun remoteImageDoesNotUseNodeOriginOrBearer() {
        remoteServer.enqueue(
            MockResponse()
                .setResponseCode(200)
                .setHeader("Content-Type", "image/jpeg")
                .setBody("jpeg-bytes"),
        )
        val url = "http://127.0.0.1:${remoteServer.port}/pic.jpg"
        val result = loader().load(url)
        assertEquals("image/jpeg", result.contentType)
        assertEquals("jpeg-bytes", String(result.bytes))
        assertEquals(0, nodeServer.requestCount)
        val req = remoteServer.takeRequest()
        assertEquals("/pic.jpg", req.path)
        assertNull(req.getHeader("Authorization"))
    }

    @Test
    fun rejectedDestinationsDoNotHitTheNetwork() {
        for (dest in listOf(
            "/Users/me/notes.txt",
            "javascript:alert(1)",
            "data:image/png;base64,aaaa",
        )) {
            try {
                loader().load(dest)
                fail("expected rejection for $dest")
            } catch (e: IOException) {
                assertTrue(e.message!!.contains("unsupported"))
            }
        }
        assertEquals(0, nodeServer.requestCount)
        assertEquals(0, remoteServer.requestCount)
    }
}

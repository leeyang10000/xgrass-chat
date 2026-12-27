package com.xgrass.chat.data

import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okio.Buffer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** `HarnessApi.fetchAppLogo` against MockWebServer (no real network). */
class AppLogoApiTest {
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

    private fun api(basePath: String = "") =
        HarnessApi("http://127.0.0.1:${server.port}$basePath", "xg_test_key", allowLoopbackHttp = true)

    private fun png(extra: Int = 16): ByteArray =
        byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A) + ByteArray(extra)

    private fun pngResponse(bytes: ByteArray, contentType: String = "image/png") =
        MockResponse().setResponseCode(200).setHeader("Content-Type", contentType).setBody(Buffer().write(bytes))

    private fun failure(block: suspend () -> Unit): HarnessError {
        val error = runCatching { runBlocking { block() } }.exceptionOrNull()
        assertNotNull("expected HarnessError", error)
        return error as HarnessError
    }

    @Test
    fun fetchesPngWithBearerAndEncodedKey() {
        val bytes = png(100)
        server.enqueue(pngResponse(bytes))
        val got = runBlocking { api().fetchAppLogo("release:browser", "r1", AppLogoBytes.MAX_BYTES) }
        assertTrue(bytes.contentEquals(got))
        val req = server.takeRequest()
        assertEquals("GET", req.method)
        assertEquals("/api/apps/logo?key=release%3Abrowser&rev=r1", req.path)
        assertEquals("Bearer xg_test_key", req.getHeader("Authorization"))
    }

    @Test
    fun omitsRevWhenAbsentOrInvalid() {
        server.enqueue(pngResponse(png()))
        server.enqueue(pngResponse(png()))
        runBlocking {
            api().fetchAppLogo("dev:12:my-app", null, AppLogoBytes.MAX_BYTES)
            api().fetchAppLogo("release:browser", "bad rev", AppLogoBytes.MAX_BYTES)
        }
        assertEquals("/api/apps/logo?key=dev%3A12%3Amy-app", server.takeRequest().path)
        assertEquals("/api/apps/logo?key=release%3Abrowser", server.takeRequest().path)
    }

    @Test
    fun keepsPathBasedRelayPrefix() {
        server.enqueue(pngResponse(png()))
        runBlocking { api("/n/xgrass-abc").fetchAppLogo("release:browser", "r1", AppLogoBytes.MAX_BYTES) }
        val req = server.takeRequest()
        assertEquals("/n/xgrass-abc/api/apps/logo?key=release%3Abrowser&rev=r1", req.path)
        assertEquals("Bearer xg_test_key", req.getHeader("Authorization"))
    }

    @Test
    fun notFoundAndInvalidInputKeepTheirStatus() {
        server.enqueue(MockResponse().setResponseCode(404).setHeader("Content-Type", "application/json").setBody("""{"code":"not_found"}"""))
        server.enqueue(MockResponse().setResponseCode(400).setHeader("Content-Type", "application/json").setBody("""{"code":"invalid_input"}"""))
        val notFound = failure { api().fetchAppLogo("release:browser", "r1", AppLogoBytes.MAX_BYTES) }
        assertEquals(404, notFound.status)
        assertEquals(AppLogoException.Kind.NotFound, AppLogoErrors.kindFor(notFound.status, notFound.code))
        val invalid = failure { api().fetchAppLogo("release:browser", "r1", AppLogoBytes.MAX_BYTES) }
        assertEquals(400, invalid.status)
        assertEquals(AppLogoException.Kind.Invalid, AppLogoErrors.kindFor(invalid.status, invalid.code))
    }

    @Test
    fun rejectsWrongContentTypeAndOversizedBodies() {
        server.enqueue(pngResponse(png(), contentType = "text/html"))
        val wrongType = failure { api().fetchAppLogo("release:browser", "r1", AppLogoBytes.MAX_BYTES) }
        assertEquals("invalid_response", wrongType.code)

        server.enqueue(pngResponse(png(AppLogoBytes.MAX_BYTES + 1024)))
        val tooLarge = failure { api().fetchAppLogo("release:browser", "r1", AppLogoBytes.MAX_BYTES) }
        assertEquals("too_large", tooLarge.code)
    }

    @Test
    fun invalidKeyIsRejectedWithoutARequest() {
        val error = failure { api().fetchAppLogo("../etc/passwd", "r1", AppLogoBytes.MAX_BYTES) }
        assertEquals("invalid_input", error.code)
        assertEquals(0, server.requestCount)
    }
}

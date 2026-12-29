package com.xgrass.chat.data

import java.util.concurrent.TimeUnit
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test

class AppearanceControllerTest {
    private lateinit var server: MockWebServer
    private lateinit var nodeManager: NodeSessionManager

    @Before
    fun setUp() {
        server = MockWebServer()
        server.start(java.net.InetAddress.getByName("127.0.0.1"), 0)
        nodeManager = NodeSessionManager()
    }

    @After
    fun tearDown() {
        nodeManager.disconnect(notifyReset = false)
        server.shutdown()
    }

    private fun connect(harnessId: String) {
        nodeManager.switchTo(
            harnessId = harnessId,
            label = "测试节点 $harnessId",
            origin = "http://127.0.0.1:${server.port}",
            token = "xg_test",
            source = "manual",
            meta = NodeMeta(harnessId, 1, emptyMap()),
        )
    }

    @Test
    fun connectedAppearanceChangesStayLocalAndNeverPost() = runBlocking {
        server.enqueue(MockResponse().setResponseCode(500))
        connect("h_test")
        val store = MemorySecureStore()
        val controller = AppearanceController(store)

        assertNull(controller.setAppearance("theme", "dark"))
        assertNull(controller.setAppearance("palette", "forest"))
        assertNull(controller.setAppearance("locale", "en"))
        assertNull(controller.setAppearance("fontSize", 18))
        assertNull(controller.setAppearance("chatFontSize", 16))

        val state = controller.state.value
        assertEquals("dark", state.theme)
        assertEquals(PaletteId.Forest, state.palette)
        assertEquals("en", state.locale)
        assertEquals(18, state.fontSize)
        assertEquals(16, state.chatFontSize)
        assertEquals("dark", store.getPref(AppearanceController.PREF_THEME, ""))
        assertEquals("forest", store.getPref(AppearanceController.PREF_PALETTE, ""))
        assertEquals("en", store.getPref(AppearanceController.PREF_LOCALE, ""))
        assertEquals("18", store.getPref(AppearanceController.PREF_FONT_SIZE, ""))
        assertNull(server.takeRequest(100, TimeUnit.MILLISECONDS))
        assertEquals(0, server.requestCount)
    }

    @Test
    fun newFontDefaultPreservesStoredSize() {
        val store = MemorySecureStore()
        val controller = AppearanceController(store)
        assertEquals(13, controller.state.value.fontSize)
        assertEquals(15, controller.state.value.chatFontSize)
        store.setPref(AppearanceController.PREF_FONT_SIZE, "14")
        store.setPref(AppearanceController.PREF_CHAT_FONT_SIZE, "18")
        val reloaded = AppearanceController(store)
        assertEquals(14, reloaded.state.value.fontSize)
        assertEquals(18, reloaded.state.value.chatFontSize)
        // Only the six desktop chat sizes are accepted.
        store.setPref(AppearanceController.PREF_CHAT_FONT_SIZE, "17")
        assertEquals(15, AppearanceController(store).state.value.chatFontSize)
    }

    @Test
    fun switchingSessionsKeepsLocalAppearance() = runBlocking {
        val store = MemorySecureStore()
        store.setPref(AppearanceController.PREF_THEME, "light")
        store.setPref(AppearanceController.PREF_PALETTE, "ocean")
        store.setPref(AppearanceController.PREF_LOCALE, "en")
        store.setPref(AppearanceController.PREF_FONT_SIZE, "16")
        val controller = AppearanceController(store)

        connect("h_first")
        connect("h_second")
        controller.setAppearance("theme", "dark")
        connect("h_third")

        assertEquals("dark", controller.state.value.theme)
        assertEquals(PaletteId.Ocean, controller.state.value.palette)
        assertEquals("en", controller.state.value.locale)
        assertEquals(16, controller.state.value.fontSize)
        assertNull(server.takeRequest(100, TimeUnit.MILLISECONDS))
    }
}

package com.xgrass.chat.node

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.xgrass.chat.XgrassApplication
import com.xgrass.chat.data.ConnectOutcome
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Real-device smoke: loads libxgrass_android.so, starts the real host, uses local TLS management, connects and stops. */
@RunWith(AndroidJUnit4::class)
class EmbeddedNodeSmokeTest {
    @Test
    fun embeddedNodeStartsManagesConnectsAndStops() = runBlocking {
        val app = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as XgrassApplication
        val container = app.container
        val controller = container.nodeHost
        assertTrue("native library should load on this ABI", NativeHostBridge.libraryLoaded)
        assertTrue(NativeHostBridge.abiVersion() >= 1)

        controller.start()
        withTimeout(30_000) {
            while (controller.state.value.phase != NodePhase.RUNNING &&
                controller.state.value.phase != NodePhase.FAILED
            ) {
                delay(100)
            }
        }
        val state = controller.state.value
        assertEquals("node start failed: ${state.error}", NodePhase.RUNNING, state.phase)
        val ready = controller.currentReady()
        assertNotNull(ready)
        ready!!
        assertTrue(ready.origin.startsWith("https://127.0.0.1:"))
        assertTrue(ready.harnessId.isNotBlank())
        assertTrue(ready.trustedCertPem.contains("BEGIN CERTIFICATE"))
        assertTrue(ready.businessToken.isNotBlank())

        // Management works over pinned local TLS.
        val keys = controller.listKeys().getOrThrow()
        assertTrue(keys.any { it.name == "Android Local" })
        val created = controller.createKey("Instrumentation Key").getOrThrow()
        assertTrue(created.token.isNotBlank())
        assertTrue(controller.revokeKey(created.id).isSuccess)
        val status = controller.refreshStatus()
        assertNotNull(status)
        assertEquals(true, status!!.get("mobile")?.asBoolean)

        // Embedded connection verifies meta through pinned TLS and submits source=embedded.
        val outcome = container.connections.connectEmbedded()
        assertTrue("connectEmbedded failed: $outcome", outcome is ConnectOutcome.Success)
        val session = container.nodeManager.info.value
        assertNotNull(session)
        assertEquals("embedded", session!!.source)
        assertEquals(ready.harnessId, session.harnessId)

        // Stop only tears down the embedded session; restart keeps harness id.
        controller.stop()
        withTimeout(30_000) {
            while (controller.state.value.phase != NodePhase.STOPPED) delay(100)
        }
        withTimeout(5_000) {
            while (container.nodeManager.info.value != null) delay(50)
        }
        controller.start()
        withTimeout(30_000) {
            while (controller.state.value.phase != NodePhase.RUNNING &&
                controller.state.value.phase != NodePhase.FAILED
            ) {
                delay(100)
            }
        }
        assertEquals(NodePhase.RUNNING, controller.state.value.phase)
        val second = controller.currentReady()
        assertNotNull(second)
        assertEquals(ready.harnessId, second!!.harnessId)
        assertFalse(second.origin == ready.origin && second.hostEpoch == ready.hostEpoch)
        controller.stop()
        withTimeout(30_000) {
            while (controller.state.value.phase != NodePhase.STOPPED) delay(100)
        }
    }
}

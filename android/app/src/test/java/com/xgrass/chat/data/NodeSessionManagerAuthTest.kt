package com.xgrass.chat.data

import kotlinx.coroutines.runBlocking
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
import org.junit.Before
import org.junit.Test
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger

class NodeSessionManagerAuthTest {
    private lateinit var server: MockWebServer
    private lateinit var manager: NodeSessionManager
    private val metaCalls = AtomicInteger(0)
    private val callbacks = CopyOnWriteArrayList<NodeAuthFailure>()

    @Before
    fun setUp() {
        server = MockWebServer()
        manager = NodeSessionManager()
        callbacks.clear()
        metaCalls.set(0)
    }

    @After
    fun tearDown() {
        manager.disconnect(notifyReset = false)
        server.shutdown()
    }

    private fun meta(harnessId: String) =
        MockResponse().setResponseCode(200).setHeader("Content-Type", "application/json")
            .setBody("""{"harness_id":"$harnessId","protocol_version":1,"capabilities":{}}""")

    private fun unauthorized() =
        MockResponse().setResponseCode(401).setHeader("Content-Type", "application/json")
            .setBody("""{"code":"unauthorized","message":"missing or invalid node API key"}""")

    private fun start(dispatcher: Dispatcher, harnessId: String = "h_1", token: String = "xg_a"): NodeSession {
        server.dispatcher = dispatcher
        server.start(java.net.InetAddress.getByName("127.0.0.1"), 0)
        val session = manager.switchTo(
            harnessId = harnessId,
            label = "节点",
            origin = "http://127.0.0.1:${server.port}",
            token = token,
            source = "lan",
            meta = NodeMeta(harnessId, 1, emptyMap()),
            bindingHarnessId = harnessId,
            credentialVersion = 1L,
        )
        manager.onNodeAuthFailure = { _, failure -> callbacks.add(failure) }
        return session
    }

    private fun waitUntil(timeoutMs: Long = 3_000, predicate: () -> Boolean) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (predicate()) return
            Thread.sleep(10)
        }
        org.junit.Assert.fail("condition not met in ${timeoutMs}ms")
    }

    @Test
    fun late401FromOldSessionCannotDisconnectNewActiveSession() {
        val aArrived = java.util.concurrent.CountDownLatch(1)
        val releaseA = java.util.concurrent.CountDownLatch(1)
        val sessionA = start(object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                metaCalls.incrementAndGet()
                return if (request.getHeader("Authorization") == "Bearer xg_a") {
                    aArrived.countDown()
                    releaseA.await(3, java.util.concurrent.TimeUnit.SECONDS)
                    unauthorized()
                } else {
                    meta("h_1")
                }
            }
        }, token = "xg_a")
        val genA = sessionA.generation
        manager.reportAuthFailure(genA, 401, phase = RequestPhase.BUSINESS)
        assertTrue(aArrived.await(3, java.util.concurrent.TimeUnit.SECONDS))

        // B connects successfully while A's verification request is still pending.
        val sessionB = manager.switchTo(
            harnessId = "h_1", label = "节点", origin = "http://127.0.0.1:${server.port}",
            token = "xg_b", source = "lan", meta = NodeMeta("h_1", 1, emptyMap()),
            bindingHarnessId = "h_1", credentialVersion = 2L,
        )
        releaseA.countDown()
        Thread.sleep(300)
        // A's late 401 is discarded: B stays current and no failure callback fires.
        assertNotNull(manager.current())
        assertEquals(sessionB.generation, manager.current()!!.generation)
        assertTrue(manager.isCurrent(sessionB.generation))
        assertTrue(callbacks.isEmpty())
    }

    @Test
    fun authFailureAfterDisconnectDoesNotInvokeCallback() {
        val arrived = java.util.concurrent.CountDownLatch(1)
        val release = java.util.concurrent.CountDownLatch(1)
        val session = start(object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                metaCalls.incrementAndGet()
                arrived.countDown()
                release.await(3, java.util.concurrent.TimeUnit.SECONDS)
                return unauthorized()
            }
        })
        manager.reportAuthFailure(session.generation, 401, phase = RequestPhase.SSE)
        assertTrue(arrived.await(3, java.util.concurrent.TimeUnit.SECONDS))
        manager.disconnect()
        release.countDown()
        Thread.sleep(300)
        assertNull(manager.current())
        assertTrue(callbacks.isEmpty())
    }

    @Test
    fun verificationTimeoutIsAmbiguousAndKeepsSessionAndCredential() {
        manager.authVerificationTimeoutMs = 80L
        val arrived = java.util.concurrent.CountDownLatch(1)
        val release = java.util.concurrent.CountDownLatch(1)
        val session = start(object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                metaCalls.incrementAndGet()
                arrived.countDown()
                release.await(3, java.util.concurrent.TimeUnit.SECONDS)
                return unauthorized()
            }
        })
        manager.reportAuthFailure(session.generation, 401, phase = RequestPhase.BUSINESS)
        assertTrue(arrived.await(3, java.util.concurrent.TimeUnit.SECONDS))
        waitUntil { callbacks.isNotEmpty() }
        val failure = callbacks.single()
        assertEquals(401, failure.status)
        assertFalse(failure.confirmed)
        assertEquals(ErrorSource.NODE, failure.source)
        assertEquals(RequestPhase.BUSINESS, failure.phase)
        // Session and credential are not torn down on timeout/ambiguity.
        assertNotNull(manager.current())
        assertTrue(manager.isCurrent(session.generation))
        release.countDown()
    }

    @Test
    fun confirmationOnlyAfterMetaAlsoReturns401() {
        val session = start(object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                metaCalls.incrementAndGet()
                return unauthorized()
            }
        })
        manager.reportAuthFailure(session.generation, 401, phase = RequestPhase.BUSINESS)
        waitUntil { callbacks.isNotEmpty() }
        val failure = callbacks.single()
        assertTrue(failure.confirmed)
        assertEquals(401, failure.status)
        assertEquals(1, metaCalls.get())
        // Confirmed rejection tears down the session exactly once.
        assertNull(manager.current())
        manager.reportAuthFailure(session.generation, 401, phase = RequestPhase.BUSINESS)
        Thread.sleep(150)
        assertEquals(1, callbacks.size)
        assertEquals(1, metaCalls.get())
    }

    @Test
    fun verification503AndIdentityMismatchKeepSession() {
        var response = MockResponse().setResponseCode(503)
            .setHeader("Content-Type", "application/json")
            .setBody("""{"code":"auth_unavailable","message":"unavailable"}""")
        val session = start(object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse = response
        })
        manager.reportAuthFailure(session.generation, 401, phase = RequestPhase.BUSINESS)
        waitUntil { callbacks.isNotEmpty() }
        assertFalse("failure=${callbacks.last()}", callbacks.last().confirmed)
        assertEquals("failure=${callbacks.last()}", 503, callbacks.last().upstreamStatus)
        assertNotNull(manager.current())

        // Another 401 after verification completed may run a fresh single verification;
        // identity mismatch stays ambiguous and keeps the session.
        response = meta("h_other")
        manager.reportAuthFailure(session.generation, 401, phase = RequestPhase.BUSINESS)
        waitUntil { callbacks.size == 2 }
        assertFalse(callbacks.last().confirmed)
        assertNotNull(manager.current())
        assertTrue(manager.isCurrent(session.generation))
    }

    @Test
    fun concurrent401sShareSingleMetaVerificationAndKeepSessionOnSuccess() {
        val session = start(object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                metaCalls.incrementAndGet()
                Thread.sleep(250)
                return meta("h_1")
            }
        })
        repeat(5) {
            manager.reportAuthFailure(session.generation, 401, phase = RequestPhase.BUSINESS)
        }
        Thread.sleep(800)
        assertEquals(1, metaCalls.get())
        assertTrue(callbacks.isEmpty())
        assertNotNull(manager.current())
        assertTrue(manager.isCurrent(session.generation))
    }
}

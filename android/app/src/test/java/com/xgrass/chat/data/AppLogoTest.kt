package com.xgrass.chat.data

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestCoroutineScheduler
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.IOException

private fun pngBytes(extra: Int = 16): ByteArray =
    byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A) + ByteArray(extra)

private class FakeLogoSource : AppLogoSource {
    val calls = mutableListOf<Pair<String, String?>>()
    var handler: suspend (String, String?) -> ByteArray = { _, _ -> pngBytes() }

    override suspend fun fetch(key: String, rev: String?): ByteArray {
        calls.add(key to rev)
        return handler(key, rev)
    }
}

private class LoaderEnv(scheduler: TestCoroutineScheduler, maxCacheBytes: Int = 100) {
    var now = 0L
    val source = FakeLogoSource()
    var decode: (ByteArray) -> String? = { "img:${it.size}" }
    val loader = AppLogoLoader<String>(
        source = source,
        decode = { decode(it) },
        sizeOf = { 10 },
        maxCacheBytes = maxCacheBytes,
        nowMs = { now },
        dispatcher = StandardTestDispatcher(scheduler),
    )
}

@OptIn(ExperimentalCoroutinesApi::class)
class AppLogoTest {
    private val key = "release:browser"

    // ---- rev / URL / cache key -------------------------------------------------------------

    @Test
    fun revAcceptsOnlySafeCharsetAndLength() {
        assertEquals("a1.B_2-x", AppLogoRev.sanitize("a1.B_2-x"))
        assertEquals("a".repeat(64), AppLogoRev.sanitize("a".repeat(64)))
        for (bad in listOf(null, "", " ", "a b", "a/b", "a?b", "a&b", "a%20b", "é", "a".repeat(65))) {
            assertNull("rev '$bad'", AppLogoRev.sanitize(bad))
        }
    }

    @Test
    fun pathEncodesKeyAndAppendsValidRev() {
        assertEquals("/api/apps/logo?key=release%3Abrowser&rev=abc123", AppLogoRequest.path("release:browser", "abc123"))
        assertEquals("/api/apps/logo?key=dev%3A12%3Amy-app&rev=r.1_x", AppLogoRequest.path("dev:12:my-app", "r.1_x"))
        assertEquals("/api/apps/logo?key=release%3Abrowser", AppLogoRequest.path("release:browser", null))
    }

    @Test
    fun pathDropsInvalidRevAndRejectsInvalidKey() {
        assertEquals("/api/apps/logo?key=release%3Abrowser", AppLogoRequest.path("release:browser", "a b&c=d"))
        assertEquals("/api/apps/logo?key=release%3Abrowser", AppLogoRequest.path("release:browser", "x".repeat(65)))
        for (bad in listOf("", "browser", "release:", "release:A", "../x", "release:a/b", "dev:x:app", "release:a&key=b")) {
            assertNull("key '$bad'", AppLogoRequest.path(bad, "r1"))
        }
    }

    @Test
    fun cacheKeyIsKeyPipeRev() {
        assertEquals("release:browser|r1", AppLogoRequest.cacheKey("release:browser", "r1"))
        assertEquals("release:browser|", AppLogoRequest.cacheKey("release:browser", null))
        assertEquals("release:browser|", AppLogoRequest.cacheKey("release:browser", "bad rev"))
    }

    @Test
    fun pngMagicAndSampleSize() {
        assertTrue(AppLogoBytes.looksLikePng(pngBytes()))
        assertFalse(AppLogoBytes.looksLikePng(byteArrayOf(1, 2, 3)))
        assertFalse(AppLogoBytes.looksLikePng("<html>not a png</html>".toByteArray()))
        assertEquals(2, AppLogoDecode.sampleSize(512, 512, 256))
        assertEquals(1, AppLogoDecode.sampleSize(256, 256, 256))
        assertEquals(1, AppLogoDecode.sampleSize(300, 300, 256))
        assertEquals(4, AppLogoDecode.sampleSize(1024, 1024, 256))
        assertEquals(1, AppLogoDecode.sampleSize(0, 512, 256))
        // The narrower side limits the sample size.
        assertEquals(1, AppLogoDecode.sampleSize(2048, 300, 256))
    }

    @Test
    fun errorKindsFollowHttpStatus() {
        assertEquals(AppLogoException.Kind.NotFound, AppLogoErrors.kindFor(404, "http_404"))
        assertEquals(AppLogoException.Kind.Invalid, AppLogoErrors.kindFor(400, "invalid_input"))
        assertEquals(AppLogoException.Kind.Invalid, AppLogoErrors.kindFor(null, "invalid_input"))
        assertEquals(AppLogoException.Kind.TooLarge, AppLogoErrors.kindFor(null, "too_large"))
        assertEquals(AppLogoException.Kind.Decode, AppLogoErrors.kindFor(200, "invalid_response"))
        assertEquals(AppLogoException.Kind.Network, AppLogoErrors.kindFor(500, "http_500"))
        assertEquals(AppLogoException.Kind.Network, AppLogoErrors.kindFor(null, "network_error"))
    }

    // ---- byte LRU --------------------------------------------------------------------------

    @Test
    fun lruEvictsLeastRecentlyUsedByBytes() {
        val cache = ByteLruCache<String>(25) { 10 }
        cache.put("a", "A")
        cache.put("b", "B")
        assertEquals(2, cache.size)
        cache.put("c", "C") // 30 > 25 -> evict a
        assertNull(cache.get("a", 0))
        assertEquals("B", cache.get("b", 0)) // b is now most recent
        cache.put("d", "D") // evict c, not b
        assertNull(cache.get("c", 0))
        assertEquals("B", cache.get("b", 0))
        assertEquals("D", cache.get("d", 0))
        assertEquals(20, cache.sizeBytes)
    }

    @Test
    fun lruRejectsOversizedAndReplacesSameKey() {
        val sizes = mapOf("big" to 50, "small" to 10, "smaller" to 4)
        val cache = ByteLruCache<String>(25) { sizes.getValue(it) }
        assertFalse(cache.put("k", "big"))
        assertNull(cache.get("k", 0))
        assertEquals(0, cache.sizeBytes)
        assertTrue(cache.put("k", "small"))
        assertTrue(cache.put("k", "smaller"))
        assertEquals(1, cache.size)
        assertEquals(4, cache.sizeBytes)
        cache.clear()
        assertEquals(0, cache.size)
    }

    @Test
    fun lruEntriesExpire() {
        val cache = ByteLruCache<String>(100) { 10 }
        cache.put("k", "v", expiresAtMs = 100)
        assertEquals("v", cache.get("k", 99))
        assertNull(cache.get("k", 100))
        assertEquals(0, cache.sizeBytes)
    }

    // ---- loader ----------------------------------------------------------------------------

    @Test
    fun loadCachesByKeyAndRev() = runTest {
        val env = LoaderEnv(testScheduler)
        assertEquals(AppLogoResult.Loaded("img:24"), env.loader.load(key, "r1"))
        assertEquals(AppLogoResult.Loaded("img:24"), env.loader.load(key, "r1"))
        assertEquals(1, env.source.calls.size)
        assertEquals("img:24", env.loader.peek(key, "r1"))
        // A new rev is a new cache entry and a new request.
        assertNull(env.loader.peek(key, "r2"))
        env.loader.load(key, "r2")
        assertEquals(listOf(key to "r1", key to "r2"), env.source.calls)
    }

    @Test
    fun concurrentLoadsOfSameKeyShareOneFetch() = runTest {
        val env = LoaderEnv(testScheduler)
        val gate = CompletableDeferred<Unit>()
        env.source.handler = { _, _ -> gate.await(); pngBytes() }
        val a = async { env.loader.load(key, "r1") }
        val b = async { env.loader.load(key, "r1") }
        runCurrent()
        assertEquals(1, env.source.calls.size)
        gate.complete(Unit)
        assertEquals(AppLogoResult.Loaded("img:24"), a.await())
        assertEquals(AppLogoResult.Loaded("img:24"), b.await())
        assertEquals(1, env.source.calls.size)
    }

    @Test
    fun cancellingLastWaiterCancelsTheFetch() = runTest {
        val env = LoaderEnv(testScheduler)
        var cancelled = false
        env.source.handler = { _, _ ->
            try {
                awaitCancellation()
            } finally {
                cancelled = true
            }
        }
        val job = launch { env.loader.load(key, "r1") }
        runCurrent()
        assertEquals(1, env.source.calls.size)
        job.cancel()
        runCurrent()
        assertTrue(cancelled)
        // A later request starts a fresh fetch instead of joining the cancelled one.
        env.source.handler = { _, _ -> pngBytes() }
        assertEquals(AppLogoResult.Loaded("img:24"), env.loader.load(key, "r1"))
        assertEquals(2, env.source.calls.size)
    }

    @Test
    fun networkFailureBacksOffExponentiallyWithoutStorm() = runTest {
        val env = LoaderEnv(testScheduler)
        env.source.handler = { _, _ -> throw IOException("offline") }
        assertEquals(AppLogoResult.Unavailable(AppLogoException.Kind.Network), env.loader.load(key, "r1"))
        assertEquals(1, env.source.calls.size)
        // Inside the 5s window: answered from the failure record, no request.
        env.now = 4_999
        assertEquals(AppLogoResult.Unavailable(AppLogoException.Kind.Network), env.loader.load(key, "r1"))
        assertEquals(1, env.source.calls.size)
        // Window over: one retry; the next delay doubles to 10s.
        env.now = 5_000
        env.loader.load(key, "r1")
        assertEquals(2, env.source.calls.size)
        env.now = 14_999
        env.loader.load(key, "r1")
        assertEquals(2, env.source.calls.size)
        env.now = 15_000
        env.loader.load(key, "r1")
        assertEquals(3, env.source.calls.size)
    }

    @Test
    fun successAfterFailureClearsBackoffAndCaches() = runTest {
        val env = LoaderEnv(testScheduler)
        env.source.handler = { _, _ -> throw IOException("offline") }
        env.loader.load(key, "r1")
        env.now = 5_000
        env.source.handler = { _, _ -> pngBytes() }
        assertEquals(AppLogoResult.Loaded("img:24"), env.loader.load(key, "r1"))
        assertEquals("img:24", env.loader.peek(key, "r1"))
    }

    @Test
    fun notFoundWaitsTheFullCap() = runTest {
        val env = LoaderEnv(testScheduler)
        env.source.handler = { _, _ -> throw AppLogoException(AppLogoException.Kind.NotFound, "404") }
        assertEquals(AppLogoResult.Unavailable(AppLogoException.Kind.NotFound), env.loader.load(key, "r1"))
        env.now = 299_999
        env.loader.load(key, "r1")
        assertEquals(1, env.source.calls.size)
        env.now = 300_000
        env.loader.load(key, "r1")
        assertEquals(2, env.source.calls.size)
    }

    @Test
    fun oversizedNonPngAndUndecodableBodiesAreFailures() = runTest {
        val env = LoaderEnv(testScheduler)
        var decodeCalls = 0
        env.decode = { decodeCalls += 1; null }

        env.source.handler = { _, _ -> pngBytes(AppLogoBytes.MAX_BYTES) }
        assertEquals(AppLogoResult.Unavailable(AppLogoException.Kind.TooLarge), env.loader.load("release:a", "r1"))

        env.source.handler = { _, _ -> "<html>nope</html>".toByteArray() }
        assertEquals(AppLogoResult.Unavailable(AppLogoException.Kind.Decode), env.loader.load("release:b", "r1"))
        assertEquals(0, decodeCalls)

        env.source.handler = { _, _ -> pngBytes() }
        assertEquals(AppLogoResult.Unavailable(AppLogoException.Kind.Decode), env.loader.load("release:c", "r1"))
        assertEquals(1, decodeCalls)

        env.decode = { throw IllegalStateException("boom") }
        assertEquals(AppLogoResult.Unavailable(AppLogoException.Kind.Decode), env.loader.load("release:d", "r1"))
        assertNull(env.loader.peek("release:c", "r1"))
    }

    @Test
    fun invalidKeyNeverReachesTheSource() = runTest {
        val env = LoaderEnv(testScheduler)
        assertEquals(AppLogoResult.Unavailable(AppLogoException.Kind.Invalid), env.loader.load("../x", "r1"))
        assertEquals(0, env.source.calls.size)
        assertNull(env.loader.peek("../x", "r1"))
    }

    @Test
    fun requestWithoutRevIsCachedButExpires() = runTest {
        val env = LoaderEnv(testScheduler)
        env.loader.load(key, null)
        assertEquals(listOf<Pair<String, String?>>(key to null), env.source.calls)
        assertEquals("img:24", env.loader.peek(key, null))
        env.now = AppLogoLoader.NO_REV_TTL_MS - 1
        assertEquals("img:24", env.loader.peek(key, null))
        env.now = AppLogoLoader.NO_REV_TTL_MS
        assertNull(env.loader.peek(key, null))
    }

    @Test
    fun cacheEvictsByByteBudgetAcrossKeys() = runTest {
        val env = LoaderEnv(testScheduler, maxCacheBytes = 25) // each image counts 10 bytes
        env.loader.load("release:a", "r1")
        env.loader.load("release:b", "r1")
        env.loader.load("release:c", "r1")
        assertNull(env.loader.peek("release:a", "r1"))
        assertEquals("img:24", env.loader.peek("release:b", "r1"))
        assertEquals("img:24", env.loader.peek("release:c", "r1"))
    }

    @Test
    fun resetDropsCacheFailuresAndDiscardsInFlightResults() = runTest {
        val env = LoaderEnv(testScheduler)
        env.loader.load("release:a", "r1")
        env.source.handler = { _, _ -> throw IOException("offline") }
        env.loader.load("release:b", "r1")
        env.loader.reset()
        assertNull(env.loader.peek("release:a", "r1"))
        env.source.handler = { _, _ -> pngBytes() }
        // Failure record is gone: no backoff wait after reset.
        assertEquals(AppLogoResult.Loaded("img:24"), env.loader.load("release:b", "r1"))

        // A fetch that started before a reset must not be stored for the new session.
        val gate = CompletableDeferred<Unit>()
        env.source.handler = { _, _ -> gate.await(); pngBytes() }
        val pending = async { env.loader.load("release:z", "r1") }
        runCurrent()
        env.loader.reset()
        gate.complete(Unit)
        pending.await()
        assertNull(env.loader.peek("release:z", "r1"))
    }
}

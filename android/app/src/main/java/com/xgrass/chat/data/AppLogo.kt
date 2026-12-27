package com.xgrass.chat.data

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import java.net.URLEncoder

/**
 * Opaque logo revision published by the Harness (`AppSummary.logo`). Only
 * `[A-Za-z0-9._-]`, at most 64 chars; anything else is treated as "no logo".
 */
object AppLogoRev {
    const val MAX_LENGTH = 64

    fun sanitize(raw: String?): String? {
        if (raw.isNullOrEmpty() || raw.length > MAX_LENGTH) return null
        return if (raw.all(::isAllowed)) raw else null
    }

    private fun isAllowed(ch: Char): Boolean =
        ch in 'a'..'z' || ch in 'A'..'Z' || ch in '0'..'9' || ch == '.' || ch == '_' || ch == '-'
}

/** `GET /api/apps/logo?key=<url-encoded app.key>&rev=<logo>`; `rev` is optional. */
object AppLogoRequest {
    const val PATH = "/api/apps/logo"

    /** Relative request path, or null when [key] is not a valid app key. An invalid [rev] is omitted. */
    fun path(key: String, rev: String?): String? {
        if (AppKeys.parse(key) == null) return null
        val out = StringBuilder(PATH).append("?key=").append(encode(key))
        AppLogoRev.sanitize(rev)?.let { out.append("&rev=").append(it) }
        return out.toString()
    }

    /** Cache key `key|rev` (empty rev when absent or invalid). */
    fun cacheKey(key: String, rev: String?): String = "$key|${AppLogoRev.sanitize(rev).orEmpty()}"

    private fun encode(value: String): String = URLEncoder.encode(value, "UTF-8").replace("+", "%20")
}

object AppLogoBytes {
    /** Hard cap for a logo response body. */
    const val MAX_BYTES = 512 * 1024

    private val PNG_MAGIC = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A)

    fun looksLikePng(bytes: ByteArray): Boolean {
        if (bytes.size < PNG_MAGIC.size) return false
        for (i in PNG_MAGIC.indices) if (bytes[i] != PNG_MAGIC[i]) return false
        return true
    }
}

object AppLogoDecode {
    /** Logos are decoded to at most this many pixels per side (covers 80dp at 3x). */
    const val TARGET_PX = 256

    /** Refuse absurd source dimensions before allocating a bitmap. */
    const val MAX_SOURCE_PX = 4096

    /** Largest power-of-two `inSampleSize` that keeps both sides >= [target]. */
    fun sampleSize(width: Int, height: Int, target: Int = TARGET_PX): Int {
        if (width <= 0 || height <= 0 || target <= 0) return 1
        var sample = 1
        while (width / (sample * 2) >= target && height / (sample * 2) >= target) sample *= 2
        return sample
    }
}

class AppLogoException(val kind: Kind, message: String) : Exception(message) {
    enum class Kind { NotFound, Invalid, TooLarge, Decode, Network }
}

object AppLogoErrors {
    fun kindFor(status: Int?, code: String?): AppLogoException.Kind = when {
        status == 404 -> AppLogoException.Kind.NotFound
        status == 400 || code == "invalid_input" -> AppLogoException.Kind.Invalid
        code == "too_large" -> AppLogoException.Kind.TooLarge
        code == "invalid_response" -> AppLogoException.Kind.Decode
        else -> AppLogoException.Kind.Network
    }
}

/** Where logo bytes come from. Tests inject a fake; production uses [NodeAppLogoSource]. */
interface AppLogoSource {
    /** Raw PNG bytes (already size-capped by the implementation or re-checked by the loader). */
    suspend fun fetch(key: String, rev: String?): ByteArray
}

/** Production source: the current node session's authenticated API client (same relay/TLS policy as `/api/apps`). */
class NodeAppLogoSource(private val nodeManager: NodeSessionManager) : AppLogoSource {
    override suspend fun fetch(key: String, rev: String?): ByteArray {
        val api = nodeManager.currentApi()
            ?: throw AppLogoException(AppLogoException.Kind.Network, "no node session")
        try {
            return api.fetchAppLogo(key, rev, AppLogoBytes.MAX_BYTES)
        } catch (e: HarnessError) {
            throw AppLogoException(AppLogoErrors.kindFor(e.status, e.code), e.code)
        }
    }
}

sealed interface AppLogoResult<out T> {
    data class Loaded<T>(val value: T) : AppLogoResult<T>
    data class Unavailable(val kind: AppLogoException.Kind) : AppLogoResult<Nothing>
}

/** Failure retry delays. Deterministic failures (404/400/oversize/bad image) wait the full cap. */
class AppLogoBackoff(
    private val baseMs: Long = 5_000L,
    private val capMs: Long = 300_000L,
) {
    fun delayMs(kind: AppLogoException.Kind, failures: Int): Long = when (kind) {
        AppLogoException.Kind.Network -> {
            val shift = (failures - 1).coerceIn(0, 16)
            (baseMs * (1L shl shift)).coerceAtMost(capMs)
        }
        else -> capMs
    }
}

/**
 * Byte-budgeted LRU. Pure JVM on purpose: `android.util.LruCache` is a no-op stub
 * under `unitTests.isReturnDefaultValues`, so its eviction could not be tested.
 */
class ByteLruCache<V : Any>(
    private val maxBytes: Int,
    private val sizeOf: (V) -> Int,
) {
    private class Entry<V>(val value: V, val bytes: Int, val expiresAtMs: Long)

    private val map = LinkedHashMap<String, Entry<V>>(16, 0.75f, true)
    private var total = 0

    val size: Int
        get() = synchronized(this) { map.size }

    val sizeBytes: Int
        get() = synchronized(this) { total }

    @Synchronized
    fun get(key: String, nowMs: Long): V? {
        val entry = map[key] ?: return null
        if (nowMs >= entry.expiresAtMs) {
            map.remove(key)
            total -= entry.bytes
            return null
        }
        return entry.value
    }

    /** Returns false (and stores nothing) when one value alone exceeds the budget. */
    @Synchronized
    fun put(key: String, value: V, expiresAtMs: Long = Long.MAX_VALUE): Boolean {
        map.remove(key)?.let { total -= it.bytes }
        val bytes = sizeOf(value).coerceAtLeast(1)
        if (bytes > maxBytes) return false
        map[key] = Entry(value, bytes, expiresAtMs)
        total += bytes
        val it = map.entries.iterator()
        while (total > maxBytes && it.hasNext()) {
            val eldest = it.next()
            total -= eldest.value.bytes
            it.remove()
        }
        return true
    }

    @Synchronized
    fun clear() {
        map.clear()
        total = 0
    }
}

/**
 * Loads, decodes and caches app logos.
 *
 * - Requests for the same `key|rev` share one fetch; the fetch is cancelled when the last
 *   waiter (composable) leaves.
 * - Failures are remembered with a bounded backoff, so a missing/broken logo never causes a
 *   request storm and never blocks anything: callers just get [AppLogoResult.Unavailable].
 * - [reset] (session switch) drops cache and failures; fetches that started before the reset
 *   can finish but are neither stored nor joined by new requests.
 */
class AppLogoLoader<T : Any>(
    private val source: AppLogoSource,
    private val decode: (ByteArray) -> T?,
    sizeOf: (T) -> Int,
    maxCacheBytes: Int = DEFAULT_CACHE_BYTES,
    private val nowMs: () -> Long = { System.currentTimeMillis() },
    dispatcher: CoroutineDispatcher = Dispatchers.IO,
    private val backoff: AppLogoBackoff = AppLogoBackoff(),
) {
    private class Failure(val kind: AppLogoException.Kind, val count: Int, val retryAtMs: Long)
    private class Flight<T>(val deferred: Deferred<AppLogoResult<T>>) {
        var waiters = 0
    }

    private sealed interface Claim<out T> {
        data class Done<T>(val result: AppLogoResult<T>) : Claim<T>
        data class Join<T>(val flightKey: String, val flight: Flight<T>) : Claim<T>
    }

    private val lock = Any()
    private val cache = ByteLruCache(maxCacheBytes, sizeOf)
    private val failures = LinkedHashMap<String, Failure>()
    private val inflight = HashMap<String, Flight<T>>()
    private var epoch = 0L
    private val scope = CoroutineScope(SupervisorJob() + dispatcher)

    /** Cached image for `key|rev` without touching the network. */
    fun peek(key: String, rev: String?): T? {
        if (AppLogoRequest.path(key, rev) == null) return null
        return cache.get(AppLogoRequest.cacheKey(key, rev), nowMs())
    }

    /** Drop everything (call on node session switch / disconnect). */
    fun reset() {
        synchronized(lock) {
            epoch += 1
            cache.clear()
            failures.clear()
        }
    }

    suspend fun load(key: String, rev: String?): AppLogoResult<T> {
        val cleanRev = AppLogoRev.sanitize(rev)
        if (AppLogoRequest.path(key, cleanRev) == null) {
            return AppLogoResult.Unavailable(AppLogoException.Kind.Invalid)
        }
        val cacheKey = AppLogoRequest.cacheKey(key, cleanRev)
        val claim: Claim<T> = synchronized(lock) {
            val now = nowMs()
            val hit = cache.get(cacheKey, now)
            val failure = failures[cacheKey]
            if (hit != null) {
                Claim.Done(AppLogoResult.Loaded(hit))
            } else if (failure != null && now < failure.retryAtMs) {
                Claim.Done(AppLogoResult.Unavailable(failure.kind))
            } else {
                val flightKey = "$epoch#$cacheKey"
                val flight = inflight.getOrPut(flightKey) { newFlight(flightKey, cacheKey, key, cleanRev, epoch) }
                flight.waiters += 1
                Claim.Join(flightKey, flight)
            }
        }
        return when (claim) {
            is Claim.Done -> claim.result
            is Claim.Join -> awaitFlight(claim.flightKey, claim.flight)
        }
    }

    private suspend fun awaitFlight(flightKey: String, flight: Flight<T>): AppLogoResult<T> {
        try {
            flight.deferred.start()
            return flight.deferred.await()
        } finally {
            synchronized(lock) {
                flight.waiters -= 1
                // Last waiter left (composable disposed) while the fetch is still running: cancel it.
                if (flight.waiters <= 0 && flight.deferred.isActive) {
                    if (inflight[flightKey] === flight) inflight.remove(flightKey)
                    flight.deferred.cancel()
                }
            }
        }
    }

    private fun newFlight(flightKey: String, cacheKey: String, key: String, rev: String?, startEpoch: Long): Flight<T> {
        val deferred = scope.async(start = CoroutineStart.LAZY) { fetchAndStore(cacheKey, key, rev, startEpoch) }
        val flight = Flight(deferred)
        deferred.invokeOnCompletion {
            synchronized(lock) { if (inflight[flightKey] === flight) inflight.remove(flightKey) }
        }
        return flight
    }

    private suspend fun fetchAndStore(cacheKey: String, key: String, rev: String?, startEpoch: Long): AppLogoResult<T> {
        val outcome: AppLogoResult<T> = try {
            val bytes = source.fetch(key, rev)
            if (bytes.size > AppLogoBytes.MAX_BYTES) {
                throw AppLogoException(AppLogoException.Kind.TooLarge, "logo too large")
            }
            if (!AppLogoBytes.looksLikePng(bytes)) {
                throw AppLogoException(AppLogoException.Kind.Decode, "not a png")
            }
            val decoded: T? = try {
                decode(bytes)
            } catch (e: CancellationException) {
                throw e
            } catch (_: Throwable) {
                null
            }
            if (decoded == null) throw AppLogoException(AppLogoException.Kind.Decode, "decode failed")
            AppLogoResult.Loaded(decoded)
        } catch (e: CancellationException) {
            throw e
        } catch (e: AppLogoException) {
            AppLogoResult.Unavailable(e.kind)
        } catch (_: Throwable) {
            AppLogoResult.Unavailable(AppLogoException.Kind.Network)
        }

        synchronized(lock) {
            if (epoch == startEpoch) {
                val now = nowMs()
                when (outcome) {
                    is AppLogoResult.Loaded -> {
                        // Without a rev the host cannot tell us the logo changed, so let it expire.
                        val expires = if (rev == null) now + NO_REV_TTL_MS else Long.MAX_VALUE
                        cache.put(cacheKey, outcome.value, expires)
                        failures.remove(cacheKey)
                    }
                    is AppLogoResult.Unavailable -> {
                        val count = (failures[cacheKey]?.count ?: 0) + 1
                        failures.remove(cacheKey)
                        failures[cacheKey] = Failure(outcome.kind, count, now + backoff.delayMs(outcome.kind, count))
                        while (failures.size > MAX_FAILURES) {
                            val it = failures.keys.iterator()
                            it.next()
                            it.remove()
                        }
                    }
                }
            }
        }
        return outcome
    }

    companion object {
        const val DEFAULT_CACHE_BYTES = 8 * 1024 * 1024
        const val NO_REV_TTL_MS = 5 * 60 * 1000L
        const val MAX_FAILURES = 128
    }
}

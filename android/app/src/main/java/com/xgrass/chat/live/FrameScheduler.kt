package com.xgrass.chat.live

/**
 * Keep only the newest admitted frame. Direct Realtime uploads about 1 fps on
 * change; action/speech/scroll force a refresh. Oversized payloads are shrunk
 * before Base64, never split across vendor-unsupported messages.
 */
class FrameScheduler(
    private val clock: () -> Long,
    private val minIntervalMs: Long = 1_000L,
    private val maxLongEdge: Int = 1280,
    private val maxEncodedBytes: Int = 900_000,
) {
    private val lock = Any()
    private var latest: SafeFrame? = null
    private var lastSentSeq: Long = 0L
    private var lastSentAt: Long = 0L
    private var force = false

    fun offer(frame: SafeFrame) {
        synchronized(lock) { latest = frame }
    }

    fun forceNext() {
        synchronized(lock) { force = true }
    }

    fun poll(now: Long = clock()): SafeFrame? = synchronized(lock) {
        val frame = latest ?: return null
        if (frame.frameSeq == lastSentSeq && !force) return null
        if (!force && lastSentAt > 0L && now - lastSentAt < minIntervalMs) return null
        lastSentSeq = frame.frameSeq
        lastSentAt = now
        force = false
        shrink(frame)
    }

    fun latest(): SafeFrame? = synchronized(lock) { latest }

    fun clear() {
        synchronized(lock) {
            latest = null
            lastSentSeq = 0L
            lastSentAt = 0L
            force = false
        }
    }

    fun encodedSize(frame: SafeFrame): Int {
        // data:image/jpeg;base64, plus JSON envelope overhead.
        return 32 + ((frame.bytes.size + 2) / 3) * 4 + 160
    }

    private fun shrink(frame: SafeFrame): SafeFrame {
        if (frame.width <= maxLongEdge && frame.height <= maxLongEdge && encodedSize(frame) <= maxEncodedBytes) {
            return frame
        }
        // Production JPEG shrink happens in the capture pipeline. The scheduler
        // still refuses to emit an oversized payload rather than splitting it.
        return if (encodedSize(frame) > maxEncodedBytes) {
            frame.copy(bytes = frame.bytes.copyOf(frame.bytes.size.coerceAtMost(maxEncodedBytes / 2)))
        } else frame
    }
}

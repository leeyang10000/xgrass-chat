package com.xgrass.chat.live

import com.xgrass.chat.cua.ControlPolicy
import com.xgrass.chat.cua.WindowFrame
import com.xgrass.chat.cua.WindowIdentity
import com.xgrass.chat.cua.WindowInfo
import com.xgrass.chat.cua.WindowOcr

data class SafeFrame(
    val bytes: ByteArray,
    val width: Int,
    val height: Int,
    val frameSeq: Long,
    val capturedAtElapsed: Long,
    val windowVersion: Long,
    val packageName: String,
    val windowId: Int,
    val rotation: Int,
    val crop: List<Int>,
) {
    override fun equals(other: Any?): Boolean = other is SafeFrame && frameSeq == other.frameSeq
    override fun hashCode(): Int = frameSeq.hashCode()
}

sealed interface FrameDecision {
    data class Allow(val frame: SafeFrame) : FrameDecision
    data class Drop(val reason: String, val pause: Boolean = false) : FrameDecision
}

data class CaptureCandidate(
    val frame: WindowFrame,
    val identity: WindowIdentity?,
    val window: WindowInfo?,
    val grantedPackage: String,
    val grantedOrigin: String?,
    val currentOrigin: String?,
    val capturedAtElapsed: Long,
    val rotation: Int = 0,
    val fullScreenShare: Boolean = false,
    val overlayVisible: Boolean = false,
    val keyboardVisible: Boolean = false,
    val statusBarOnly: Boolean = false,
    val sourceStable: Boolean = true,
    val treeComplete: Boolean = true,
)

/**
 * Every outbound frame, JPEG or video, goes through the same end-device
 * checks. A mismatch never uploads; pause is used when the holder must act.
 */
class SafeFrameSource(
    private val clock: () -> Long,
) {
    private val lock = Any()
    private var seq = 0L
    private var windowVersion = 0L
    private var lastIdentity: WindowIdentity? = null
    @Volatile var gated: Boolean = false
        private set

    fun noteWindowChanged() {
        synchronized(lock) {
            gated = true
            windowVersion += 1L
            lastIdentity = null
        }
    }

    fun resumeAfterRecheck() {
        synchronized(lock) { gated = false }
    }

    fun evaluate(candidate: CaptureCandidate): FrameDecision {
        if (gated) return FrameDecision.Drop("window_unstable")
        if (candidate.fullScreenShare) return FrameDecision.Drop("fullscreen_share", pause = true)
        if (candidate.overlayVisible || candidate.keyboardVisible || candidate.statusBarOnly) {
            return FrameDecision.Drop("chrome_occlusion")
        }
        if (!candidate.sourceStable) return FrameDecision.Drop("source_unstable")
        val identity = candidate.identity ?: return FrameDecision.Drop("missing_identity", pause = true)
        if (!ControlPolicy.isEligiblePackage(identity.packageName)) {
            return FrameDecision.Drop("blocked_package", pause = true)
        }
        val granted = candidate.grantedPackage.trim()
        if (granted != ControlPolicy.ALL_PACKAGES_TOKEN && identity.packageName != granted) {
            return FrameDecision.Drop("package_mismatch", pause = true)
        }
        if (!LiveGrant.browserSourceMatches(candidate.grantedOrigin, candidate.currentOrigin) &&
            candidate.grantedOrigin != null
        ) {
            return FrameDecision.Drop("origin_mismatch", pause = true)
        }
        val window = candidate.window ?: return FrameDecision.Drop("missing_tree")
        if (window.packageName != identity.packageName || window.windowId != identity.windowId) {
            return FrameDecision.Drop("window_mismatch", pause = true)
        }
        if (!candidate.treeComplete) return FrameDecision.Drop("incomplete_tree", pause = true)
        val texts = ArrayList<String>()
        var password = false
        fun walk(node: com.xgrass.chat.cua.WindowNode?) {
            if (node == null) return
            if (node.password) password = true
            node.text?.let { texts += it }
            node.children.forEach { walk(it) }
        }
        walk(window.root)
        if (password || WindowOcr.isSensitivePage(texts.asSequence())) {
            return FrameDecision.Drop("sensitive_ui", pause = true)
        }
        val bytes = candidate.frame.bytes
        if (bytes.isEmpty()) return FrameDecision.Drop("empty_frame")
        val frame = synchronized(lock) {
            if (lastIdentity != null && lastIdentity != identity) {
                gated = true
                windowVersion += 1L
                lastIdentity = identity
                return FrameDecision.Drop("window_changed", pause = true)
            }
            lastIdentity = identity
            seq += 1L
            SafeFrame(
                bytes = bytes,
                width = candidate.frame.width,
                height = candidate.frame.height,
                frameSeq = seq,
                capturedAtElapsed = candidate.capturedAtElapsed.coerceAtLeast(clock()),
                windowVersion = windowVersion,
                packageName = identity.packageName,
                windowId = identity.windowId,
                rotation = candidate.rotation,
                crop = candidate.frame.windowBounds.ifEmpty { listOf(0, 0, candidate.frame.width, candidate.frame.height) },
            )
        }
        return FrameDecision.Allow(frame)
    }
}

package com.xgrass.chat.live

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

enum class LiveSessionPhase {
    Idle,
    Checking,
    AwaitingConsent,
    Connecting,
    WaitingForTarget,
    Live,
    Paused,
    Handoff,
    Stopping,
    Ended,
    Failed,
}

enum class LiveMediaPhase {
    Idle,
    Active,
    Paused,
    Closed,
    Failed,
}

enum class LiveActionPhase {
    Closed,
    Accepting,
    Frozen,
}

/** Independent activity states; never inferred from a single `isLive` flag. */
data class LiveActivityState(
    val recording: LiveMediaPhase = LiveMediaPhase.Idle,
    val uploadingFrames: LiveMediaPhase = LiveMediaPhase.Idle,
    val modelPlayback: LiveMediaPhase = LiveMediaPhase.Idle,
    val actionQueue: LiveActionPhase = LiveActionPhase.Closed,
)

data class LivePreflight(
    val ok: Boolean = true,
    val checks: Map<String, Boolean> = emptyMap(),
    val reasons: List<String> = emptyList(),
)

data class LiveSessionState(
    val phase: LiveSessionPhase = LiveSessionPhase.Idle,
    val liveEpoch: Long = 0L,
    val turnEpoch: Long = 0L,
    val grant: LiveGrant? = null,
    val pendingDraft: LiveGrantDraft? = null,
    val activity: LiveActivityState = LiveActivityState(),
    val remainingMs: Long? = null,
    val preflight: LivePreflight? = null,
    val reason: String? = null,
) {
    val isLive: Boolean get() = phase == LiveSessionPhase.Live
    val canOfferWrites: Boolean get() = phase == LiveSessionPhase.Live && grant?.permissions?.allowWrites == true
}

/**
 * Ordered local shutdown hooks. Closing media and local writes always happens
 * first, then tool cancellation, buffer clearing and resource release. Each
 * step is invoked once per live epoch even for duplicate/late stop events.
 */
interface LiveControlSink {
    fun closeLocalCaptureAndWrites(liveEpoch: Long, reason: String) {}
    fun cancelTools(liveEpoch: Long, reason: String) {}
    fun clearBuffers(liveEpoch: Long, reason: String) {}
    fun releaseResources(liveEpoch: Long, reason: String) {}
    fun cancelTurn(liveEpoch: Long, previousTurnEpoch: Long, newTurnEpoch: Long, reason: String) {}
}

sealed interface LiveTransitionResult {
    data class Ok(val state: LiveSessionState) : LiveTransitionResult
    data class Rejected(val code: String, val message: String) : LiveTransitionResult
}

/**
 * Authoritative in-memory Live session state machine.
 *
 * - Every new connection gets a new monotonic `liveEpoch`; barge-in and
 *   cancellation advance `turnEpoch`.
 * - All asynchronous transport/tool callbacks must check `isCurrentLive` /
 *   `isCurrentTurn` before mutating state or dispatching work.
 * - Stop, expiry, lock, node exit, backend loss, projection stop and remote
 *   revoke all converge on one idempotent shutdown path.
 * - Nothing is persisted; a recreated instance always starts at Idle.
 */
class LiveSessionController(
    private val clock: () -> Long,
    sink: LiveControlSink = object : LiveControlSink {},
) {
    private val lock = Any()
    private val _state = MutableStateFlow(LiveSessionState())
    val state: StateFlow<LiveSessionState> = _state
    private val cleanedEpochs = LinkedHashSet<Long>()
    private var sink: LiveControlSink = sink

    fun setSink(sink: LiveControlSink) {
        synchronized(lock) { this.sink = sink }
    }

    fun tick(): LiveSessionState {
        val now = clock()
        var expired: LiveSessionState? = null
        val current = synchronized(lock) {
            val cur = _state.value
            if (cur.phase == LiveSessionPhase.Stopping || isTerminal(cur.phase)) return@synchronized cur
            val grant = cur.grant
            if (grant != null && grant.isExpired(now) && cur.phase != LiveSessionPhase.Handoff) {
                val stopped = beginStopLocked(cur, "expired")
                expired = stopped
                stopped
            } else if (grant != null && cur.remainingMs != grant.remainingMs(now)) {
                val next = cur.copy(remainingMs = grant.remainingMs(now))
                _state.value = next
                next
            } else cur
        }
        expired?.let { runCleanup(it.liveEpoch, "expired") }
        return _state.value
    }

    private fun isTerminal(phase: LiveSessionPhase): Boolean =
        phase == LiveSessionPhase.Idle || phase == LiveSessionPhase.Ended || phase == LiveSessionPhase.Failed

    /**
     * Start a fresh check/connection attempt. Duplicate presses while a session
     * is checking/active/stopping are idempotent and never open a second epoch.
     */
    fun beginCheck(): LiveSessionState {
        synchronized(lock) {
            val cur = _state.value
            if (!isTerminal(cur.phase)) return cur
            val epoch = cur.liveEpoch + 1L
            val next = LiveSessionState(
                phase = LiveSessionPhase.Checking,
                liveEpoch = epoch,
                turnEpoch = 0L,
                grant = null,
                pendingDraft = null,
                activity = LiveActivityState(),
                remainingMs = null,
                preflight = null,
                reason = null,
            )
            _state.value = next
            return next
        }
    }

    fun updatePreflight(preflight: LivePreflight): LiveSessionState {
        synchronized(lock) {
            val cur = _state.value
            if (cur.phase != LiveSessionPhase.Checking && cur.phase != LiveSessionPhase.AwaitingConsent) return cur
            val next = cur.copy(preflight = preflight)
            _state.value = next
            return next
        }
    }

    fun failPreflight(reason: String, message: String = ""): LiveSessionState {
        val failed = synchronized(lock) {
            val cur = _state.value
            if (cur.phase != LiveSessionPhase.Checking) return cur
            val next = cur.copy(
                phase = LiveSessionPhase.Failed,
                reason = reason.ifBlank { "preflight_failed" },
            )
            _state.value = next
            next
        }
        return failed
    }

    fun prepareConsent(draft: LiveGrantDraft): LiveTransitionResult {
        val error = draft.validate()
        if (error != null) {
            return LiveTransitionResult.Rejected(error, "实时协助授权参数无效：$error")
        }
        synchronized(lock) {
            val cur = _state.value
            if (cur.phase != LiveSessionPhase.Checking) {
                return LiveTransitionResult.Rejected("INVALID_STATE", "当前状态不能请求授权")
            }
            val next = cur.copy(
                phase = LiveSessionPhase.AwaitingConsent,
                pendingDraft = draft,
                reason = null,
            )
            _state.value = next
            return LiveTransitionResult.Ok(next)
        }
    }

    /** Only this explicit phone-side approval creates a timed grant. */
    fun approveConsent(): LiveTransitionResult {
        val now = clock()
        synchronized(lock) {
            val cur = _state.value
            if (cur.phase != LiveSessionPhase.AwaitingConsent) {
                return LiveTransitionResult.Rejected("INVALID_STATE", "当前没有等待确认的授权")
            }
            val draft = cur.pendingDraft
                ?: return LiveTransitionResult.Rejected("INVALID_STATE", "缺少授权参数")
            val error = draft.validate()
            if (error != null) {
                return LiveTransitionResult.Rejected(error, "实时协助授权参数无效：$error")
            }
            val grant = LiveGrant(
                liveEpoch = cur.liveEpoch,
                backend = draft.backend.trim().lowercase(),
                route = draft.route.trim().lowercase(),
                targetPackage = draft.targetPackage.trim(),
                browserOrigin = draft.browserOrigin?.trim(),
                destination = draft.destination.trim(),
                model = draft.model.trim(),
                permissions = draft.permissions,
                issuedAtElapsed = now,
                deadlineElapsed = now + draft.durationMs,
            )
            val next = cur.copy(
                phase = LiveSessionPhase.Connecting,
                grant = grant,
                pendingDraft = null,
                remainingMs = draft.durationMs,
                activity = LiveActivityState(),
                reason = null,
            )
            _state.value = next
            return LiveTransitionResult.Ok(next)
        }
    }

    fun rejectConsent(reason: String = "consent_rejected"): LiveSessionState {
        val transitioned = synchronized(lock) {
            val cur = _state.value
            if (cur.phase != LiveSessionPhase.AwaitingConsent && cur.phase != LiveSessionPhase.Checking) {
                return cur
            }
            val next = cur.copy(
                phase = LiveSessionPhase.Ended,
                pendingDraft = null,
                grant = null,
                activity = LiveActivityState(),
                remainingMs = null,
                reason = reason,
            )
            _state.value = next
            next
        }
        return transitioned
    }

    fun markWaitingForTarget(): LiveSessionState {
        val expired = expireIfNeeded()
        if (expired != null) return expired
        synchronized(lock) {
            val cur = _state.value
            if (cur.phase != LiveSessionPhase.Connecting && cur.phase != LiveSessionPhase.WaitingForTarget) return cur
            if (cur.phase == LiveSessionPhase.WaitingForTarget) return cur
            val next = cur.copy(phase = LiveSessionPhase.WaitingForTarget)
            _state.value = next
            return next
        }
    }

    fun markLive(): LiveTransitionResult {
        expireIfNeeded()
        synchronized(lock) {
            val cur = _state.value
            if (cur.phase != LiveSessionPhase.Connecting && cur.phase != LiveSessionPhase.WaitingForTarget) {
                return LiveTransitionResult.Rejected("INVALID_STATE", "当前状态不能进入实时会话")
            }
            val grant = cur.grant
                ?: return LiveTransitionResult.Rejected("INVALID_STATE", "缺少授权")
            if (grant.isExpired(clock())) {
                return LiveTransitionResult.Rejected("CONTROL_EXPIRED", "实时协助授权已过期")
            }
            val perms = grant.permissions
            val next = cur.copy(
                phase = LiveSessionPhase.Live,
                activity = LiveActivityState(
                    recording = if (perms.microphone) LiveMediaPhase.Active else LiveMediaPhase.Idle,
                    uploadingFrames = if (perms.continuousScreen) LiveMediaPhase.Active else LiveMediaPhase.Idle,
                    modelPlayback = LiveMediaPhase.Idle,
                    actionQueue = LiveActionPhase.Accepting,
                ),
                remainingMs = grant.remainingMs(clock()),
                reason = null,
            )
            _state.value = next
            return LiveTransitionResult.Ok(next)
        }
    }

    /**
     * Barge-in: freeze/cancel the old turn, stop local playback, keep listening.
     * The returned turn epoch invalidates every earlier async result.
     */
    fun bargeIn(reason: String = "barge_in"): Long {
        val transitioned = synchronized(lock) {
            val cur = _state.value
            if (!cur.isLive) return@synchronized null
            val oldTurn = cur.turnEpoch
            val nextTurn = oldTurn + 1L
            val next = cur.copy(
                turnEpoch = nextTurn,
                activity = cur.activity.copy(
                    modelPlayback = LiveMediaPhase.Closed,
                    actionQueue = LiveActionPhase.Frozen,
                ),
                reason = reason,
            )
            _state.value = next
            Triple(cur.liveEpoch, oldTurn, nextTurn)
        }
        if (transitioned != null) {
            runCatching { sink.cancelTurn(transitioned.first, transitioned.second, transitioned.third, reason) }
            return transitioned.third
        }
        return synchronized(lock) { _state.value.turnEpoch }
    }

    /** Cancel the current turn without changing media; old results are stale. */
    fun cancelTurn(reason: String = "turn_cancelled"): Long {
        val transitioned = synchronized(lock) {
            val cur = _state.value
            if (!cur.isLive && cur.phase != LiveSessionPhase.Paused) return@synchronized null
            val oldTurn = cur.turnEpoch
            val nextTurn = oldTurn + 1L
            val next = cur.copy(
                turnEpoch = nextTurn,
                activity = cur.activity.copy(
                    modelPlayback = LiveMediaPhase.Closed,
                    actionQueue = LiveActionPhase.Frozen,
                ),
                reason = reason,
            )
            _state.value = next
            Triple(cur.liveEpoch, oldTurn, nextTurn)
        }
        if (transitioned != null) {
            runCatching { sink.cancelTurn(transitioned.first, transitioned.second, transitioned.third, reason) }
            return transitioned.third
        }
        return synchronized(lock) { _state.value.turnEpoch }
    }

    /** Allow the new turn's actions after a barge-in/cancel while still live. */
    fun resumeActionsAfterBargeIn(): Boolean = synchronized(lock) {
        val cur = _state.value
        if (!cur.isLive) return false
        _state.value = cur.copy(
            activity = cur.activity.copy(actionQueue = LiveActionPhase.Accepting),
        )
        true
    }

    /** Phone-holder pause: close uploads/recording/writes, keep deadline running. */
    fun pause(reason: String = "user_pause"): LiveSessionState {
        val transitioned = synchronized(lock) {
            val cur = _state.value
            if (cur.phase != LiveSessionPhase.Live) return@synchronized null
            val oldTurn = cur.turnEpoch
            val nextTurn = oldTurn + 1L
            val next = cur.copy(
                phase = LiveSessionPhase.Paused,
                turnEpoch = nextTurn,
                activity = cur.activity.copy(
                    recording = if (cur.activity.recording == LiveMediaPhase.Active) LiveMediaPhase.Paused else cur.activity.recording,
                    uploadingFrames = if (cur.activity.uploadingFrames == LiveMediaPhase.Active) LiveMediaPhase.Paused else cur.activity.uploadingFrames,
                    modelPlayback = LiveMediaPhase.Closed,
                    actionQueue = LiveActionPhase.Frozen,
                ),
                remainingMs = cur.grant?.remainingMs(clock()),
                reason = reason,
            )
            _state.value = next
            Triple(cur.liveEpoch, oldTurn, nextTurn)
        }
        if (transitioned != null) {
            runCatching { sink.cancelTurn(transitioned.first, transitioned.second, transitioned.third, reason) }
            return synchronized(lock) { _state.value }
        }
        return _state.value
    }

    /** Resume is only accepted from the phone UI and never extends the deadline. */
    fun resume(): LiveTransitionResult {
        val expired = expireIfNeeded()
        if (expired != null) {
            return LiveTransitionResult.Rejected("CONTROL_EXPIRED", "实时协助授权已过期")
        }
        synchronized(lock) {
            val cur = _state.value
            if (cur.phase != LiveSessionPhase.Paused) {
                return LiveTransitionResult.Rejected("INVALID_STATE", "当前没有暂停的实时协助")
            }
            val grant = cur.grant ?: return LiveTransitionResult.Rejected("INVALID_STATE", "缺少授权")
            val perms = grant.permissions
            val next = cur.copy(
                phase = LiveSessionPhase.Live,
                turnEpoch = cur.turnEpoch + 1L,
                activity = LiveActivityState(
                    recording = if (perms.microphone) LiveMediaPhase.Active else LiveMediaPhase.Idle,
                    uploadingFrames = if (perms.continuousScreen) LiveMediaPhase.Active else LiveMediaPhase.Idle,
                    modelPlayback = LiveMediaPhase.Idle,
                    actionQueue = LiveActionPhase.Accepting,
                ),
                remainingMs = grant.remainingMs(clock()),
                reason = null,
            )
            _state.value = next
            return LiveTransitionResult.Ok(next)
        }
    }

    /** Handoff keeps the user's page untouched: close everything, then summarize locally. */
    fun enterHandoff(reason: String = "user_handoff"): LiveSessionState {
        val cleaned = synchronized(lock) {
            val cur = _state.value
            if (cur.phase == LiveSessionPhase.Handoff) return@synchronized cur
            if (isTerminal(cur.phase) || cur.phase == LiveSessionPhase.Stopping) return@synchronized cur
            val next = cur.copy(
                phase = LiveSessionPhase.Handoff,
                grant = null,
                pendingDraft = null,
                activity = LiveActivityState(
                    recording = LiveMediaPhase.Closed,
                    uploadingFrames = LiveMediaPhase.Closed,
                    modelPlayback = LiveMediaPhase.Closed,
                    actionQueue = LiveActionPhase.Closed,
                ),
                remainingMs = 0L,
                reason = reason,
            )
            _state.value = next
            next
        }
        runCleanup(cleaned.liveEpoch, reason)
        return cleaned
    }

    fun finishHandoff(): LiveSessionState = synchronized(lock) {
        val cur = _state.value
        if (cur.phase != LiveSessionPhase.Handoff) return cur
        val next = cur.copy(phase = LiveSessionPhase.Ended)
        _state.value = next
        next
    }

    /** Idempotent local-first stop: media/writes closed before tool cancellation. */
    fun stop(reason: String = "manual_stop"): LiveSessionState {
        val stopped = synchronized(lock) {
            val cur = _state.value
            if (isTerminal(cur.phase) || cur.phase == LiveSessionPhase.Handoff) return@synchronized cur
            beginStopLocked(cur, reason)
        }
        runCleanup(stopped.liveEpoch, reason)
        return stopped
    }

    fun fail(reason: String, message: String = ""): LiveSessionState {
        val normalized = reason.ifBlank { "failed" }
        val stopped = synchronized(lock) {
            val cur = _state.value
            if (isTerminal(cur.phase) || cur.phase == LiveSessionPhase.Stopping ||
                cur.phase == LiveSessionPhase.Handoff
            ) return cur
            beginStopLocked(cur, normalized)
        }
        runCleanup(stopped.liveEpoch, stopped.reason ?: normalized, LiveSessionPhase.Failed)
        return _state.value
    }

    private fun beginStopLocked(cur: LiveSessionState, reason: String): LiveSessionState {
        val next = cur.copy(
            phase = LiveSessionPhase.Stopping,
            grant = null,
            pendingDraft = null,
            activity = LiveActivityState(
                recording = LiveMediaPhase.Closed,
                uploadingFrames = LiveMediaPhase.Closed,
                modelPlayback = LiveMediaPhase.Closed,
                actionQueue = LiveActionPhase.Closed,
            ),
            remainingMs = 0L,
            reason = reason,
        )
        _state.value = next
        return next
    }

    private fun runCleanup(
        liveEpoch: Long,
        reason: String,
        finalPhase: LiveSessionPhase = LiveSessionPhase.Ended,
    ) {
        if (liveEpoch <= 0L) return
        val shouldRun = synchronized(lock) {
            if (cleanedEpochs.contains(liveEpoch)) return@synchronized false
            cleanedEpochs.add(liveEpoch)
            if (cleanedEpochs.size > 64) cleanedEpochs.remove(cleanedEpochs.first())
            true
        }
        if (!shouldRun) return
        val sink = this.sink
        // Strict order: close local capture/writes -> cancel tools -> clear
        // buffers -> release resources. Each step is isolated.
        runCatching { sink.closeLocalCaptureAndWrites(liveEpoch, reason) }
        runCatching { sink.cancelTools(liveEpoch, reason) }
        runCatching { sink.clearBuffers(liveEpoch, reason) }
        runCatching { sink.releaseResources(liveEpoch, reason) }
        synchronized(lock) {
            val cur = _state.value
            if (cur.liveEpoch == liveEpoch && cur.phase == LiveSessionPhase.Stopping) {
                val next = cur.copy(phase = finalPhase)
                _state.value = next
            }
        }
    }

    private fun expireIfNeeded(): LiveSessionState? {
        val now = clock()
        val expired = synchronized(lock) {
            val cur = _state.value
            val grant = cur.grant
            if (grant != null && grant.isExpired(now) && cur.phase != LiveSessionPhase.Handoff &&
                cur.phase != LiveSessionPhase.Stopping && !isTerminal(cur.phase)
            ) {
                beginStopLocked(cur, "expired")
            } else null
        }
        expired?.let { runCleanup(it.liveEpoch, "expired") }
        return expired
    }

    fun isCurrentLive(liveEpoch: Long): Boolean = synchronized(lock) {
        val cur = _state.value
        cur.liveEpoch == liveEpoch &&
            (cur.phase == LiveSessionPhase.Live || cur.phase == LiveSessionPhase.Paused)
    }

    fun isCurrentTurn(liveEpoch: Long, turnEpoch: Long): Boolean = synchronized(lock) {
        val cur = _state.value
        cur.liveEpoch == liveEpoch &&
            cur.turnEpoch == turnEpoch &&
            (cur.phase == LiveSessionPhase.Live || cur.phase == LiveSessionPhase.Paused)
    }

    /** Gate checked immediately before dispatching any Live system action. */
    fun canDispatch(liveEpoch: Long, turnEpoch: Long, write: Boolean): Boolean {
        val now = clock()
        return synchronized(lock) {
            val cur = _state.value
            val grant = cur.grant
            grant != null &&
                cur.phase == LiveSessionPhase.Live &&
                cur.liveEpoch == liveEpoch &&
                cur.turnEpoch == turnEpoch &&
                cur.activity.actionQueue == LiveActionPhase.Accepting &&
                !grant.isExpired(now) &&
                (!write || grant.permissions.allowWrites)
        }
    }

    fun snapshot(): LiveSessionState = _state.value
}

package com.xgrass.chat.cua

import com.google.gson.JsonArray
import com.google.gson.JsonObject
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/**
 * UI/notification-only task progress. It intentionally carries no input text,
 * window content, screenshots or clipboard data; only app identity and phase.
 */
data class ControlTaskProgress(
    val packageName: String = "",
    val appLabel: String = "",
    val phase: String = PHASE_READING,
    val steps: Int = 0,
    val startedAtElapsed: Long = 0L,
) {
    companion object {
        const val PHASE_READING = "reading"
        const val PHASE_ACTING = "acting"
        const val PHASE_PAUSED = "paused"
    }
}

/** Authoritative control state projected to Rust. Never persisted. */
data class ControlProjection(
    val state: String = STATE_OFF,
    val grantEpoch: Long = 0L,
    val hostEpoch: String = "",
    val packages: List<String> = emptyList(),
    val allowScreenshot: Boolean = false,
    val accessibilityBound: Boolean = false,
    val remainingMs: Long? = null,
    val reason: String? = null,
    /** Authoritative target route selected by the phone holder. */
    val route: String = ROUTE_MAIN,
    /** Screen/surface instance epoch bound to this grant. */
    val surfaceEpoch: Long = 0L,
    /** On-device OCR permission; snapshot upload permission stays allowScreenshot. */
    val allowLocalOcr: Boolean = false,
) {
    val isActive: Boolean get() = state == STATE_ACTIVE

    fun toJson(): JsonObject = JsonObject().apply {
        addProperty("state", state)
        addProperty("grantEpoch", grantEpoch)
        addProperty("hostEpoch", hostEpoch)
        add("packages", JsonArray().apply { packages.forEach { add(it) } })
        addProperty("allowScreenshot", allowScreenshot)
        addProperty("accessibilityBound", accessibilityBound)
        if (remainingMs != null) addProperty("remainingMs", remainingMs) else add("remainingMs", com.google.gson.JsonNull.INSTANCE)
        if (reason != null) addProperty("reason", reason) else add("reason", com.google.gson.JsonNull.INSTANCE)
        addProperty("route", route)
        addProperty("surfaceEpoch", surfaceEpoch)
        addProperty("allowLocalOcr", allowLocalOcr)
    }

    companion object {
        const val STATE_OFF = "Off"
        const val STATE_NEEDS_ACCESSIBILITY = "NeedsAccessibility"
        const val STATE_READY_TO_GRANT = "ReadyToGrant"
        const val STATE_ACTIVE = "Active"
        const val STATE_PAUSED = "Paused"
        const val STATE_EXPIRED = "Expired"
        const val ROUTE_MAIN = "main"
        const val ROUTE_BACKGROUND = "background"
    }
}

sealed interface GrantResult {
    data object Granted : GrantResult
    data class Rejected(val code: String, val message: String) : GrantResult
}

/**
 * Authoritative phone-side authorization holder.
 *
 * - Only the UI calls [grant] on the main thread after explicit user action.
 * - Deadline is checked with a monotonic clock ([SystemClock.elapsedRealtime]).
 * - Nothing is written to DB, prefs, SavedStateHandle or sync.
 * - Any stop/expiry/lock/accessibility loss/node stop/remote revoke invalidates
 *   the current grant immediately and bumps nothing for old tasks to reuse.
 */
class ControlSession(
    private val clock: () -> Long,
    private val audit: (String) -> Unit = {},
) {
    private val lock = Any()
    private val _state = MutableStateFlow(ControlProjection())
    val state: StateFlow<ControlProjection> = _state
    private val _task = MutableStateFlow<ControlTaskProgress?>(null)
    val taskProgress: StateFlow<ControlTaskProgress?> = _task
    private var deadlineElapsed: Long = 0L
    private var onInvalidated: ((Long, String) -> Unit)? = null
    private var onPaused: ((Long, String) -> Unit)? = null
    private var ownerTaskId: Long? = null
    private var actionEpoch: Long = 0L

    fun setInvalidationListener(listener: (Long, String) -> Unit) {
        synchronized(lock) { onInvalidated = listener }
    }

    /** Pause is not revocation: owners keep their lease and snapshots are dropped. */
    fun setPauseListener(listener: (Long, String) -> Unit) {
        synchronized(lock) { onPaused = listener }
    }

    /** Bind the task that currently owns the task lease; resume only accepts it. */
    fun bindOwnerTask(taskId: Long) {
        synchronized(lock) {
            if (ownerTaskId == null) ownerTaskId = taskId
        }
    }

    fun ownerTaskId(): Long? = synchronized(lock) { ownerTaskId }

    fun actionEpoch(): Long = synchronized(lock) { actionEpoch }

    fun setHostEpoch(epoch: String) {
        val updated = synchronized(lock) {
            val current = _state.value
            if (current.hostEpoch == epoch) return@synchronized null
            val next = current.copy(hostEpoch = epoch)
            _state.value = next
            next
        }
        if (updated != null) audit("host_epoch")
    }

    /** Re-check whether the user really enabled this accessibility service. */
    fun refreshAccessibility(bound: Boolean) {
        var invalidated = false
        val next = synchronized(lock) {
            val current = _state.value
            if (!bound) {
                val wasGranted = current.state == ControlProjection.STATE_ACTIVE ||
                    current.state == ControlProjection.STATE_PAUSED
                deadlineElapsed = 0L
                _task.value = null
                val next = current.copy(
                    state = ControlProjection.STATE_NEEDS_ACCESSIBILITY,
                    accessibilityBound = false,
                    packages = emptyList(),
                    allowScreenshot = false,
                    remainingMs = null,
                    reason = if (wasGranted) "accessibility_unbound" else null,
                )
                invalidated = wasGranted
                _state.value = next
                next
            } else {
                val next = when (current.state) {
                    ControlProjection.STATE_OFF,
                    ControlProjection.STATE_NEEDS_ACCESSIBILITY -> current.copy(
                        state = ControlProjection.STATE_READY_TO_GRANT,
                        accessibilityBound = true,
                        reason = null,
                    )
                    else -> current.copy(accessibilityBound = true)
                }
                _state.value = next
                next
            }
        }
        if (invalidated) notifyInvalidated(next.grantEpoch, next.reason ?: "accessibility_unbound")
        audit("accessibility_${if (bound) "bound" else "unbound"}")
    }

    fun grant(
        packages: Collection<String>,
        durationMs: Long,
        allowScreenshot: Boolean,
        accessibilityBound: Boolean,
        notificationsAvailable: Boolean,
        route: String = ControlProjection.ROUTE_MAIN,
        allowLocalOcr: Boolean = false,
        backgroundReady: Boolean = false,
        backgroundSupported: Boolean = true,
    ): GrantResult {
        val now = clock()
        var invalidatedEpoch: Long? = null
        val result = synchronized(lock) {
            val current = _state.value
            val normalizedRoute = route.trim().lowercase()
            if (normalizedRoute != ControlProjection.ROUTE_MAIN &&
                normalizedRoute != ControlProjection.ROUTE_BACKGROUND
            ) {
                return@synchronized GrantResult.Rejected("INVALID_ROUTE", "invalid target screen route")
            }
            if (normalizedRoute == ControlProjection.ROUTE_BACKGROUND) {
                if (!backgroundSupported) {
                    return@synchronized GrantResult.Rejected(
                        "API_UNSUPPORTED",
                        "当前系统低于 Android 14，不支持后台屏。",
                    )
                }
                if (!backgroundReady) {
                    return@synchronized GrantResult.Rejected(
                        "ROUTE_UNAVAILABLE",
                        "后台屏通道未就绪，不会改用主屏。",
                    )
                }
            }
            if (!accessibilityBound && normalizedRoute == ControlProjection.ROUTE_MAIN) {
                val next = current.copy(
                    state = ControlProjection.STATE_NEEDS_ACCESSIBILITY,
                    accessibilityBound = false,
                    packages = emptyList(),
                    allowScreenshot = false,
                    remainingMs = null,
                    reason = "accessibility_unavailable",
                    route = normalizedRoute,
                    allowLocalOcr = false,
                )
                _state.value = next
                return@synchronized GrantResult.Rejected(
                    "ACCESSIBILITY_UNAVAILABLE",
                    "请先在系统设置中启用 Xgrass 无障碍服务。",
                )
            }
            if (!notificationsAvailable) {
                val next = current.copy(
                    state = ControlProjection.STATE_READY_TO_GRANT,
                    accessibilityBound = true,
                    packages = emptyList(),
                    allowScreenshot = false,
                    remainingMs = null,
                    reason = "notifications_unavailable",
                )
                _state.value = next
                return@synchronized GrantResult.Rejected(
                    "NOTIFICATIONS_UNAVAILABLE",
                    "需要开启通知权限并显示常驻通知后才能开始限时控制。",
                )
            }
            val allowed = packages.asSequence()
                .map { it.trim() }
                .filter { ControlPolicy.isEligiblePackage(it) }
                .distinct()
                .toList()
            if (allowed.isEmpty()) {
                val next = current.copy(
                    state = ControlProjection.STATE_READY_TO_GRANT,
                    accessibilityBound = true,
                    packages = emptyList(),
                    allowScreenshot = false,
                    remainingMs = null,
                    reason = "no_apps_selected",
                )
                _state.value = next
                return@synchronized GrantResult.Rejected(
                    "NO_APPS_SELECTED",
                    "请至少选择一个允许控制的应用。",
                )
            }
            if (durationMs <= 0L) {
                return@synchronized GrantResult.Rejected("INVALID_DURATION", "控制时长无效。")
            }
            if (current.state == ControlProjection.STATE_ACTIVE || current.state == ControlProjection.STATE_PAUSED) {
                invalidatedEpoch = current.grantEpoch
            }
            val epoch = current.grantEpoch + 1L
            val surfaceEpoch = if (normalizedRoute == ControlProjection.ROUTE_BACKGROUND) {
                current.surfaceEpoch + 1L
            } else {
                0L
            }
            deadlineElapsed = now + durationMs
            ownerTaskId = null
            actionEpoch += 1L
            _task.value = null
            val next = ControlProjection(
                state = ControlProjection.STATE_ACTIVE,
                grantEpoch = epoch,
                hostEpoch = current.hostEpoch,
                packages = allowed,
                allowScreenshot = allowScreenshot,
                accessibilityBound = accessibilityBound,
                remainingMs = durationMs,
                reason = null,
                route = normalizedRoute,
                surfaceEpoch = surfaceEpoch,
                allowLocalOcr = allowLocalOcr,
            )
            _state.value = next
            GrantResult.Granted
        }
        invalidatedEpoch?.let { notifyInvalidated(it, "replaced") }
        audit(if (result is GrantResult.Granted) "grant" else "grant_rejected")
        return result
    }

    /** Expire on monotonic deadline. Call from ticker, request path and UI. */
    fun tick(): ControlProjection {
        val now = clock()
        var expired: ControlProjection? = null
        val next = synchronized(lock) {
            val current = _state.value
            val granted = current.state == ControlProjection.STATE_ACTIVE ||
                current.state == ControlProjection.STATE_PAUSED
            if (granted && now >= deadlineElapsed) {
                deadlineElapsed = 0L
                ownerTaskId = null
                actionEpoch += 1L
                _task.value = null
                val next = current.copy(
                    state = ControlProjection.STATE_EXPIRED,
                    packages = emptyList(),
                    allowScreenshot = false,
                    allowLocalOcr = false,
                    remainingMs = 0L,
                    reason = "expired",
                )
                _state.value = next
                expired = next
                next
            } else {
                if (granted) {
                    val remaining = (deadlineElapsed - now).coerceAtLeast(0L)
                    if (current.remainingMs != remaining) {
                        val next = current.copy(remainingMs = remaining)
                        _state.value = next
                        next
                    } else current
                } else current
            }
        }
        expired?.let { notifyInvalidated(it.grantEpoch, "expired") }
        return next
    }

    /** Immediate invalidation: manual stop, lock screen, node stop, remote revoke. */
    fun revoke(reason: String) {
        val revoked = synchronized(lock) {
            val current = _state.value
            if (current.state != ControlProjection.STATE_ACTIVE &&
                current.state != ControlProjection.STATE_PAUSED &&
                current.state != ControlProjection.STATE_READY_TO_GRANT &&
                current.state != ControlProjection.STATE_NEEDS_ACCESSIBILITY
            ) {
                return
            }
            ownerTaskId = null
            actionEpoch += 1L
            _task.value = null
            if (current.state == ControlProjection.STATE_ACTIVE ||
                current.state == ControlProjection.STATE_PAUSED
            ) {
                deadlineElapsed = 0L
                val next = current.copy(
                    state = ControlProjection.STATE_EXPIRED,
                    packages = emptyList(),
                    allowScreenshot = false,
                    allowLocalOcr = false,
                    remainingMs = 0L,
                    reason = reason,
                )
                _state.value = next
                next
            } else {
                // No active grant; keep the accessibility/ready projection.
                val next = current.copy(
                    packages = emptyList(),
                    allowScreenshot = false,
                    allowLocalOcr = false,
                    remainingMs = null,
                    reason = if (reason == "remote_revoke" || reason == "manual_stop") null else current.reason,
                )
                _state.value = next
                next
            }
        }
        notifyInvalidated(revoked.grantEpoch, reason)
        audit("revoke_$reason")
    }

    fun pause(reason: String) {
        val paused = synchronized(lock) {
            val current = _state.value
            if (current.state != ControlProjection.STATE_ACTIVE) return
            actionEpoch += 1L
            val next = current.copy(
                state = ControlProjection.STATE_PAUSED,
                reason = reason,
                remainingMs = (deadlineElapsed - clock()).coerceAtLeast(0L),
            )
            _state.value = next
            _task.value = _task.value?.copy(phase = ControlTaskProgress.PHASE_PAUSED)
            next
        }
        notifyPaused(paused.grantEpoch, reason)
        audit("pause")
    }

    /**
     * Resume only the original task and never extend the monotonic deadline.
     * Expiry while paused permanently invalidates the grant generation.
     */
    fun resume(taskId: Long? = null): GrantResult {
        val now = clock()
        var invalidatedEpoch: Long? = null
        val result = synchronized(lock) {
            val current = _state.value
            if (current.state == ControlProjection.STATE_EXPIRED) {
                return@synchronized GrantResult.Rejected("CONTROL_EXPIRED", "The timed control grant expired")
            }
            if (current.state != ControlProjection.STATE_PAUSED) {
                return@synchronized GrantResult.Rejected("CONTROL_NOT_GRANTED", "No paused control grant")
            }
            if (ownerTaskId != null && taskId != ownerTaskId) {
                return@synchronized GrantResult.Rejected("CONTROL_NOT_GRANTED", "Only the original task may resume this paused grant")
            }
            if (current.route == ControlProjection.ROUTE_MAIN && !current.accessibilityBound) {
                return@synchronized GrantResult.Rejected("ACCESSIBILITY_UNAVAILABLE", "Accessibility service is unavailable")
            }
            if (now >= deadlineElapsed) {
                deadlineElapsed = 0L
                ownerTaskId = null
                actionEpoch += 1L
                _task.value = null
                val next = current.copy(
                    state = ControlProjection.STATE_EXPIRED,
                    packages = emptyList(),
                    allowScreenshot = false,
                    allowLocalOcr = false,
                    remainingMs = 0L,
                    reason = "expired",
                )
                _state.value = next
                invalidatedEpoch = next.grantEpoch
                GrantResult.Rejected("CONTROL_EXPIRED", "The timed control grant expired")
            } else {
                actionEpoch += 1L
                val next = current.copy(
                    state = ControlProjection.STATE_ACTIVE,
                    remainingMs = (deadlineElapsed - now).coerceAtLeast(0L),
                    reason = null,
                )
                _state.value = next
                _task.value = _task.value?.copy(phase = ControlTaskProgress.PHASE_READING)
                GrantResult.Granted
            }
        }
        invalidatedEpoch?.let { notifyInvalidated(it, "expired") }
        audit(if (result is GrantResult.Granted) "resume" else "resume_rejected")
        return result
    }

    /** Called when the accessibility service is disconnected or node stops. */
    fun invalidateForNodeStop() {
        val current = synchronized(lock) {
            val cur = _state.value
            ownerTaskId = null
            actionEpoch += 1L
            _task.value = null
            if (cur.state == ControlProjection.STATE_ACTIVE || cur.state == ControlProjection.STATE_PAUSED) {
                deadlineElapsed = 0L
                val next = cur.copy(
                    state = ControlProjection.STATE_EXPIRED,
                    packages = emptyList(),
                    allowScreenshot = false,
                    allowLocalOcr = false,
                    remainingMs = 0L,
                    reason = "node_stopped",
                )
                _state.value = next
                next
            } else {
                cur
            }
        }
        notifyInvalidated(current.grantEpoch, "node_stopped")
        audit("node_stop")
    }

    fun projection(): ControlProjection = tick()

    fun isActiveNow(): Boolean = tick().isActive

    fun activeGrant(): Pair<Long, Set<String>>? {
        val p = tick()
        if (!p.isActive) return null
        return p.grantEpoch to p.packages.toSet()
    }

    /**
     * Update UI/notification progress for the current task. Only app identity
     * and a coarse phase are stored; never input text or window content.
     * Starting a grant alone does not show the overlay; the first real task
     * operation creates the progress entry.
     */
    fun updateTaskProgress(
        packageName: String,
        appLabel: String,
        phase: String,
    ) {
        synchronized(lock) {
            val current = _state.value
            if (current.state != ControlProjection.STATE_ACTIVE) return
            val existing = _task.value
            _task.value = ControlTaskProgress(
                packageName = packageName.ifBlank { existing?.packageName.orEmpty() },
                appLabel = appLabel.ifBlank { existing?.appLabel.orEmpty() },
                phase = phase,
                steps = existing?.steps ?: 0,
                startedAtElapsed = existing?.startedAtElapsed ?: clock(),
            )
        }
    }

    /** Count one successfully dispatched real write/action (never reads). */
    fun recordTaskStep(packageName: String, appLabel: String) {
        synchronized(lock) {
            if (_state.value.state != ControlProjection.STATE_ACTIVE) return
            val existing = _task.value
            _task.value = ControlTaskProgress(
                packageName = packageName.ifBlank { existing?.packageName.orEmpty() },
                appLabel = appLabel.ifBlank { existing?.appLabel.orEmpty() },
                phase = ControlTaskProgress.PHASE_READING,
                steps = (existing?.steps ?: 0) + 1,
                startedAtElapsed = existing?.startedAtElapsed ?: clock(),
            )
        }
    }

    /** Task finished normally: release lease and remove progress/overlay but keep the timed grant. */
    fun releaseTask(taskId: Long, grantEpoch: Long? = null) {
        synchronized(lock) {
            if (ownerTaskId == null || ownerTaskId == taskId) {
                if (grantEpoch == null || _state.value.grantEpoch == grantEpoch) {
                    ownerTaskId = null
                    _task.value = null
                }
            }
        }
    }

    fun deadlineFromNow(): Long = synchronized(lock) { deadlineElapsed }
    fun now(): Long = clock()

    private fun notifyInvalidated(epoch: Long, reason: String) {
        val listener = synchronized(lock) { onInvalidated }
        runCatching { listener?.invoke(epoch, reason) }
    }

    private fun notifyPaused(epoch: Long, reason: String) {
        val listener = synchronized(lock) { onPaused }
        runCatching { listener?.invoke(epoch, reason) }
    }
}

/** Shared package policy: Xgrass and system authorization screens are never controllable. */
object ControlPolicy {
    val SYSTEM_BLOCKED_PACKAGES = setOf(
        "android",
        "com.android.systemui",
        "com.android.settings",
        "com.android.permissioncontroller",
        "com.google.android.permissioncontroller",
        "com.android.packageinstaller",
        "com.google.android.packageinstaller",
        "com.xgrass.chat",
    )

    fun isEligiblePackage(packageName: String): Boolean {
        val pkg = packageName.trim()
        if (pkg.isEmpty()) return false
        if (pkg in SYSTEM_BLOCKED_PACKAGES) return false
        if (pkg.startsWith("com.android.internal")) return false
        return true
    }
}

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

/** Bounded capabilities reported by the selected backend. */
data class ControlCapabilities(
    val observe: Boolean = true,
    val launchApp: Boolean = false,
    val click: Boolean = true,
    val typeText: Boolean = true,
    val scroll: Boolean = true,
    val swipe: Boolean = false,
    val back: Boolean = true,
    val windowFrame: Boolean = false,
    val localOcr: Boolean = false,
) {
    fun toJson(): JsonObject = JsonObject().apply {
        addProperty("observe", observe)
        addProperty("launchApp", launchApp)
        addProperty("click", click)
        addProperty("typeText", typeText)
        addProperty("scroll", scroll)
        addProperty("swipe", swipe)
        addProperty("back", back)
        addProperty("windowFrame", windowFrame)
        addProperty("localOcr", localOcr)
    }
}

/** Authoritative control state projected to Rust. Never persisted. */
data class ControlProjection(
    val state: String = STATE_OFF,
    val grantEpoch: Long = 0L,
    val hostEpoch: String = "",
    val packages: List<String> = emptyList(),
    /** `selected` allowlist, or `system` for every eligible package including system UI. */
    val scope: String = SCOPE_SELECTED,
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
    /** Executing backend: accessibility | shizuku | wireless_adb. */
    val backend: String = BACKEND_ACCESSIBILITY,
    /** Execution channel instance epoch, bumped on new channel/authorization. */
    val backendEpoch: Long = 0L,
    /** Whether the selected backend is currently ready to observe/act. */
    val ready: Boolean = false,
    /** Task lease owner: worker | live. */
    val owner: String = OWNER_WORKER,
    val capabilities: ControlCapabilities = ControlCapabilities(),
    /** Voice-call default: no monotonic deadline while the grant stays Active/Paused. */
    val unlimited: Boolean = false,
) {
    val isActive: Boolean get() = state == STATE_ACTIVE
    val isUnlimitedGrant: Boolean
        get() = unlimited && (isActive || state == STATE_PAUSED)

    fun remainingLabel(en: Boolean = false): String {
        if (isUnlimitedGrant) return if (en) "no time limit" else "不限时"
        val total = ((remainingMs ?: 0L) / 1000L).coerceAtLeast(0L)
        return "%d:%02d".format(total / 60, total % 60)
    }

    fun remainingPhrase(en: Boolean = false): String {
        if (isUnlimitedGrant) return remainingLabel(en)
        return if (en) "${remainingLabel()} left" else "剩余 ${remainingLabel()}"
    }

    fun toJson(): JsonObject = JsonObject().apply {
        addProperty("state", state)
        addProperty("grantEpoch", grantEpoch)
        addProperty("hostEpoch", hostEpoch)
        add("packages", JsonArray().apply { packages.forEach { add(it) } })
        addProperty("scope", scope)
        addProperty("allowScreenshot", allowScreenshot)
        addProperty("accessibilityBound", accessibilityBound)
        if (remainingMs != null) addProperty("remainingMs", remainingMs) else add("remainingMs", com.google.gson.JsonNull.INSTANCE)
        if (reason != null) addProperty("reason", reason) else add("reason", com.google.gson.JsonNull.INSTANCE)
        addProperty("route", route)
        addProperty("surfaceEpoch", surfaceEpoch)
        addProperty("allowLocalOcr", allowLocalOcr)
        addProperty("backend", backend)
        addProperty("backendEpoch", backendEpoch)
        addProperty("ready", ready)
        addProperty("owner", owner)
        add("capabilities", capabilities.toJson())
        addProperty("unlimited", unlimited)
    }

    companion object {
        const val STATE_OFF = "Off"
        const val STATE_NEEDS_ACCESSIBILITY = "NeedsAccessibility"
        const val STATE_NEEDS_BACKEND = "NeedsBackend"
        const val STATE_READY_TO_GRANT = "ReadyToGrant"
        const val STATE_ACTIVE = "Active"
        const val STATE_PAUSED = "Paused"
        const val STATE_EXPIRED = "Expired"
        const val ROUTE_MAIN = "main"
        const val ROUTE_BACKGROUND = "background"
        const val BACKEND_ACCESSIBILITY = "accessibility"
        const val BACKEND_SHIZUKU = "shizuku"
        const val BACKEND_WIRELESS_ADB = "wireless_adb"
        const val OWNER_WORKER = "worker"
        const val OWNER_LIVE = "live"
        const val SCOPE_SELECTED = "selected"
        const val SCOPE_SYSTEM = "system"

        val BACKENDS = setOf(BACKEND_ACCESSIBILITY, BACKEND_SHIZUKU, BACKEND_WIRELESS_ADB)
        val OWNERS = setOf(OWNER_WORKER, OWNER_LIVE)
        val SCOPES = setOf(SCOPE_SELECTED, SCOPE_SYSTEM)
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
            val active = current.state == ControlProjection.STATE_ACTIVE ||
                current.state == ControlProjection.STATE_PAUSED
            // A non-accessibility grant must not be disturbed when the
            // accessibility service binds or unbinds.
            if (active && current.backend != ControlProjection.BACKEND_ACCESSIBILITY) {
                val next = current.copy(accessibilityBound = bound)
                if (next != current) _state.value = next
                return@synchronized if (next != current) next else current
            }
            if (!bound) {
                val wasGranted = active
                deadlineElapsed = 0L
                _task.value = null
                val next = current.copy(
                    state = ControlProjection.STATE_NEEDS_ACCESSIBILITY,
                    accessibilityBound = false,
                    ready = false,
                    packages = emptyList(),
                    allowScreenshot = false,
                    remainingMs = null,
                    reason = if (wasGranted) "accessibility_unbound" else null,
                    unlimited = false,
                )
                invalidated = wasGranted
                if (next != current) _state.value = next
                if (next != current) next else current
            } else {
                val next = when (current.state) {
                    ControlProjection.STATE_OFF,
                    ControlProjection.STATE_NEEDS_ACCESSIBILITY -> current.copy(
                        state = ControlProjection.STATE_READY_TO_GRANT,
                        accessibilityBound = true,
                        ready = true,
                        reason = null,
                    )
                    ControlProjection.STATE_NEEDS_BACKEND -> current.copy(
                        accessibilityBound = true,
                        ready = current.backend == ControlProjection.BACKEND_ACCESSIBILITY,
                    )
                    else -> current.copy(
                        accessibilityBound = true,
                        ready = if (current.backend == ControlProjection.BACKEND_ACCESSIBILITY) {
                            true
                        } else {
                            current.ready
                        },
                    )
                }
                if (next != current) _state.value = next
                if (next != current) next else current
            }
        }
        if (invalidated) notifyInvalidated(next.grantEpoch, next.reason ?: "accessibility_unbound")
        audit("accessibility_${if (bound) "bound" else "unbound"}")
    }

    /**
     * Update readiness for the selected backend channel instance. Events for
     * another backend or an old backend epoch are ignored. Losing the selected
     * backend invalidates the active grant immediately.
     */
    fun refreshBackend(
        backend: String,
        backendEpoch: Long,
        ready: Boolean,
        reason: String = "backend_lost",
    ): Boolean {
        val normalized = backend.trim().lowercase()
        var invalidated: ControlProjection? = null
        val matched = synchronized(lock) {
            val current = _state.value
            if (current.backend != normalized || current.backendEpoch != backendEpoch) {
                return@synchronized false
            }
            val active = current.state == ControlProjection.STATE_ACTIVE ||
                current.state == ControlProjection.STATE_PAUSED
            if (!ready) {
                if (active) {
                    deadlineElapsed = 0L
                    ownerTaskId = null
                    actionEpoch += 1L
                    _task.value = null
                    val next = current.copy(
                        state = ControlProjection.STATE_EXPIRED,
                        ready = false,
                        packages = emptyList(),
                        allowScreenshot = false,
                        allowLocalOcr = false,
                        remainingMs = 0L,
                        reason = reason,
                        unlimited = false,
                    )
                    _state.value = next
                    invalidated = next
                } else if (current.state == ControlProjection.STATE_READY_TO_GRANT ||
                    current.state == ControlProjection.STATE_NEEDS_BACKEND
                ) {
                    _state.value = current.copy(
                        state = ControlProjection.STATE_NEEDS_BACKEND,
                        ready = false,
                        reason = reason,
                    )
                }
            } else {
                _state.value = current.copy(ready = true, reason = if (current.isActive) null else current.reason)
            }
            true
        }
        invalidated?.let { notifyInvalidated(it.grantEpoch, reason) }
        if (matched) audit("backend_${normalized}_${if (ready) "ready" else "lost"}")
        return matched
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
        backend: String = ControlProjection.BACKEND_ACCESSIBILITY,
        owner: String = ControlProjection.OWNER_WORKER,
        backendReady: Boolean? = null,
        backendEpoch: Long? = null,
        surfaceEpoch: Long? = null,
        capabilities: ControlCapabilities? = null,
        scope: String = ControlProjection.SCOPE_SELECTED,
        unlimited: Boolean = false,
    ): GrantResult {
        val now = clock()
        var invalidatedEpoch: Long? = null
        val result = synchronized(lock) {
            val current = _state.value
            val normalizedRoute = route.trim().lowercase()
            val normalizedBackend = backend.trim().lowercase()
            val normalizedOwner = owner.trim().lowercase()
            if (normalizedRoute != ControlProjection.ROUTE_MAIN &&
                normalizedRoute != ControlProjection.ROUTE_BACKGROUND
            ) {
                return@synchronized GrantResult.Rejected("INVALID_ROUTE", "invalid target screen route")
            }
            if (normalizedBackend !in ControlProjection.BACKENDS) {
                return@synchronized GrantResult.Rejected("INVALID_BACKEND", "invalid control backend")
            }
            if (normalizedOwner !in ControlProjection.OWNERS) {
                return@synchronized GrantResult.Rejected("INVALID_OWNER", "invalid task owner")
            }
            val normalizedScope = scope.trim().lowercase().ifEmpty { ControlProjection.SCOPE_SELECTED }
            if (normalizedScope !in ControlProjection.SCOPES) {
                return@synchronized GrantResult.Rejected("INVALID_SCOPE", "invalid control scope")
            }
            val backendIsAccessibility = normalizedBackend == ControlProjection.BACKEND_ACCESSIBILITY
            val explicitBackendReady = backendReady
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
            if (normalizedRoute == ControlProjection.ROUTE_MAIN) {
                if (backendIsAccessibility && !accessibilityBound) {
                    val next = current.copy(
                        state = ControlProjection.STATE_NEEDS_ACCESSIBILITY,
                        accessibilityBound = false,
                        ready = false,
                        packages = emptyList(),
                        allowScreenshot = false,
                        remainingMs = null,
                        reason = "accessibility_unavailable",
                        route = normalizedRoute,
                        backend = normalizedBackend,
                        allowLocalOcr = false,
                    )
                    _state.value = next
                    return@synchronized GrantResult.Rejected(
                        "ACCESSIBILITY_UNAVAILABLE",
                        "请先在系统设置中启用 Xgrass 无障碍服务。",
                    )
                }
                if (!backendIsAccessibility && explicitBackendReady != true) {
                    val next = current.copy(
                        state = ControlProjection.STATE_NEEDS_BACKEND,
                        ready = false,
                        packages = emptyList(),
                        allowScreenshot = false,
                        remainingMs = null,
                        reason = "backend_unavailable",
                        route = normalizedRoute,
                        backend = normalizedBackend,
                        allowLocalOcr = false,
                    )
                    _state.value = next
                    return@synchronized GrantResult.Rejected(
                        "BACKEND_UNAVAILABLE",
                        "所选控制后端未就绪，不会改用其他后端或主屏。",
                    )
                }
            }
            if (!notificationsAvailable) {
                val next = current.copy(
                    state = if (normalizedBackend == ControlProjection.BACKEND_ACCESSIBILITY) {
                        ControlProjection.STATE_READY_TO_GRANT
                    } else {
                        ControlProjection.STATE_NEEDS_BACKEND
                    },
                    accessibilityBound = accessibilityBound,
                    ready = false,
                    packages = emptyList(),
                    allowScreenshot = false,
                    remainingMs = null,
                    reason = "notifications_unavailable",
                    backend = normalizedBackend,
                )
                _state.value = next
                return@synchronized GrantResult.Rejected(
                    "NOTIFICATIONS_UNAVAILABLE",
                    "需要开启通知权限并显示常驻通知后才能开始限时控制。",
                )
            }
            val allowed = if (normalizedScope == ControlProjection.SCOPE_SYSTEM) {
                listOf(ControlPolicy.ALL_PACKAGES_TOKEN)
            } else {
                packages.asSequence()
                    .map { it.trim() }
                    .filter { ControlPolicy.isEligiblePackage(it) }
                    .distinct()
                    .toList()
            }
            if (allowed.isEmpty()) {
                val next = current.copy(
                    state = if (normalizedBackend == ControlProjection.BACKEND_ACCESSIBILITY) {
                        ControlProjection.STATE_READY_TO_GRANT
                    } else {
                        ControlProjection.STATE_NEEDS_BACKEND
                    },
                    accessibilityBound = accessibilityBound,
                    ready = if (normalizedBackend == ControlProjection.BACKEND_ACCESSIBILITY) {
                        accessibilityBound
                    } else {
                        explicitBackendReady == true
                    },
                    packages = emptyList(),
                    allowScreenshot = false,
                    remainingMs = null,
                    reason = "no_apps_selected",
                    backend = normalizedBackend,
                )
                _state.value = next
                return@synchronized GrantResult.Rejected(
                    "NO_APPS_SELECTED",
                    "请至少选择一个允许控制的应用。",
                )
            }
            if (!unlimited && durationMs <= 0L) {
                return@synchronized GrantResult.Rejected("INVALID_DURATION", "控制时长无效。")
            }
            if (current.state == ControlProjection.STATE_ACTIVE || current.state == ControlProjection.STATE_PAUSED) {
                invalidatedEpoch = current.grantEpoch
            }
            val epoch = current.grantEpoch + 1L
            val resolvedSurfaceEpoch = surfaceEpoch ?: if (normalizedRoute == ControlProjection.ROUTE_BACKGROUND) {
                current.surfaceEpoch + 1L
            } else {
                0L
            }
            val resolvedBackendEpoch = backendEpoch ?: (current.backendEpoch + 1L)
            val resolvedReady = if (normalizedRoute == ControlProjection.ROUTE_BACKGROUND) {
                if (backendIsAccessibility) accessibilityBound && backgroundReady else backgroundReady
            } else if (backendIsAccessibility) {
                accessibilityBound
            } else {
                explicitBackendReady == true
            }
            val resolvedCapabilities = capabilities ?: ControlCapabilities(
                observe = true,
                launchApp = normalizedRoute == ControlProjection.ROUTE_MAIN,
                click = true,
                typeText = true,
                scroll = true,
                swipe = normalizedRoute == ControlProjection.ROUTE_MAIN,
                back = normalizedRoute == ControlProjection.ROUTE_MAIN,
                windowFrame = allowScreenshot && accessibilityBound,
                localOcr = allowLocalOcr && backendIsAccessibility,
            )
            deadlineElapsed = if (unlimited) Long.MAX_VALUE else now + durationMs
            ownerTaskId = null
            actionEpoch += 1L
            _task.value = null
            val next = ControlProjection(
                state = ControlProjection.STATE_ACTIVE,
                grantEpoch = epoch,
                hostEpoch = current.hostEpoch,
                packages = allowed,
                scope = normalizedScope,
                allowScreenshot = allowScreenshot,
                accessibilityBound = accessibilityBound,
                remainingMs = if (unlimited) null else durationMs,
                reason = null,
                route = normalizedRoute,
                surfaceEpoch = resolvedSurfaceEpoch,
                allowLocalOcr = allowLocalOcr,
                backend = normalizedBackend,
                backendEpoch = resolvedBackendEpoch,
                ready = resolvedReady,
                owner = normalizedOwner,
                capabilities = resolvedCapabilities,
                unlimited = unlimited,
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
            if (granted && current.unlimited) {
                current
            } else if (granted && now >= deadlineElapsed) {
                deadlineElapsed = 0L
                ownerTaskId = null
                actionEpoch += 1L
                _task.value = null
                val next = current.copy(
                    state = ControlProjection.STATE_EXPIRED,
                    ready = false,
                    packages = emptyList(),
                    allowScreenshot = false,
                    allowLocalOcr = false,
                    remainingMs = 0L,
                    reason = "expired",
                    unlimited = false,
                )
                _state.value = next
                expired = next
                next
            } else {
                if (granted) {
                    val remaining = (deadlineElapsed - now).coerceAtLeast(0L)
                    // Publish at whole-second granularity so notifications, JNI
                    // and Compose do not fire on every millisecond of countdown.
                    val published = current.remainingMs
                    val secondChanged = published == null ||
                        published / 1_000L != remaining / 1_000L
                    if (secondChanged) {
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
                    ready = false,
                    packages = emptyList(),
                    allowScreenshot = false,
                    allowLocalOcr = false,
                    remainingMs = 0L,
                    reason = reason,
                    unlimited = false,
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
                remainingMs = if (current.unlimited) null else (deadlineElapsed - clock()).coerceAtLeast(0L),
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
            if (!current.ready) {
                val code = if (current.backend == ControlProjection.BACKEND_ACCESSIBILITY) {
                    "ACCESSIBILITY_UNAVAILABLE"
                } else {
                    "BACKEND_UNAVAILABLE"
                }
                return@synchronized GrantResult.Rejected(code, "The selected control backend is unavailable")
            }
            if (!current.unlimited && now >= deadlineElapsed) {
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
                    unlimited = false,
                )
                _state.value = next
                invalidatedEpoch = next.grantEpoch
                GrantResult.Rejected("CONTROL_EXPIRED", "The timed control grant expired")
            } else {
                actionEpoch += 1L
                val next = current.copy(
                    state = ControlProjection.STATE_ACTIVE,
                    remainingMs = if (current.unlimited) null else (deadlineElapsed - now).coerceAtLeast(0L),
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
                    ready = false,
                    packages = emptyList(),
                    allowScreenshot = false,
                    allowLocalOcr = false,
                    remainingMs = 0L,
                    reason = "node_stopped",
                    unlimited = false,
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

    fun packageGranted(packageName: String): Boolean {
        val p = tick()
        return p.isActive && ControlPolicy.allows(p, packageName)
    }

    /** Full binding needed by backends before dispatching any action. */
    fun activeGrantBinding(): ControlProjection? {
        val p = tick()
        return if (p.isActive && p.ready) p else null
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

/**
 * Package policy for phone control.
 *
 * Xgrass itself is never controllable. System UI/settings/installers are
 * eligible when the holder picks them, or when the grant scope is `system`
 * (all eligible packages). Password, captcha and payment pages stay blocked
 * by the executor, not by package identity.
 */
object ControlPolicy {
    const val SELF_PACKAGE = "com.xgrass.chat"
    const val ALL_PACKAGES_TOKEN = "*"

    val SELF_BLOCKED_PACKAGES = setOf(SELF_PACKAGE)

    /** Only the host app; system UI is grantable. */
    val SYSTEM_BLOCKED_PACKAGES = SELF_BLOCKED_PACKAGES

    fun isSelfBlocked(packageName: String): Boolean {
        val pkg = packageName.trim()
        return pkg == SELF_PACKAGE || pkg.startsWith("com.android.internal")
    }

    fun isEligiblePackage(packageName: String): Boolean {
        val pkg = packageName.trim()
        if (pkg.isEmpty() || pkg == ALL_PACKAGES_TOKEN) return false
        if (isSelfBlocked(pkg)) return false
        return true
    }

    fun allowsAllEligible(projection: ControlProjection): Boolean {
        val scope = projection.scope.trim().lowercase()
        return scope == ControlProjection.SCOPE_SYSTEM ||
            projection.packages.any { it.trim() == ALL_PACKAGES_TOKEN }
    }

    fun allows(projection: ControlProjection, packageName: String): Boolean {
        if (!isEligiblePackage(packageName)) return false
        if (allowsAllEligible(projection)) return true
        return packageName.trim() in projection.packages
    }
}

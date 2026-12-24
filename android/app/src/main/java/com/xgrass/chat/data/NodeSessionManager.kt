package com.xgrass.chat.data

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import java.util.concurrent.atomic.AtomicLong

/** UI-visible session info. Never contains the node API key. */
data class SessionInfo(
    val generation: Long,
    val harnessId: String,
    val label: String,
    val origin: String,
    val source: String,
    val protocolVersion: Int,
    val capabilities: Map<String, Boolean>,
    val provider: String,
    val model: String,
    val workdir: String,
    val permission: String,
    val thinking: String,
    val trustedCertPem: String? = null,
    val tier: String? = null,
    val bindingHarnessId: String? = null,
    val credentialVersion: Long? = null,
)

/**
 * Typed auth outcome delivered to the connection layer. `confirmed` is true
 * only after a read-only `/api/meta` verification confirmed the node rejects
 * the active credential; ambiguous failures keep the session and saved key.
 */
data class NodeAuthFailure(
    val status: Int,
    val confirmed: Boolean,
    val source: ErrorSource = ErrorSource.NODE,
    val phase: RequestPhase = RequestPhase.BUSINESS,
    val upstreamStatus: Int? = null,
    val upstreamCode: String? = null,
    val code: String? = null,
    val message: String? = null,
)

/** Internal session object; token stays inside data/ and is never logged or rendered. */
class NodeSession internal constructor(
    val generation: Long,
    val harnessId: String,
    val label: String,
    val origin: String,
    val source: String,
    internal val token: String,
    val trustedCertPem: String?,
    val api: HarnessApi,
    val meta: NodeMeta,
    val scope: CoroutineScope,
    val tier: String? = null,
    val bindingHarnessId: String? = null,
    val relayAccess: RelayAccess? = null,
    val credentialVersion: Long? = null,
) {
    fun info(): SessionInfo = SessionInfo(
        generation = generation,
        harnessId = harnessId,
        label = label,
        origin = origin,
        source = source,
        protocolVersion = meta.protocolVersion,
        capabilities = meta.capabilities,
        provider = meta.provider,
        model = meta.model,
        workdir = meta.workdir,
        permission = meta.permission,
        thinking = meta.thinking,
        trustedCertPem = trustedCertPem,
        tier = tier,
        bindingHarnessId = bindingHarnessId,
        credentialVersion = credentialVersion,
    )
}

/**
 * Owns the single active node session and generation counter. Switching bumps
 * generation, cancels the old session scope and all in-flight node HTTP calls.
 * Every state transition (switch/disconnect/meta update/auth handling) shares
 * one synchronization boundary; network verification runs without the lock.
 */
class NodeSessionManager(
    private val onSessionReset: (Long) -> Unit = {},
) {
    private sealed interface VerifyOutcome {
        data object Verified : VerifyOutcome
        data class Unconfirmed(val info: NodeAuthFailure) : VerifyOutcome
        data class Confirmed(val info: NodeAuthFailure) : VerifyOutcome
    }

    private val lock = Any()
    private val generation = AtomicLong(1)
    @Volatile
    private var current: NodeSession? = null
    private val _info = MutableStateFlow<SessionInfo?>(null)
    val info: StateFlow<SessionInfo?> = _info

    /** Single-flight read-only `/api/meta` verification scope (lives outside session scopes). */
    private val authScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var verifyJob: Job? = null
    private var verifyGeneration = 0L
    /** Bound on one auth verification round; timeout is ambiguity, not revocation. */
    internal var authVerificationTimeoutMs: Long = 5_000L

    /** Called with a typed auth outcome; `confirmed=false` means keep session/key. */
    var onNodeAuthFailure: ((NodeSession, NodeAuthFailure) -> Unit)? = null

    fun currentGeneration(): Long = generation.get()

    fun current(): NodeSession? = current

    fun currentApi(): HarnessApi? = current?.api

    fun switchTo(
        harnessId: String,
        label: String,
        origin: String,
        token: String,
        source: String,
        meta: NodeMeta,
        trustedCertPem: String? = null,
        tier: String? = null,
        bindingHarnessId: String? = null,
        relayAccess: RelayAccess? = null,
        credentialVersion: Long? = null,
    ): NodeSession = switchToIfCurrent(
        harnessId, label, origin, token, source, meta, trustedCertPem, tier, bindingHarnessId, relayAccess,
        credentialVersion,
    ) { true }!!

    /**
     * Commit only if the owning attempt is still current. The guard is checked
     * under the manager lock immediately before tearing down the old session.
     */
    fun switchToIfCurrent(
        harnessId: String,
        label: String,
        origin: String,
        token: String,
        source: String,
        meta: NodeMeta,
        trustedCertPem: String? = null,
        tier: String? = null,
        bindingHarnessId: String? = null,
        relayAccess: RelayAccess? = null,
        credentialVersion: Long? = null,
        guard: () -> Boolean,
    ): NodeSession? = synchronized(lock) {
        // Re-check the owning attempt while holding the manager lock so a
        // superseded attempt can never commit or tear down the live session.
        if (!guard()) return@synchronized null
        val gen = generation.incrementAndGet()
        cancelVerificationLocked()
        disposeCurrentLocked(resetSignal = null)
        val allowHttp = origin.startsWith("http://") && isLoopbackOrigin(origin)
        val api = HarnessApi(origin, token, trustedCertPem, allowLoopbackHttp = allowHttp, relayAccess = relayAccess)
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
        val session = NodeSession(
            generation = gen,
            harnessId = harnessId,
            label = label,
            origin = origin,
            source = source,
            token = token,
            trustedCertPem = trustedCertPem,
            api = api,
            meta = meta,
            scope = scope,
            tier = tier,
            bindingHarnessId = bindingHarnessId,
            relayAccess = relayAccess,
            credentialVersion = credentialVersion,
        )
        current = session
        _info.value = session.info()
        onSessionReset(gen)
        session
    }

    /** Update visible meta after a settings/model change without bumping generation. */
    fun updateMeta(meta: NodeMeta) {
        synchronized(lock) {
            val session = current ?: return
            if (session.generation != generation.get()) return
            val updated = NodeSession(
                session.generation, session.harnessId, session.label, session.origin, session.source,
                session.token, session.trustedCertPem, session.api, meta, session.scope,
                session.tier, session.bindingHarnessId, session.relayAccess, session.credentialVersion,
            )
            current = updated
            _info.value = updated.info()
        }
    }

    fun disconnect(notifyReset: Boolean = true) {
        synchronized(lock) {
            val gen = generation.incrementAndGet()
            cancelVerificationLocked()
            disposeCurrentLocked(resetSignal = if (notifyReset) gen else null)
            _info.value = null
        }
    }

    /**
     * Called from clients when the active node returns 401/403. 403 never tears
     * down a session. A 401 triggers one shared read-only `/api/meta` check for
     * this generation: only a confirmed node rejection disconnects; a successful
     * or ambiguous verification keeps the session and its key.
     */
    fun reportAuthFailure(
        observedGeneration: Long,
        status: Int,
        source: ErrorSource = ErrorSource.NODE,
        phase: RequestPhase = RequestPhase.BUSINESS,
        upstreamStatus: Int? = null,
        upstreamCode: String? = null,
        code: String? = null,
        message: String? = null,
    ) {
        if (status != 401 || source != ErrorSource.NODE) return
        synchronized(lock) {
            val session = current ?: return
            if (session.generation != observedGeneration || generation.get() != observedGeneration) return
            if (verifyJob?.isActive == true && verifyGeneration == observedGeneration) return
            verifyGeneration = observedGeneration
            verifyJob = authScope.launch {
                verifyAndApply(session, source, phase, upstreamStatus, upstreamCode, code, message)
            }
        }
    }

    fun reportAuthFailure(observedGeneration: Long, error: HarnessError) {
        if (!error.isNodeAuthRejected) return
        reportAuthFailure(
            observedGeneration, 401,
            source = error.source, phase = error.phase,
            upstreamStatus = error.upstreamStatus, upstreamCode = error.upstreamCode,
            code = error.code, message = error.message,
        )
    }

    private suspend fun verifyAndApply(
        session: NodeSession,
        source: ErrorSource,
        phase: RequestPhase,
        upstreamStatus: Int?,
        upstreamCode: String?,
        code: String?,
        message: String?,
    ) {
        val outcome: VerifyOutcome = try {
            val meta = withTimeoutOrNull(authVerificationTimeoutMs) {
                session.api.fetchMeta(RequestPhase.AUTH)
            }
            when {
                meta == null -> VerifyOutcome.Unconfirmed(
                    NodeAuthFailure(
                        status = 401, confirmed = false, source = source, phase = phase,
                        upstreamStatus = upstreamStatus, upstreamCode = upstreamCode, code = code,
                        message = "节点凭据核验超时，已保留保存的 Key，请稍后重试",
                    ),
                )
                meta.harnessId != session.harnessId -> VerifyOutcome.Unconfirmed(
                    NodeAuthFailure(
                        status = 401, confirmed = false, source = source, phase = phase,
                        code = "identity_mismatch",
                        message = "节点身份与当前会话不一致，已保留保存的 Key",
                    ),
                )
                else -> VerifyOutcome.Verified
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: HarnessError) {
            if (e.isNodeAuthRejected) {
                VerifyOutcome.Confirmed(
                    NodeAuthFailure(
                        status = 401, confirmed = true,
                        source = e.source, phase = RequestPhase.AUTH,
                        upstreamStatus = e.upstreamStatus ?: e.status,
                        upstreamCode = e.upstreamCode ?: e.code,
                        code = e.code, message = e.message,
                    ),
                )
            } else {
                VerifyOutcome.Unconfirmed(
                    NodeAuthFailure(
                        status = 401, confirmed = false, source = source, phase = phase,
                        upstreamStatus = e.upstreamStatus ?: e.status,
                        upstreamCode = e.upstreamCode ?: e.code, code = e.code, message = e.message,
                    ),
                )
            }
        } catch (e: Throwable) {
            VerifyOutcome.Unconfirmed(
                NodeAuthFailure(
                    status = 401, confirmed = false, source = source, phase = phase,
                    code = code, message = e.message ?: "无法确认节点凭据状态，已保留保存的 Key",
                ),
            )
        }

        var notify: NodeAuthFailure? = null
        synchronized(lock) {
            // Late verification from an old session can never affect a new one.
            if (current !== session || generation.get() != session.generation) {
                if (verifyGeneration == session.generation) {
                    verifyJob = null
                    verifyGeneration = 0L
                }
                return
            }
            verifyJob = null
            verifyGeneration = 0L
            when (outcome) {
                VerifyOutcome.Verified -> Unit
                is VerifyOutcome.Unconfirmed -> notify = outcome.info
                is VerifyOutcome.Confirmed -> {
                    val gen = generation.incrementAndGet()
                    disposeCurrentLocked(resetSignal = gen)
                    notify = outcome.info
                }
            }
        }
        notify?.let { info ->
            val callback = onNodeAuthFailure
            if (callback != null) {
                // Notification carries the session generation; receivers re-check before acting.
                callback(session, info)
            }
        }
    }

    private fun cancelVerificationLocked() {
        verifyJob?.cancel()
        verifyJob = null
        verifyGeneration = 0L
    }

    private fun disposeCurrentLocked(resetSignal: Long?) {
        val old = current
        if (old != null) {
            old.scope.cancel()
            runCatching { old.api.client().dispatcher.cancelAll() }
            old.relayAccess?.disconnect()
        }
        current = null
        _info.value = null
        if (resetSignal != null) onSessionReset(resetSignal)
    }

    fun isCurrent(gen: Long): Boolean = gen == generation.get() && current?.generation == gen
}

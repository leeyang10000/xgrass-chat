package com.xgrass.chat.data

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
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
    )
}

/**
 * Owns the single active node session and generation counter. Switching bumps
 * generation, cancels the old session scope and all in-flight node HTTP calls.
 */
class NodeSessionManager(
    private val onSessionReset: (Long) -> Unit = {},
) {
    private val generation = AtomicLong(1)
    private var current: NodeSession? = null
    private val _info = MutableStateFlow<SessionInfo?>(null)
    val info: StateFlow<SessionInfo?> = _info

    /** Called when any node request reports 401/403 for the active generation. */
    var onNodeAuthFailure: ((NodeSession, Int) -> Unit)? = null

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
    ): NodeSession {
        val gen = generation.incrementAndGet()
        disposeCurrent(resetSignal = null)
        val allowHttp = origin.startsWith("http://127.0.0.1") || origin.startsWith("http://localhost")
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
        )
        current = session
        _info.value = session.info()
        onSessionReset(gen)
        return session
    }

    /** Update visible meta after a settings/model change without bumping generation. */
    fun updateMeta(meta: NodeMeta) {
        val session = current ?: return
        if (session.generation != generation.get()) return
        val updated = NodeSession(
            session.generation, session.harnessId, session.label, session.origin, session.source,
            session.token, session.trustedCertPem, session.api, meta, session.scope,
            session.tier, session.bindingHarnessId, session.relayAccess,
        )
        current = updated
        _info.value = updated.info()
    }

    fun disconnect(notifyReset: Boolean = true) {
        val gen = generation.incrementAndGet()
        disposeCurrent(resetSignal = if (notifyReset) gen else null)
        _info.value = null
    }

    /** Called from clients when the active node rejects its credential (401/403). */
    fun reportAuthFailure(observedGeneration: Long, status: Int) {
        val session = current ?: return
        if (session.generation != observedGeneration || generation.get() != observedGeneration) return
        // Stop the stream/requests immediately and notify the connection layer.
        val gen = generation.incrementAndGet()
        disposeCurrent(resetSignal = gen)
        onNodeAuthFailure?.invoke(session, status)
    }

    private fun disposeCurrent(resetSignal: Long?) {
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

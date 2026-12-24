package com.xgrass.chat.data

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.time.Instant

/**
 * Short-lived Server relay access ticket for one account-claimed device.
 * Tokens stay in memory only, are never stored in prefs or logged, and are
 * renewed single-flight before expiry. The Server re-validates the interactive
 * login session, client installation, policy and bans on every request.
 */
class RelayAccess(
    private val api: ServerApi,
    private val harnessId: String,
    private val keyId: String,
) {
    private data class Ticket(
        val id: String,
        val token: String,
        var renewAtMs: Long,
        var expiresAtMs: Long,
    )

    private val mutex = Mutex()
    private var ticket: Ticket? = null
    private val cleanupScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    private fun parseTime(raw: String?, fallbackMs: Long): Long =
        runCatching { Instant.parse(raw).toEpochMilli() }.getOrNull() ?: (System.currentTimeMillis() + fallbackMs)

    suspend fun ensureToken(): String = mutex.withLock {
        val now = System.currentTimeMillis()
        val current = ticket
        if (current != null && current.expiresAtMs > now) {
            if (now < current.renewAtMs) return current.token
            try {
                val renewed = api.renewRelaySession(current.id)
                val next = Ticket(
                    id = current.id,
                    token = renewed.accessToken,
                    renewAtMs = parseTime(renewed.renewAfter, 4 * 60 * 1000),
                    expiresAtMs = parseTime(renewed.expiresAt, 5 * 60 * 1000),
                )
                ticket = next
                return next.token
            } catch (e: ServerError) {
                if (e.status == 401 || e.status == 403 || e.status == 409) {
                    ticket = null
                } else if (current.expiresAtMs > System.currentTimeMillis()) {
                    return current.token
                }
            } catch (_: Throwable) {
                if (current.expiresAtMs > System.currentTimeMillis()) return current.token
            }
        }
        val created = try {
            api.createRelaySession(harnessId, keyId)
        } catch (e: ServerError) {
            throw ServerError(
                e.message ?: "无法创建中继会话",
                status = e.status,
                code = e.code,
                network = e.network,
                source = "relay_ticket",
                phase = "ticket_create",
            )
        }
        val next = Ticket(
            id = created.id,
            token = created.accessToken,
            renewAtMs = parseTime(created.renewAfter, 4 * 60 * 1000),
            expiresAtMs = parseTime(created.expiresAt, 5 * 60 * 1000),
        )
        ticket = next
        next.token
    }

    /** Best-effort logical session release; never blocks disconnect. */
    fun disconnect() {
        val current = ticket ?: return
        ticket = null
        cleanupScope.launch {
            runCatching { api.endRelaySession(current.id) }
        }
    }
}

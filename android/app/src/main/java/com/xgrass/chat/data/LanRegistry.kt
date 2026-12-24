package com.xgrass.chat.data

/** Pure registry for mDNS LAN candidates: incremental updates, 5s loss grace and conflicts. */
data class LanRow(
    val harnessId: String,
    val name: String,
    val version: String,
    val host: String,
    val port: Int,
    val present: Boolean = true,
    val lostAt: Long? = null,
    val conflict: Boolean = false,
    val scheme: String = "https",
    val skipIdentityCheck: Boolean = false,
) {
    val origin: String get() = lanOrigin(host, port, scheme)
}

/** One observed service endpoint candidate before TLS/key/meta verification. */
data class LanEndpointCandidate(
    val harnessId: String,
    val name: String,
    val version: String,
    val host: String,
    val port: Int,
    val scheme: String = "https",
    val skipIdentityCheck: Boolean = false,
    val serviceName: String = "",
    val seq: Long = 0L,
    val discoveredAt: Long = 0L,
    val present: Boolean = true,
    val lostAt: Long? = null,
    val conflict: Boolean = false,
) {
    val origin: String get() = lanOrigin(host, port, scheme)
}

/**
 * Aggregates candidates by harness id. A same-id service on another host is a
 * conflict (never merged or switched to); a new port on the same host becomes
 * the preferred candidate without letting an old instance's loss remove it.
 */
class LanRegistry {
    private val endpoints = LinkedHashMap<String, MutableList<LanEndpointCandidate>>()
    private val primaryHost = HashMap<String, String>()
    private val conflictHosts = HashMap<String, MutableSet<String>>()
    private var lastSeq = 0L

    fun snapshot(): List<LanRow> = endpoints.keys.mapNotNull { id -> rowFor(id) }

    /** Current candidates for one harness id, including lost/conflicting entries within grace. */
    fun candidates(harnessId: String): List<LanEndpointCandidate> =
        endpoints[harnessId]?.toList().orEmpty()

    /**
     * Returns false when invalid or when another host is already claiming this
     * harness id. Same-host port changes update the preferred endpoint and return true.
     */
    fun onResolved(
        harnessId: String,
        name: String,
        version: String,
        host: String,
        port: Int,
        scheme: String = "https",
        skipIdentityCheck: Boolean = false,
        serviceName: String = "",
        seq: Long = 0L,
        now: Long = System.currentTimeMillis(),
    ): Boolean {
        if (harnessId.isBlank() || host.isBlank() || port <= 0) return false
        val canonicalHost = host.trim()
        val primary = primaryHost[harnessId]
        if (primary == null) {
            primaryHost[harnessId] = canonicalHost
        } else if (!primary.equals(canonicalHost, ignoreCase = true)) {
            // Same harness id claiming another host is an anomaly: never merge or send a key there.
            conflictHosts.getOrPut(harnessId) { LinkedHashSet() }.add(canonicalHost.lowercase())
            upsertEndpoint(
                harnessId, name, version, canonicalHost, port, scheme, skipIdentityCheck,
                serviceName, seq, now, conflict = true,
            )
            return false
        }
        val conflict = conflictHosts[harnessId]?.isNotEmpty() == true
        upsertEndpoint(
            harnessId, name, version, canonicalHost, port, scheme, skipIdentityCheck,
            serviceName, seq, now, conflict = conflict,
        )
        return true
    }

    private fun upsertEndpoint(
        harnessId: String,
        name: String,
        version: String,
        host: String,
        port: Int,
        scheme: String,
        skipIdentityCheck: Boolean,
        serviceName: String,
        seq: Long,
        now: Long,
        conflict: Boolean,
    ) {
        val effectiveSeq = if (seq > 0) seq else ++lastSeq
        if (effectiveSeq > lastSeq) lastSeq = effectiveSeq
        val list = endpoints.getOrPut(harnessId) { ArrayList() }
        if (!conflict) {
            val sameHost = list.filter { !it.conflict && it.host.equals(host, ignoreCase = true) }
            val maxSeq = sameHost.maxOfOrNull { it.seq } ?: 0L
            if (seq > 0 && effectiveSeq < maxSeq) {
                // Late/stale resolve for an older endpoint instance: never resurrect
                // or outrank the newer discovery result.
                return
            }
            if (sameHost.any { it.port != port && it.seq <= effectiveSeq }) {
                // A newer port on the same host supersedes older endpoints; a later
                // loss of the old instance therefore cannot remove the new one.
                list.removeAll { !it.conflict && it.host.equals(host, ignoreCase = true) && it.port != port }
            }
        }
        val keyName = serviceName.trim()
        // Match the same endpoint identity: host+port (and service name when both known).
        val existing = list.firstOrNull { ep ->
            ep.host.equals(host, ignoreCase = true) && ep.port == port &&
                (!conflict) && (keyName.isEmpty() || ep.serviceName.isEmpty() || ep.serviceName == keyName)
        } ?: list.firstOrNull { ep ->
            conflict && ep.conflict && ep.host.equals(host, ignoreCase = true) && ep.port == port
        }
        if (existing != null) {
            val index = list.indexOf(existing)
            list[index] = existing.copy(
                name = name.ifBlank { existing.name },
                version = version.ifBlank { existing.version },
                scheme = scheme.ifBlank { existing.scheme },
                skipIdentityCheck = skipIdentityCheck,
                serviceName = keyName.ifBlank { existing.serviceName },
                seq = maxOf(existing.seq, effectiveSeq),
                discoveredAt = if (now > 0) now else existing.discoveredAt,
                present = true,
                lostAt = null,
                conflict = conflict || existing.conflict,
            )
        } else {
            list.add(
                LanEndpointCandidate(
                    harnessId = harnessId,
                    name = name.ifBlank { host },
                    version = version,
                    host = host,
                    port = port,
                    scheme = scheme.ifBlank { "https" },
                    skipIdentityCheck = skipIdentityCheck,
                    serviceName = keyName,
                    seq = effectiveSeq,
                    discoveredAt = now,
                    present = true,
                    lostAt = null,
                    conflict = conflict,
                ),
            )
        }
    }

    /**
     * Mark candidates lost. With host/port specified only that endpoint changes;
     * if a later resolve superseded it (`expectedSeq` older), the late loss is ignored.
     * Without them all candidates for the id are marked lost (legacy call shape).
     */
    fun onLost(
        harnessId: String,
        now: Long,
        host: String? = null,
        port: Int? = null,
        expectedSeq: Long? = null,
    ): Boolean {
        val list = endpoints[harnessId] ?: return false
        var changed = false
        for (index in list.indices) {
            val ep = list[index]
            if (!ep.present) continue
            if (host != null && !ep.host.equals(host.trim(), ignoreCase = true)) continue
            if (port != null && ep.port != port) continue
            if (expectedSeq != null && ep.seq > expectedSeq) continue
            list[index] = ep.copy(present = false, lostAt = now)
            if (ep.conflict) {
                conflictHosts[harnessId]?.remove(ep.host.lowercase())
                if (conflictHosts[harnessId]?.isEmpty() == true) conflictHosts.remove(harnessId)
            }
            changed = true
        }
        return changed
    }

    /**
     * Remove absent candidates after the grace period. A newer present candidate
     * on the same harness keeps the device alive; returns removed harness ids.
     */
    fun tick(now: Long, graceMs: Long = 5000, preserveIds: Set<String> = emptySet()): List<String> {
        val removedIds = ArrayList<String>()
        val ids = endpoints.keys.toList()
        for (id in ids) {
            if (id in preserveIds) continue
            val list = endpoints[id] ?: continue
            list.removeAll { ep ->
                if (ep.present) return@removeAll false
                val lostAt = ep.lostAt ?: return@removeAll false
                if (now - lostAt < graceMs) return@removeAll false
                if (ep.conflict) {
                    conflictHosts[id]?.remove(ep.host.lowercase())
                }
                true
            }
            if (conflictHosts[id]?.isEmpty() == true) conflictHosts.remove(id)
            if (list.isEmpty()) {
                endpoints.remove(id)
                primaryHost.remove(id)
                conflictHosts.remove(id)
                removedIds.add(id)
            }
        }
        return removedIds
    }

    fun clear() {
        endpoints.clear()
        primaryHost.clear()
        conflictHosts.clear()
    }

    fun preserved(ids: Set<String>): List<LanRow> = snapshot().filter { it.harnessId in ids }

    private fun rowFor(harnessId: String): LanRow? {
        val list = endpoints[harnessId] ?: return null
        if (list.isEmpty()) return null
        val primary = primaryHost[harnessId]
        val conflicts = conflictHosts[harnessId]
        val conflictActive = conflicts?.isNotEmpty() == true
        val primaryCandidates = if (primary != null) {
            list.filter { it.host.equals(primary, ignoreCase = true) }
        } else {
            emptyList()
        }
        val pool = primaryCandidates.ifEmpty { list.filterNot { it.conflict } }.ifEmpty { list }
        // The newest resolved endpoint on the primary host is the preferred
        // candidate (a new port wins; a lost new port does not fall back to an old port).
        val chosen = pool.sortedWith(
            compareByDescending<LanEndpointCandidate> { it.seq }
                .thenByDescending { it.present }
                .thenByDescending { it.discoveredAt },
        ).first()
        return LanRow(
            harnessId = harnessId,
            name = chosen.name.ifBlank { "Xgrass Node" },
            version = chosen.version,
            host = chosen.host,
            port = chosen.port,
            present = chosen.present,
            lostAt = chosen.lostAt,
            conflict = conflictActive || chosen.conflict,
            scheme = chosen.scheme,
            skipIdentityCheck = chosen.skipIdentityCheck,
        )
    }
}

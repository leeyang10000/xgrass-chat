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

class LanRegistry {
    private val rows = LinkedHashMap<String, LanRow>()
    private val conflictHosts = HashMap<String, String>()

    fun snapshot(): List<LanRow> = rows.values.toList()

    /** Returns false when a conflicting host is already known for this harness id. */
    fun onResolved(harnessId: String, name: String, version: String, host: String, port: Int): Boolean {
        if (harnessId.isBlank() || host.isBlank() || port <= 0) return false
        val existing = rows[harnessId]
        if (existing == null) {
            rows[harnessId] = LanRow(harnessId, name.ifBlank { host }, version, host, port)
            return true
        }
        val sameTarget = existing.host.equals(host, ignoreCase = true) && existing.port == port
        if (!sameTarget) {
            // Same harness id claiming another host is an anomaly: never merge or send a key there.
            val known = conflictHosts[harnessId]
            if (known == null) {
                conflictHosts[harnessId] = "$host:$port"
                rows[harnessId] = existing.copy(name = name.ifBlank { existing.name }, conflict = true)
            }
            return false
        }
        rows[harnessId] = existing.copy(
            name = name.ifBlank { existing.name },
            version = version.ifBlank { existing.version },
            present = true,
            lostAt = null,
        )
        return true
    }

    fun onLost(harnessId: String, now: Long) {
        val existing = rows[harnessId] ?: return
        if (!existing.present) return
        rows[harnessId] = existing.copy(present = false, lostAt = now)
    }

    /** Remove absent, non-preserved rows after the grace period. Returns removed ids. */
    fun tick(now: Long, graceMs: Long = 5000, preserveIds: Set<String> = emptySet()): List<String> {
        val removed = ArrayList<String>()
        val iter = rows.entries.iterator()
        while (iter.hasNext()) {
            val (id, row) = iter.next()
            if (row.present || id in preserveIds) continue
            val lostAt = row.lostAt ?: continue
            if (now - lostAt >= graceMs) {
                iter.remove()
                conflictHosts.remove(id)
                removed.add(id)
            }
        }
        return removed
    }

    fun clear() {
        rows.clear()
        conflictHosts.clear()
    }

    fun preserved(ids: Set<String>): List<LanRow> = rows.values.filter { it.harnessId in ids }
}

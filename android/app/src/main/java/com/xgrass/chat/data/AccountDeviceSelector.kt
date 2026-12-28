package com.xgrass.chat.data

import java.util.concurrent.atomic.AtomicLong

/** Pure account-device selection used after a successful login/restore load. */
sealed interface AccountDeviceDecision {
    data class Connect(val key: ClaimedKey) : AccountDeviceDecision
    data class HistoryMissing(val harnessId: String) : AccountDeviceDecision
    data object ZeroDevices : AccountDeviceDecision
    data class MultipleDevices(val keys: List<ClaimedKey>) : AccountDeviceDecision
}

object AccountDeviceSelector {
    /** Collapse multiple claimed keys for the same harness_id into one device. */
    fun dedupe(keys: List<ClaimedKey>): List<ClaimedKey> {
        val byHarness = LinkedHashMap<String, ClaimedKey>()
        for (key in keys) {
            val id = key.harnessId.trim()
            if (id.isEmpty()) continue
            val existing = byHarness[id]
            if (existing == null || rank(key) < rank(existing)) byHarness[id] = key
        }
        return byHarness.values.toList()
    }

    /** Match web `claimedKeyStatusCopy`: offline/disabled devices stay listed. */
    fun statusLabel(key: ClaimedKey): String {
        val endpoint = key.relayEndpoint?.trim().orEmpty()
        if (endpoint.isNotEmpty()) {
            return if (key.relayStatus == null || key.relayStatus == "ready") "可连接" else "暂无可用地址"
        }
        return when (key.relayStatus) {
            "ready", "connecting" -> "连接中"
            "offline", "revoked", "disabled", "unsupported" -> "不在线"
            else -> "暂无可用地址"
        }
    }

    private fun rank(key: ClaimedKey): Int = when {
        !key.relayEndpoint.isNullOrBlank() -> 0
        key.relayStatus == null || key.relayStatus == "ready" -> 1
        key.relayStatus == "connecting" -> 2
        key.relayStatus == "disabled" || key.relayStatus == "unsupported" -> 3
        else -> 4
    }

    /**
     * Saved history is exact: if its authorization disappeared, never silently
     * switch (even when only one other device remains). Without history, one
     * deduped device auto-connects, multiple require choosing, zero guides to
     * claim/direct.
     */
    fun decide(keys: List<ClaimedKey>, lastDeviceId: String?): AccountDeviceDecision {
        val history = lastDeviceId?.trim().orEmpty()
        if (history.isNotEmpty()) {
            val match = keys.firstOrNull { it.harnessId.trim() == history }
            return if (match != null) AccountDeviceDecision.Connect(match)
            else AccountDeviceDecision.HistoryMissing(history)
        }
        val unique = dedupe(keys)
        return when (unique.size) {
            0 -> AccountDeviceDecision.ZeroDevices
            1 -> AccountDeviceDecision.Connect(unique[0])
            else -> AccountDeviceDecision.MultipleDevices(unique)
        }
    }
}

/** Version gate so late connection attempts can never replace a newer choice. */
class ConnectionAttemptGate {
    private val sequence = AtomicLong(0)
    private val current = AtomicLong(0)

    fun begin(): Long {
        val id = sequence.incrementAndGet()
        current.set(id)
        return id
    }

    fun invalidate() {
        sequence.incrementAndGet()
        current.set(sequence.get())
    }

    fun isCurrent(attempt: Long): Boolean = attempt != 0L && current.get() == attempt
}

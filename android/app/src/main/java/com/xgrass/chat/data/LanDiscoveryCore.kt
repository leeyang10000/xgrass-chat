package com.xgrass.chat.data

import java.util.ArrayDeque
import java.util.Locale

/** Service type advertised by the Host (mdns-sd) and returned by Android NSD callbacks. */
const val XGRASS_SERVICE_TYPE = "_xgrass-harness._tcp.local."

/** Browse type passed to NsdManager.discoverServices: Android NSD rejects the `.local.` suffix. */
const val XGRASS_NSD_BROWSE_TYPE = "_xgrass-harness._tcp."

/** Resolve request parameters: one 4s wait, one 500ms delayed requeue for transient failures. */
const val LAN_RESOLVE_TIMEOUT_MS = 4_000L
const val LAN_RESOLVE_RETRY_DELAY_MS = 500L
const val LAN_RESOLVE_MAX_ATTEMPTS = 2

/** After this long without an online node the UI explains which discovery stage is still waiting. */
const val LAN_NOTICE_WAIT_MS = 8_000L

/**
 * Normalizes an NSD service type for exact comparison:
 * case-insensitive, one optional leading dot, optional trailing dots and one optional `.local`.
 * Extra labels/domains, other protocols and blank strings do not match.
 */
fun normalizeNsdServiceType(value: String?): String? {
    var normalized = value?.trim()?.lowercase(Locale.ROOT) ?: return null
    if (normalized.isEmpty()) return null
    if (normalized.startsWith(".")) normalized = normalized.substring(1)
    if (normalized.isEmpty() || normalized.startsWith(".")) return null
    normalized = normalized.trimEnd('.')
    if (normalized.isEmpty()) return null
    if (normalized.endsWith(".local")) {
        normalized = normalized.removeSuffix(".local").trimEnd('.')
    }
    if (normalized.isEmpty()) return null
    return normalized
}

fun matchesNsdServiceType(
    serviceType: String?,
    expected: String = XGRASS_NSD_BROWSE_TYPE,
): Boolean {
    val actual = normalizeNsdServiceType(serviceType) ?: return false
    val wanted = normalizeNsdServiceType(expected) ?: return false
    return actual == wanted
}

enum class LanNetworkTransition {
    NONE,
    BECAME_UNAVAILABLE,
    SWITCHED,
    BECAME_AVAILABLE,
}

enum class LanListenerPhase { IDLE, STARTING, STARTED, STOPPING }

/** Unified start gate: callers, permission, network and no equivalent pending request. */
fun shouldStartLanBrowse(
    hasOwners: Boolean,
    hasPermission: Boolean,
    networkAvailable: Boolean,
    phase: LanListenerPhase,
    hasRetryPending: Boolean,
    hasError: Boolean,
    hasPendingRestart: Boolean = false,
): Boolean = hasOwners &&
    hasPermission &&
    networkAvailable &&
    phase == LanListenerPhase.IDLE &&
    !hasRetryPending &&
    !hasError &&
    !hasPendingRestart

/**
 * Uses the actual default Network identity (not its display label) to distinguish
 * Wi-Fi A -> Wi-Fi B from repeated notifications for the same network.
 */
fun decideLanNetworkTransition(
    previousAvailable: Boolean,
    previousNetworkId: String?,
    nextAvailable: Boolean,
    nextNetworkId: String?,
): LanNetworkTransition = when {
    !nextAvailable -> if (previousAvailable) LanNetworkTransition.BECAME_UNAVAILABLE else LanNetworkTransition.NONE
    !previousAvailable -> LanNetworkTransition.BECAME_AVAILABLE
    previousNetworkId != null && nextNetworkId != null && previousNetworkId != nextNetworkId ->
        LanNetworkTransition.SWITCHED
    else -> LanNetworkTransition.NONE
}

enum class LanRejectReason(val logName: String) {
    MISSING_ID("missing_id"),
    INVALID_PORT("invalid_port"),
    NO_USABLE_ADDRESS("no_usable_address"),
    ID_CONFLICT("id_conflict"),
}

data class LanResolvedCandidate(
    val harnessId: String,
    val name: String,
    val version: String,
    val host: String,
    val port: Int,
)

sealed interface LanResolveValidation {
    data class Valid(val candidate: LanResolvedCandidate) : LanResolveValidation
    data class Rejected(val reason: LanRejectReason) : LanResolveValidation
}

/** Accepts only literal IPv4 LAN-usable unicast addresses; never hostnames, loopback or wildcard. */
fun parseUsableLanIpv4(raw: String?): String? {
    var trimmed = raw?.trim().orEmpty()
    if (trimmed.startsWith("/")) trimmed = trimmed.trimStart('/').trim()
    trimmed = trimmed.substringBefore('%')
    val mapped = Regex("^::ffff:([0-9.]+)$", RegexOption.IGNORE_CASE).matchEntire(trimmed)
    if (mapped != null) trimmed = mapped.groupValues[1]
    val parts = trimmed.split('.')
    if (parts.size != 4) return null
    val octets = IntArray(4)
    for (index in 0 until 4) {
        val part = parts[index]
        if (part.isEmpty() || part.length > 3 || part.any { !it.isDigit() }) return null
        if (part.length > 1 && part.startsWith('0')) return null
        val value = part.toIntOrNull() ?: return null
        if (value !in 0..255) return null
        octets[index] = value
    }
    val first = octets[0]
    val second = octets[1]
    if (first == 0 || first == 127 || first >= 224) return null
    if (first == 169 && second == 254) return null
    if (first == 100 && second in 64..127) return null
    if (octets[3] == 0 || octets[3] == 255) return null
    return octets.joinToString(".")
}

fun validateLanResolvedService(
    harnessId: String?,
    port: Int,
    name: String?,
    version: String?,
    addressCandidates: List<String?>,
): LanResolveValidation {
    val id = harnessId?.trim().orEmpty()
    if (id.isEmpty()) return LanResolveValidation.Rejected(LanRejectReason.MISSING_ID)
    if (port <= 0 || port > 65535) return LanResolveValidation.Rejected(LanRejectReason.INVALID_PORT)
    val host = addressCandidates.firstNotNullOfOrNull { parseUsableLanIpv4(it) }
        ?: return LanResolveValidation.Rejected(LanRejectReason.NO_USABLE_ADDRESS)
    val resolvedName = name?.trim().orEmpty().ifEmpty { "Xgrass Node" }
    val resolvedVersion = version?.trim().orEmpty()
    return LanResolveValidation.Valid(
        LanResolvedCandidate(
            harnessId = id,
            name = resolvedName,
            version = resolvedVersion,
            host = host,
            port = port,
        ),
    )
}

data class LanResolveEntry<T>(
    val requestId: Long,
    val session: Long,
    val networkId: String?,
    val serviceName: String,
    val payload: T,
    val attempt: Int = 0,
    val readyAtMs: Long = 0L,
)

enum class LanResolveOutcome {
    SUCCESS,
    INVALID,
    TRANSIENT_FAILURE,
    TIMEOUT,
}

data class LanResolveCompletion<T>(
    val entry: LanResolveEntry<T>,
    val outcome: LanResolveOutcome,
    val retryScheduled: Boolean,
    val retryAtMs: Long? = null,
    val finalAttempt: Boolean = true,
)

data class LanResolveCancelResult(
    val cancelledInFlight: Boolean,
    val removedPending: Int,
)

private data class ResolveKey(
    val session: Long,
    val networkId: String?,
    val serviceName: String,
)

/**
 * Pure resolve queue with session/request ids, per-network+instance dedupe,
 * timeout/transient one-shot retry and service-lost cancellation.
 */
class LanResolveQueue<T>(
    private val maxAttempts: Int = LAN_RESOLVE_MAX_ATTEMPTS,
    private val retryDelayMs: Long = LAN_RESOLVE_RETRY_DELAY_MS,
) {
    private val pending = ArrayDeque<LanResolveEntry<T>>()
    private val activeKeys = HashSet<ResolveKey>()
    private var inFlight: LanResolveEntry<T>? = null
    private var nextRequestId = 1L

    val pendingCount: Int get() = pending.size
    val hasInFlight: Boolean get() = inFlight != null
    val inFlightRequestId: Long? get() = inFlight?.requestId

    private fun keyOf(entry: LanResolveEntry<T>) = ResolveKey(entry.session, entry.networkId, entry.serviceName)

    fun enqueue(
        session: Long,
        networkId: String?,
        serviceName: String,
        payload: T,
        now: Long,
    ): Boolean {
        if (serviceName.isBlank()) return false
        val key = ResolveKey(session, networkId, serviceName)
        if (!activeKeys.add(key)) return false
        pending.addLast(
            LanResolveEntry(
                requestId = nextRequestId++,
                session = session,
                networkId = networkId,
                serviceName = serviceName,
                payload = payload,
                attempt = 0,
                readyAtMs = now,
            ),
        )
        return true
    }

    fun takeNext(session: Long, now: Long): LanResolveEntry<T>? {
        if (inFlight != null) return null
        val iterator = pending.iterator()
        while (iterator.hasNext()) {
            val entry = iterator.next()
            if (entry.session != session) {
                iterator.remove()
                activeKeys.remove(keyOf(entry))
                continue
            }
            if (entry.readyAtMs <= now) {
                iterator.remove()
                inFlight = entry
                return entry
            }
        }
        return null
    }

    fun nextReadyAt(session: Long): Long? {
        if (inFlight != null) return null
        var earliest: Long? = null
        for (entry in pending) {
            if (entry.session != session) continue
            val current = earliest
            if (current == null || entry.readyAtMs < current) earliest = entry.readyAtMs
        }
        return earliest
    }

    fun complete(requestId: Long, outcome: LanResolveOutcome, now: Long): LanResolveCompletion<T>? {
        val current = inFlight ?: return null
        if (current.requestId != requestId) return null
        inFlight = null
        val key = keyOf(current)
        if ((outcome == LanResolveOutcome.TRANSIENT_FAILURE || outcome == LanResolveOutcome.TIMEOUT) &&
            current.attempt + 1 < maxAttempts
        ) {
            val retry = current.copy(attempt = current.attempt + 1, readyAtMs = now + retryDelayMs)
            pending.addLast(retry)
            return LanResolveCompletion(
                entry = current,
                outcome = outcome,
                retryScheduled = true,
                retryAtMs = retry.readyAtMs,
                finalAttempt = false,
            )
        }
        activeKeys.remove(key)
        return LanResolveCompletion(
            entry = current,
            outcome = outcome,
            retryScheduled = false,
            finalAttempt = true,
        )
    }

    fun cancelServiceLost(session: Long, networkId: String?, serviceName: String): LanResolveCancelResult {
        var removed = 0
        val iterator = pending.iterator()
        while (iterator.hasNext()) {
            val entry = iterator.next()
            if (entry.session == session && entry.networkId == networkId && entry.serviceName == serviceName) {
                iterator.remove()
                activeKeys.remove(keyOf(entry))
                removed += 1
            }
        }
        var cancelledInFlight = false
        val current = inFlight
        if (current != null && current.session == session &&
            current.networkId == networkId && current.serviceName == serviceName
        ) {
            inFlight = null
            activeKeys.remove(keyOf(current))
            cancelledInFlight = true
        }
        return LanResolveCancelResult(cancelledInFlight, removed)
    }

    fun invalidateSession() {
        pending.clear()
        inFlight = null
        activeKeys.clear()
    }
}

/** NSD rows plus the Debug emulator host probe; never drop a live probe result on an empty snapshot. */
fun mergeLanDiscoveryRows(nsdRows: List<LanRow>, emulatorHostRow: LanRow?): List<LanRow> {
    val extra = emulatorHostRow ?: return nsdRows
    if (nsdRows.any { it.host.equals(extra.host, ignoreCase = true) && it.port == extra.port }) {
        return nsdRows
    }
    return listOf(extra) + nsdRows
}

enum class LanNoticeKind {
    PERMISSION_DENIED,
    NETWORK_UNAVAILABLE,
    DISCOVERY_ERROR,
    STARTING,
    WAITING_SYSTEM_CONFIRM,
    DISCOVERING,
    NO_BROADCAST,
    SERVICE_TYPE_MISMATCH,
    RESOLVING_NODES,
    RESOLVE_FAILED,
    REMEMBERED_ONLY,
    EMPTY,
    EMULATOR_PROBING,
    EMULATOR_MAPPING_MISSING,
    EMULATOR_SERVICE_UNAVAILABLE,
    EMULATOR_RESPONSE_MISMATCH,
}

data class LanDiscoveryNotice(
    val kind: LanNoticeKind,
    val text: String,
    val isError: Boolean = false,
)

data class LanDiscoveryState(
    val started: Boolean = false,
    val scanning: Boolean = false,
    val rows: List<LanRow> = emptyList(),
    val error: String? = null,
    val permissionDenied: Boolean = false,
    val networkAvailable: Boolean = true,
    val networkLabel: String = "",
    val everResolved: Boolean = false,
    val emulatorNetwork: Boolean = false,
    val starting: Boolean = false,
    val discoveryConfirmed: Boolean = false,
    val waitingSinceMs: Long? = null,
    val rawServiceCallbacks: Int = 0,
    val matchedServiceCallbacks: Int = 0,
    val typeMismatchCallbacks: Int = 0,
    val resolvePendingCount: Int = 0,
    val resolveFailureCount: Int = 0,
    val missingIdCount: Int = 0,
    val invalidPortCount: Int = 0,
    val noAddressCount: Int = 0,
    val conflictCount: Int = 0,
    val emulatorProbeStatus: EmulatorProbeStatus = EmulatorProbeStatus.UNKNOWN,
    val autoRetryPending: Boolean = false,
)

/**
 * Single source of truth for both the banner and the empty-list copy.
 * Before 8s it explains the current stage; after 8s it uses recorded evidence.
 * Auto retries keep the original waiting start so the timer is not reset.
 */
fun resolveLanDiscoveryNotice(
    state: LanDiscoveryState,
    nowMs: Long,
    hasOnlineRows: Boolean,
    hasRememberedRows: Boolean,
): LanDiscoveryNotice? {
    if (!state.started) return null
    if (state.emulatorNetwork) {
        if (hasOnlineRows) return null
        return when (state.emulatorProbeStatus) {
            EmulatorProbeStatus.CONNECTED -> null
            EmulatorProbeStatus.MAPPING_MISSING -> LanDiscoveryNotice(
                LanNoticeKind.EMULATOR_MAPPING_MISSING,
                "模拟器未检测到本机 Harness 端口映射：请在项目根目录运行 npm run android:reverse 后刷新" +
                    "（桌面端重启后需重新映射）。也可手填 http://10.0.2.2:实际端口。",
            )
            EmulatorProbeStatus.SERVICE_UNAVAILABLE -> LanDiscoveryNotice(
                LanNoticeKind.EMULATOR_SERVICE_UNAVAILABLE,
                "模拟器端口 3000 已映射，但目标本机服务不可用（可能桌面端已重启并更换端口）。" +
                    "请重新运行 npm run android:reverse 后刷新。",
            )
            EmulatorProbeStatus.RESPONSE_MISMATCH -> LanDiscoveryNotice(
                LanNoticeKind.EMULATOR_RESPONSE_MISMATCH,
                "模拟器端口 3000 的响应不是 xgrass Harness，请检查端口映射后刷新。",
            )
            EmulatorProbeStatus.UNKNOWN -> LanDiscoveryNotice(
                LanNoticeKind.EMULATOR_PROBING,
                "正在探测本机 Harness…",
            )
        }
    }
    if (state.permissionDenied) {
        return LanDiscoveryNotice(
            LanNoticeKind.PERMISSION_DENIED,
            "缺少「附近设备」权限，无法扫描附近节点。请授予附近设备权限后点刷新。",
            isError = true,
        )
    }
    if (!state.networkAvailable) {
        return LanDiscoveryNotice(
            LanNoticeKind.NETWORK_UNAVAILABLE,
            "当前没有可用的局域网（${state.networkLabel.ifEmpty { "未连接 Wi-Fi / 以太网" }}）。连接 Wi-Fi 后会自动重新发现。",
        )
    }
    val error = state.error
    if (error != null) {
        val suffix = if (state.autoRetryPending) "。将自动重试（退避最长 30 秒）。" else "。"
        return LanDiscoveryNotice(LanNoticeKind.DISCOVERY_ERROR, "$error$suffix", isError = true)
    }
    if (hasOnlineRows) return null
    val since = state.waitingSinceMs
    val elapsed = if (since != null) (nowMs - since).coerceAtLeast(0L) else LAN_NOTICE_WAIT_MS
    if (!state.discoveryConfirmed) {
        return if (elapsed < LAN_NOTICE_WAIT_MS) {
            LanDiscoveryNotice(LanNoticeKind.STARTING, "正在启动局域网发现")
        } else {
            LanDiscoveryNotice(LanNoticeKind.WAITING_SYSTEM_CONFIRM, "系统尚未确认启动")
        }
    }
    if (since != null && elapsed < LAN_NOTICE_WAIT_MS) {
        return if (hasRememberedRows) null else LanDiscoveryNotice(LanNoticeKind.DISCOVERING, "正在扫描局域网设备…")
    }
    return when {
        state.rawServiceCallbacks == 0 -> LanDiscoveryNotice(LanNoticeKind.NO_BROADCAST, "未收到 xgrass 节点广播")
        state.matchedServiceCallbacks == 0 ->
            LanDiscoveryNotice(LanNoticeKind.SERVICE_TYPE_MISMATCH, "收到服务但类型不匹配")
        state.resolvePendingCount > 0 -> LanDiscoveryNotice(LanNoticeKind.RESOLVING_NODES, "正在解析节点")
        state.resolveFailureCount > 0 -> LanDiscoveryNotice(
            LanNoticeKind.RESOLVE_FAILED,
            if (hasRememberedRows) {
                "未能刷新当前局域网地址。可点已记住的设备重试；若节点刚重启，请先点刷新。"
            } else {
                "节点信息解析失败"
            },
        )
        hasRememberedRows -> LanDiscoveryNotice(LanNoticeKind.REMEMBERED_ONLY, "暂无在线设备（保留已记住设备）。")
        else -> LanDiscoveryNotice(LanNoticeKind.EMPTY, "暂无设备")
    }
}

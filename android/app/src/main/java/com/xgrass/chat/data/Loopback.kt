package com.xgrass.chat.data

import okhttp3.HttpUrl.Companion.toHttpUrlOrNull

/** Debug-only Android emulator alias for the host machine's loopback interface. */
const val EMULATOR_HOST_LOOPBACK = "10.0.2.2"

/** Synthetic LAN row id for the Debug emulator host probe until a real harness_id is known. */
const val EMULATOR_HOST_HARNESS_ID = "debug-emulator-host"

/** Stable emulator-side port; the Tauri sidecar uses a dynamic host port. */
const val DEFAULT_HARNESS_PORT = 3000

fun isLoopbackHost(host: String?): Boolean {
    val normalized = host?.trim()?.trimStart('[')?.trimEnd(']')?.lowercase().orEmpty()
    return normalized == "127.0.0.1" ||
        normalized == "localhost" ||
        normalized == "::1" ||
        normalized == EMULATOR_HOST_LOOPBACK
}

fun isLoopbackOrigin(raw: String): Boolean {
    val parsed = raw.trim().toHttpUrlOrNull()
    if (parsed != null) return isLoopbackHost(parsed.host)
    val host = raw.substringAfter("://", raw).substringBefore('/').substringBefore(':')
    return isLoopbackHost(host)
}

fun lanOrigin(host: String, port: Int, scheme: String = "https"): String = "$scheme://$host:$port"

/**
 * Android emulator fingerprints. Used so Debug builds can probe the host Harness;
 * mDNS/NSD cannot cross the emulator NAT.
 */
fun isEmulatorDevice(
    fingerprint: String,
    model: String,
    manufacturer: String,
    hardware: String,
    product: String,
): Boolean {
    val fp = fingerprint.lowercase()
    val mdl = model.lowercase()
    val man = manufacturer.lowercase()
    val hw = hardware.lowercase()
    val prod = product.lowercase()
    return fp.startsWith("generic") ||
        fp.contains("emulator") ||
        mdl.contains("emulator") ||
        mdl.contains("android sdk built for") ||
        man.contains("genymotion") ||
        hw.contains("goldfish") ||
        hw.contains("ranchu") ||
        prod.contains("sdk") ||
        prod.contains("emulator") ||
        prod.contains("simulator") ||
        prod.contains("google_sdk")
}

/** Real devices need Wi-Fi/Ethernet for NSD. Emulators use a virtual NIC and host aliases. */
fun lanDiscoveryNetworkAvailable(
    hasInternet: Boolean,
    wifiOrEthernet: Boolean,
    emulator: Boolean,
): Boolean = if (emulator) true else hasInternet && wifiOrEthernet

/**
 * Origins Debug emulator probing tries, in order:
 * 1. `127.0.0.1` after `adb reverse tcp:3000 tcp:3000`
 * 2. `10.0.2.2` — emulator NAT alias for the host loopback
 */
fun emulatorHostProbeOrigins(port: Int = DEFAULT_HARNESS_PORT): List<String> = listOf(
    "http://127.0.0.1:$port",
    "http://$EMULATOR_HOST_LOOPBACK:$port",
)

/** Unauthenticated `GET /api/meta` is 401/403 on a real Harness. */
fun looksLikeHarnessProbeStatus(status: Int): Boolean = status == 401 || status == 403

/** Matches the challenge the reverse script checks before mapping the dynamic port. */
fun matchesHarnessProbeChallenge(wwwAuthenticate: String?): Boolean =
    wwwAuthenticate?.trim()?.equals("Bearer realm=\"xgrass-harness\"", ignoreCase = true) == true

/** A 401 must carry the xgrass challenge; a bare 401/403/200/404 is a response mismatch. */
fun looksLikeHarnessProbeResponse(status: Int, wwwAuthenticate: String?): Boolean = when (status) {
    401 -> matchesHarnessProbeChallenge(wwwAuthenticate)
    403 -> true
    else -> false
}

fun isAdbReverseProbeOrigin(raw: String): Boolean =
    raw.trim().toHttpUrlOrNull()?.host == "127.0.0.1"

fun emulatorProbeOriginKind(raw: String): String =
    if (isAdbReverseProbeOrigin(raw)) "adb_reverse" else "host_alias"

enum class EmulatorProbeStatus {
    UNKNOWN,
    MAPPING_MISSING,
    SERVICE_UNAVAILABLE,
    RESPONSE_MISMATCH,
    CONNECTED,
}

enum class EmulatorAttemptKind {
    SUCCESS,
    CONNECTION_REFUSED,
    TIMEOUT,
    IO_ERROR,
    RESPONSE_MISMATCH,
}

data class EmulatorProbeAttempt(
    val origin: String,
    val kind: EmulatorAttemptKind,
    val httpStatus: Int? = null,
)

data class EmulatorProbeDecision(
    val status: EmulatorProbeStatus,
    val origin: String? = null,
)

/**
 * Combines ordered probe attempts:
 * - any matching Harness response wins (so fallback alias works without a mapping);
 * - an unexpected HTTP response is reported as a response mismatch;
 * - a refused 127.0.0.1:3000 means the adb reverse mapping is missing;
 * - an accepted-then-broken connection means the mapping target is unavailable.
 */
fun classifyEmulatorProbe(attempts: List<EmulatorProbeAttempt>): EmulatorProbeDecision {
    val success = attempts.firstOrNull { it.kind == EmulatorAttemptKind.SUCCESS }
    if (success != null) return EmulatorProbeDecision(EmulatorProbeStatus.CONNECTED, success.origin)
    if (attempts.any { it.kind == EmulatorAttemptKind.RESPONSE_MISMATCH }) {
        return EmulatorProbeDecision(EmulatorProbeStatus.RESPONSE_MISMATCH)
    }
    val reverseAttempt = attempts.firstOrNull { isAdbReverseProbeOrigin(it.origin) }
    if (reverseAttempt != null && reverseAttempt.kind == EmulatorAttemptKind.CONNECTION_REFUSED) {
        return EmulatorProbeDecision(EmulatorProbeStatus.MAPPING_MISSING)
    }
    if (attempts.any {
            it.kind == EmulatorAttemptKind.CONNECTION_REFUSED ||
                it.kind == EmulatorAttemptKind.TIMEOUT ||
                it.kind == EmulatorAttemptKind.IO_ERROR
        }
    ) {
        return EmulatorProbeDecision(EmulatorProbeStatus.SERVICE_UNAVAILABLE)
    }
    return EmulatorProbeDecision(EmulatorProbeStatus.UNKNOWN)
}

fun emulatorHostLanRow(origin: String, name: String = "本机 Harness（模拟器）"): LanRow? {
    val parsed = origin.trim().toHttpUrlOrNull() ?: return null
    if (parsed.scheme != "http" || !isLoopbackHost(parsed.host) || parsed.port <= 0) return null
    return LanRow(
        harnessId = EMULATOR_HOST_HARNESS_ID,
        name = name,
        version = "",
        host = parsed.host,
        port = parsed.port,
        scheme = "http",
        skipIdentityCheck = true,
    )
}

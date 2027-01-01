package com.xgrass.chat.domain

import com.xgrass.chat.BuildConfig
import com.xgrass.chat.data.ErrorSource
import com.xgrass.chat.data.HarnessError
import com.xgrass.chat.data.RequestPhase
import com.xgrass.chat.data.LanBinding
import com.xgrass.chat.data.LastConnection
import com.xgrass.chat.data.ManualNode
import com.xgrass.chat.data.NodeRoute
import com.xgrass.chat.data.isLoopbackOrigin
import java.security.MessageDigest
import java.security.cert.CertificateFactory
import java.security.cert.X509Certificate

internal val PRODUCTION_SERVER: String get() = BuildConfig.PRODUCTION_SERVER_URL

internal fun defaultServerUrl(configured: String, debug: Boolean, emulator: Boolean): String =
    if (debug && !emulator && isLoopbackOrigin(configured)) PRODUCTION_SERVER else configured

internal fun HarnessError.isUnreachable(): Boolean =
    network && source == ErrorSource.NETWORK && status == null && !certificate && !aborted && !stale && code == "network_error"

/**
 * LAN → relay fallback for an account-claimed device.
 * Identity, protocol, cancelled trust, and credential 401 / credential-type 403 stay terminal.
 * TLS/certificate and network failures continue to the same device's relay (matches desktop).
 */
internal fun HarnessError.isFallbackEligible(): Boolean {
    if (aborted || stale) return false
    if (status == 401) return false
    val terminal = setOf(
        "protocol_mismatch",
        "invalid_meta",
        "identity_mismatch",
        "certificate_cancelled",
        "insecure_origin",
        "invalid_origin",
    )
    if (code in terminal) return false
    if (status == 403) return code == "forbidden_origin"
    if (status != null) return false
    if (certificate || code == "tls_certificate") return true
    return network || phase == RequestPhase.TLS || phase == RequestPhase.AUTH
}

internal data class CertificateDetails(val subject: String, val fingerprint: String)

internal fun certificateDetails(pem: String): CertificateDetails? = runCatching {
    val leaf = CertificateFactory.getInstance("X.509").generateCertificate(pem.byteInputStream()) as X509Certificate
    val digest = MessageDigest.getInstance("SHA-256").digest(leaf.encoded)
    CertificateDetails(leaf.subjectX500Principal.name, digest.joinToString(":") { "%02X".format(it) })
}.getOrNull()

internal data class LocalRestoreTarget(val binding: LanBinding, val manual: Boolean, val routeId: String? = null) {
    // An address history is not an identity. Never replay a credential to another host,
    // a different scheme, or a different manual base path, even if discovery suggests it.
    fun routes(): List<NodeRoute> {
        if (binding.scheme != "https" || !binding.isUsableCredential || !binding.hasTrustedIdentityFor(binding.host)) return emptyList()
        return (listOf(binding.primaryRoute()) + binding.allRoutes()).distinctBy { it.key() }.filter {
            it.scheme == "https" && it.host.equals(binding.host, ignoreCase = true) && it.port in 1..65535 &&
                if (manual) it.manual && (routeId == null || it.key() == routeId) else it.lan
        }
    }
}

internal fun selectLocalRestore(
    last: LastConnection?,
    bindings: List<LanBinding>,
    hasAccount: Boolean,
    accountHistory: String?,
): LocalRestoreTarget? {
    if (last != null) {
        if (last.source != "manual" && last.source != "lan") return null
        val binding = bindings.firstOrNull { it.harnessId == last.harnessId } ?: return null
        return LocalRestoreTarget(binding, last.source == "manual", last.manualId)
    }
    val binding = if (hasAccount) {
        bindings.firstOrNull { it.harnessId == accountHistory }
    } else {
        bindings.singleOrNull { it.isUsableCredential && it.scheme == "https" && it.hasTrustedIdentityFor(it.host) }
    } ?: return null
    return LocalRestoreTarget(binding, !binding.primaryRoute().lan)
}

internal fun LanBinding.manualEntries(): List<ManualNode> = allRoutes().filter { it.manual }.map {
    ManualNode(it.key(), name, it.manualOrigin, token = "", harnessId = harnessId)
}

/** Null means the last association was removed; a shared route keeps the other entry point. */
internal fun LanBinding.withoutAssociation(manualId: String?): LanBinding? {
    val kept = allRoutes().mapNotNull { route ->
        when {
            manualId == null -> route.takeIf { it.manual }?.copy(lan = false)
            route.key() != manualId -> route
            else -> route.takeIf { it.lan }?.copy(manual = false, manualPath = "")
        }
    }
    val primary = kept.firstOrNull { it.sameEndpoint(primaryRoute()) } ?: kept.firstOrNull() ?: return null
    return copy(host = primary.host, port = primary.port, scheme = primary.scheme, routes = kept,
        credentialVersion = credentialVersion + 1).normalized()
}

package com.xgrass.chat.domain

import android.net.http.SslCertificate
import android.os.Build
import java.io.ByteArrayInputStream
import java.net.URI
import java.security.MessageDigest
import java.security.cert.CertificateFactory
import java.security.cert.X509Certificate

/**
 * WebView TLS uses the same session pin as native chat. It never trusts every
 * user CA, skips host checks, or falls back to HTTP.
 */
object AppWebTls {
    enum class Decision { SystemDefault, EvaluatePin, Cancel }

    fun hostMatches(challengeHost: String, challengePort: Int, expectedOrigin: String): Boolean {
        val uri = runCatching { URI(expectedOrigin.trim()) }.getOrNull() ?: return false
        val host = uri.host?.takeIf { it.isNotEmpty() } ?: return false
        val scheme = (uri.scheme ?: "https").lowercase()
        val expectedPort = if (uri.port != -1) uri.port else if (scheme == "https") 443 else 80
        val port = if (challengePort == 0) expectedPort else challengePort
        return challengeHost.equals(host, ignoreCase = true) && port == expectedPort
    }

    fun decision(
        challengeHost: String,
        challengePort: Int,
        expectedOrigin: String,
        pinnedPem: String?,
    ): Decision {
        if (!hostMatches(challengeHost, challengePort, expectedOrigin)) return Decision.Cancel
        val pin = pinnedPem?.trim().orEmpty()
        return if (pin.isEmpty()) Decision.SystemDefault else Decision.EvaluatePin
    }

    fun hostPort(url: String): Pair<String, Int>? {
        val uri = runCatching { URI(url) }.getOrNull() ?: return null
        val host = uri.host?.takeIf { it.isNotEmpty() } ?: return null
        val scheme = (uri.scheme ?: "https").lowercase()
        val port = if (uri.port != -1) uri.port else if (scheme == "https") 443 else 80
        return host to port
    }

    fun pinMatches(pinnedPem: String, presented: X509Certificate): Boolean {
        val expected = certificateDetails(pinnedPem) ?: return false
        val digest = MessageDigest.getInstance("SHA-256").digest(presented.encoded)
        val fingerprint = digest.joinToString(":") { "%02X".format(it) }
        return fingerprint.equals(expected.fingerprint, ignoreCase = true)
    }

    fun sslCertificateX509(cert: SslCertificate): X509Certificate? {
        if (Build.VERSION.SDK_INT >= 29) return cert.x509Certificate
        val bundle = SslCertificate.saveState(cert)
        val bytes = bundle.getByteArray("x509-certificate") ?: return null
        return runCatching {
            CertificateFactory.getInstance("X.509")
                .generateCertificate(ByteArrayInputStream(bytes)) as X509Certificate
        }.getOrNull()
    }
}

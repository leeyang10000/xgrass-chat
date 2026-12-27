package com.xgrass.chat.data

import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.ByteArrayInputStream
import java.security.KeyFactory
import java.security.KeyStore
import java.security.SecureRandom
import java.security.cert.CertificateFactory
import java.security.cert.X509Certificate
import java.security.spec.PKCS8EncodedKeySpec
import java.util.Base64
import javax.net.ssl.KeyManagerFactory
import javax.net.ssl.SSLContext

class TlsPinningTest {
    private fun resource(name: String): String =
        javaClass.classLoader!!.getResourceAsStream(name)!!.bufferedReader().use { it.readText() }

    private fun certBody(pem: String): String =
        pem.replace(Regex("[^A-Za-z0-9+/=]"), "")

    /** Same PEM layout HarnessApi persists after a successful TLS pin. */
    private fun canonicalPem(pem: String): String {
        val der = Base64.getDecoder().decode(
            certBody(pem.substringAfter("BEGIN CERTIFICATE").substringBefore("END CERTIFICATE")),
        )
        val cert = CertificateFactory.getInstance("X.509")
            .generateCertificate(ByteArrayInputStream(der)) as X509Certificate
        return "-----BEGIN CERTIFICATE-----\n" +
            Base64.getEncoder().encodeToString(cert.encoded).chunked(64).joinToString("\n") +
            "\n-----END CERTIFICATE-----\n"
    }

    private fun httpsServer(): MockWebServer {
        val certPem = resource("tls/test-cert-1.pem")
        val keyPem = resource("tls/test-key-1.pem")
        val certDer = Base64.getDecoder().decode(certBody(certPem.substringAfter("BEGIN CERTIFICATE").substringBefore("END CERTIFICATE")))
        val keyDer = Base64.getDecoder().decode(certBody(keyPem.substringAfter("BEGIN PRIVATE KEY").substringBefore("END PRIVATE KEY")))
        val cert = CertificateFactory.getInstance("X.509")
            .generateCertificate(ByteArrayInputStream(certDer)) as X509Certificate
        val key = KeyFactory.getInstance("RSA").generatePrivate(PKCS8EncodedKeySpec(keyDer))
        val keyStore = KeyStore.getInstance(KeyStore.getDefaultType()).apply {
            load(null, null)
            setKeyEntry("server", key, "test".toCharArray(), arrayOf(cert))
        }
        val kmf = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm())
        kmf.init(keyStore, "test".toCharArray())
        val ssl = SSLContext.getInstance("TLS")
        ssl.init(kmf.keyManagers, null, SecureRandom())
        val server = MockWebServer()
        server.useHttps(ssl.socketFactory, false)
        server.start(java.net.InetAddress.getByName("127.0.0.1"), 0)
        return server
    }

    @Test
    fun coldStartRestoresOnlyThePinnedManualRouteWithoutAServerAccount() {
        val server = httpsServer()
        val directory = java.nio.file.Files.createTempDirectory("connection-restore").toFile()
        val store = MemorySecureStore()
        val manager = NodeSessionManager()
        val route = NodeRoute("https", "127.0.0.1", server.port, manual = true)
        val binding = LanBinding("home", "Home", route.host, route.port, certPem = canonicalPem(resource("tls/test-cert-1.pem")),
            token = "xg_home", routes = listOf(route))
        store.saveLanBinding(binding)
        store.setLastConnection(LastConnection("manual", binding.harnessId, route.key()))
        server.enqueue(MockResponse().setResponseCode(401))
        server.enqueue(MockResponse().setBody("""{"protocol_version":1,"harness_id":"home"}"""))
        val controller = ConnectionController(store, manager, PreviewRepository(directory, store, manager))
        try {
            runBlocking { kotlinx.coroutines.withTimeout(5000) { controller.account.first { !it.restoring } } }
            assertEquals("manual", manager.current()?.source)
            assertEquals("home", manager.current()?.harnessId)
            assertEquals(2, server.requestCount)
            assertNull(server.takeRequest().getHeader("Authorization"))
            assertEquals("Bearer xg_home", server.takeRequest().getHeader("Authorization"))
            assertNull(store.getAccountToken())
        } finally {
            controller.shutdownForTest()
            manager.disconnect()
            server.shutdown()
            directory.deleteRecursively()
        }
    }

    @Test
    fun verifyTlsReturnsValidatedLeafCertificateWithoutSendingKey() = runBlocking {
        val server = httpsServer()
        try {
            val pinned = resource("tls/test-cert-1.pem")
            server.enqueue(
                MockResponse().setResponseCode(401)
                    .setHeader("Content-Type", "application/json")
                    .setBody("""{"code":"unauthorized","message":"missing or invalid node API key"}"""),
            )
            val origin = "https://127.0.0.1:${server.port}"
            val result = HarnessApi.verifyTls(origin, pinned)
            assertTrue(result.isSuccess)
            val leaf = result.getOrNull()
            assertNotNull(leaf)
            assertEquals(certBody(pinned), certBody(leaf!!))
            val req = server.takeRequest(2, java.util.concurrent.TimeUnit.SECONDS)
            assertNotNull(req)
            assertEquals("/api/meta", req!!.path)
            // TLS probe must never carry credentials.
            assertNull(req.getHeader("Authorization"))
            assertNull(req.getHeader("X-Xgrass-Relay-Access"))
        } finally {
            server.shutdown()
        }
    }

    @Test
    fun certificateMismatchRejectsBeforeAnyKeyedRequestReachesServer() = runBlocking {
        val server = httpsServer()
        try {
            val origin = "https://127.0.0.1:${server.port}"
            val wrongPin = resource("tls/test-cert-2.pem")

            val verify = HarnessApi.verifyTls(origin, wrongPin)
            assertTrue(verify.isFailure)
            val verifyError = verify.exceptionOrNull()
            assertTrue(verifyError is HarnessError)
            verifyError as HarnessError
            assertEquals("tls_certificate", verifyError.code)
            assertTrue(verifyError.certificate)
            assertEquals(0, server.requestCount)

            // A keyed probe under the same mismatched pin is also rejected at TLS.
            try {
                HarnessApi.probeNodeMeta(
                    origin = origin,
                    token = "xg_secret_node_key",
                    pinnedCertPem = wrongPin,
                )
                fail("expected certificate rejection")
            } catch (e: HarnessError) {
                assertEquals("tls_certificate", e.code)
                assertTrue(e.certificate)
                assertFalse(e.isNodeAuthRejected)
            }
            // Zero HTTP requests reached the node, so the Key was never transmitted.
            assertEquals(0, server.requestCount)
        } finally {
            server.shutdown()
        }
    }

    @Test
    fun unpinnedSelfSignedHandshakeFailsButCapturesPeerCertificateForConfirmation() = runBlocking {
        val server = httpsServer()
        try {
            val origin = "https://127.0.0.1:${server.port}"
            val result = HarnessApi.verifyTls(origin, pinnedCertPem = null)
            assertTrue(result.isFailure)
            val error = result.exceptionOrNull() as HarnessError
            assertEquals("tls_certificate", error.code)
            assertTrue(error.certificate)
            assertNotNull(error.certificatePem)
            assertTrue(error.certificatePem!!.contains("BEGIN CERTIFICATE"))
            assertEquals(0, server.requestCount)
        } finally {
            server.shutdown()
        }
    }
}

package com.xgrass.chat.cua

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import javax.crypto.Cipher

class AdbPairingTest {
    @Test
    fun pairingInputsRejectBadPortAndCode() {
        assertFalse(AdbPairing.pairingInputsValid(0, "123456"))
        assertFalse(AdbPairing.pairingInputsValid(70000, "123456"))
        assertFalse(AdbPairing.pairingInputsValid(37123, "12345"))
        assertFalse(AdbPairing.pairingInputsValid(37123, "1234567"))
        assertFalse(AdbPairing.pairingInputsValid(37123, "12a456"))
        assertTrue(AdbPairing.pairingInputsValid(37123, "123456"))
    }

    @Test
    fun passwordIsCodeThenExportedMaterial() {
        val material = ByteArray(64) { it.toByte() }
        val password = AdbPairing.password("123456", material)
        assertEquals(6 + 64, password.size)
        assertEquals("123456", password.copyOfRange(0, 6).decodeToString())
        assertArrayEquals(material, password.copyOfRange(6, password.size))
    }

    @Test
    fun peerInfoIsFixedSizeWithRsaType() {
        val key = "adb-pub".toByteArray()
        val info = AdbPairing.peerInfo(key)
        assertEquals(AdbPairing.PEER_INFO_SIZE, info.size)
        assertEquals(AdbPairing.PEER_RSA_PUB_KEY, info[0])
        assertEquals('a'.code.toByte(), info[1])
        assertEquals(0, info.last().toInt())
    }

    @Test
    fun packetHeaderRoundTrip() {
        val payload = ByteArray(32) { 7 }
        val encoded = AdbPairing.encodeHeader(AdbPairing.TYPE_SPAKE2, payload.size)
        val (type, size) = AdbPairing.decodeHeader(encoded)
        assertEquals(AdbPairing.TYPE_SPAKE2, type)
        assertEquals(32, size)
        val sink = ByteArrayOutputStream()
        AdbPairing.writePacket(sink, AdbPairing.TYPE_PEER_INFO, payload)
        val read = AdbPairing.readPacket(ByteArrayInputStream(sink.toByteArray()), AdbPairing.TYPE_PEER_INFO)
        assertArrayEquals(payload, read)
    }

    @Test
    fun gcmPeerInfoRoundTrip() {
        val key = ByteArray(16) { 3 }
        val plain = AdbPairing.peerInfo("xgrass-key".toByteArray())
        val encrypted = AdbPairing.encryptPeerInfo(key, plain)
        assertTrue(encrypted.size > plain.size)
        assertArrayEquals(plain, AdbPairing.decryptPeerInfo(key, encrypted))
    }

    @Test(expected = IllegalArgumentException::class)
    fun gcmWrongKeyIsTreatedAsCodeMismatch() {
        val plain = AdbPairing.peerInfo(byteArrayOf(1, 2, 3))
        val encrypted = AdbPairing.encryptPeerInfo(ByteArray(16) { 1 }, plain)
        AdbPairing.decryptPeerInfo(ByteArray(16) { 2 }, encrypted)
    }

    @Test
    fun gcmNonceIsLittleEndianCounter() {
        val nonce = AdbPairing.gcmNonce(1)
        assertEquals(12, nonce.size)
        assertEquals(1, nonce[0].toInt())
        assertEquals(0, nonce[1].toInt())
        Cipher.getInstance("AES/GCM/NoPadding")
    }
}

class AndroidAdbShellTest {
    private class RecordingWireless : AdbWirelessClient {
        var pairCalls = 0
        var connectCalls = 0
        override fun pair(host: String, port: Int, code: String): Boolean {
            pairCalls += 1
            return host == AdbPairing.LOCAL_HOST
        }
        override fun connect(host: String, port: Int): Boolean {
            connectCalls += 1
            return host == AdbPairing.LOCAL_HOST && port in 1..65535
        }
        override fun exec(command: List<String>, timeoutMs: Long): ShellResult =
            ShellResult(0, stdout = command.joinToString(" "))
        override fun disconnect() {}
        override fun isConnected(): Boolean = connectCalls > 0
    }

    @Test
    fun pairRejectsInvalidInputsBeforeWireless() {
        val wireless = RecordingWireless()
        val shell = AndroidAdbShell(wireless)
        assertFalse(shell.pair(0, "123456"))
        assertFalse(shell.pair(37123, "12"))
        assertEquals(0, wireless.pairCalls)
        assertTrue(shell.pair(37123, "123456"))
        assertEquals(1, wireless.pairCalls)
    }

    @Test
    fun connectRejectsInvalidPort() {
        val wireless = RecordingWireless()
        val shell = AndroidAdbShell(wireless)
        assertFalse(shell.connect(0))
        assertEquals(0, wireless.connectCalls)
        assertTrue(shell.connect(41234))
        assertEquals(1, wireless.connectCalls)
        assertTrue(shell.isAvailable())
    }
}

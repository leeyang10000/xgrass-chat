package com.xgrass.chat.cua

import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.InputStream
import java.io.OutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets
import java.security.GeneralSecurityException
import javax.crypto.Cipher
import javax.crypto.Mac
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Android 11+ wireless-debug pairing packets, as specified by AOSP
 * `pairing_connection` / `pairing_auth` (Apache-2.0). Pairing codes stay in RAM.
 */
internal object AdbPairing {
    const val VERSION: Byte = 1
    const val TYPE_SPAKE2: Byte = 0
    const val TYPE_PEER_INFO: Byte = 1
    const val PEER_RSA_PUB_KEY: Byte = 0
    const val PEER_INFO_SIZE = 8192
    const val MAX_PAYLOAD = PEER_INFO_SIZE * 2
    const val EXPORT_SIZE = 64
    const val HEADER_SIZE = 6
    const val AES_KEY_SIZE = 16
    const val GCM_NONCE_SIZE = 12
    const val GCM_TAG_BITS = 128
    const val LOCAL_HOST = "127.0.0.1"

    val exportLabel: String = "adb-label\u0000"
    val clientName: ByteArray = "adb pair client\u0000".toByteArray(StandardCharsets.UTF_8)
    val serverName: ByteArray = "adb pair server\u0000".toByteArray(StandardCharsets.UTF_8)
    val hkdfInfo: ByteArray = "adb pairing_auth aes-128-gcm key".toByteArray(StandardCharsets.UTF_8)

    fun pairingInputsValid(port: Int, code: String): Boolean =
        port in 1..65535 && code.matches(Regex("\\d{6}"))

    fun password(code: String, exportedKeyMaterial: ByteArray): ByteArray {
        val codeBytes = code.toByteArray(StandardCharsets.UTF_8)
        return codeBytes + exportedKeyMaterial
    }

    fun peerInfo(adbPublicKey: ByteArray): ByteArray {
        val info = ByteArray(PEER_INFO_SIZE)
        info[0] = PEER_RSA_PUB_KEY
        val n = minOf(adbPublicKey.size, PEER_INFO_SIZE - 1)
        System.arraycopy(adbPublicKey, 0, info, 1, n)
        return info
    }

    fun encodeHeader(type: Byte, payloadSize: Int): ByteArray {
        val buffer = ByteBuffer.allocate(HEADER_SIZE).order(ByteOrder.BIG_ENDIAN)
        buffer.put(VERSION).put(type).putInt(payloadSize)
        return buffer.array()
    }

    fun decodeHeader(header: ByteArray): Pair<Byte, Int> {
        require(header.size == HEADER_SIZE) { "pairing header size" }
        val buffer = ByteBuffer.wrap(header).order(ByteOrder.BIG_ENDIAN)
        val version = buffer.get()
        val type = buffer.get()
        val size = buffer.int
        if (version != VERSION) throw IllegalArgumentException("pairing version")
        if (size <= 0 || size > MAX_PAYLOAD) throw IllegalArgumentException("pairing payload")
        return type to size
    }

    fun writePacket(out: OutputStream, type: Byte, payload: ByteArray) {
        val stream = DataOutputStream(out)
        stream.write(encodeHeader(type, payload.size))
        stream.write(payload)
        stream.flush()
    }

    fun readPacket(input: InputStream, expectedType: Byte): ByteArray {
        val stream = DataInputStream(input)
        val header = ByteArray(HEADER_SIZE)
        stream.readFully(header)
        val (type, size) = decodeHeader(header)
        if (type != expectedType) throw IllegalArgumentException("pairing packet type")
        val payload = ByteArray(size)
        stream.readFully(payload)
        return payload
    }

    fun hkdfSha256(ikm: ByteArray, info: ByteArray, length: Int): ByteArray {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(ByteArray(32), "HmacSHA256"))
        val prk = mac.doFinal(ikm)
        mac.init(SecretKeySpec(prk, "HmacSHA256"))
        val out = ByteArray(length)
        var previous = ByteArray(0)
        var offset = 0
        var counter = 1
        while (offset < length) {
            mac.update(previous)
            mac.update(info)
            mac.update(counter.toByte())
            previous = mac.doFinal()
            val n = minOf(previous.size, length - offset)
            System.arraycopy(previous, 0, out, offset, n)
            offset += n
            counter++
        }
        return out
    }

    fun aesKey(secret: ByteArray): ByteArray = hkdfSha256(secret, hkdfInfo, AES_KEY_SIZE)

    fun gcmNonce(counter: Long): ByteArray =
        ByteBuffer.allocate(GCM_NONCE_SIZE).order(ByteOrder.LITTLE_ENDIAN).putLong(counter).array()

    fun gcm(mode: Int, key: ByteArray, counter: Long, input: ByteArray): ByteArray {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(mode, SecretKeySpec(key, "AES"), GCMParameterSpec(GCM_TAG_BITS, gcmNonce(counter)))
        return cipher.doFinal(input)
    }

    fun encryptPeerInfo(key: ByteArray, peerInfo: ByteArray): ByteArray =
        gcm(Cipher.ENCRYPT_MODE, key, 0, peerInfo)

    fun decryptPeerInfo(key: ByteArray, payload: ByteArray): ByteArray {
        val plain = try {
            gcm(Cipher.DECRYPT_MODE, key, 0, payload)
        } catch (error: GeneralSecurityException) {
            throw IllegalArgumentException("pairing code mismatch")
        }
        if (plain.size != PEER_INFO_SIZE) throw IllegalArgumentException("peer info size")
        return plain
    }
}

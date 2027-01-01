package com.xgrass.chat.cua

import android.net.ssl.SSLSockets
import android.os.Build
import io.github.dinbtechit.spake2.Spake2Context
import io.github.dinbtechit.spake2.Spake2Role
import okhttp3.tls.HeldCertificate
import okhttp3.tls.HandshakeCertificates
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.File
import java.math.BigInteger
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets
import java.security.interfaces.RSAPublicKey
import java.util.Base64
import java.util.concurrent.TimeUnit
import javax.crypto.Cipher
import javax.net.ssl.SSLSocket

internal interface AdbWirelessClient {
    fun pair(host: String, port: Int, code: String): Boolean
    fun connect(host: String, port: Int): Boolean
    fun exec(command: List<String>, timeoutMs: Long): ShellResult
    fun disconnect()
    fun isConnected(): Boolean
}

/**
 * Local wireless debugging: TLS 1.3 pairing (SPAKE2) then TLS-wrapped ADB
 * shell. Host is always loopback. Pairing codes are never written to disk.
 */
internal class AdbWirelessEndpoint(
    private val storeDir: File,
) : AdbWirelessClient {
    private val lock = Any()
    private var session: AdbTlsSession? = null

    override fun pair(host: String, port: Int, code: String): Boolean {
        if (host != AdbPairing.LOCAL_HOST) return false
        if (!AdbPairing.pairingInputsValid(port, code)) return false
        if (Build.VERSION.SDK_INT < 30) return false
        val identity = AdbIdentity.loadOrCreate(storeDir)
        val raw = Socket()
        try {
            raw.connect(InetSocketAddress(host, port), CONNECT_TIMEOUT_MS)
            raw.tcpNoDelay = true
            raw.soTimeout = IO_TIMEOUT_MS
            val tls = identity.wrap(raw, host, port)
            tls.startHandshake()
            val exported = exportKeyingMaterial(tls)
            val password = AdbPairing.password(code, exported)
            val spake = Spake2Context(Spake2Role.ALICE, AdbPairing.clientName, AdbPairing.serverName)
            val ours = spake.generateMessage(password)
            AdbPairing.writePacket(tls.outputStream, AdbPairing.TYPE_SPAKE2, ours)
            val theirs = AdbPairing.readPacket(tls.inputStream, AdbPairing.TYPE_SPAKE2)
            val secret = spake.processMessage(theirs)
            val aes = AdbPairing.aesKey(secret)
            val peer = AdbPairing.peerInfo(identity.adbPublicKey)
            AdbPairing.writePacket(
                tls.outputStream,
                AdbPairing.TYPE_PEER_INFO,
                AdbPairing.encryptPeerInfo(aes, peer),
            )
            val reply = AdbPairing.readPacket(tls.inputStream, AdbPairing.TYPE_PEER_INFO)
            AdbPairing.decryptPeerInfo(aes, reply)
            return true
        } finally {
            runCatching { raw.close() }
        }
    }

    override fun connect(host: String, port: Int): Boolean = synchronized(lock) {
        if (host != AdbPairing.LOCAL_HOST || port !in 1..65535) return false
        if (Build.VERSION.SDK_INT < 30) return false
        disconnectLocked()
        val identity = AdbIdentity.loadOrCreate(storeDir)
        val next = AdbTlsSession.open(identity, host, port)
        session = next
        true
    }

    override fun exec(command: List<String>, timeoutMs: Long): ShellResult {
        val live = synchronized(lock) { session } ?: return ShellResult(1, stderr = "adb_not_connected")
        return live.shell(command.joinToString(" "), timeoutMs)
    }

    override fun disconnect() {
        synchronized(lock) { disconnectLocked() }
    }

    override fun isConnected(): Boolean = synchronized(lock) { session != null }

    private fun disconnectLocked() {
        runCatching { session?.close() }
        session = null
    }

    private fun exportKeyingMaterial(tls: SSLSocket): ByteArray {
        if (Build.VERSION.SDK_INT >= 31) {
            return SSLSockets.exportKeyingMaterial(tls, AdbPairing.exportLabel, null, AdbPairing.EXPORT_SIZE)
                ?: throw IllegalStateException("tls export")
        }
        val conscrypt = Class.forName("com.android.org.conscrypt.Conscrypt")
        val exported = conscrypt
            .getMethod(
                "exportKeyingMaterial",
                SSLSocket::class.java,
                String::class.java,
                ByteArray::class.java,
                Int::class.javaPrimitiveType,
            )
            .invoke(null, tls, AdbPairing.exportLabel, null, AdbPairing.EXPORT_SIZE) as ByteArray?
        return exported ?: throw IllegalStateException("tls export")
    }

    companion object {
        const val CONNECT_TIMEOUT_MS = 8_000
        const val IO_TIMEOUT_MS = 15_000
    }
}

internal class AdbIdentity(
    val held: HeldCertificate,
    val adbPublicKey: ByteArray,
) {
    fun wrap(raw: Socket, host: String, port: Int): SSLSocket {
        val certificates = HandshakeCertificates.Builder()
            .heldCertificate(held)
            .addInsecureHost(host)
            .build()
        val ssl = certificates.sslSocketFactory().createSocket(raw, host, port, true) as SSLSocket
        ssl.enabledProtocols = arrayOf("TLSv1.3")
        return ssl
    }

    fun signToken(token: ByteArray): ByteArray {
        val cipher = Cipher.getInstance("RSA/ECB/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, held.keyPair.private)
        cipher.update(RSA_SHA1_PADDING)
        return cipher.doFinal(token)
    }

    companion object {
        private const val KEY_WORDS = 64
        private val RSA_SHA1_PADDING: ByteArray = buildRsaSha1Padding()

        fun loadOrCreate(dir: File): AdbIdentity {
            dir.mkdirs()
            val certFile = File(dir, "cert.pem")
            val keyFile = File(dir, "key.pkcs8.pem")
            val pubFile = File(dir, "adbkey.pub")
            val held = if (certFile.isFile && keyFile.isFile) {
                HeldCertificate.decode(certFile.readText() + keyFile.readText())
            } else {
                HeldCertificate.Builder()
                    .rsa2048()
                    .commonName("xgrass")
                    .duration(3650, TimeUnit.DAYS)
                    .build()
                    .also { generated ->
                        certFile.writeText(generated.certificatePem())
                        keyFile.writeText(generated.privateKeyPkcs8Pem())
                    }
            }
            val publicKey = held.keyPair.public as RSAPublicKey
            val encoded = Base64.getEncoder().encodeToString(adbRsaPublicKey(publicKey))
            val pubLine = "$encoded xgrass@phone"
            if (!pubFile.isFile) pubFile.writeText(pubLine)
            val bytes = pubLine.toByteArray(StandardCharsets.UTF_8)
            val withNul = ByteArray(bytes.size + 1)
            System.arraycopy(bytes, 0, withNul, 0, bytes.size)
            return AdbIdentity(held, withNul)
        }

        fun adbRsaPublicKey(publicKey: RSAPublicKey): ByteArray {
            val r32 = BigInteger.ZERO.setBit(32)
            var modulus = publicKey.modulus
            val r = BigInteger.ZERO.setBit(KEY_WORDS * 32)
            var rr = r.modPow(BigInteger.valueOf(2), modulus)
            val n0inv = modulus.remainder(r32).modInverse(r32).negate()
            val nWords = IntArray(KEY_WORDS)
            val rrWords = IntArray(KEY_WORDS)
            for (i in 0 until KEY_WORDS) {
                val rrDiv = rr.divideAndRemainder(r32)
                rr = rrDiv[0]
                rrWords[i] = rrDiv[1].toInt()
                val nDiv = modulus.divideAndRemainder(r32)
                modulus = nDiv[0]
                nWords[i] = nDiv[1].toInt()
            }
            val buffer = ByteBuffer.allocate(4 + 4 + KEY_WORDS * 4 * 2 + 4).order(ByteOrder.LITTLE_ENDIAN)
            buffer.putInt(KEY_WORDS)
            buffer.putInt(n0inv.toInt())
            nWords.forEach { buffer.putInt(it) }
            rrWords.forEach { buffer.putInt(it) }
            buffer.putInt(publicKey.publicExponent.toInt())
            return buffer.array()
        }

        private fun buildRsaSha1Padding(): ByteArray {
            val digestInfo = byteArrayOf(
                0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14,
            )
            val pad = ByteArray(256 - 20)
            pad[0] = 0
            pad[1] = 1
            val ffCount = pad.size - 3 - digestInfo.size
            for (i in 2 until 2 + ffCount) pad[i] = 0xFF.toByte()
            pad[2 + ffCount] = 0
            System.arraycopy(digestInfo, 0, pad, 3 + ffCount, digestInfo.size)
            return pad
        }
    }
}

private class AdbTlsSession(
    private val socket: SSLSocket,
    private val identity: AdbIdentity,
) {
    private val input = DataInputStream(socket.inputStream)
    private val output = DataOutputStream(socket.outputStream)
    private val lock = Any()

    fun shell(command: String, timeoutMs: Long): ShellResult = synchronized(lock) {
        val previous = socket.soTimeout
        socket.soTimeout = timeoutMs.coerceIn(1_000L, 60_000L).toInt()
        try {
            val localId = 1
            write(CMD_OPEN, localId, 0, "shell,v2,raw:$command\u0000".toByteArray(StandardCharsets.UTF_8))
            var remoteId = 0
            val stdout = StringBuilder()
            val stderr = StringBuilder()
            var exit = 0
            while (true) {
                val message = read()
                when (message.command) {
                    CMD_OKAY -> {
                        if (message.arg1 == localId) remoteId = message.arg0
                    }
                    CMD_WRTE -> {
                        if (remoteId == 0) remoteId = message.arg0
                        parseShellV2(message.payload, stdout, stderr)?.let { exit = it }
                        write(CMD_OKAY, localId, remoteId, ByteArray(0))
                    }
                    CMD_CLSE -> {
                        write(CMD_CLSE, localId, remoteId, ByteArray(0))
                        return ShellResult(exit, stdout.toString(), stderr.toString())
                    }
                    CMD_FAIL -> {
                        val reason = String(message.payload, StandardCharsets.UTF_8).trim('\u0000')
                        return ShellResult(1, stderr = reason.ifEmpty { "adb_fail" })
                    }
                    else -> return ShellResult(1, stderr = "adb_unexpected")
                }
            }
            error("adb shell closed")
        } finally {
            socket.soTimeout = previous
        }
    }

    fun close() {
        runCatching { socket.close() }
    }

    private fun write(command: Int, arg0: Int, arg1: Int, payload: ByteArray) {
        var checksum = 0
        for (byte in payload) checksum += byte.toInt() and 0xff
        val header = ByteBuffer.allocate(24).order(ByteOrder.LITTLE_ENDIAN)
        header.putInt(command)
        header.putInt(arg0)
        header.putInt(arg1)
        header.putInt(payload.size)
        header.putInt(checksum)
        header.putInt(command xor -1)
        output.write(header.array())
        if (payload.isNotEmpty()) output.write(payload)
        output.flush()
    }

    private fun read(): AdbMessage {
        val header = ByteArray(24)
        input.readFully(header)
        val buffer = ByteBuffer.wrap(header).order(ByteOrder.LITTLE_ENDIAN)
        val command = buffer.int
        val arg0 = buffer.int
        val arg1 = buffer.int
        val length = buffer.int
        buffer.int
        val magic = buffer.int
        if (magic != (command xor -1) || length < 0 || length > 1024 * 1024) {
            throw IllegalStateException("adb header")
        }
        val payload = ByteArray(length)
        if (length > 0) input.readFully(payload)
        return AdbMessage(command, arg0, arg1, payload)
    }

    companion object {
        private const val CMD_CNXN = 0x4e584e43
        private const val CMD_AUTH = 0x48545541
        private const val CMD_OPEN = 0x4e45504f
        private const val CMD_OKAY = 0x59414b4f
        private const val CMD_CLSE = 0x45534c43
        private const val CMD_WRTE = 0x45545257
        private const val CMD_STLS = 0x534c5453
        private const val CMD_FAIL = 0x4c494146
        private const val AUTH_TOKEN = 1
        private const val AUTH_SIGNATURE = 2
        private const val AUTH_RSAPUBLICKEY = 3
        private const val A_VERSION = 0x01000001
        private const val STLS_VERSION = 0x01000000
        private const val MAX_DATA = 256 * 1024
        private const val ID_STDOUT = 1
        private const val ID_STDERR = 2
        private const val ID_EXIT = 3

        fun open(identity: AdbIdentity, host: String, port: Int): AdbTlsSession {
            val raw = Socket()
            raw.connect(InetSocketAddress(host, port), AdbWirelessEndpoint.CONNECT_TIMEOUT_MS)
            raw.tcpNoDelay = true
            raw.soTimeout = AdbWirelessEndpoint.IO_TIMEOUT_MS
            sendPlain(raw, CMD_STLS, STLS_VERSION, 0, ByteArray(0))
            runCatching { readPlain(raw) }
            val tls = identity.wrap(raw, host, port)
            tls.startHandshake()
            val session = AdbTlsSession(tls, identity)
            session.handshake()
            return session
        }

        private fun sendPlain(socket: Socket, command: Int, arg0: Int, arg1: Int, payload: ByteArray) {
            var checksum = 0
            for (byte in payload) checksum += byte.toInt() and 0xff
            val header = ByteBuffer.allocate(24).order(ByteOrder.LITTLE_ENDIAN)
            header.putInt(command).putInt(arg0).putInt(arg1).putInt(payload.size).putInt(checksum).putInt(command xor -1)
            val out = socket.getOutputStream()
            out.write(header.array())
            if (payload.isNotEmpty()) out.write(payload)
            out.flush()
        }

        private fun readPlain(socket: Socket): AdbMessage {
            val input = DataInputStream(socket.getInputStream())
            val header = ByteArray(24)
            input.readFully(header)
            val buffer = ByteBuffer.wrap(header).order(ByteOrder.LITTLE_ENDIAN)
            val command = buffer.int
            val arg0 = buffer.int
            val arg1 = buffer.int
            val length = buffer.int
            buffer.int
            buffer.int
            val payload = ByteArray(length.coerceIn(0, 1024 * 1024))
            if (payload.isNotEmpty()) input.readFully(payload)
            return AdbMessage(command, arg0, arg1, payload)
        }

        private fun parseShellV2(
            payload: ByteArray,
            stdout: StringBuilder,
            stderr: StringBuilder,
        ): Int? {
            var offset = 0
            var exit: Int? = null
            while (offset + 5 <= payload.size) {
                val id = payload[offset].toInt() and 0xff
                val length = ByteBuffer.wrap(payload, offset + 1, 4).order(ByteOrder.LITTLE_ENDIAN).int
                offset += 5
                if (length < 0 || offset + length > payload.size) break
                val chunk = payload.copyOfRange(offset, offset + length)
                offset += length
                when (id) {
                    ID_STDOUT -> stdout.append(String(chunk, StandardCharsets.UTF_8))
                    ID_STDERR -> stderr.append(String(chunk, StandardCharsets.UTF_8))
                    ID_EXIT -> if (chunk.size >= 4) {
                        exit = ByteBuffer.wrap(chunk).order(ByteOrder.LITTLE_ENDIAN).int
                    }
                }
            }
            return exit
        }
    }

    private fun handshake() {
        write(
            CMD_CNXN,
            A_VERSION,
            MAX_DATA,
            "host::features=shell_v2,cmd,stat_v2\u0000".toByteArray(StandardCharsets.UTF_8),
        )
        var sentSignature = false
        var sentKey = false
        while (true) {
            val message = read()
            when (message.command) {
                CMD_CNXN -> return
                CMD_AUTH -> when (message.arg0) {
                    AUTH_TOKEN -> {
                        if (!sentSignature) {
                            sentSignature = true
                            write(CMD_AUTH, AUTH_SIGNATURE, 0, identity.signToken(message.payload))
                        } else if (!sentKey) {
                            sentKey = true
                            write(CMD_AUTH, AUTH_RSAPUBLICKEY, 0, identity.adbPublicKey)
                        } else {
                            throw IllegalStateException("adb auth rejected")
                        }
                    }
                    else -> throw IllegalStateException("adb auth")
                }
                CMD_FAIL -> throw IllegalStateException("adb fail")
                else -> throw IllegalStateException("adb handshake")
            }
        }
    }
}

private data class AdbMessage(
    val command: Int,
    val arg0: Int,
    val arg1: Int,
    val payload: ByteArray,
)

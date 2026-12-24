package com.xgrass.chat.data

import com.xgrass.chat.domain.MarkdownImageSrc
import com.xgrass.chat.domain.PreviewKindClassifier
import kotlinx.coroutines.runBlocking
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.util.concurrent.TimeUnit

/**
 * Loads Markdown images the same way the desktop shell does: absolute local
 * image paths go through `/api/attachment` with the node Bearer (never a
 * query token); http(s) URLs use a credential-free client.
 */
class MarkdownImageLoader(
    private val nodeManager: NodeSessionManager,
    private val externalClient: OkHttpClient = defaultExternalClient,
) {
    fun load(rawDestination: String): AttachmentResult {
        return when (val resolved = MarkdownImageSrc.resolve(rawDestination)) {
            is MarkdownImageSrc.Resolved.Local -> loadLocal(resolved.path)
            is MarkdownImageSrc.Resolved.Remote -> loadRemote(resolved.url)
            null -> throw IOException("unsupported image destination")
        }
    }

    fun loadLocal(path: String): AttachmentResult {
        val session = nodeManager.current() ?: throw IOException("not connected")
        val gen = session.generation
        val normalized = path.replace('\\', '/')
        return try {
            val result = runBlocking { session.api.fetchAttachment(normalized) }
            if (!nodeManager.isCurrent(gen)) throw IOException("stale connection")
            val mime = result.contentType.ifBlank { PreviewKindClassifier.mimeForExtension(path) }
            AttachmentResult(result.bytes, mime.ifBlank { "application/octet-stream" }, result.contentLength)
        } catch (e: HarnessError) {
            if (e.isNodeAuthRejected) {
                nodeManager.reportAuthFailure(
                    gen, 401, source = e.source, phase = e.phase,
                    upstreamStatus = e.upstreamStatus, upstreamCode = e.upstreamCode,
                    code = e.code, message = e.message,
                )
            }
            throw IOException(e.message ?: "attachment failed", e)
        }
    }

    fun loadRemote(url: String): AttachmentResult {
        val request = Request.Builder().url(url).header("Accept", "image/*").build()
        val response = try {
            externalClient.newCall(request).execute()
        } catch (e: IOException) {
            throw e
        } catch (e: Throwable) {
            throw IOException(e.message ?: "network error", e)
        }
        response.use { resp ->
            if (!resp.isSuccessful) throw IOException("HTTP ${resp.code}")
            val body = resp.body ?: throw IOException("empty body")
            val declared = body.contentLength()
            if (declared > MAX_EXTERNAL_IMAGE_BYTES) throw IOException("image too large")
            val out = ByteArrayOutputStream(if (declared in 1..MAX_EXTERNAL_IMAGE_BYTES) declared.toInt() else 8192)
            val buffer = ByteArray(16 * 1024)
            var total = 0L
            body.byteStream().use { input ->
                while (true) {
                    val read = input.read(buffer)
                    if (read < 0) break
                    total += read
                    if (total > MAX_EXTERNAL_IMAGE_BYTES) throw IOException("image too large")
                    out.write(buffer, 0, read)
                }
            }
            val mime = resp.header("Content-Type")?.substringBefore(';')?.trim().orEmpty()
                .ifBlank { PreviewKindClassifier.mimeForExtension(url) }
                .ifBlank { "image/*" }
            return AttachmentResult(out.toByteArray(), mime, total)
        }
    }

    companion object {
        const val MAX_EXTERNAL_IMAGE_BYTES = PreviewRepository.MAX_EXTERNAL_IMAGE_BYTES

        val defaultExternalClient: OkHttpClient by lazy {
            OkHttpClient.Builder()
                .connectTimeout(5, TimeUnit.SECONDS)
                .readTimeout(20, TimeUnit.SECONDS)
                .followRedirects(true)
                .followSslRedirects(true)
                .build()
        }
    }
}

package com.xgrass.chat.data

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.okhttp.OkHttpDataSource
import com.xgrass.chat.domain.PreviewKindClassifier
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.TimeUnit
import kotlin.coroutines.coroutineContext

/** Sources accepted by the single full-screen FilePreviewScreen. */
sealed interface PreviewSource {
    val displayName: String

    data class NodeFile(
        val path: String,
        val name: String = path.substringAfterLast('/').substringAfterLast('\\'),
        val mime: String = "",
    ) : PreviewSource {
        override val displayName: String get() = name.ifBlank { path.substringAfterLast('/').substringAfterLast('\\').ifBlank { "文件" } }
    }

    data class LocalContent(
        val uri: String,
        val name: String = "",
        val mime: String = "",
    ) : PreviewSource {
        override val displayName: String get() = name.ifBlank { "附件" }
    }

    data class InlineText(
        override val displayName: String,
        val text: String,
        val mime: String = "text/plain",
    ) : PreviewSource

    data class ExternalImage(
        val url: String,
        override val displayName: String = url.substringBefore('?').substringBefore('#').substringAfterLast('/').ifBlank { "图片" },
    ) : PreviewSource
}

data class PreparedPreview(
    val displayName: String,
    val kind: String,
    val mime: String,
    val file: File? = null,
    val contentUri: String? = null,
    val inlineText: String? = null,
    val size: Long = 0,
    val truncatedText: Boolean = false,
    val sourcePath: String? = null,
    val archive: ArchiveList? = null,
)

data class MediaStreamInfo(
    val url: String,
    val dataSourceFactory: DataSource.Factory,
    val mime: String,
    val hls: Boolean = false,
)

class PreviewRepository private constructor(
    context: Context?,
    private val store: SecureStore,
    private val nodeManager: NodeSessionManager,
    private val cacheRoot: File,
) {
    constructor(
        context: Context,
        store: SecureStore,
        nodeManager: NodeSessionManager,
    ) : this(
        context,
        store,
        nodeManager,
        File((context.applicationContext ?: context).cacheDir, "preview"),
    )

    /** Node-only test constructor; never touches Android content/cache APIs. */
    internal constructor(
        cacheRoot: File,
        store: SecureStore,
        nodeManager: NodeSessionManager,
    ) : this(null, store, nodeManager, cacheRoot)

    private val appContext: Context? = context?.applicationContext ?: context
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val externalClient = OkHttpClient.Builder()
        .connectTimeout(5, TimeUnit.SECONDS)
        .readTimeout(20, TimeUnit.SECONDS)
        .followRedirects(true)
        .followSslRedirects(true)
        .build()

    fun onSessionReset() {
        scope.launch {
            runCatching { if (cacheRoot.exists()) cacheRoot.deleteRecursively() }
        }
    }

    fun clearAll() {
        scope.launch { runCatching { if (cacheRoot.exists()) cacheRoot.deleteRecursively() } }
    }

    suspend fun prepare(source: PreviewSource): PreparedPreview = withContext(Dispatchers.IO) {
        when (source) {
            is PreviewSource.InlineText -> prepareInline(source.displayName, source.text, source.mime)
            is PreviewSource.LocalContent -> prepareLocal(source)
            is PreviewSource.NodeFile -> prepareNodeFile(source)
            is PreviewSource.ExternalImage -> prepareExternalImage(source)
        }
    }

    /**
     * Streaming media source for node audio/video. Both use HLS
     * (`GET /api/attachment/hls`); the node transcodes audio to AAC-LC.
     * Bearer is attached only to the exact node origin.
     */
    fun mediaStream(source: PreviewSource): MediaStreamInfo? {
        return when (source) {
            is PreviewSource.NodeFile -> {
                val session = nodeManager.current() ?: return null
                val mime = source.mime.ifBlank { PreviewKindClassifier.mimeForExtension(source.displayName) }
                val kind = PreviewKindClassifier.previewKind(source.displayName, source.mime)
                val hls = kind == "video" || kind == "audio"
                MediaStreamInfo(
                    url = session.origin.trimEnd('/') + session.api.mediaUrl(source.path, hls = hls),
                    dataSourceFactory = OkHttpDataSource.Factory(session.api.client()),
                    mime = if (hls) "application/vnd.apple.mpegurl" else mime,
                    hls = hls,
                )
            }
            is PreviewSource.LocalContent -> {
                val mime = source.mime.ifBlank { PreviewKindClassifier.mimeForExtension(source.displayName) }
                MediaStreamInfo(
                    url = source.uri,
                    dataSourceFactory = androidx.media3.datasource.DefaultDataSource.Factory(requireNotNull(appContext)),
                    mime = mime,
                )
            }
            else -> null
        }
    }

    suspend fun listCueTracks(path: String?): List<com.xgrass.chat.domain.CueTrack> {
        val session = nodeManager.current() ?: return emptyList()
        if (path.isNullOrBlank()) return emptyList()
        return runCatching { session.api.listCueTracks(path) }.getOrDefault(emptyList())
    }

    suspend fun fetchCueFile(path: String, id: String): String {
        val session = nodeManager.current() ?: return ""
        return session.api.fetchCueFile(path, id)
    }

    suspend fun searchDanmaku(path: String, q: String = ""): com.xgrass.chat.domain.DanmakuSearchResponse {
        val session = nodeManager.current() ?: return com.xgrass.chat.domain.DanmakuSearchResponse("", emptyList())
        return session.api.searchDanmaku(path, q)
    }

    suspend fun syncDanmaku(path: String, repo: String, file: String): com.xgrass.chat.domain.CueTrack {
        val session = nodeManager.current() ?: throw HarnessError("节点连接已断开", code = "disconnected")
        return session.api.syncDanmaku(path, repo, file)
    }

    private fun prepareInline(name: String, text: String, mime: String): PreparedPreview {
        // A Markdown fence named `preview.svg` is source text rendered in the
        // sandboxed SVG viewer, never an attachment image.
        val kind = if (PreviewKindClassifier.isSvg(name)) "text" else PreviewKindClassifier.previewKind(name, mime)
        val truncated = text.length > MAX_TEXT_CHARS
        val keepFull = PreviewKindClassifier.isHtml(name) || PreviewKindClassifier.isSvg(name)
        return PreparedPreview(
            displayName = name,
            kind = kind,
            mime = mime,
            inlineText = if (keepFull || !truncated) text else text.substring(0, MAX_TEXT_CHARS),
            size = text.toByteArray().size.toLong(),
            truncatedText = truncated,
        )
    }

    private fun prepareLocal(source: PreviewSource.LocalContent): PreparedPreview {
        val uri = Uri.parse(source.uri)
        val resolver = requireNotNull(appContext).contentResolver
        var name = source.name
        var size = -1L
        var mime = source.mime
        runCatching {
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
                if (c.moveToFirst()) {
                    val nameIdx = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                    if (name.isBlank() && nameIdx >= 0) name = c.getString(nameIdx) ?: ""
                    val sizeIdx = c.getColumnIndex(OpenableColumns.SIZE)
                    if (sizeIdx >= 0 && !c.isNull(sizeIdx)) size = c.getLong(sizeIdx)
                }
            }
        }
        if (mime.isBlank()) {
            mime = runCatching { resolver.getType(uri) }.getOrNull().orEmpty()
        }
        if (name.isBlank()) name = uri.lastPathSegment?.substringAfterLast('/') ?: "附件"
        val kind = PreviewKindClassifier.previewKind(name, mime)
        if (kind == "image" || kind == "audio" || kind == "video") {
            val svgText = if (kind == "image" && PreviewKindClassifier.isSvg(name)) {
                runCatching { resolver.openInputStream(uri)?.use { it.bufferedReader().readText() } }.getOrNull()
            } else null
            return PreparedPreview(
                displayName = name, kind = kind, mime = mime.ifBlank { PreviewKindClassifier.mimeForExtension(name) },
                contentUri = source.uri, inlineText = svgText, size = size.coerceAtLeast(0),
            )
        }
        val archiveFormat = PreviewKindClassifier.archiveFormat(name)
        if (kind == "archive") {
            if (size > HarnessApi.MAX_DOCUMENT_BYTES) {
                throw HarnessError("文件过大，超过 64 MiB 限制", code = "too_large")
            }
            val listing = if (archiveFormat == "zip") scanLocalZip(uri) else null
            return PreparedPreview(
                displayName = name,
                kind = "archive",
                mime = mime.ifBlank { PreviewKindClassifier.mimeForExtension(name) },
                size = size.coerceAtLeast(0),
                archive = listing,
            )
        }
        if (archiveFormat != null && !PreviewKindClassifier.isSupportedArchive(archiveFormat)) {
            // rar/7z and split archives: never copy them into the preview cache
            // just to show an unsupported card.
            return PreparedPreview(
                displayName = name,
                kind = "file",
                mime = mime.ifBlank { PreviewKindClassifier.mimeForExtension(name) },
                contentUri = source.uri,
                size = size.coerceAtLeast(0),
            )
        }
        if (size > HarnessApi.MAX_DOCUMENT_BYTES) {
            throw HarnessError("文件过大，超过 64 MiB 限制", code = "too_large")
        }
        val dest = isolatedFile("local", "local", sha256(source.uri), safeFileName(name))
        var total = 0L
        try {
            resolver.openInputStream(uri)?.use { input ->
                dest.outputStream().use { output ->
                    val buffer = ByteArray(16 * 1024)
                    while (true) {
                        val read = input.read(buffer)
                        if (read < 0) break
                        total += read
                        if (total > HarnessApi.MAX_DOCUMENT_BYTES) {
                            throw HarnessError("文件过大，超过 64 MiB 限制", code = "too_large")
                        }
                        output.write(buffer, 0, read)
                    }
                }
            } ?: throw HarnessError("无法读取所选文件", code = "read_failed")
        } catch (e: Throwable) {
            dest.delete()
            throw e
        }
        return buildPrepared(name, kind, mime.ifBlank { PreviewKindClassifier.mimeForExtension(name) }, dest, total, null)
    }

    /** Read content:// streams without extracting entries to disk or caching the archive. */
    private fun scanLocalZip(uri: Uri): ArchiveList {
        val stream = requireNotNull(appContext).contentResolver.openInputStream(uri)
            ?: throw HarnessError("无法读取所选文件", code = "read_failed")
        return stream.use { raw ->
            java.util.zip.ZipInputStream(raw.buffered()).use { zip ->
                val entries = ArrayList<ArchiveEntry>()
                var truncated = false
                var expandedBytes = 0L
                val buffer = ByteArray(8192)
                try {
                    while (true) {
                        val entry = zip.nextEntry ?: break
                        if (entries.size >= MAX_ARCHIVE_ENTRIES || entry.size > HarnessApi.MAX_DOCUMENT_BYTES - expandedBytes) {
                            truncated = true
                            break
                        }
                        // nextEntry would otherwise inflate the previous entry without a limit.
                        while (true) {
                            val read = zip.read(buffer)
                            if (read < 0) break
                            expandedBytes += read
                            if (expandedBytes > HarnessApi.MAX_DOCUMENT_BYTES) {
                                truncated = true
                                break
                            }
                        }
                        if (truncated) break
                        val rawName = entry.name ?: ""
                        val directory = entry.isDirectory || rawName.endsWith("/")
                        entries.add(
                            ArchiveEntry(
                                name = sanitizeArchiveName(rawName),
                                size = if (directory) 0 else entry.size.coerceAtLeast(0),
                                compressedSize = entry.compressedSize.takeIf { it >= 0 },
                                directory = directory,
                                unsafe = isUnsafeArchiveName(rawName),
                                symlink = false,
                            ),
                        )
                    }
                } catch (e: java.util.zip.ZipException) {
                    val message = (e.message ?: "").lowercase()
                    if (message.contains("encrypt")) {
                        throw HarnessError("压缩包已加密，无法列出目录", code = "encrypted_archive")
                    }
                    throw HarnessError("压缩包已损坏或格式无效", code = "invalid_archive")
                } catch (e: java.io.IOException) {
                    throw HarnessError("压缩包无法读取", code = "invalid_archive")
                }
                ArchiveList(
                    format = "zip",
                    entries = entries,
                    truncated = truncated,
                    encrypted = false,
                )
            }
        }
    }

    private suspend fun prepareNodeFile(source: PreviewSource.NodeFile): PreparedPreview {
        val session = nodeManager.current() ?: throw HarnessError("尚未连接节点", code = "not_connected")
        val gen = session.generation
        val name = source.displayName
        val kind = PreviewKindClassifier.previewKind(name, source.mime)
        if (kind == "audio" || kind == "video") {
            // Media streams directly from the node with Range; it never consumes the 64 MiB document limit.
            session.api.ensureRelayTicket()
            return PreparedPreview(
                displayName = name,
                kind = kind,
                mime = source.mime.ifBlank { PreviewKindClassifier.mimeForExtension(name) },
                sourcePath = source.path,
            )
        }
        if (kind == "archive") {
            // Directory listing is metadata-only: never pull the archive bytes.
            try {
                val listing = session.api.archiveList(source.path)
                if (!nodeManager.isCurrent(gen)) {
                    throw HarnessError("连接已切换，旧请求已取消", code = "stale_connection", stale = true, aborted = true)
                }
                return PreparedPreview(
                    displayName = name,
                    kind = "archive",
                    mime = source.mime.ifBlank { PreviewKindClassifier.mimeForExtension(name) },
                    sourcePath = source.path,
                    archive = listing,
                )
            } catch (e: HarnessError) {
                if (e.isNodeAuthRejected) {
                    nodeManager.reportAuthFailure(gen, 401, source = e.source, phase = e.phase, code = e.code)
                }
                throw e
            }
        }
        if (PreviewKindClassifier.isUnsupportedArchive(name)) {
            // rar/7z etc. stay a generic file card and do not download 64 MiB
            // just to say the format cannot be listed.
            return PreparedPreview(
                displayName = name,
                kind = "file",
                mime = source.mime.ifBlank { PreviewKindClassifier.mimeForExtension(name) },
                sourcePath = source.path,
            )
        }
        val account = accountTag()
        val dest = isolatedFile(account, session.harnessId, "gen-$gen-${shortHash(source.path)}", safeFileName(name))
        try {
            val size = session.api.downloadToFile(source.path, dest, HarnessApi.MAX_DOCUMENT_BYTES)
            if (!nodeManager.isCurrent(gen)) {
                dest.delete()
                throw HarnessError("连接已切换，旧请求已取消", code = "stale_connection", stale = true, aborted = true)
            }
            return buildPrepared(name, kind, source.mime.ifBlank { PreviewKindClassifier.mimeForExtension(name) }, dest, size, source.path)
        } catch (e: HarnessError) {
            dest.delete()
            if (e.isNodeAuthRejected) {
                nodeManager.reportAuthFailure(gen, 401, source = e.source, phase = e.phase, code = e.code)
            }
            throw e
        } catch (e: CancellationException) {
            dest.delete()
            throw e
        } catch (e: Throwable) {
            dest.delete()
            throw HarnessError(e.message ?: "下载失败", code = "download_failed")
        }
    }

    private suspend fun prepareExternalImage(source: PreviewSource.ExternalImage): PreparedPreview {
        val url = source.url.toHttpUrlOrNull() ?: throw HarnessError("外部图片地址无效", code = "invalid_url")
        val request = Request.Builder().url(url).header("Accept", "image/*").build()
        val response = try {
            externalClient.newCall(request).execute()
        } catch (e: Throwable) {
            throw HarnessError("无法加载外部图片：${e.message ?: "网络错误"}", code = "network_error", network = true)
        }
        response.use { resp ->
            if (!resp.isSuccessful) throw HarnessError("外部图片加载失败（HTTP ${resp.code}）", status = resp.code, code = "http_${resp.code}")
            val body = resp.body ?: throw HarnessError("外部图片响应为空", code = "empty_body")
            if (body.contentLength() > MAX_EXTERNAL_IMAGE_BYTES) throw HarnessError("图片过大，超过 25 MiB 限制", code = "too_large")
            val mime = resp.header("Content-Type")?.substringBefore(';')?.trim().orEmpty()
            val name = source.displayName
            val dest = isolatedFile(accountTag(), "external", shortHash(source.url), safeFileName(name))
            var total = 0L
            try {
                body.byteStream().use { input ->
                    dest.outputStream().use { output ->
                        val buffer = ByteArray(16 * 1024)
                        while (true) {
                            coroutineContext.ensureActive()
                            val read = input.read(buffer)
                            if (read < 0) break
                            total += read
                            if (total > MAX_EXTERNAL_IMAGE_BYTES) throw HarnessError("图片过大，超过 25 MiB 限制", code = "too_large")
                            output.write(buffer, 0, read)
                        }
                    }
                }
            } catch (e: Throwable) {
                dest.delete()
                throw e
            }
            return buildPrepared(name, "image", mime.ifBlank { PreviewKindClassifier.mimeForExtension(name) }, dest, total, null)
        }
    }

    private fun buildPrepared(
        name: String,
        kind: String,
        mime: String,
        file: File,
        size: Long,
        sourcePath: String?,
    ): PreparedPreview {
        if (kind == "image" && PreviewKindClassifier.isSvg(name)) {
            val raw = file.readText(Charsets.UTF_8)
            return PreparedPreview(
                displayName = name, kind = kind, mime = mime, file = file, inlineText = raw,
                size = size, truncatedText = raw.length > MAX_TEXT_CHARS, sourcePath = sourcePath,
            )
        }
        if (kind == "text") {
            // HTML/SVG previews need the whole document (a cut inside <script>
            // aborts rendering); only the source/save limit is 40k chars.
            val keepFull = PreviewKindClassifier.isHtml(name) || PreviewKindClassifier.isSvg(name)
            if (keepFull) {
                val raw = file.readText(Charsets.UTF_8)
                return PreparedPreview(
                    displayName = name, kind = kind, mime = mime, file = file, inlineText = raw,
                    size = size, truncatedText = raw.length > MAX_TEXT_CHARS, sourcePath = sourcePath,
                )
            }
            val raw = readTextLimited(file, MAX_TEXT_CHARS)
            val text = if (raw.length > MAX_TEXT_CHARS) raw.substring(0, MAX_TEXT_CHARS) else raw
            return PreparedPreview(
                displayName = name, kind = kind, mime = mime, file = file, inlineText = text,
                size = size, truncatedText = raw.length > MAX_TEXT_CHARS, sourcePath = sourcePath,
            )
        }
        return PreparedPreview(
            displayName = name, kind = kind, mime = mime, file = file, size = size, sourcePath = sourcePath,
        )
    }

    private fun readTextLimited(file: File, maxChars: Int): String {
        val bytes = file.inputStream().use { input ->
            val out = java.io.ByteArrayOutputStream()
            val buffer = ByteArray(8192)
            var total = 0
            while (total < maxChars * 4 + 4) {
                val read = input.read(buffer, 0, minOf(buffer.size, maxChars * 4 + 4 - total))
                if (read < 0) break
                out.write(buffer, 0, read)
                total += read
            }
            out.toByteArray()
        }
        return String(bytes, Charsets.UTF_8)
    }

    private fun isolatedFile(account: String, node: String, extra: String, fileName: String): File {
        val dir = File(cacheRoot, "${safeSegment(account)}/${safeSegment(node)}/${safeSegment(extra)}")
        dir.mkdirs()
        return File(dir, fileName)
    }

    private fun accountTag(): String {
        val user = Json.parseObject(store.getAccountUserJson())
        val id = user?.strOrNull("id")
        return if (id.isNullOrBlank()) "anon" else id
    }

    private fun safeSegment(value: String): String = value.replace(Regex("[^A-Za-z0-9._-]"), "_").take(80).trim('.').ifEmpty { "_" }

    private fun safeFileName(name: String): String {
        val cleaned = name.substringAfterLast('/').substringAfterLast('\\').replace(Regex("[\\x00-\\x1f<>:\"/\\\\|?*]"), "_").trim().trim('.')
        return cleaned.take(120).ifEmpty { "file" }
    }

    private fun sha256(value: String): String = MessageDigest.getInstance("SHA-256").digest(value.toByteArray())
        .joinToString("") { "%02x".format(it) }

    private fun shortHash(value: String): String = sha256(value).take(16)

    companion object {
        const val MAX_TEXT_CHARS = 40_000
        const val MAX_EXTERNAL_IMAGE_BYTES = 25L * 1024 * 1024
        const val MAX_ARCHIVE_ENTRIES = 2048
    }
}

private fun sanitizeArchiveName(raw: String): String {
    val out = StringBuilder(raw.length)
    for (ch in raw) {
        when {
            ch == '\\' -> out.append('/')
            ch.code < 0x20 || ch.code in 0x7f..0x9f -> out.append('_')
            else -> out.append(ch)
        }
    }
    return out.toString()
}

private fun isUnsafeArchiveName(raw: String): Boolean {
    if (raw.contains('\u0000')) return true
    val normalized = raw.replace('\\', '/')
    if (normalized.startsWith("/")) return true
    if (normalized.length >= 2) {
        val first = normalized[0].code
        if ((first in 65..90 || first in 97..122) && normalized[1] == ':') return true
    }
    return normalized.split('/').contains("..")
}

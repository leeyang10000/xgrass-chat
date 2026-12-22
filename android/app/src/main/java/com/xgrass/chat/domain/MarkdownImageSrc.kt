package com.xgrass.chat.domain

import java.net.URI
import java.net.URLDecoder
import java.net.URLEncoder
import java.nio.charset.StandardCharsets

/**
 * Port of `ui/src/markdown/image-src.ts`: decide whether a Markdown image
 * destination is an absolute local image (loaded via the node attachment
 * route) or a remote HTTP(S) URL. javascript/data/non-images are rejected.
 */
object MarkdownImageSrc {
    const val SCHEME = "xgrass-att"

    private val WINDOWS_ABSOLUTE = Regex("^[a-z]:[\\\\/]", RegexOption.IGNORE_CASE)
    private val UNC_ABSOLUTE = Regex("^\\\\\\\\[^\\\\]")

    sealed class Resolved {
        data class Local(val path: String) : Resolved()
        data class Remote(val url: String) : Resolved()
    }

    fun resolve(url: String): Resolved? {
        val local = localImagePath(url) ?: return remoteHttpUrl(url)?.let { Resolved.Remote(it) }
        return Resolved.Local(local)
    }

    fun localImagePath(url: String): String? {
        val value = url.trim()
        if (value.isEmpty()) return null
        if (value.startsWith("file:", ignoreCase = true)) {
            return fileUrlPath(value)?.takeIf { PreviewKindClassifier.hasImageExtension(it) }
        }
        if (value.startsWith("/") && !value.startsWith("//")) {
            return value.takeIf { PreviewKindClassifier.hasImageExtension(it) }
        }
        if (WINDOWS_ABSOLUTE.containsMatchIn(value) || UNC_ABSOLUTE.containsMatchIn(value)) {
            return value.takeIf { PreviewKindClassifier.hasImageExtension(it) }
        }
        return null
    }

    fun remoteHttpUrl(url: String): String? {
        val value = url.trim()
        if (value.isEmpty()) return null
        return try {
            val protocol = URI(value).scheme?.lowercase()
            if (protocol == "http" || protocol == "https") value else null
        } catch (_: Exception) {
            null
        }
    }

    /**
     * Destination Markwon should load: `xgrass-att://node?path=` for local
     * images, the original HTTP(S) URL for remotes, or null to keep alt text.
     */
    fun loaderDestination(url: String): String? {
        val value = url.trim()
        if (value.startsWith("$SCHEME:")) return value
        return when (val resolved = resolve(value)) {
            is Resolved.Local -> attachmentDestination(resolved.path)
            is Resolved.Remote -> resolved.url
            null -> null
        }
    }

    fun attachmentDestination(path: String): String {
        val encoded = URLEncoder.encode(path, StandardCharsets.UTF_8.name()).replace("+", "%20")
        return "$SCHEME://node?path=$encoded"
    }

    private fun fileUrlPath(value: String): String? {
        return try {
            val parsed = URI(value)
            val pathname = decodePath(parsed.rawPath ?: parsed.path ?: "")
            if (!parsed.host.isNullOrEmpty()) {
                "//${parsed.host}$pathname"
            } else {
                pathname.replace(Regex("^/([a-z]:[\\\\/])", RegexOption.IGNORE_CASE), "$1")
            }
        } catch (_: Exception) {
            null
        }
    }

    private fun decodePath(raw: String): String {
        if (raw.isEmpty()) return raw
        return try {
            URLDecoder.decode(raw.replace("+", "%2B"), StandardCharsets.UTF_8.name())
        } catch (_: Exception) {
            raw
        }
    }
}

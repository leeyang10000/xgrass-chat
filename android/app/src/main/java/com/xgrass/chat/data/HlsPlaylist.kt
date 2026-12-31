package com.xgrass.chat.data

/**
 * Node HLS playlists rewrite ffmpeg's `seg_XXXXX.ts` names into root-absolute
 * `/api/attachment/hls/seg…` URIs. Desktop hls.js maps those back through
 * `nodeFetch`. Native players resolve them against the HTTP host, which drops a
 * relay prefix such as `/n/<label>` and 404s.
 *
 * Prefix those URIs with the session origin (including any path prefix) before
 * handing the playlist to ExoPlayer.
 */
object HlsPlaylist {
    private const val HLS_API = "/api/attachment/hls"

    fun isPlaylistPath(encodedPath: String): Boolean =
        encodedPath.endsWith(HLS_API)

    fun absolutize(raw: String, origin: String): String {
        val prefix = origin.trimEnd('/')
        if (prefix.isEmpty()) return raw
        val builder = StringBuilder(raw.length + prefix.length)
        var index = 0
        while (index < raw.length) {
            val newline = raw.indexOf('\n', index).let { if (it < 0) raw.length else it }
            var line = raw.substring(index, newline)
            val hadCr = line.endsWith("\r")
            val core = if (hadCr) line.substring(0, line.length - 1) else line
            val trimmed = core.trim()
            val rewritten = if (trimmed.startsWith(HLS_API)) prefix + trimmed else core
            builder.append(rewritten)
            if (hadCr) builder.append('\r')
            if (newline < raw.length) builder.append('\n')
            index = if (newline < raw.length) newline + 1 else raw.length
        }
        return builder.toString()
    }
}

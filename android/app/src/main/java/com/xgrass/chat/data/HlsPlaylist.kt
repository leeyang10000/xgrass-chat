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
    private const val DURATION_TAG = "#EXT-X-XGRASS-DURATION:"

    @Volatile
    var lastDurationMs: Long = 0
        private set

    fun isPlaylistPath(encodedPath: String): Boolean =
        encodedPath.endsWith(HLS_API)

    fun durationSeconds(raw: String): Double {
        var tagged = 0.0
        var extinf = 0.0
        for (line in raw.lineSequence()) {
            val trimmed = line.trim()
            if (trimmed.startsWith(DURATION_TAG)) {
                val value = trimmed.removePrefix(DURATION_TAG).trim().toDoubleOrNull() ?: 0.0
                if (value.isFinite() && value > 0) tagged = value
                continue
            }
            if (!trimmed.startsWith("#EXTINF:")) continue
            val value = trimmed.removePrefix("#EXTINF:").substringBefore(',').trim().toDoubleOrNull() ?: 0.0
            if (value.isFinite() && value > 0) extinf += value
        }
        return maxOf(tagged, extinf)
    }

    fun absolutize(raw: String, origin: String): String {
        val seconds = durationSeconds(raw)
        if (seconds > 0) lastDurationMs = (seconds * 1000.0).toLong()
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

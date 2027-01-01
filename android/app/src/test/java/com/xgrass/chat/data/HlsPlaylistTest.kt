package com.xgrass.chat.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HlsPlaylistTest {
    @Test
    fun playlistPathIgnoresSegments() {
        assertTrue(HlsPlaylist.isPlaylistPath("/api/attachment/hls"))
        assertTrue(HlsPlaylist.isPlaylistPath("/n/label/api/attachment/hls"))
        assertFalse(HlsPlaylist.isPlaylistPath("/api/attachment/hls/seg"))
        assertFalse(HlsPlaylist.isPlaylistPath("/n/label/api/attachment/hls/seg"))
        assertFalse(HlsPlaylist.isPlaylistPath("/api/attachment"))
    }

    @Test
    fun relayOriginKeepsTheNodePrefixOnSegmentUris() {
        val raw = "#EXTM3U\n#EXTINF:2.0,\n/api/attachment/hls/seg?path=C%3A/work/clip.mp4&name=seg_00000.ts\n"
        val out = HlsPlaylist.absolutize(raw, "https://chat-nodes.example.com/n/label")
        assertTrue(
            out.contains("https://chat-nodes.example.com/n/label/api/attachment/hls/seg?path=C%3A/work/clip.mp4&name=seg_00000.ts"),
        )
        assertFalse(out.lineSequence().any { it.startsWith("/api/") })
        assertTrue(out.contains("#EXTM3U"))
    }

    @Test
    fun lanOriginKeepsRootAbsoluteApiPathsHostLocal() {
        val raw = "#EXTM3U\n#EXTINF:2.0,\n/api/attachment/hls/seg?path=clip.mp3&name=seg_00000.ts\n"
        val out = HlsPlaylist.absolutize(raw, "http://127.0.0.1:3100/")
        assertEquals(
            "#EXTM3U\n#EXTINF:2.0,\nhttp://127.0.0.1:3100/api/attachment/hls/seg?path=clip.mp3&name=seg_00000.ts\n",
            out,
        )
    }

    @Test
    fun commentsAndBlankLinesStayUntouched() {
        val raw = "#EXTM3U\n\n#EXT-X-ENDLIST\n"
        assertEquals(raw, HlsPlaylist.absolutize(raw, "https://node.example/n/a"))
    }

    @Test
    fun playlistDurationUsesTagThenExtinfSum() {
        assertEquals(
            3.5,
            HlsPlaylist.durationSeconds("#EXTM3U\n#EXTINF:2.0,\nseg.ts\n#EXTINF:1.5,\nseg2.ts\n"),
            0.001,
        )
        assertEquals(
            12.25,
            HlsPlaylist.durationSeconds("#EXTM3U\n#EXT-X-XGRASS-DURATION:12.25\n#EXTINF:2.0,\nseg.ts\n"),
            0.001,
        )
        assertEquals(0.0, HlsPlaylist.durationSeconds("#EXTM3U\n"), 0.0)
    }
}

package com.xgrass.chat.domain

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MediaCuesTest {
    private val vtt = """
        WEBVTT

        00:00:01.000 --> 00:00:04.000
        Hello

        00:00:05.000 --> 00:00:08.500
        World
    """.trimIndent()

    private val srt = """
        1
        00:00:01,000 --> 00:00:04,000
        Hello

        2
        00:00:05,000 --> 00:00:08,500
        World
    """.trimIndent()

    private val lrc = """
        [00:01.00]Hello
        [00:05.00]World
        [01:18.50]第三行
    """.trimIndent()

    @Test
    fun parsesWebvttSrtAndLrcIntoTimedCues() {
        val parsedVtt = MediaCues.parseWebVtt(vtt)
        assertEquals(2, parsedVtt.size)
        assertEquals("Hello", parsedVtt[0].text)
        assertEquals(1.0, parsedVtt[0].start, 0.0)
        assertEquals(8.5, parsedVtt[1].end, 0.0)

        val parsedSrt = MediaCues.parseSrt(srt)
        assertEquals("World", parsedSrt[1].text)
        assertEquals(5.0, parsedSrt[1].start, 0.0)

        val parsedLrc = MediaCues.parseLrc(lrc)
        assertEquals(3, parsedLrc.size)
        assertEquals(78.5, parsedLrc[1].end, 0.0)
        assertEquals("第三行", parsedLrc[2].text)
        assertTrue(parsedLrc[2].end.isInfinite())
    }

    @Test
    fun parseCueSourcePicksFormatFromHintOrPayload() {
        assertEquals("Hello", MediaCues.parseCueSource(vtt, "clip.vtt")[0].text)
        assertEquals(5.0, MediaCues.parseCueSource(srt, "clip.srt")[1].start, 0.0)
        assertEquals(78.5, MediaCues.parseCueSource(lrc, "song.lrc")[2].start, 0.0)
        assertEquals("Hello", MediaCues.parseCueSource(lrc, "sidecar:lrc")[0].text)
    }

    @Test
    fun activeCueAndLyricsWindowFollowCurrentTime() {
        val cues = MediaCues.parseLrc(lrc)
        assertEquals(-1, MediaCues.activeCueIndex(cues, 0.5))
        assertEquals(0, MediaCues.activeCueIndex(cues, 1.0))
        assertEquals(1, MediaCues.activeCueIndex(cues, 5.0))
        assertEquals(2, MediaCues.activeCueIndex(cues, 90.0))
        val window = MediaCues.lyricsWindow(cues, 5.0)
        assertEquals("Hello", window.previous)
        assertEquals("World", window.current)
        assertEquals("第三行", window.next)
    }

    @Test
    fun defaultTrackPrefersSidecarAndSidecarIdsStayInWhitelist() {
        val embedded = CueTrack("embedded:0", "embedded", "eng")
        val sidecar = CueTrack("sidecar:lrc", "sidecar", "LRC")
        assertEquals("sidecar:lrc", MediaCues.defaultCueTrack(listOf(embedded, sidecar))?.id)
        assertEquals("embedded:0", MediaCues.defaultCueTrack(listOf(embedded))?.id)
        assertEquals("vtt", MediaCues.sidecarExtOf("sidecar:vtt"))
        assertEquals("srt", MediaCues.sidecarExtOf("sidecar:srt"))
        assertEquals("lrc", MediaCues.sidecarExtOf("sidecar:lrc"))
        assertEquals("xml", MediaCues.sidecarExtOf("sidecar:xml"))
        assertEquals("json", MediaCues.sidecarExtOf("sidecar:json"))
        assertNull(MediaCues.sidecarExtOf("sidecar:txt"))
        assertNull(MediaCues.sidecarExtOf("sidecar:vtt/../../secret"))
        assertNull(MediaCues.sidecarExtOf("embedded:0"))
    }

    @Test
    fun usltWithoutTimelineIsStatic() {
        val cues = MediaCues.parseCueSource("整段歌词", "embedded:uslt")
        assertTrue(MediaCues.isStaticLyrics(cues))
        assertEquals("整段歌词", cues[0].text)
    }
}

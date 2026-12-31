package com.xgrass.chat.domain

import org.junit.Assert.assertEquals
import org.junit.Test

class MediaDanmakuTest {
    private val xml = """
        <?xml version="1.0"?>
        <i>
          <d p="1.5,1,25,16777215,0,0,0,0">hello</d>
          <d p="3,5,25,16711680,0,0,0,0">top &amp; &lt;b&gt;red&lt;/b&gt;</d>
          <d p="4,4,25,255,0,0,0,0">bottom</d>
        </i>
    """.trimIndent()

    private val json = """[[1.5,0,16777215,"u","hello"],[3,1,16711680,"u","top"]]"""

    @Test
    fun parsesBilibiliXml() {
        val items = MediaDanmaku.parseBilibiliXml(xml)
        assertEquals(3, items.size)
        assertEquals("hello", items[0].text)
        assertEquals(1.5, items[0].time, 0.0)
        assertEquals("scroll", items[0].mode)
        assertEquals("top", items[1].mode)
        assertEquals("top & red", items[1].text)
        assertEquals(0xFF0000, items[1].color)
        assertEquals("bottom", items[2].mode)
    }

    @Test
    fun parsesDplayerJson() {
        val items = MediaDanmaku.parseDanmakuJson(json)
        assertEquals(2, items.size)
        assertEquals("top", items[1].mode)
        assertEquals(0xFF0000, items[1].color)
    }

    @Test
    fun parseSourceFollowsHint() {
        assertEquals("hello", MediaDanmaku.parseDanmakuSource(xml, "sidecar:xml")[0].text)
        assertEquals("top", MediaDanmaku.parseDanmakuSource(json, "sidecar:json")[1].mode)
    }
}

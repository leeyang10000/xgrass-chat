package com.xgrass.chat.domain

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.URLDecoder

class MarkdownImageSrcTest {
    @Test
    fun absoluteLocalImagePathsResolveForEverySupportedFormat() {
        for (name in listOf("a.png", "a.jpeg", "a.webp", "a.svg", "角色 设定.ico")) {
            val dest = MarkdownImageSrc.loaderDestination("/Users/me/作品/$name")
            assertNotNull(name, dest)
            assertTrue(name, dest!!.startsWith("${MarkdownImageSrc.SCHEME}://node?path="))
            val path = dest.substringAfter("path=")
            val decoded = URLDecoder.decode(path, "UTF-8")
            assertTrue(name, decoded.endsWith(name))
        }
    }

    @Test
    fun windowsAndFileUrlsResolveToAttachmentScheme() {
        assertNotNull(MarkdownImageSrc.loaderDestination("C:\\Users\\me\\shot.PNG"))
        assertNotNull(MarkdownImageSrc.loaderDestination("file:///Users/me/photo%20one.webp"))
        val dest = MarkdownImageSrc.loaderDestination("file:///Users/me/photo%20one.webp")!!
        val decoded = URLDecoder.decode(dest.substringAfter("path="), "UTF-8")
        assertTrue(decoded.contains("photo one.webp"))
    }

    @Test
    fun remoteImagesPassThroughUntouched() {
        assertEquals(
            "https://example.com/a.png",
            MarkdownImageSrc.loaderDestination("https://example.com/a.png"),
        )
        assertEquals(
            "http://example.com/b.svg?raw=1",
            MarkdownImageSrc.loaderDestination("http://example.com/b.svg?raw=1"),
        )
    }

    @Test
    fun localNonImagesAndExecutableProtocolsAreRejected() {
        assertNull(MarkdownImageSrc.loaderDestination("/Users/me/notes.txt"))
        assertNull(MarkdownImageSrc.loaderDestination("C:\\Users\\me\\report.pdf"))
        assertNull(MarkdownImageSrc.loaderDestination("file:///Users/me/archive.zip"))
        assertNull(MarkdownImageSrc.loaderDestination("javascript:alert(1)"))
        assertNull(MarkdownImageSrc.loaderDestination("data:image/png;base64,aaaa"))
    }
}

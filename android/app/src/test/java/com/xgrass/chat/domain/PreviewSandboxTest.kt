package com.xgrass.chat.domain

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PreviewSandboxTest {
    @Test
    fun allowsOnlyAboutAndDataUrls() {
        assertTrue(PreviewSandbox.isAllowedUrl("about:blank"))
        assertTrue(PreviewSandbox.isAllowedUrl("about:srcdoc"))
        assertTrue(PreviewSandbox.isAllowedUrl("data:text/html,<h1>Hi</h1>"))
        assertTrue(PreviewSandbox.isAllowedUrl("DATA:image/svg+xml,<svg/>"))
        assertTrue(PreviewSandbox.isAllowedUrl("blob:https://xgrass-html-preview.invalid/abc"))
        assertTrue(PreviewSandbox.isAllowedUrl(PreviewSandbox.BASE_URL))
        assertTrue(PreviewSandbox.isAllowedUrl(PreviewSandbox.BASE_URL.trimEnd('/')))
        assertTrue(PreviewSandbox.isAllowedUrl(PreviewSandbox.BASE_URL + "#top"))
        assertFalse(PreviewSandbox.isAllowedUrl(PreviewSandbox.BASE_URL + "evil.js"))
        assertFalse(PreviewSandbox.isAllowedUrl("https://example.com"))
        assertFalse(PreviewSandbox.isAllowedUrl("http://example.com/a.png"))
        assertFalse(PreviewSandbox.isAllowedUrl("ws://example.com/socket"))
        assertFalse(PreviewSandbox.isAllowedUrl("wss://example.com/socket"))
        assertFalse(PreviewSandbox.isAllowedUrl("file:///etc/passwd"))
        assertFalse(PreviewSandbox.isAllowedUrl("content://com.example/file"))
        assertFalse(PreviewSandbox.isAllowedUrl("javascript:alert(1)"))
        assertFalse(PreviewSandbox.isAllowedUrl(""))
        assertFalse(PreviewSandbox.isAllowedUrl(null))
        assertTrue(isBlockedPreviewUrl("https://example.com"))
        assertTrue(isAllowedPreviewUrl("about:blank"))
    }

    @Test
    fun installsPolicyAndEphemeralStorageBeforeHtmlScripts() {
        val script = "<script>boot()</script>"
        for (raw in listOf(script, "<html><body>$script</body></html>", "<!DOCTYPE html><html><head>$script</head></html>")) {
            val document = PreviewSandbox.htmlDocument(raw)
            assertTrue(document.contains("connect-src 'none'"))
            assertTrue(document.contains("script-src 'unsafe-inline'"))
            assertTrue(document.contains("'wasm-unsafe-eval'"))
            assertTrue(document.indexOf("Content-Security-Policy") in 0 until document.indexOf("localStorage"))
            assertTrue(document.indexOf("localStorage") < document.indexOf(script))
        }
    }

    @Test
    fun svgIsAnInertImageWithScriptsDisabled() {
        val document = PreviewSandbox.svgDocument("<svg onload='x'><script>bad()</script><circle r='4'/></svg>")
        assertTrue(document.contains("script-src 'none'"))
        assertTrue(document.contains("data:image/svg+xml;base64,"))
        assertFalse(document.contains("<script"))
        assertFalse(document.contains("onload"))
    }

    @Test
    fun stripsLeadingYamlFrontmatterFromPlans() {
        val plan = "---\nname: Android preview\noverview: parity\n---\n# Title\n\nBody"
        assertEquals("# Title\n\nBody", stripFrontmatter(plan))
        val crlf = "---\r\nname: x\r\n---\r\n# Title"
        assertEquals("# Title", stripFrontmatter(crlf))
        val noFrontmatter = "# Title\n\n---\nnot frontmatter"
        assertEquals(noFrontmatter, stripFrontmatter(noFrontmatter))
        val unclosed = "---\nname: x\n# Title"
        assertEquals(unclosed, stripFrontmatter(unclosed))
        val emptyFrontmatter = "---\n---\nbody"
        assertEquals(emptyFrontmatter, stripFrontmatter(emptyFrontmatter))
    }

    @Test
    fun storageShimIsInjectedIntoHeadOrPrepended() {
        val withHead = "<!doctype html><html><head><title>x</title></head><body></body></html>"
        val shimmed = PreviewSandbox.withStorageShim(withHead)
        assertTrue(shimmed.contains("STORAGE") || shimmed.contains("localStorage"))
        val headEnd = shimmed.indexOf("<head>") + "<head>".length
        assertTrue(shimmed.startsWith(withHead.substring(0, headEnd) + "<style>"))
        assertTrue(shimmed.endsWith("<title>x</title></head><body></body></html>"))
        val noHead = "<svg xmlns=\"http://www.w3.org/2000/svg\"/>"
        assertTrue(PreviewSandbox.withStorageShim(noHead).startsWith("<style>"))
        assertTrue(PreviewSandbox.withStorageShim(noHead).endsWith(noHead))
    }
}

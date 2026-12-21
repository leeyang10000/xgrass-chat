package com.xgrass.chat.domain

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PreviewKindTest {
    @Test
    fun mapsEveryImageFormatToImageRenderer() {
        for (ext in listOf("png", "jpeg", "webp", "svg", "ico", "jpg", "gif", "bmp", "avif")) {
            assertEquals(ext, "image", PreviewKindClassifier.previewKind("file.$ext"))
        }
    }

    @Test
    fun keepsOtherRenderersAndOfficeFormats() {
        assertEquals("pdf", PreviewKindClassifier.previewKind("report.pdf"))
        assertEquals("audio", PreviewKindClassifier.previewKind("track.mp3"))
        assertEquals("video", PreviewKindClassifier.previewKind("clip.mp4"))
        assertEquals("text", PreviewKindClassifier.previewKind("notes.md"))
        assertEquals("file", PreviewKindClassifier.previewKind("archive.zip"))
        assertEquals("docx", PreviewKindClassifier.previewKind("report.docx"))
        assertEquals("xlsx", PreviewKindClassifier.previewKind("data.xlsx"))
        assertEquals("pptx", PreviewKindClassifier.previewKind("slides.pptx"))
        assertEquals("file", PreviewKindClassifier.previewKind("legacy.doc"))
        assertEquals("file", PreviewKindClassifier.previewKind("legacy.xls"))
        assertEquals("file", PreviewKindClassifier.previewKind("legacy.ppt"))
    }

    @Test
    fun handlesCaseAndExtensionlessAndMimeFallback() {
        assertEquals("image", PreviewKindClassifier.previewKind("PHOTO.JPG"))
        assertEquals("pdf", PreviewKindClassifier.previewKind("REPORT.PDF"))
        assertEquals("file", PreviewKindClassifier.previewKind("README"))
        assertEquals("text", PreviewKindClassifier.previewKind("Dockerfile", "text/plain"))
        assertEquals("image", PreviewKindClassifier.previewKind("raw.bin", "image/png"))
        assertEquals("audio", PreviewKindClassifier.previewKind("noext", "audio/mpeg"))
        assertEquals("video", PreviewKindClassifier.previewKind("noext", "video/mp4"))
        assertEquals("pdf", PreviewKindClassifier.previewKind("noext", "application/pdf"))
        assertEquals("docx", PreviewKindClassifier.previewKind("noext", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"))
        assertEquals("xlsx", PreviewKindClassifier.previewKind("noext", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"))
        assertEquals("pptx", PreviewKindClassifier.previewKind("noext", "application/vnd.openxmlformats-officedocument.presentationml.presentation"))
        assertEquals("text", PreviewKindClassifier.previewKind("data.bin", "application/json"))
        assertEquals("file", PreviewKindClassifier.previewKind("blob"))
    }

    @Test
    fun imageExtensionIgnoresQueryAndFragments() {
        assertTrue(PreviewKindClassifier.hasImageExtension("/Users/me/photo.webp?size=2"))
        assertTrue(PreviewKindClassifier.hasImageExtension("/Users/me/shot.png#frag"))
        assertFalse(PreviewKindClassifier.hasImageExtension("/Users/me/report.pdf"))
        assertFalse(PreviewKindClassifier.hasImageExtension("/Users/me/no-extension"))
        assertTrue(PreviewKindClassifier.isMarkdown("notes.markdown"))
        assertTrue(PreviewKindClassifier.isHtml("page.HTM"))
        assertTrue(PreviewKindClassifier.isSvg("icon.SVG"))
        assertEquals("image/svg+xml", PreviewKindClassifier.mimeForExtension("x.svg"))
    }
}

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
    fun recognizesCameraMediaAndParameterizedMimeTypes() {
        for (ext in listOf("heic", "heif")) {
            val name = "IMG.${ext.uppercase()}?size=2"
            assertTrue(PreviewKindClassifier.hasImageExtension(name))
            assertEquals("image", PreviewKindClassifier.previewKind(name))
            assertEquals("image/$ext", PreviewKindClassifier.mimeForExtension(name))
        }
        assertTrue(PreviewKindClassifier.hasVideoExtension("clip.MOV#start"))
        assertEquals("pdf", PreviewKindClassifier.previewKind("download", "Application/PDF; version=1.7"))
    }

    @Test
    fun keepsOtherRenderersAndOfficeFormats() {
        assertEquals("pdf", PreviewKindClassifier.previewKind("report.pdf"))
        assertEquals("audio", PreviewKindClassifier.previewKind("track.mp3"))
        assertEquals("video", PreviewKindClassifier.previewKind("clip.mp4"))
        assertEquals("text", PreviewKindClassifier.previewKind("notes.md"))
        assertEquals("archive", PreviewKindClassifier.previewKind("archive.zip"))
        assertEquals("archive", PreviewKindClassifier.previewKind("notes.tar.gz"))
        assertEquals("archive", PreviewKindClassifier.previewKind("notes.tgz"))
        assertEquals("archive", PreviewKindClassifier.previewKind("bundle.tar"))
        assertEquals("file", PreviewKindClassifier.previewKind("archive.rar"))
        assertEquals("file", PreviewKindClassifier.previewKind("archive.7z"))
        assertEquals("file", PreviewKindClassifier.previewKind("archive.tar.xz"))
        assertEquals("file", PreviewKindClassifier.previewKind("archive.zip.001"))
        assertEquals("docx", PreviewKindClassifier.previewKind("report.docx"))
        assertEquals("xlsx", PreviewKindClassifier.previewKind("data.xlsx"))
        assertEquals("pptx", PreviewKindClassifier.previewKind("slides.pptx"))
        assertEquals("file", PreviewKindClassifier.previewKind("legacy.doc"))
        assertEquals("file", PreviewKindClassifier.previewKind("legacy.xls"))
        assertEquals("file", PreviewKindClassifier.previewKind("legacy.ppt"))
    }

    @Test
    fun archiveFormatMatchesCompoundSuffixesAndRejectsUnsupportedOnes() {
        assertEquals("tgz", PreviewKindClassifier.archiveFormat("a.tar.gz"))
        assertEquals("tgz", PreviewKindClassifier.archiveFormat("A.TGZ"))
        assertEquals("tar", PreviewKindClassifier.archiveFormat("bundle.tar"))
        assertEquals("zip", PreviewKindClassifier.archiveFormat("bundle.ZIP?download=1"))
        assertEquals("rar", PreviewKindClassifier.archiveFormat("bundle.rar"))
        assertEquals("7z", PreviewKindClassifier.archiveFormat("bundle.7z"))
        assertEquals("tar.xz", PreviewKindClassifier.archiveFormat("bundle.tar.xz"))
        assertEquals("tar.bz2", PreviewKindClassifier.archiveFormat("bundle.tar.bz2"))
        assertEquals("split", PreviewKindClassifier.archiveFormat("bundle.zip.001"))
        assertEquals("split", PreviewKindClassifier.archiveFormat("bundle.r00"))
        assertEquals(null, PreviewKindClassifier.archiveFormat("readme.md"))
        assertTrue(PreviewKindClassifier.isUnsupportedArchive("bundle.rar"))
        assertFalse(PreviewKindClassifier.isUnsupportedArchive("bundle.zip"))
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
    fun fencePreviewNameMapsFenceLabelsToPreviewFileNames() {
        assertEquals("preview.html", PreviewKindClassifier.fencePreviewName("html"))
        assertEquals("preview.js", PreviewKindClassifier.fencePreviewName("javascript"))
        assertEquals("preview.ts", PreviewKindClassifier.fencePreviewName("TS"))
        assertEquals("preview.py", PreviewKindClassifier.fencePreviewName("python"))
        assertEquals("preview.md", PreviewKindClassifier.fencePreviewName("md"))
        assertEquals("preview.svg", PreviewKindClassifier.fencePreviewName("svg"))
        assertEquals("preview.json", PreviewKindClassifier.fencePreviewName("json"))
        assertEquals("preview.txt", PreviewKindClassifier.fencePreviewName(null))
        assertEquals("preview.txt", PreviewKindClassifier.fencePreviewName(""))
        assertEquals("preview.txt", PreviewKindClassifier.fencePreviewName("not-a-lang"))
        assertTrue(PreviewKindClassifier.isHtmlPreviewLang("html"))
        assertTrue(PreviewKindClassifier.isHtmlPreviewLang("HTM"))
        assertFalse(PreviewKindClassifier.isHtmlPreviewLang("markdown"))
        assertFalse(PreviewKindClassifier.isHtmlPreviewLang(null))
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

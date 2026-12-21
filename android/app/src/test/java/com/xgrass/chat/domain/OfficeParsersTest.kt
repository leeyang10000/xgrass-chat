package com.xgrass.chat.domain

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class OfficeParsersTest {
    private fun text(value: String): ByteArray = value.toByteArray(Charsets.UTF_8)

    private fun zip(entries: List<Pair<String, ByteArray>>): ByteArray {
        val bos = ByteArrayOutputStream()
        ZipOutputStream(bos).use { zos ->
            for ((name, data) in entries) {
                zos.putNextEntry(ZipEntry(name))
                zos.write(data)
                zos.closeEntry()
            }
        }
        return bos.toByteArray()
    }

    private fun zip(vararg entries: Pair<String, ByteArray>): ByteArray = zip(entries.toList())

    private fun assertOoxmlFails(messagePart: String? = null, block: () -> Unit) {
        try {
            block()
        } catch (e: OoxmlException) {
            if (messagePart != null) {
                assertTrue(
                    "Expected message containing [$messagePart], was [${e.message}]",
                    e.message.orEmpty().contains(messagePart),
                )
            }
            return
        }
        fail("Expected OoxmlException to be thrown")
    }

    @Test
    fun parsesDocxBlocksAndEmbeddedImage() {
        val png = byteArrayOf(
            0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3,
        )
        val document = """
            <?xml version="1.0" encoding="UTF-8" standalone="yes"?>
            <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
                xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
                xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
              <w:body>
                <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>标题</w:t></w:r></w:p>
                <w:p>
                  <w:r><w:t>Hello</w:t><w:tab/><w:t>World</w:t><w:br/><w:delText>Deleted</w:delText><w:t>Line2</w:t></w:r>
                </w:p>
                <w:p/>
                <w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>有序项</w:t></w:r></w:p>
                <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t>无序项</w:t></w:r></w:p>
                <w:p><w:pPr><w:numPr><w:ilvl w:val="2"/><w:numId w:val="99"/></w:numPr></w:pPr><w:r><w:t>回退项</w:t></w:r></w:p>
                <w:tbl>
                  <w:tr>
                    <w:tc><w:p><w:r><w:t>A1</w:t></w:r></w:p></w:tc>
                    <w:tc><w:p><w:r><w:t>B1</w:t></w:r></w:p></w:tc>
                  </w:tr>
                  <w:tr>
                    <w:tc><w:p><w:r><w:t>A2</w:t></w:r></w:p></w:tc>
                    <w:tc><w:p><w:r><w:t>B2</w:t></w:r></w:p></w:tc>
                  </w:tr>
                </w:tbl>
                <w:p><w:r><w:drawing><a:blip r:embed="rIdImg"/></w:drawing></w:r></w:p>
              </w:body>
            </w:document>
        """.trimIndent()
        val numbering = """
            <w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
              <w:abstractNum w:abstractNumId="0">
                <w:lvl w:ilvl="1"><w:numFmt w:val="decimal"/></w:lvl>
              </w:abstractNum>
              <w:abstractNum w:abstractNumId="1">
                <w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/></w:lvl>
              </w:abstractNum>
              <w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
              <w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>
            </w:numbering>
        """.trimIndent()
        val rels = """
            <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
              <Relationship Id="rIdImg"
                Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image"
                Target="media/image1.png"/>
              <Relationship Id="rIdExternal"
                Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image"
                Target="https://example.com/remote.png" TargetMode="External"/>
            </Relationships>
        """.trimIndent()
        val docx = zip(
            "word/document.xml" to text(document),
            "word/_rels/document.xml.rels" to text(rels),
            "word/numbering.xml" to text(numbering),
            "word/media/image1.png" to png,
            "word/vbaProject.bin" to byteArrayOf(1, 2, 3, 4),
        )

        val parsed = OfficeParsers.parseDocx(docx)
        assertEquals(7, parsed.blocks.size)
        assertEquals(DocxBlock.Heading(1, "标题"), parsed.blocks[0])
        assertEquals(DocxBlock.Paragraph("Hello\tWorld\nLine2"), parsed.blocks[1])
        assertEquals(DocxBlock.ListItem("有序项", true, 1), parsed.blocks[2])
        assertEquals(DocxBlock.ListItem("无序项", false, 0), parsed.blocks[3])
        assertEquals(DocxBlock.ListItem("回退项", false, 2), parsed.blocks[4])
        assertEquals(
            DocxBlock.Table(listOf(listOf("A1", "B1"), listOf("A2", "B2"))),
            parsed.blocks[5],
        )
        assertTrue(parsed.blocks[6] is DocxBlock.Image)
        val image = parsed.blocks[6] as DocxBlock.Image
        assertArrayEquals(png, image.bytes)
        assertEquals("image/png", image.mime)
    }

    @Test
    fun parsesXlsxMultiSheetSharedStringsStylesAndFormulaCache() {
        val workbook = """
            <workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"
                xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
              <sheets>
                <sheet name="数据" sheetId="1" r:id="rId1"/>
                <sheet name="第二页" sheetId="2" r:id="rId2"/>
              </sheets>
            </workbook>
        """.trimIndent()
        val workbookRels = """
            <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
              <Relationship Id="rId1"
                Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet"
                Target="worksheets/sheet1.xml"/>
              <Relationship Id="rId2"
                Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet"
                Target="worksheets/sheet2.xml"/>
            </Relationships>
        """.trimIndent()
        val sharedStrings = """
            <sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
              <si><t>名称</t></si>
              <si><r><t>苹果</t></r><r><t>派</t></r></si>
              <si><t>Third</t></si>
            </sst>
        """.trimIndent()
        val styles = """
            <styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
              <numFmts count="1"><numFmt numFmtId="164" formatCode="yyyy\-mm\-dd\ hh:mm"/></numFmts>
              <cellXfs count="3">
                <xf numFmtId="0"/>
                <xf numFmtId="14"/>
                <xf numFmtId="164"/>
              </cellXfs>
            </styleSheet>
        """.trimIndent()
        val sheet1 = """
            <worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
              <dimension ref="A1:F6"/>
              <sheetData>
                <row r="1">
                  <c r="A1" t="s"><v>0</v></c>
                  <c r="B1" t="s"><v>1</v></c>
                  <c r="C1" t="inlineStr"><is><t>内联</t></is></c>
                  <c r="E1"><v>42</v></c>
                </row>
                <row r="2">
                  <c r="A2"><f>1+1</f><v>2</v></c>
                  <c r="B2" t="str"><f>A1</f><v>公式文本</v></c>
                  <c r="C2" t="b"><v>1</v></c>
                  <c r="D2" t="b"><v>0</v></c>
                  <c r="E2"><v>3.50</v></c>
                </row>
                <row r="3">
                  <c r="A3" s="1"><v>45292</v></c>
                  <c r="B3" s="2"><v>45292.5</v></c>
                  <c r="C3"><v>0.5</v></c>
                </row>
              </sheetData>
            </worksheet>
        """.trimIndent()
        val xlsx = zip(
            "xl/workbook.xml" to text(workbook),
            "xl/_rels/workbook.xml.rels" to text(workbookRels),
            "xl/sharedStrings.xml" to text(sharedStrings),
            "xl/styles.xml" to text(styles),
            "xl/worksheets/sheet1.xml" to text(sheet1),
        )

        val parsed = OfficeParsers.parseXlsx(xlsx)
        assertEquals(2, parsed.sheets.size)
        val first = parsed.sheets[0]
        assertEquals("数据", first.name)
        assertEquals(
            listOf(
                listOf("名称", "苹果派", "内联", "", "42"),
                listOf("2", "公式文本", "TRUE", "FALSE", "3.5"),
                listOf("2024-01-01", "2024-01-01 12:00", "0.5"),
            ),
            first.rows,
        )
        assertFalse(first.truncatedRows)
        assertFalse(first.truncatedCols)
        assertNull(first.totalRowsHint)

        val second = parsed.sheets[1]
        assertEquals("第二页", second.name)
        assertEquals(emptyList<List<String>>(), second.rows)
        assertFalse(second.truncatedRows)
        assertFalse(second.truncatedCols)
    }

    @Test
    fun capsXlsxRowsAndColumnsWithTruncationFlags() {
        val workbook = """
            <workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"
                xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
              <sheets><sheet name="Big" sheetId="1" r:id="rId1"/></sheets>
            </workbook>
        """.trimIndent()
        val workbookRels = """
            <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
              <Relationship Id="rId1"
                Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet"
                Target="worksheets/sheet1.xml"/>
            </Relationships>
        """.trimIndent()
        val sheet = """
            <worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
              <sheetData>
                <row r="1">
                  <c r="A1"><v>1</v></c>
                  <c r="CC1"><v>2</v></c>
                </row>
                <row r="201"><c r="A201"><v>3</v></c></row>
              </sheetData>
            </worksheet>
        """.trimIndent()
        val xlsx = zip(
            "xl/workbook.xml" to text(workbook),
            "xl/_rels/workbook.xml.rels" to text(workbookRels),
            "xl/worksheets/sheet1.xml" to text(sheet),
        )

        val parsed = OfficeParsers.parseXlsx(xlsx)
        assertEquals(1, parsed.sheets.size)
        val result = parsed.sheets[0]
        assertEquals("Big", result.name)
        assertEquals(listOf(listOf("1")), result.rows)
        assertTrue(result.truncatedRows)
        assertTrue(result.truncatedCols)
        assertEquals(201, result.totalRowsHint)
    }

    @Test
    fun parsesPptxSlideOrderTextImagesCapAndEmptySlide() {
        val pNs = "http://schemas.openxmlformats.org/presentationml/2006/main"
        val aNs = "http://schemas.openxmlformats.org/drawingml/2006/main"
        val rNs = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
        val presentation = """
            <p:presentation xmlns:p="$pNs" xmlns:r="$rNs">
              <p:sldIdLst>
                <p:sldId id="256" r:id="rId2"/>
                <p:sldId id="257" r:id="rId1"/>
                <p:sldId id="258" r:id="rId3"/>
              </p:sldIdLst>
            </p:presentation>
        """.trimIndent()
        val presentationRels = """
            <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
              <Relationship Id="rId1"
                Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide"
                Target="slides/slide1.xml"/>
              <Relationship Id="rId2"
                Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide"
                Target="slides/slide2.xml"/>
              <Relationship Id="rId3"
                Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide"
                Target="slides/slide3.xml"/>
            </Relationships>
        """.trimIndent()
        val slideWithImage = """
            <p:sld xmlns:p="$pNs" xmlns:a="$aNs" xmlns:r="$rNs">
              <p:cSld><p:spTree>
                <p:sp><p:txBody>
                  <a:p><a:r><a:t>季度汇报</a:t></a:r></a:p>
                  <a:p><a:r><a:t>第一</a:t></a:r><a:r><a:t>点</a:t></a:r></a:p>
                </p:txBody></p:sp>
                <p:pic><p:blipFill><a:blip r:embed="rIdImg1"/></p:blipFill></p:pic>
                <p:pic><p:blipFill><a:blip r:embed="rIdExt"/></p:blipFill></p:pic>
              </p:spTree></p:cSld>
            </p:sld>
        """.trimIndent()
        val slideWithImageRels = """
            <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
              <Relationship Id="rIdImg1"
                Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image"
                Target="../media/imageA.png"/>
              <Relationship Id="rIdExt"
                Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image"
                Target="https://example.com/ext.png" TargetMode="External"/>
            </Relationships>
        """.trimIndent()
        val emptySlide = """
            <p:sld xmlns:p="$pNs" xmlns:a="$aNs"><p:cSld><p:spTree/></p:cSld></p:sld>
        """.trimIndent()
        val gallerySlide = buildString {
            append("<p:sld xmlns:p=\"$pNs\" xmlns:a=\"$aNs\" xmlns:r=\"$rNs\"><p:cSld><p:spTree>")
            append("<p:sp><p:txBody><a:p><a:r><a:t>Gallery</a:t></a:r></a:p></p:txBody></p:sp>")
            for (i in 1..9) {
                append("<p:pic><p:blipFill><a:blip r:embed=\"rIdImg$i\"/></p:blipFill></p:pic>")
            }
            append("</p:spTree></p:cSld></p:sld>")
        }
        val galleryRels = buildString {
            append("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">")
            for (i in 1..9) {
                append(
                    "<Relationship Id=\"rIdImg$i\" " +
                        "Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" " +
                        "Target=\"../media/img$i.png\"/>",
                )
            }
            append("</Relationships>")
        }
        val pngA = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 7)
        val entries = mutableListOf<Pair<String, ByteArray>>(
            "ppt/presentation.xml" to text(presentation),
            "ppt/_rels/presentation.xml.rels" to text(presentationRels),
            "ppt/slides/slide2.xml" to text(slideWithImage),
            "ppt/slides/_rels/slide2.xml.rels" to text(slideWithImageRels),
            "ppt/slides/slide1.xml" to text(emptySlide),
            "ppt/slides/slide3.xml" to text(gallerySlide),
            "ppt/slides/_rels/slide3.xml.rels" to text(galleryRels),
            "ppt/media/imageA.png" to pngA,
        )
        for (i in 1..9) {
            entries.add("ppt/media/img$i.png" to byteArrayOf(i.toByte(), 0x50, 0x4E, 0x47))
        }

        val parsed = OfficeParsers.parsePptx(zip(entries))
        assertEquals(3, parsed.slides.size)

        val first = parsed.slides[0]
        assertEquals(1, first.index)
        assertEquals("季度汇报", first.title)
        assertEquals(listOf("季度汇报", "第一点"), first.paragraphs)
        assertEquals(1, first.images.size)
        assertArrayEquals(pngA, first.images[0])
        assertFalse(first.empty)

        val second = parsed.slides[1]
        assertEquals(2, second.index)
        assertEquals("第 2 页", second.title)
        assertEquals(emptyList<String>(), second.paragraphs)
        assertEquals(0, second.images.size)
        assertTrue(second.empty)

        val third = parsed.slides[2]
        assertEquals(3, third.index)
        assertEquals("Gallery", third.title)
        assertEquals(listOf("Gallery"), third.paragraphs)
        assertEquals(OfficeParsers.MAX_PPTX_IMAGES_PER_SLIDE, third.images.size)
        for (i in 1..OfficeParsers.MAX_PPTX_IMAGES_PER_SLIDE) {
            assertArrayEquals(byteArrayOf(i.toByte(), 0x50, 0x4E, 0x47), third.images[i - 1])
        }
        assertFalse(third.empty)
    }

    @Test
    fun rejectsEncryptedAndCorruptedInput() {
        val oleHeader = byteArrayOf(
            0xD0.toByte(), 0xCF.toByte(), 0x11, 0xE0.toByte(),
            0xA1.toByte(), 0xB1.toByte(), 0x1A, 0xE1.toByte(),
        )
        assertOoxmlFails("文件已加密或不是有效的 OOXML 文档") {
            OfficeParsers.parseDocx(oleHeader)
        }
        assertOoxmlFails("文件已加密或不是有效的 OOXML 文档") {
            OfficeParsers.parseXlsx("not a zip at all".toByteArray())
        }
        assertOoxmlFails("文件已加密或不是有效的 OOXML 文档") {
            OfficeParsers.parsePptx(byteArrayOf())
        }
        val brokenZip = byteArrayOf(0x50, 0x4B, 0x03, 0x04, 0x14, 0x00, 0x00, 0x00)
        assertOoxmlFails {
            OfficeParsers.parseXlsx(brokenZip)
        }
    }

    @Test
    fun rejectsPathTraversalAndAbsoluteEntryNames() {
        val document = """
            <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body/></w:document>
        """.trimIndent()
        assertOoxmlFails("路径") {
            OfficeParsers.parseDocx(
                zip("../evil.txt" to text("x"), "word/document.xml" to text(document)),
            )
        }
        assertOoxmlFails("路径") {
            OfficeParsers.parseDocx(
                zip("/absolute.txt" to text("x"), "word/document.xml" to text(document)),
            )
        }
        assertOoxmlFails("路径") {
            OfficeParsers.parseDocx(
                zip("word\\..\\evil.txt" to text("x"), "word/document.xml" to text(document)),
            )
        }
    }

    @Test
    fun rejectsDeepXmlDoctypeAndMalformedXml() {
        val deepXml = buildString {
            append("<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>")
            repeat(70) { append("<w:tbl>") }
            repeat(70) { append("</w:tbl>") }
            append("</w:body></w:document>")
        }
        assertOoxmlFails("嵌套过深") {
            OfficeParsers.parseDocx(zip("word/document.xml" to text(deepXml)))
        }

        val doctypeXml = "<!DOCTYPE foo [<!ENTITY xxe SYSTEM \"file:///etc/passwd\">]>" +
            "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"/>"
        assertOoxmlFails {
            OfficeParsers.parseDocx(zip("word/document.xml" to text(doctypeXml)))
        }

        assertOoxmlFails {
            OfficeParsers.parseDocx(zip("word/document.xml" to text("<w:document>")))
        }
    }

    @Test
    fun rejectsMissingCorePartsAndEmptyWorkbook() {
        assertOoxmlFails {
            OfficeParsers.parseDocx(zip("word/other.xml" to text("<x/>")))
        }
        assertOoxmlFails {
            OfficeParsers.parsePptx(zip("ppt/media/image1.png" to byteArrayOf(1, 2, 3)))
        }
        val emptyWorkbook = """
            <workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"
                xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets/></workbook>
        """.trimIndent()
        assertOoxmlFails {
            OfficeParsers.parseXlsx(zip("xl/workbook.xml" to text(emptyWorkbook)))
        }
        assertOoxmlFails {
            OfficeParsers.parseXlsx(zip("xl/sharedStrings.xml" to text("<sst/>")))
        }
    }

    @Test
    fun rejectsOversizedEntry() {
        val bos = ByteArrayOutputStream()
        ZipOutputStream(bos).use { zos ->
            zos.putNextEntry(ZipEntry("padding.bin"))
            val chunk = ByteArray(1024 * 1024)
            repeat(65) { zos.write(chunk) }
            zos.closeEntry()
        }
        assertOoxmlFails("过大") {
            OfficeParsers.parseDocx(bos.toByteArray())
        }
    }
}

package com.xgrass.chat.domain

import org.xml.sax.Attributes
import org.xml.sax.InputSource
import org.xml.sax.SAXException
import org.xml.sax.helpers.DefaultHandler
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.math.BigDecimal
import java.time.LocalDate
import java.util.Locale
import java.util.zip.ZipInputStream
import javax.xml.XMLConstants
import javax.xml.parsers.SAXParserFactory

class OoxmlException(message: String) : Exception(message)

sealed interface DocxBlock {
    data class Heading(val level: Int, val text: String) : DocxBlock
    data class Paragraph(val text: String) : DocxBlock
    data class ListItem(val text: String, val ordered: Boolean, val level: Int) : DocxBlock
    data class Table(val rows: List<List<String>>) : DocxBlock
    data class Image(val bytes: ByteArray, val mime: String = "image/png") : DocxBlock
}

data class ParsedDocx(val blocks: List<DocxBlock>)

data class SheetData(
    val name: String,
    val rows: List<List<String>>,
    val truncatedRows: Boolean,
    val truncatedCols: Boolean,
    val totalRowsHint: Int? = null,
)

data class ParsedXlsx(val sheets: List<SheetData>)

data class SlideData(
    val index: Int,
    val title: String,
    val paragraphs: List<String>,
    val images: List<ByteArray>,
    val empty: Boolean,
)

data class ParsedPptx(val slides: List<SlideData>)

object OfficeParsers {
    const val MAX_TOTAL_UNZIPPED_BYTES = 128L * 1024 * 1024
    const val MAX_ENTRIES = 4000
    const val MAX_ENTRY_BYTES = 64L * 1024 * 1024
    const val MAX_XML_DEPTH = 64
    const val MAX_XLSX_ROWS = 200
    const val MAX_XLSX_COLS = 80
    const val MAX_PPTX_SLIDES = 300
    const val MAX_PPTX_IMAGES_PER_SLIDE = 8

    fun parseDocx(bytes: ByteArray): ParsedDocx {
        val pkg = loadZip(bytes) { name ->
            name == "word/document.xml" ||
                name == "word/_rels/document.xml.rels" ||
                name == "word/numbering.xml" ||
                name.startsWith("word/media/") ||
                imageExtensionOf(name) in IMAGE_EXTENSIONS
        }
        return parseDocxPackage(pkg)
    }

    fun parseXlsx(bytes: ByteArray): ParsedXlsx {
        val pkg = loadZip(bytes) { name ->
            name == "xl/workbook.xml" ||
                name == "xl/_rels/workbook.xml.rels" ||
                name == "xl/sharedstrings.xml" ||
                name == "xl/styles.xml" ||
                (name.startsWith("xl/") && name.endsWith(".xml"))
        }
        return parseXlsxPackage(pkg)
    }

    fun parsePptx(bytes: ByteArray): ParsedPptx {
        val pkg = loadZip(bytes) { name ->
            name == "ppt/presentation.xml" ||
                name == "ppt/_rels/presentation.xml.rels" ||
                (name.startsWith("ppt/") && (name.endsWith(".xml") || name.endsWith(".rels"))) ||
                name.startsWith("ppt/media/") ||
                imageExtensionOf(name) in IMAGE_EXTENSIONS
        }
        return parsePptxPackage(pkg)
    }
}

private const val MSG_CORRUPT = "文件已损坏或格式不受支持"
private const val MSG_ENCRYPTED = "文件已加密或不是有效的 OOXML 文档"
private const val MSG_TOO_LARGE = "解压内容过大"
private const val MSG_TOO_MANY_ENTRIES = "压缩包条目过多"
private const val MSG_TOO_DEEP = "XML 嵌套过深"
private const val MSG_UNSAFE_PATH = "压缩包包含不安全的文件路径"
private const val MSG_UNSAFE_XML = "XML 包含不安全的文档类型声明"
private const val MSG_EXTERNAL_ENTITY = "文档包含不安全的 XML 外部引用"
private const val MAX_DOCX_IMAGES = 40

private const val REL_NS = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
private const val REL_NS_STRICT = "http://purl.oclc.org/ooxml/officeDocument/relationships"

private val IMAGE_EXTENSIONS = setOf(
    "png", "jpg", "jpeg", "gif", "bmp", "webp", "svg", "tif", "tiff", "emf", "wmf",
)

private val HEADING_STYLE_REGEX = Regex("^heading\\s*([1-6])\\z", RegexOption.IGNORE_CASE)

// ---------------------------------------------------------------------------
// Secure XML / SAX plumbing
// ---------------------------------------------------------------------------

private abstract class SafeHandler : DefaultHandler() {
    var abort: OoxmlException? = null
    private var depth = 0

    override fun startElement(uri: String?, localName: String?, qName: String?, attributes: Attributes?) {
        depth++
        if (depth > OfficeParsers.MAX_XML_DEPTH) {
            val err = OoxmlException(MSG_TOO_DEEP)
            abort = err
            throw SAXException(err.message)
        }
        onStart(localNameOf(localName, qName), attributes)
    }

    override fun endElement(uri: String?, localName: String?, qName: String?) {
        try {
            onEnd(localNameOf(localName, qName))
        } finally {
            if (depth > 0) depth--
        }
    }

    override fun characters(ch: CharArray?, start: Int, length: Int) {
        if (ch != null && length > 0 && start >= 0 && start + length <= ch.size) {
            onText(ch, start, length)
        }
    }

    override fun resolveEntity(publicId: String?, systemId: String?): InputSource {
        val err = OoxmlException(MSG_EXTERNAL_ENTITY)
        abort = err
        throw SAXException(err.message)
    }

    protected abstract fun onStart(local: String, attributes: Attributes?)

    protected abstract fun onEnd(local: String)

    protected open fun onText(ch: CharArray, start: Int, length: Int) {}

    private fun localNameOf(localName: String?, qName: String?): String {
        if (!localName.isNullOrEmpty()) return localName
        return (qName ?: "").substringAfter(':')
    }
}

private fun parseXml(bytes: ByteArray, handler: SafeHandler) {
    if (hasForbiddenXmlDeclaration(bytes)) throw OoxmlException(MSG_UNSAFE_XML)
    val factory = try {
        SAXParserFactory.newInstance()
    } catch (e: Exception) {
        throw OoxmlException(MSG_CORRUPT)
    }
    factory.isNamespaceAware = true
    factory.isValidating = false
    runCatching { factory.setFeature(XMLConstants.FEATURE_SECURE_PROCESSING, true) }
    val features = listOf(
        "http://apache.org/xml/features/disallow-doctype-decl" to true,
        "http://xml.org/sax/features/external-general-entities" to false,
        "http://xml.org/sax/features/external-parameter-entities" to false,
        "http://apache.org/xml/features/nonvalidating/load-external-dtd" to false,
        "http://apache.org/xml/features/xinclude" to false,
        "http://apache.org/xml/features/expand-entity-references" to false,
    )
    for ((name, value) in features) {
        runCatching { factory.setFeature(name, value) }
    }
    val parser = try {
        factory.newSAXParser()
    } catch (e: Exception) {
        throw OoxmlException(MSG_CORRUPT)
    }
    try {
        parser.parse(ByteArrayInputStream(bytes), handler)
    } catch (e: SAXException) {
        throw handler.abort ?: OoxmlException(MSG_CORRUPT)
    } catch (e: IOException) {
        throw handler.abort ?: OoxmlException(MSG_CORRUPT)
    } catch (e: RuntimeException) {
        throw handler.abort ?: OoxmlException(MSG_CORRUPT)
    }
}

private fun hasForbiddenXmlDeclaration(bytes: ByteArray): Boolean {
    val n = bytes.size
    if (n < 3) return false
    var i = 0
    val limit = n - 3
    while (i <= limit) {
        if ((bytes[i].toInt() and 0xFF) == '<'.code && (bytes[i + 1].toInt() and 0xFF) == '!'.code) {
            if (matchesAsciiIgnoreCase(bytes, i, "<!DOCTYPE") || matchesAsciiIgnoreCase(bytes, i, "<!ENTITY")) {
                return true
            }
        }
        i++
    }
    return false
}

private fun matchesAsciiIgnoreCase(bytes: ByteArray, offset: Int, token: String): Boolean {
    if (offset + token.length > bytes.size) return false
    for (j in token.indices) {
        val a = asciiLower(bytes[offset + j].toInt() and 0xFF)
        val b = asciiLower(token[j].code)
        if (a != b) return false
    }
    return true
}

private fun asciiLower(c: Int): Int = if (c in 65..90) c + 32 else c

private fun attr(attributes: Attributes?, name: String): String? {
    if (attributes == null) return null
    for (i in 0 until attributes.length) {
        val local = attributes.getLocalName(i) ?: ""
        val qName = attributes.getQName(i) ?: ""
        if (local == name || qName == name) return attributes.getValue(i)
    }
    return null
}

private fun relAttr(attributes: Attributes?, name: String): String? {
    if (attributes == null) return null
    var prefixedFallback: String? = null
    for (i in 0 until attributes.length) {
        val uri = attributes.getURI(i) ?: ""
        val local = attributes.getLocalName(i) ?: ""
        val qName = attributes.getQName(i) ?: ""
        val value = attributes.getValue(i)
        if ((uri == REL_NS || uri == REL_NS_STRICT) && local == name) return value
        if (qName == "r:$name") return value
        if (qName.endsWith(":$name") && (local == name || local.isEmpty())) {
            if (prefixedFallback == null) prefixedFallback = value
        }
    }
    return prefixedFallback
}

// ---------------------------------------------------------------------------
// ZIP package loading
// ---------------------------------------------------------------------------

private class ZipPackage(private val entries: Map<String, ByteArray>) {
    fun get(path: String?): ByteArray? = if (path == null) null else entries[path.lowercase(Locale.ROOT)]
}

private fun hasZipMagic(bytes: ByteArray): Boolean =
    bytes.size >= 4 &&
        bytes[0] == 0x50.toByte() &&
        bytes[1] == 0x4B.toByte() &&
        bytes[2] == 0x03.toByte() &&
        bytes[3] == 0x04.toByte()

private fun normalizeEntryName(raw: String): String {
    if (raw.isEmpty() || raw.indexOf('\u0000') >= 0) throw OoxmlException(MSG_UNSAFE_PATH)
    val slashed = raw.replace('\\', '/')
    if (slashed.startsWith("/")) throw OoxmlException(MSG_UNSAFE_PATH)
    val segments = slashed.split('/')
    if (segments.any { it == ".." }) throw OoxmlException(MSG_UNSAFE_PATH)
    val cleaned = segments.filter { it.isNotEmpty() && it != "." }
    if (cleaned.isEmpty()) throw OoxmlException(MSG_UNSAFE_PATH)
    return cleaned.joinToString("/").lowercase(Locale.ROOT)
}

private fun loadZip(bytes: ByteArray, retain: (String) -> Boolean): ZipPackage {
    if (!hasZipMagic(bytes)) throw OoxmlException(MSG_ENCRYPTED)
    val entries = HashMap<String, ByteArray>()
    var entryCount = 0
    var totalBytes = 0L
    val buffer = ByteArray(16 * 1024)
    val zis = ZipInputStream(ByteArrayInputStream(bytes))
    try {
        while (true) {
            val entry = zis.nextEntry ?: break
            entryCount++
            if (entryCount > OfficeParsers.MAX_ENTRIES) throw OoxmlException(MSG_TOO_MANY_ENTRIES)
            val rawName = entry.name ?: throw OoxmlException(MSG_CORRUPT)
            val name = normalizeEntryName(rawName)
            val declaredSize = entry.size
            if (declaredSize > OfficeParsers.MAX_ENTRY_BYTES) throw OoxmlException(MSG_TOO_LARGE)
            if (entry.isDirectory || rawName.endsWith("/") || rawName.endsWith("\\")) {
                zis.closeEntry()
                continue
            }
            val keep = retain(name)
            val initialCapacity = if (declaredSize in 1..(1024L * 1024L)) declaredSize.toInt() else 64 * 1024
            val out = if (keep) ByteArrayOutputStream(initialCapacity) else null
            var entryBytes = 0L
            while (true) {
                val read = zis.read(buffer)
                if (read < 0) break
                if (read == 0) continue
                entryBytes += read
                totalBytes += read
                if (entryBytes > OfficeParsers.MAX_ENTRY_BYTES || totalBytes > OfficeParsers.MAX_TOTAL_UNZIPPED_BYTES) {
                    throw OoxmlException(MSG_TOO_LARGE)
                }
                out?.write(buffer, 0, read)
            }
            if (out != null) entries[name] = out.toByteArray()
            zis.closeEntry()
        }
    } catch (e: OoxmlException) {
        throw e
    } catch (e: Exception) {
        throw OoxmlException(MSG_CORRUPT)
    } finally {
        runCatching { zis.close() }
    }
    return ZipPackage(entries)
}

private fun resolvePartPath(baseDir: String, target: String): String? {
    val normalizedTarget = target.replace('\\', '/')
    if (normalizedTarget.isEmpty()) return null
    val combined = when {
        normalizedTarget.startsWith("/") -> normalizedTarget
        baseDir.isEmpty() -> normalizedTarget
        else -> "$baseDir/$normalizedTarget"
    }
    val stack = ArrayList<String>()
    for (segment in combined.split('/')) {
        when (segment) {
            "", "." -> Unit
            ".." -> {
                if (stack.isEmpty()) return null
                stack.removeAt(stack.size - 1)
            }
            else -> {
                if (segment.indexOf('\u0000') >= 0) return null
                stack.add(segment)
            }
        }
    }
    if (stack.isEmpty()) return null
    return stack.joinToString("/").lowercase(Locale.ROOT)
}

private fun relsPathForPart(partPath: String): String {
    val slash = partPath.lastIndexOf('/')
    return if (slash < 0) {
        "_rels/$partPath.rels"
    } else {
        "${partPath.substring(0, slash)}/_rels/${partPath.substring(slash + 1)}.rels"
    }
}

private fun imageExtensionOf(path: String): String {
    val base = path.substringAfterLast('/')
    val dot = base.lastIndexOf('.')
    if (dot <= 0 || dot == base.length - 1) return ""
    return base.substring(dot + 1).lowercase(Locale.ROOT)
}

private fun imageMime(path: String): String = when (imageExtensionOf(path)) {
    "png" -> "image/png"
    "jpg", "jpeg" -> "image/jpeg"
    "gif" -> "image/gif"
    "bmp" -> "image/bmp"
    "webp" -> "image/webp"
    "svg" -> "image/svg+xml"
    "tif", "tiff" -> "image/tiff"
    "emf" -> "image/x-emf"
    "wmf" -> "image/x-wmf"
    else -> "application/octet-stream"
}

private data class Relationship(val id: String, val target: String, val external: Boolean)

private fun parseRelationships(bytes: ByteArray): Map<String, Relationship> {
    val rels = HashMap<String, Relationship>()
    parseXml(bytes, object : SafeHandler() {
        override fun onStart(local: String, attributes: Attributes?) {
            if (local == "Relationship") {
                val id = attr(attributes, "Id") ?: return
                val target = attr(attributes, "Target") ?: return
                val mode = attr(attributes, "TargetMode")
                val external = mode != null && mode.equals("External", ignoreCase = true)
                rels[id] = Relationship(id, target, external)
            }
        }

        override fun onEnd(local: String) {}
    })
    return rels
}

private fun relationshipsAt(pkg: ZipPackage, path: String): Map<String, Relationship> {
    val bytes = pkg.get(path) ?: return emptyMap()
    return parseRelationships(bytes)
}

// ---------------------------------------------------------------------------
// DOCX
// ---------------------------------------------------------------------------

private fun parseDocxPackage(pkg: ZipPackage): ParsedDocx {
    val documentBytes = pkg.get("word/document.xml") ?: throw OoxmlException(MSG_CORRUPT)
    val rels = relationshipsAt(pkg, "word/_rels/document.xml.rels")
    val numbering = pkg.get("word/numbering.xml")?.let { parseNumbering(it) }
    val blocks = parseDocumentXml(documentBytes, pkg, rels, numbering)
    return ParsedDocx(blocks)
}

private data class NumberingInfo(
    val numToAbstract: Map<String, String>,
    val abstractFormats: Map<String, Map<Int, String>>,
) {
    fun isOrdered(numId: String, level: Int): Boolean {
        val abstractId = numToAbstract[numId] ?: return false
        val levels = abstractFormats[abstractId] ?: return false
        val fmt = levels[level] ?: levels[0] ?: return false
        return fmt.isNotBlank() &&
            !fmt.equals("bullet", ignoreCase = true) &&
            !fmt.equals("none", ignoreCase = true)
    }
}

private fun parseNumbering(bytes: ByteArray): NumberingInfo {
    val numToAbstract = HashMap<String, String>()
    val abstractFormats = HashMap<String, HashMap<Int, String>>()
    var currentAbstractId: String? = null
    var currentLvl: Int? = null
    var currentNumId: String? = null
    parseXml(bytes, object : SafeHandler() {
        override fun onStart(local: String, attributes: Attributes?) {
            when (local) {
                "abstractNum" -> {
                    val id = attr(attributes, "abstractNumId")
                    currentAbstractId = id
                    currentLvl = null
                    if (id != null) abstractFormats.getOrPut(id) { HashMap() }
                }
                "lvl" -> {
                    currentLvl = attr(attributes, "ilvl")?.toIntOrNull()
                }
                "numFmt" -> {
                    val abstractId = currentAbstractId
                    val lvl = currentLvl
                    if (abstractId != null && lvl != null) {
                        val fmt = attr(attributes, "val")
                        if (fmt != null) abstractFormats.getOrPut(abstractId) { HashMap() }[lvl] = fmt
                    }
                }
                "num" -> currentNumId = attr(attributes, "numId")
                "abstractNumId" -> {
                    val numId = currentNumId
                    val abstractId = attr(attributes, "val")
                    if (numId != null && abstractId != null) numToAbstract[numId] = abstractId
                }
            }
        }

        override fun onEnd(local: String) {
            when (local) {
                "abstractNum" -> {
                    currentAbstractId = null
                    currentLvl = null
                }
                "lvl" -> currentLvl = null
                "num" -> currentNumId = null
            }
        }
    })
    return NumberingInfo(numToAbstract, abstractFormats)
}

private fun headingLevelOf(styleId: String?): Int? {
    if (styleId.isNullOrBlank()) return null
    val style = styleId.trim()
    if (style.equals("Title", ignoreCase = true)) return 1
    return HEADING_STYLE_REGEX.matchEntire(style)?.groupValues?.getOrNull(1)?.toIntOrNull()
}

private fun parseDocumentXml(
    bytes: ByteArray,
    pkg: ZipPackage,
    rels: Map<String, Relationship>,
    numbering: NumberingInfo?,
): List<DocxBlock> {
    val blocks = mutableListOf<DocxBlock>()
    val tableRows = mutableListOf<MutableList<String>>()
    var tableDepth = 0
    var currentRow: MutableList<String>? = null
    var currentCell: StringBuilder? = null
    val paragraphBuf = StringBuilder()
    var inParagraph = false
    var inPPr = false
    var inRun = false
    var collectingText = false
    var styleId: String? = null
    var hasNumPr = false
    var numId: String? = null
    var ilvl = 0
    var drawingDepth = 0
    var imageCount = 0

    parseXml(bytes, object : SafeHandler() {
        override fun onStart(local: String, attributes: Attributes?) {
            when (local) {
                "p" -> {
                    inParagraph = true
                    collectingText = false
                    styleId = null
                    hasNumPr = false
                    numId = null
                    ilvl = 0
                    inPPr = false
                    inRun = false
                    paragraphBuf.setLength(0)
                }
                "pPr" -> if (inParagraph) inPPr = true
                "pStyle" -> if (inPPr) styleId = attr(attributes, "val")
                "numPr" -> if (inPPr) hasNumPr = true
                "ilvl" -> if (inPPr) ilvl = attr(attributes, "val")?.toIntOrNull() ?: 0
                "numId" -> if (inPPr) numId = attr(attributes, "val")
                "r" -> if (inParagraph) inRun = true
                "t" -> if (inParagraph && inRun) collectingText = true
                "tab" -> if (inParagraph && inRun) paragraphBuf.append('\t')
                "br", "cr" -> if (inParagraph && inRun) paragraphBuf.append('\n')
                "drawing" -> drawingDepth++
                "blip" -> {
                    if (drawingDepth > 0 && imageCount < MAX_DOCX_IMAGES) {
                        val embed = relAttr(attributes, "embed")
                        if (!embed.isNullOrEmpty()) {
                            val rel = rels[embed]
                            if (rel != null && !rel.external) {
                                val resolved = resolvePartPath("word", rel.target)
                                if (resolved != null) {
                                    val data = pkg.get(resolved)
                                    if (data != null) {
                                        blocks.add(DocxBlock.Image(data, imageMime(resolved)))
                                        imageCount++
                                    }
                                }
                            }
                        }
                    }
                }
                "tbl" -> {
                    if (tableDepth == 0) {
                        tableRows.clear()
                        currentRow = null
                        currentCell = null
                    }
                    tableDepth++
                }
                "tr" -> if (tableDepth == 1) currentRow = mutableListOf()
                "tc" -> if (tableDepth == 1) currentCell = StringBuilder()
            }
        }

        override fun onText(ch: CharArray, start: Int, length: Int) {
            if (collectingText) paragraphBuf.append(ch, start, length)
        }

        override fun onEnd(local: String) {
            when (local) {
                "t" -> collectingText = false
                "r" -> if (inRun) inRun = false
                "pPr" -> inPPr = false
                "drawing" -> if (drawingDepth > 0) drawingDepth--
                "p" -> if (inParagraph) {
                    inParagraph = false
                    collectingText = false
                    inPPr = false
                    inRun = false
                    val text = paragraphBuf.toString().trim()
                    if (tableDepth > 0) {
                        val cell = currentCell
                        if (cell != null && text.isNotEmpty()) {
                            if (cell.isNotEmpty()) cell.append('\n')
                            cell.append(text)
                        }
                    } else if (text.isNotEmpty()) {
                        if (hasNumPr) {
                            val level = ilvl.coerceIn(0, 8)
                            val ordered = numId?.let { numbering?.isOrdered(it, level) } ?: false
                            blocks.add(DocxBlock.ListItem(text, ordered, level))
                        } else {
                            val heading = headingLevelOf(styleId)
                            if (heading != null) {
                                blocks.add(DocxBlock.Heading(heading, text))
                            } else {
                                blocks.add(DocxBlock.Paragraph(text))
                            }
                        }
                    }
                    paragraphBuf.setLength(0)
                    styleId = null
                    hasNumPr = false
                    numId = null
                    ilvl = 0
                }
                "tc" -> if (tableDepth == 1) {
                    val cellText = currentCell?.toString()?.trim().orEmpty()
                    currentRow?.add(cellText)
                    currentCell = null
                }
                "tr" -> if (tableDepth == 1) {
                    val row = currentRow
                    if (row != null) tableRows.add(row)
                    currentRow = null
                }
                "tbl" -> {
                    if (tableDepth > 0) tableDepth--
                    if (tableDepth == 0) {
                        currentRow = null
                        currentCell = null
                        if (tableRows.isNotEmpty()) {
                            blocks.add(DocxBlock.Table(tableRows.map { it.toList() }))
                        }
                    }
                }
            }
        }
    })
    return blocks.toList()
}

// ---------------------------------------------------------------------------
// XLSX
// ---------------------------------------------------------------------------

private enum class DateKind { DATE, TIME, DATETIME }

private data class WorkbookSheet(val name: String, val relId: String?)

private data class XlsxWorkbook(val sheets: List<WorkbookSheet>, val date1904: Boolean)

private fun parseXlsxPackage(pkg: ZipPackage): ParsedXlsx {
    val workbookBytes = pkg.get("xl/workbook.xml") ?: throw OoxmlException(MSG_CORRUPT)
    val workbook = parseXlsxWorkbook(workbookBytes)
    if (workbook.sheets.isEmpty()) throw OoxmlException(MSG_CORRUPT)
    val sharedStrings = pkg.get("xl/sharedStrings.xml")?.let { parseSharedStrings(it) } ?: emptyList()
    val styles = pkg.get("xl/styles.xml")?.let { parseXlsxStyles(it) } ?: emptyList()
    val workbookRels = relationshipsAt(pkg, "xl/_rels/workbook.xml.rels")
    val result = ArrayList<SheetData>(workbook.sheets.size)
    for ((index, sheet) in workbook.sheets.withIndex()) {
        val rel = sheet.relId?.let { workbookRels[it] }
        val sheetPath: String? = when {
            rel != null && !rel.external -> resolvePartPath("xl", rel.target)
            rel == null -> "xl/worksheets/sheet${index + 1}.xml"
            else -> null
        }
        val sheetBytes = pkg.get(sheetPath)
        if (sheetBytes == null) {
            result.add(SheetData(sheet.name, emptyList(), false, false, null))
        } else {
            result.add(parseXlsxWorksheet(sheet.name, sheetBytes, sharedStrings, styles, workbook.date1904))
        }
    }
    return ParsedXlsx(result)
}

private fun parseXlsxWorkbook(bytes: ByteArray): XlsxWorkbook {
    val sheets = mutableListOf<WorkbookSheet>()
    var date1904 = false
    parseXml(bytes, object : SafeHandler() {
        override fun onStart(local: String, attributes: Attributes?) {
            when (local) {
                "workbookPr" -> {
                    val v = attr(attributes, "date1904")
                    date1904 = v == "1" || v.equals("true", ignoreCase = true)
                }
                "sheet" -> {
                    val name = attr(attributes, "name")?.takeIf { it.isNotEmpty() } ?: "Sheet${sheets.size + 1}"
                    val rid = relAttr(attributes, "id")
                    sheets.add(WorkbookSheet(name, rid))
                }
            }
        }

        override fun onEnd(local: String) {}
    })
    return XlsxWorkbook(sheets, date1904)
}

private fun parseSharedStrings(bytes: ByteArray): List<String> {
    val result = mutableListOf<String>()
    val current = StringBuilder()
    var inSi = false
    var inT = false
    parseXml(bytes, object : SafeHandler() {
        override fun onStart(local: String, attributes: Attributes?) {
            when (local) {
                "si" -> {
                    inSi = true
                    inT = false
                    current.setLength(0)
                }
                "t" -> if (inSi) inT = true
            }
        }

        override fun onText(ch: CharArray, start: Int, length: Int) {
            if (inSi && inT) current.append(ch, start, length)
        }

        override fun onEnd(local: String) {
            when (local) {
                "t" -> inT = false
                "si" -> if (inSi) {
                    result.add(current.toString())
                    current.setLength(0)
                    inSi = false
                    inT = false
                }
            }
        }
    })
    return result
}

private fun parseXlsxStyles(bytes: ByteArray): List<DateKind?> {
    val customFormats = HashMap<Int, String>()
    val xfNumFmtIds = mutableListOf<Int>()
    var inNumFmts = false
    var inCellXfs = false
    parseXml(bytes, object : SafeHandler() {
        override fun onStart(local: String, attributes: Attributes?) {
            when (local) {
                "numFmts" -> inNumFmts = true
                "numFmt" -> if (inNumFmts) {
                    val id = attr(attributes, "numFmtId")?.toIntOrNull()
                    val code = attr(attributes, "formatCode")
                    if (id != null && code != null) customFormats[id] = code
                }
                "cellXfs" -> inCellXfs = true
                "xf" -> if (inCellXfs) {
                    xfNumFmtIds.add(attr(attributes, "numFmtId")?.toIntOrNull() ?: 0)
                }
            }
        }

        override fun onEnd(local: String) {
            when (local) {
                "numFmts" -> inNumFmts = false
                "cellXfs" -> inCellXfs = false
            }
        }
    })
    return xfNumFmtIds.map { id -> dateKindForNumFmt(id, customFormats[id]) }
}

private fun dateKindForNumFmt(numFmtId: Int, customCode: String?): DateKind? {
    when (numFmtId) {
        14, 15, 16, 17 -> return DateKind.DATE
        18, 19, 20, 21, 45, 46, 47 -> return DateKind.TIME
        22 -> return DateKind.DATETIME
    }
    val code = customCode ?: return null
    val cleaned = cleanFormatCode(code)
    if (cleaned.isEmpty()) return null
    val hasDate = cleaned.indexOf('y') >= 0 || cleaned.indexOf('d') >= 0
    val hasTime = cleaned.indexOf('h') >= 0 || cleaned.indexOf('s') >= 0 ||
        cleaned.contains("am/pm") || cleaned.contains("a/p")
    return when {
        hasDate && hasTime -> DateKind.DATETIME
        hasDate -> DateKind.DATE
        hasTime -> DateKind.TIME
        cleaned.indexOf('m') >= 0 -> DateKind.DATE
        else -> null
    }
}

private fun cleanFormatCode(code: String): String {
    val out = StringBuilder()
    var i = 0
    val n = code.length
    while (i < n) {
        val c = code[i]
        when (c) {
            '"' -> {
                i++
                while (i < n) {
                    if (code[i] == '"') {
                        if (i + 1 < n && code[i + 1] == '"') {
                            i += 2
                            continue
                        }
                        i++
                        break
                    }
                    i++
                }
            }
            '[' -> {
                val end = code.indexOf(']', i + 1)
                if (end < 0) {
                    i = n
                } else {
                    val content = code.substring(i + 1, end).lowercase(Locale.ROOT)
                    if (content.isNotEmpty() && content.all { it == 'h' || it == 'm' || it == 's' }) {
                        out.append(content)
                    }
                    i = end + 1
                }
            }
            '\\' -> i += 2
            '_', '*' -> i += 2
            else -> {
                out.append(c.lowercaseChar())
                i++
            }
        }
    }
    return out.toString()
}

private fun formatExcelSerial(serial: Double, kind: DateKind, date1904: Boolean): String? {
    if (serial.isNaN() || serial.isInfinite() || serial < 0.0 || serial >= 2958466.0) return null
    var days = Math.floor(serial).toLong()
    var minutesOfDay = Math.round((serial - days.toDouble()) * 1440.0).toInt()
    if (minutesOfDay >= 1440) {
        minutesOfDay -= 1440
        days += 1
    }
    val base = if (date1904) LocalDate.of(1904, 1, 1) else LocalDate.of(1899, 12, 31)
    val adjustedDays = if (!date1904 && days >= 60L) days - 1 else days
    val date = try {
        base.plusDays(adjustedDays)
    } catch (e: Exception) {
        return null
    }
    val dateText = String.format(Locale.ROOT, "%04d-%02d-%02d", date.year, date.monthValue, date.dayOfMonth)
    val timeText = String.format(Locale.ROOT, "%02d:%02d", minutesOfDay / 60, minutesOfDay % 60)
    return when (kind) {
        DateKind.DATE -> dateText
        DateKind.TIME -> timeText
        DateKind.DATETIME -> "$dateText $timeText"
    }
}

private fun formatNumber(raw: String): String {
    val trimmed = raw.trim()
    val value = trimmed.toDoubleOrNull() ?: return trimmed
    if (value.isNaN() || value.isInfinite()) return trimmed
    if (value == 0.0) return "0"
    if (value == Math.floor(value) && Math.abs(value) < 1e15) {
        return value.toLong().toString()
    }
    return runCatching { BigDecimal.valueOf(value).stripTrailingZeros().toPlainString() }.getOrDefault(trimmed)
}

private fun columnIndexFromCellRef(ref: String): Int? {
    var col = 0
    var letters = 0
    while (letters < ref.length) {
        val ch = ref[letters]
        val upper = when (ch) {
            in 'A'..'Z' -> ch
            in 'a'..'z' -> ch - 32
            else -> break
        }
        col = col * 26 + (upper - 'A' + 1)
        letters++
        if (letters > 4) return null
    }
    if (letters == 0) return null
    return col - 1
}

private fun rowNumberFromCellRef(ref: String): Int? {
    var i = ref.length
    while (i > 0 && ref[i - 1].isDigit()) i--
    if (i == ref.length) return null
    return ref.substring(i).toIntOrNull()
}

private fun cellDisplayText(
    cellType: String?,
    rawValue: String,
    inlineText: String,
    styleKind: DateKind?,
    sharedStrings: List<String>,
    date1904: Boolean,
): String {
    return when (cellType) {
        "s" -> {
            val index = rawValue.trim().toIntOrNull()
            if (index != null && index in sharedStrings.indices) sharedStrings[index] else ""
        }
        "inlineStr" -> if (inlineText.isNotEmpty()) inlineText else rawValue
        "str" -> rawValue
        "b" -> when (rawValue.trim().lowercase(Locale.ROOT)) {
            "1", "true" -> "TRUE"
            "0", "false" -> "FALSE"
            else -> rawValue.trim()
        }
        "e" -> rawValue
        "d" -> rawValue.trim()
        else -> {
            val trimmed = rawValue.trim()
            if (trimmed.isEmpty()) {
                inlineText
            } else if (styleKind != null) {
                val serial = trimmed.toDoubleOrNull()
                if (serial != null) formatExcelSerial(serial, styleKind, date1904) ?: formatNumber(trimmed) else trimmed
            } else {
                formatNumber(trimmed)
            }
        }
    }
}

private fun parseXlsxWorksheet(
    sheetName: String,
    bytes: ByteArray,
    sharedStrings: List<String>,
    styles: List<DateKind?>,
    date1904: Boolean,
): SheetData {
    val rows = mutableListOf<MutableList<String>>()
    var truncatedRows = false
    var truncatedCols = false
    var dimensionRowsHint: Int? = null
    var maxRowSeen = 0
    var inSheetData = false
    var inRow = false
    var nextRowIndex = 0
    var currentRowIndex = -1
    var currentRow: MutableList<String>? = null
    var rowIsStored = false
    var inCell = false
    var nextColIndex = 0
    var currentColIndex = -1
    var cellType: String? = null
    var cellStyleIndex = 0
    var inV = false
    var inIs = false
    var inIsT = false
    val valueBuf = StringBuilder()
    val inlineBuf = StringBuilder()

    parseXml(bytes, object : SafeHandler() {
        override fun onStart(local: String, attributes: Attributes?) {
            if (local == "dimension") {
                val ref = attr(attributes, "ref")?.trim()
                if (!ref.isNullOrEmpty()) {
                    val endRef = ref.substringAfterLast(':')
                    val rowNum = rowNumberFromCellRef(endRef)
                    if (rowNum != null && rowNum > 0) dimensionRowsHint = rowNum
                }
                return
            }
            if (local == "sheetData") {
                inSheetData = true
                return
            }
            if (!inSheetData) return
            when (local) {
                "row" -> {
                    inRow = true
                    val declaredRow = attr(attributes, "r")?.trim()?.toIntOrNull()
                    val rowIndex0 = if (declaredRow != null && declaredRow > 0) declaredRow - 1 else nextRowIndex
                    currentRowIndex = rowIndex0
                    nextRowIndex = if (rowIndex0 < Int.MAX_VALUE) rowIndex0 + 1 else rowIndex0
                    maxRowSeen = maxOf(maxRowSeen, if (rowIndex0 < Int.MAX_VALUE) rowIndex0 + 1 else Int.MAX_VALUE)
                    if (rowIndex0 >= OfficeParsers.MAX_XLSX_ROWS) {
                        truncatedRows = true
                        rowIsStored = false
                        currentRow = null
                    } else {
                        while (rows.size <= rowIndex0) rows.add(mutableListOf())
                        currentRow = mutableListOf()
                        rowIsStored = true
                    }
                    nextColIndex = 0
                    inCell = false
                    inV = false
                    inIs = false
                    inIsT = false
                }
                "c" -> if (inRow) {
                    inCell = true
                    val ref = attr(attributes, "r")
                    val parsedCol = ref?.let { columnIndexFromCellRef(it) }
                    val colIndex = if (parsedCol != null && parsedCol >= 0) {
                        nextColIndex = parsedCol + 1
                        parsedCol
                    } else {
                        val idx = nextColIndex
                        nextColIndex = idx + 1
                        idx
                    }
                    currentColIndex = colIndex
                    cellType = attr(attributes, "t")?.trim()?.lowercase(Locale.ROOT)
                    cellStyleIndex = attr(attributes, "s")?.trim()?.toIntOrNull() ?: 0
                    if (colIndex >= OfficeParsers.MAX_XLSX_COLS) truncatedCols = true
                    valueBuf.setLength(0)
                    inlineBuf.setLength(0)
                    inV = false
                    inIs = false
                    inIsT = false
                }
                "v" -> if (inCell) inV = true
                "is" -> if (inCell) inIs = true
                "t" -> if (inCell && inIs) inIsT = true
            }
        }

        override fun onText(ch: CharArray, start: Int, length: Int) {
            if (!inSheetData || !inCell) return
            if (inV) {
                valueBuf.append(ch, start, length)
            } else if (inIsT) {
                inlineBuf.append(ch, start, length)
            }
        }

        override fun onEnd(local: String) {
            if (local == "sheetData") {
                inSheetData = false
                return
            }
            if (!inSheetData) return
            when (local) {
                "v" -> if (inCell) inV = false
                "t" -> if (inIsT) inIsT = false
                "is" -> if (inCell) inIs = false
                "c" -> if (inCell) {
                    val text = cellDisplayText(
                        cellType = cellType,
                        rawValue = valueBuf.toString(),
                        inlineText = inlineBuf.toString(),
                        styleKind = styles.getOrNull(cellStyleIndex),
                        sharedStrings = sharedStrings,
                        date1904 = date1904,
                    )
                    val row = currentRow
                    if (text.isNotEmpty() && rowIsStored && row != null &&
                        currentColIndex in 0 until OfficeParsers.MAX_XLSX_COLS
                    ) {
                        while (row.size <= currentColIndex) row.add("")
                        row[currentColIndex] = text
                    }
                    inCell = false
                    inV = false
                    inIs = false
                    inIsT = false
                }
                "row" -> if (inRow) {
                    val row = currentRow
                    if (row != null && rowIsStored && currentRowIndex in 0 until OfficeParsers.MAX_XLSX_ROWS) {
                        while (row.isNotEmpty() && row.last().isEmpty()) row.removeAt(row.size - 1)
                        while (rows.size <= currentRowIndex) rows.add(mutableListOf())
                        rows[currentRowIndex] = row
                    }
                    inRow = false
                    rowIsStored = false
                    currentRow = null
                    currentRowIndex = -1
                    inCell = false
                    inV = false
                    inIs = false
                    inIsT = false
                }
            }
        }
    })

    while (rows.isNotEmpty() && rows.last().isEmpty()) rows.removeAt(rows.size - 1)
    val totalRowsHint = if (truncatedRows) {
        maxOf(dimensionRowsHint ?: 0, maxRowSeen).takeIf { it > 0 }
    } else {
        null
    }
    return SheetData(
        name = sheetName,
        rows = rows.map { it.toList() },
        truncatedRows = truncatedRows,
        truncatedCols = truncatedCols,
        totalRowsHint = totalRowsHint,
    )
}

// ---------------------------------------------------------------------------
// PPTX
// ---------------------------------------------------------------------------

private fun parsePptxPackage(pkg: ZipPackage): ParsedPptx {
    val presentationBytes = pkg.get("ppt/presentation.xml") ?: throw OoxmlException(MSG_CORRUPT)
    val slideRelIds = parsePresentationSlideRelIds(presentationBytes)
    val presentationRels = relationshipsAt(pkg, "ppt/_rels/presentation.xml.rels")
    val slides = mutableListOf<SlideData>()
    for ((offset, rid) in slideRelIds.take(OfficeParsers.MAX_PPTX_SLIDES).withIndex()) {
        val index = offset + 1
        val rel = presentationRels[rid]
        val slidePath: String? = when {
            rel != null && !rel.external -> resolvePartPath("ppt", rel.target)
            rel == null -> "ppt/slides/slide$index.xml"
            else -> null
        }
        val slideBytes = slidePath?.let { pkg.get(it) }
        if (slidePath == null || slideBytes == null) {
            slides.add(SlideData(index, "第 $index 页", emptyList(), emptyList(), true))
            continue
        }
        val slideRels = relationshipsAt(pkg, relsPathForPart(slidePath))
        slides.add(parseSlideXml(index, slideBytes, slideRels, pkg))
    }
    return ParsedPptx(slides)
}

private fun parsePresentationSlideRelIds(bytes: ByteArray): List<String> {
    val ids = mutableListOf<String>()
    var inSldIdLst = false
    parseXml(bytes, object : SafeHandler() {
        override fun onStart(local: String, attributes: Attributes?) {
            when (local) {
                "sldIdLst" -> inSldIdLst = true
                "sldId" -> if (inSldIdLst) {
                    val rid = relAttr(attributes, "id")
                    if (!rid.isNullOrEmpty()) ids.add(rid)
                }
            }
        }

        override fun onEnd(local: String) {
            if (local == "sldIdLst") inSldIdLst = false
        }
    })
    return ids
}

private fun parseSlideXml(
    index: Int,
    bytes: ByteArray,
    rels: Map<String, Relationship>,
    pkg: ZipPackage,
): SlideData {
    val paragraphs = mutableListOf<String>()
    val images = mutableListOf<ByteArray>()
    val paragraphBuf = StringBuilder()
    var inParagraph = false
    var inText = false
    var picDepth = 0
    parseXml(bytes, object : SafeHandler() {
        override fun onStart(local: String, attributes: Attributes?) {
            when (local) {
                "p" -> {
                    inParagraph = true
                    inText = false
                    paragraphBuf.setLength(0)
                }
                "t" -> if (inParagraph) inText = true
                "br" -> if (inParagraph) paragraphBuf.append('\n')
                "pic" -> picDepth++
                "blip" -> if (picDepth > 0 && images.size < OfficeParsers.MAX_PPTX_IMAGES_PER_SLIDE) {
                    val embed = relAttr(attributes, "embed")
                    if (!embed.isNullOrEmpty()) {
                        val rel = rels[embed]
                        if (rel != null && !rel.external) {
                            val resolved = resolvePartPath("ppt/slides", rel.target)
                            val data = pkg.get(resolved)
                            if (data != null && data.isNotEmpty()) images.add(data)
                        }
                    }
                }
            }
        }

        override fun onText(ch: CharArray, start: Int, length: Int) {
            if (inParagraph && inText) paragraphBuf.append(ch, start, length)
        }

        override fun onEnd(local: String) {
            when (local) {
                "t" -> if (inText) inText = false
                "p" -> if (inParagraph) {
                    inParagraph = false
                    inText = false
                    val text = paragraphBuf.toString().trim()
                    if (text.isNotEmpty()) paragraphs.add(text)
                    paragraphBuf.setLength(0)
                }
                "pic" -> if (picDepth > 0) picDepth--
            }
        }
    })
    val title = paragraphs.firstOrNull() ?: "第 $index 页"
    val empty = paragraphs.isEmpty() && images.isEmpty()
    return SlideData(index, title, paragraphs.toList(), images.toList(), empty)
}

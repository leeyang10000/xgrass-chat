import Foundation
import Compression

struct OoxmlError: LocalizedError, Equatable {
    let message: String
    var errorDescription: String? { message }
}

enum DocxBlock: Equatable, Sendable {
    case heading(Int, String)
    case paragraph(String)
    case listItem(String, ordered: Bool, level: Int)
    case table([[String]])
}

struct ParsedDocx: Equatable, Sendable { let blocks: [DocxBlock] }

struct SheetData: Equatable, Sendable {
    let name: String
    let rows: [[String]]
    let truncatedRows: Bool
    let truncatedCols: Bool
}

struct ParsedXlsx: Equatable, Sendable { let sheets: [SheetData] }

struct SlideData: Equatable, Sendable {
    let index: Int
    let title: String
    let paragraphs: [String]
    let empty: Bool
}

struct ParsedPptx: Equatable, Sendable { let slides: [SlideData] }

/// Restricted OOXML parser with explicit decompression and XML nesting limits.
/// Rejects encrypted archives, unsafe paths, doctypes, external entities and
/// oversized totals instead of attempting to "repair" malicious documents.
enum OfficeParsers {
    static let maxTotalUnzippedBytes = 128 * 1024 * 1024
    static let maxEntries = 4000
    static let maxEntryBytes = 64 * 1024 * 1024
    static let maxXmlDepth = 64
    static let maxXlsxRows = 200
    static let maxXlsxCols = 80
    static let maxPptxSlides = 300

    static func parseDocx(_ data: Data) throws -> ParsedDocx {
        let pkg = try ZipPackage(data: data, retained: { name in
            name == "word/document.xml" || name == "word/_rels/document.xml.rels"
                || name == "word/numbering.xml" || name.hasPrefix("word/media/")
        })
        guard let document = pkg["word/document.xml"] else { throw OoxmlError(message: "缺少文档正文") }
        let numbering = pkg["word/numbering.xml"] as Data?
        let paired = (try? parseNumbering(numbering)) ?? [:]
        var blocks: [DocxBlock] = []
        var currentParagraph: [String] = []
        var headingLevel: Int? = nil
        var inText = false
        var tableRows: [[String]] = []
        var currentRow: [String] = []
        var currentCell: [String] = []
        var inCellText = false
        var tableDepth = 0
        var pendingNumId: String? = nil
        var pendingIlvl = 0
        try SafeXMLParser.parse(document) { event in
            switch event {
            case .start(let name, let attrs):
                switch name {
                case "p": currentParagraph = []; headingLevel = nil; pendingNumId = nil; pendingIlvl = 0
                case "pStyle":
                    let style = attrs["w:val"] ?? attrs["val"] ?? ""
                    if let range = style.range(of: #"(?i)^heading\s*([1-6])$"#, options: .regularExpression) {
                        let digits = style[range].filter { $0.isNumber }
                        headingLevel = Int(digits) ?? 1
                    }
                case "ilvl":
                    if let raw = attrs["w:val"] ?? attrs["val"], let level = Int(raw) { pendingIlvl = level }
                case "numId":
                    if let raw = attrs["w:val"] ?? attrs["val"], !raw.isEmpty { pendingNumId = raw }
                case "t": inText = true
                case "tbl": tableDepth += 1; tableRows = []
                case "tr": currentRow = []
                case "tc": currentCell = []
                default: break
                }
            case .text(let text):
                if inText { currentParagraph.append(text) }
            case .end(let name):
                switch name {
                case "t": inText = false
                case "p":
                    let text = currentParagraph.joined().trimmingCharacters(in: .whitespacesAndNewlines)
                    if tableDepth > 0 {
                        if !text.isEmpty { currentCell.append(text) }
                    } else if !text.isEmpty {
                        if let level = headingLevel {
                            blocks.append(.heading(level, text))
                        } else if let numId = pendingNumId {
                            blocks.append(.listItem(text, ordered: paired[numId] ?? true, level: pendingIlvl))
                        } else {
                            blocks.append(.paragraph(text))
                        }
                    }
                    currentParagraph = []
                case "tc":
                    let cellText = currentCell.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
                    currentRow.append(cellText)
                    currentCell = []
                case "tr":
                    if !currentRow.isEmpty { tableRows.append(currentRow) }
                    currentRow = []
                case "tbl":
                    if !tableRows.isEmpty { blocks.append(.table(tableRows)) }
                    tableRows = []
                    tableDepth = max(0, tableDepth - 1)
                default: break
                }
            }
        }
        return ParsedDocx(blocks: blocks)
    }

    private static func parseNumbering(_ data: Data?) throws -> [String: Bool] {
        guard let data else { return [:] }
        var abstractOrdered: [String: Bool] = [:]
        var numToAbstract: [String: String] = [:]
        var currentAbstract: String? = nil
        var currentNum: String? = nil
        try SafeXMLParser.parse(data) { event in
            switch event {
            case .start(let name, let attrs):
                switch name {
                case "abstractNum":
                    currentAbstract = attrs["w:abstractNumId"]
                    if let id = currentAbstract { abstractOrdered[id] = true }
                case "num":
                    currentNum = attrs["w:numId"]
                case "abstractNumId":
                    if let num = currentNum, let value = attrs["w:val"] { numToAbstract[num] = value }
                case "numFmt":
                    let fmt = attrs["w:val"] ?? attrs["val"] ?? ""
                    if fmt == "bullet", let id = currentAbstract { abstractOrdered[id] = false }
                case "lvl":
                    break
                default: break
                }
            case .end(let name):
                if name == "abstractNum" { currentAbstract = nil }
                if name == "num" { currentNum = nil }
            case .text:
                break
            }
        }
        var result: [String: Bool] = [:]
        for (num, abstract) in numToAbstract { result[num] = abstractOrdered[abstract] ?? true }
        return result
    }

    static func parseXlsx(_ data: Data) throws -> ParsedXlsx {
        let pkg = try ZipPackage(data: data, retained: { name in
            name == "xl/workbook.xml" || name == "xl/_rels/workbook.xml.rels"
                || name == "xl/sharedstrings.xml" || (name.hasPrefix("xl/") && name.hasSuffix(".xml"))
        })
        guard let workbook = pkg["xl/workbook.xml"] else { throw OoxmlError(message: "缺少工作簿") }
        var sheets: [(name: String, rid: String)] = []
        try SafeXMLParser.parse(workbook) { event in
            if case .start(let name, let attrs) = event, name == "sheet" {
                let title = attrs["name"] ?? "Sheet"
                let rid = attrs["r:id"] ?? attrs["id"] ?? ""
                sheets.append((title, rid))
            }
        }
        var rels: [String: String] = [:]
        if let relData = pkg["xl/_rels/workbook.xml.rels"] {
            try SafeXMLParser.parse(relData) { event in
                if case .start(let name, let attrs) = event, name == "Relationship" {
                    if let id = attrs["Id"], let target = attrs["Target"] {
                        rels[id] = normalizePart("xl", target)
                    }
                }
            }
        }
        var shared: [String] = []
        if let sharedData = pkg["xl/sharedstrings.xml"] {
            var current = ""
            var inText = false
            try SafeXMLParser.parse(sharedData) { event in
                switch event {
                case .start(let name, _): if name == "si" { current = "" } else if name == "t" { inText = true }
                case .text(let text): if inText { current += text }
                case .end(let name):
                    if name == "t" { inText = false }
                    if name == "si" { shared.append(current) }
                }
            }
        }
        var result: [SheetData] = []
        for sheet in sheets {
            let path = rels[sheet.rid] ?? "xl/worksheets/sheet\(result.count + 1).xml"
            guard let sheetData = pkg[path] else { continue }
            result.append(try parseWorksheet(sheetData, name: sheet.name, shared: shared))
        }
        return ParsedXlsx(sheets: result)
    }

    private static func normalizePart(_ base: String, _ target: String) -> String {
        if target.hasPrefix("/") { return String(target.dropFirst()) }
        var parts = base.split(separator: "/").map(String.init)
        for segment in target.split(separator: "/") {
            if segment == ".." { if !parts.isEmpty { parts.removeLast() } }
            else if segment != "." { parts.append(String(segment)) }
        }
        return parts.joined(separator: "/")
    }

    private static func parseWorksheet(_ data: Data, name: String, shared: [String]) throws -> SheetData {
        var rows: [[String]] = []
        var currentRow: [String] = []
        var currentCellType = ""
        var currentValue = ""
        var inValue = false
        var inInline = false
        var truncatedRows = false
        var truncatedCols = false
        var rowCount = 0
        var pendingCellColumn: Int? = nil
        try SafeXMLParser.parse(data) { event in
            switch event {
            case .start(let element, let attrs):
                switch element {
                case "row":
                    if rowCount >= maxXlsxRows { truncatedRows = true }
                    currentRow = []; inValue = false; inInline = false; currentValue = ""
                case "c":
                    currentCellType = attrs["t"] ?? ""
                    currentValue = ""
                    if let ref = attrs["r"] { pendingCellColumn = columnIndex(ref) } else { pendingCellColumn = nil }
                case "v": inValue = true
                case "is": inInline = true
                case "t" where inInline: inValue = true
                default: break
                }
            case .text(let text):
                if inValue { currentValue += text }
            case .end(let element):
                switch element {
                case "v": inValue = false
                case "is": inInline = false
                case "c":
                    let value: String
                    if currentCellType == "s" {
                        value = Int(currentValue).flatMap { shared.indices.contains($0) ? shared[$0] : nil } ?? currentValue
                    } else { value = currentValue.trimmingCharacters(in: .whitespacesAndNewlines) }
                    let col = pendingCellColumn ?? currentRow.count
                    if col < maxXlsxCols {
                        while currentRow.count < col { currentRow.append("") }
                        if currentRow.count == col { currentRow.append(value) } else { currentRow[col] = value }
                    } else { truncatedCols = true }
                    pendingCellColumn = nil
                case "row":
                    if rowCount < maxXlsxRows {
                        rows.append(currentRow)
                        rowCount += 1
                    }
                default: break
                }
            }
        }
        return SheetData(name: name, rows: rows, truncatedRows: truncatedRows, truncatedCols: truncatedCols)
    }

    private static func columnIndex(_ ref: String) -> Int? {
        var value = 0
        var seen = false
        for ch in ref.uppercased() {
            guard let ascii = ch.asciiValue, ascii >= 65, ascii <= 90 else { break }
            seen = true
            value = value * 26 + Int(ascii - 64)
        }
        return seen ? value - 1 : nil
    }

    static func parsePptx(_ data: Data) throws -> ParsedPptx {
        let pkg = try ZipPackage(data: data, retained: { name in
            name == "ppt/presentation.xml" || name == "ppt/_rels/presentation.xml.rels"
                || (name.hasPrefix("ppt/slides/") && name.hasSuffix(".xml"))
        })
        guard let presentation = pkg["ppt/presentation.xml"] else { throw OoxmlError(message: "缺少演示文稿") }
        var slideIds: [String] = []
        try SafeXMLParser.parse(presentation) { event in
            if case .start(let name, let attrs) = event, name == "sldId" {
                if let rid = attrs["r:id"] ?? attrs["id"] { slideIds.append(rid) }
            }
        }
        var rels: [String: String] = [:]
        if let relData = pkg["ppt/_rels/presentation.xml.rels"] {
            try SafeXMLParser.parse(relData) { event in
                if case .start(let name, let attrs) = event, name == "Relationship" {
                    if let id = attrs["Id"], let target = attrs["Target"] {
                        rels[id] = normalizePart("ppt", target)
                    }
                }
            }
        }
        var slides: [SlideData] = []
        let paths = slideIds.compactMap { rels[$0] }
        for (index, path) in paths.prefix(maxPptxSlides).enumerated() {
            guard let slideData = pkg[path] else { continue }
            var paragraphs: [String] = []
            var current = ""
            var inText = false
            try SafeXMLParser.parse(slideData) { event in
                switch event {
                case .start(let name, _): if name == "p" { current = "" } else if name == "t" { inText = true }
                case .text(let text): if inText { current += text }
                case .end(let name):
                    if name == "t" { inText = false }
                    if name == "p" {
                        let trimmed = current.trimmingCharacters(in: .whitespacesAndNewlines)
                        if !trimmed.isEmpty { paragraphs.append(trimmed) }
                        current = ""
                    }
                }
            }
            let title = paragraphs.first ?? ""
            slides.append(SlideData(index: index + 1, title: title, paragraphs: paragraphs, empty: paragraphs.isEmpty))
        }
        return ParsedPptx(slides: slides)
    }
}

// MARK: - Safe XML

enum SafeXMLEvent {
    case start(String, [String: String])
    case text(String)
    case end(String)
}

final class SafeXMLParser: NSObject, XMLParserDelegate {
    private let handler: (SafeXMLEvent) -> Void
    private var depth = 0
    private var failure: Error?
    private let parser: XMLParser

    private init(data: Data, handler: @escaping (SafeXMLEvent) -> Void) throws {
        // Reject doctype / entity declarations outright before handing to libxml.
        let prefix = String(data: data.prefix(512), encoding: .utf8)?.lowercased() ?? ""
        if prefix.contains("<!doctype") || prefix.contains("<!entity") {
            throw OoxmlError(message: "XML 包含不安全的文档类型声明")
        }
        self.handler = handler
        let parser = XMLParser(data: data)
        self.parser = parser
        super.init()
        parser.delegate = self
        parser.shouldResolveExternalEntities = false
        parser.externalEntityResolvingPolicy = .never
    }

    static func parse(_ data: Data, _ handler: @escaping (SafeXMLEvent) -> Void) throws {
        let parser = try SafeXMLParser(data: data, handler: handler)
        parser.parser.parse()
        if let failure = parser.failure { throw failure }
        if parser.parser.parserError != nil && parser.failure == nil {
            throw OoxmlError(message: "文件已损坏或格式不受支持")
        }
    }

    func parser(_ parser: XMLParser, didStartElement elementName: String, namespaceURI: String?,
                qualifiedName qName: String?, attributes attributeDict: [String: String] = [:]) {
        depth += 1
        if depth > OfficeParsers.maxXmlDepth {
            failure = OoxmlError(message: "XML 嵌套过深")
            parser.abortParsing()
            return
        }
        let local = elementName.split(separator: ":").last.map(String.init) ?? elementName
        handler(.start(local, attributeDict))
    }

    func parser(_ parser: XMLParser, foundCharacters string: String) {
        if !string.isEmpty { handler(.text(string)) }
    }

    func parser(_ parser: XMLParser, didEndElement elementName: String, namespaceURI: String?, qualifiedName qName: String?) {
        if depth > 0 { depth -= 1 }
        let local = elementName.split(separator: ":").last.map(String.init) ?? elementName
        handler(.end(local))
    }

    func parser(_ parser: XMLParser, foundExternalEntityDeclarationWithName name: String, publicID: String?, systemID: String?) {
        failure = OoxmlError(message: "文档包含不安全的 XML 外部引用")
        parser.abortParsing()
    }

    func parser(_ parser: XMLParser, resolveExternalEntityName name: String, parseMethod: String) -> Data? {
        failure = OoxmlError(message: "文档包含不安全的 XML 外部引用")
        return nil
    }
}

// MARK: - Bounded ZIP reader

final class ZipPackage {
    struct Entry {
        let name: String
        let method: UInt16
        let compressedSize: Int
        let uncompressedSize: Int
        let localHeaderOffset: Int
        let flags: UInt16
    }

    private let bytes: [UInt8]
    private let entries: [String: Entry]
    let totalUncompressed: Int

    init(data: Data, retained: (String) -> Bool) throws {
        let bytes = [UInt8](data)
        self.bytes = bytes
        guard bytes.count >= 22 else { throw OoxmlError(message: "文件已损坏或格式不受支持") }
        guard let eocd = Self.findEOCD(bytes) else { throw OoxmlError(message: "文件已损坏或格式不受支持") }
        let entryCount = Int(Self.le16(bytes, eocd + 10))
        let centralOffset = Int(Self.le32(bytes, eocd + 16))
        guard entryCount <= OfficeParsers.maxEntries else { throw OoxmlError(message: "压缩包条目过多") }
        guard centralOffset >= 0, centralOffset < bytes.count else { throw OoxmlError(message: "文件已损坏或格式不受支持") }
        var parsed: [String: Entry] = [:]
        var offset = centralOffset
        var total = 0
        for _ in 0..<entryCount {
            guard offset + 46 <= bytes.count, Self.le32(bytes, offset) == 0x02014b50 else {
                throw OoxmlError(message: "文件已损坏或格式不受支持")
            }
            let flags = Self.le16(bytes, offset + 8)
            let method = Self.le16(bytes, offset + 10)
            let compressed = Int(Self.le32(bytes, offset + 20))
            let uncompressed = Int(Self.le32(bytes, offset + 24))
            let nameLen = Int(Self.le16(bytes, offset + 28))
            let extraLen = Int(Self.le16(bytes, offset + 30))
            let commentLen = Int(Self.le16(bytes, offset + 32))
            let localOffset = Int(Self.le32(bytes, offset + 42))
            guard offset + 46 + nameLen <= bytes.count else { throw OoxmlError(message: "文件已损坏或格式不受支持") }
            let nameData = Data(bytes[(offset + 46)..<(offset + 46 + nameLen)])
            let rawName = String(data: nameData, encoding: .utf8) ?? String(decoding: nameData, as: UTF8.self)
            offset += 46 + nameLen + extraLen + commentLen
            if rawName.hasSuffix("/") { continue }
            if rawName.contains("..") || rawName.hasPrefix("/") || rawName.contains("\\") || rawName.contains("\0") {
                throw OoxmlError(message: "压缩包包含不安全的文件路径")
            }
            let normalized = rawName.lowercased()
            if flags & 0x1 != 0 { throw OoxmlError(message: "文件已加密或不是有效的 OOXML 文档") }
            if method != 0 && method != 8 { throw OoxmlError(message: "文件已损坏或格式不受支持") }
            if uncompressed > OfficeParsers.maxEntryBytes { throw OoxmlError(message: "解压内容过大") }
            guard compressed >= 0, uncompressed >= 0 else { throw OoxmlError(message: "文件已损坏或格式不受支持") }
            total += uncompressed
            if total > OfficeParsers.maxTotalUnzippedBytes { throw OoxmlError(message: "解压内容过大") }
            if retained(normalized) {
                parsed[normalized] = Entry(name: normalized, method: method, compressedSize: compressed,
                                           uncompressedSize: uncompressed, localHeaderOffset: localOffset, flags: flags)
            }
        }
        self.entries = parsed
        self.totalUncompressed = total
    }

    subscript(name: String) -> Data? {
        guard let entry = entries[name.lowercased()] else { return nil }
        return try? read(entry)
    }

    private func read(_ entry: Entry) throws -> Data {
        let off = entry.localHeaderOffset
        guard off + 30 <= bytes.count, Self.le32(bytes, off) == 0x04034b50 else {
            throw OoxmlError(message: "文件已损坏或格式不受支持")
        }
        let nameLen = Int(Self.le16(bytes, off + 26))
        let extraLen = Int(Self.le16(bytes, off + 28))
        let start = off + 30 + nameLen + extraLen
        let end = start + entry.compressedSize
        guard start >= 0, end <= bytes.count else { throw OoxmlError(message: "文件已损坏或格式不受支持") }
        let compressed = Data(bytes[start..<end])
        if entry.method == 0 {
            guard compressed.count == entry.uncompressedSize || entry.uncompressedSize == 0 else {
                throw OoxmlError(message: "文件已损坏或格式不受支持")
            }
            return compressed
        }
        return try Self.inflate(compressed, expected: entry.uncompressedSize, limit: OfficeParsers.maxEntryBytes)
    }

    private static func inflate(_ data: Data, expected: Int, limit: Int) throws -> Data {
        guard !data.isEmpty else { return Data() }
        let streamPointer = UnsafeMutablePointer<compression_stream>.allocate(capacity: 1)
        defer { streamPointer.deallocate() }
        guard compression_stream_init(streamPointer, COMPRESSION_STREAM_DECODE, COMPRESSION_ZLIB) == COMPRESSION_STATUS_OK else {
            throw OoxmlError(message: "解压内容过大")
        }
        defer { compression_stream_destroy(streamPointer) }
        let bufferSize = 64 * 1024
        let destination = UnsafeMutablePointer<UInt8>.allocate(capacity: bufferSize)
        defer { destination.deallocate() }
        var output = Data()
        output.reserveCapacity(min(max(expected, 1024), limit))
        let ok: Bool = data.withUnsafeBytes { raw in
            guard let base = raw.bindMemory(to: UInt8.self).baseAddress else { return false }
            streamPointer.pointee.src_ptr = base
            streamPointer.pointee.src_size = data.count
            while true {
                streamPointer.pointee.dst_ptr = destination
                streamPointer.pointee.dst_size = bufferSize
                let status = compression_stream_process(streamPointer, Int32(COMPRESSION_STREAM_FINALIZE.rawValue))
                let produced = bufferSize - streamPointer.pointee.dst_size
                if produced > 0 {
                    if output.count + produced > limit { return false }
                    output.append(destination, count: produced)
                }
                if status == COMPRESSION_STATUS_END { return true }
                if status != COMPRESSION_STATUS_OK { return false }
                if produced == 0 && streamPointer.pointee.src_size == 0 { return false }
            }
        }
        guard ok else { throw OoxmlError(message: "解压内容过大") }
        return output
    }

    private static func findEOCD(_ bytes: [UInt8]) -> Int? {
        let minOffset = max(0, bytes.count - 22 - 65535)
        var index = bytes.count - 22
        while index >= minOffset {
            if bytes[index] == 0x50 && bytes[index + 1] == 0x4b && bytes[index + 2] == 0x05 && bytes[index + 3] == 0x06 {
                return index
            }
            index -= 1
        }
        return nil
    }

    private static func le16(_ bytes: [UInt8], _ offset: Int) -> UInt16 {
        UInt16(bytes[offset]) | (UInt16(bytes[offset + 1]) << 8)
    }

    private static func le32(_ bytes: [UInt8], _ offset: Int) -> UInt32 {
        UInt32(bytes[offset]) | (UInt32(bytes[offset + 1]) << 8)
            | (UInt32(bytes[offset + 2]) << 16) | (UInt32(bytes[offset + 3]) << 24)
    }
}

import XCTest
@testable import XgrassChat

final class PreviewTests: XCTestCase {
    func testPreviewClassificationAndLimits() {
        XCTAssertEqual(PreviewKindClassifier.previewKind("a.PNG"), "image")
        XCTAssertEqual(PreviewKindClassifier.previewKind("a.heic"), "image")
        XCTAssertTrue(PreviewKindClassifier.hasImageExtension("IMG.HEIC"))
        XCTAssertTrue(PreviewKindClassifier.hasVideoExtension("clip.MOV"))
        XCTAssertEqual(PreviewKindClassifier.previewKind("a.svg"), "image")
        XCTAssertEqual(PreviewKindClassifier.previewKind("a.md"), "text")
        XCTAssertEqual(PreviewKindClassifier.previewKind("a.docx"), "docx")
        XCTAssertEqual(PreviewKindClassifier.previewKind("a.xlsx"), "xlsx")
        XCTAssertEqual(PreviewKindClassifier.previewKind("a.pptx"), "pptx")
        XCTAssertEqual(PreviewKindClassifier.previewKind("a.pdf"), "pdf")
        XCTAssertEqual(PreviewKindClassifier.previewKind("a.zip"), "archive")
        XCTAssertEqual(PreviewKindClassifier.previewKind("a.rar"), "file")
        XCTAssertEqual(PreviewKindClassifier.previewKind("a.mp4"), "video")
        XCTAssertEqual(PreviewKindClassifier.previewKind("a.mp3"), "audio")
        XCTAssertEqual(PreviewKindClassifier.fencePreviewName("typescript"), "preview.ts")
        XCTAssertEqual(PreviewKindClassifier.fencePreviewName("svg"), "preview.svg")
        XCTAssertEqual(PreviewKindClassifier.fencePreviewName("weird-lang"), "preview.txt")
        XCTAssertEqual(AppConfig.maxDocumentBytes, 64 * 1024 * 1024)
        XCTAssertEqual(AppConfig.maxCueBytes, 16 * 1024 * 1024)
        XCTAssertEqual(PreviewRepository.maxTextChars, 40_000)
        XCTAssertEqual(OfficeParsers.maxXlsxRows, 200)
        XCTAssertEqual(OfficeParsers.maxXlsxCols, 80)
        XCTAssertEqual(OfficeParsers.maxPptxSlides, 300)
    }

    func testHtmlPreviewKeepsScriptsAddsCspAndStorageShim() {
        let source = """
        <html><head><title>snake</title></head><body onload="start()">
        <script>start()</script>
        <canvas id="c"></canvas>
        </body></html>
        """
        let html = HTMLSanitizer.htmlDocument(source)
        XCTAssertTrue(html.contains("<script>start()</script>"))
        XCTAssertTrue(html.contains("onload=\"start()\""))
        XCTAssertTrue(html.contains("localStorage"))
        XCTAssertTrue(html.contains("Content-Security-Policy"))
        XCTAssertTrue(html.contains("script-src 'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval' blob:"))
        XCTAssertTrue(html.contains("connect-src 'none'"))
        XCTAssertTrue(html.contains("default-src 'none'"))
        let shimAt = html.range(of: "localStorage")!.lowerBound
        let gameAt = html.range(of: "<script>start()")!.lowerBound
        XCTAssertLessThan(shimAt, gameAt)
        let fragment = HTMLSanitizer.htmlDocument("<script>boot()</script><div>hi</div>")
        XCTAssertTrue(fragment.contains("<script>boot()</script>"))
        XCTAssertTrue(fragment.contains("<head"))
        let noHead = HTMLSanitizer.htmlDocument("<html><body><script>run()</script></body></html>")
        XCTAssertTrue(noHead.contains("<head"))
        XCTAssertTrue(noHead.contains("<script>run()</script>"))
    }

    func testSvgPreviewStripsScriptsAndKeepsMarkup() {
        let svg = HTMLSanitizer.svgDocument("<svg onload='x'><script>bad()</script><circle r='4'/></svg>")
        XCTAssertFalse(svg.lowercased().contains("<script"))
        XCTAssertFalse(svg.lowercased().contains("onload"))
        XCTAssertTrue(svg.contains("<circle"))
        XCTAssertTrue(svg.contains("Content-Security-Policy"))
        XCTAssertTrue(svg.contains("script-src 'none'"))
    }

    func testPreviewSandboxAllowsOnlyIsolatedUrls() {
        XCTAssertTrue(PreviewSandbox.isAllowedURLString("about:blank"))
        XCTAssertTrue(PreviewSandbox.isAllowedURLString("about:srcdoc"))
        XCTAssertTrue(PreviewSandbox.isAllowedURLString("data:text/html,<h1>Hi</h1>"))
        XCTAssertTrue(PreviewSandbox.isAllowedURLString("DATA:image/svg+xml,<svg/>"))
        XCTAssertTrue(PreviewSandbox.isAllowedURLString("blob:https://xgrass-html-preview.invalid/abc"))
        XCTAssertTrue(PreviewSandbox.isAllowedURL(PreviewSandbox.baseURL))
        XCTAssertTrue(PreviewSandbox.isAllowedURLString("https://xgrass-html-preview.invalid"))
        XCTAssertTrue(PreviewSandbox.isAllowedURLString("https://xgrass-html-preview.invalid/#top"))
        XCTAssertFalse(PreviewSandbox.isAllowedURLString("https://xgrass-html-preview.invalid/evil.js"))
        XCTAssertFalse(PreviewSandbox.isAllowedURLString("https://example.com"))
        XCTAssertFalse(PreviewSandbox.isAllowedURLString("javascript:alert(1)"))
        XCTAssertFalse(PreviewSandbox.isAllowedURLString("file:///etc/passwd"))
        XCTAssertFalse(PreviewSandbox.isAllowedURLString(""))
        XCTAssertFalse(PreviewSandbox.isAllowedURL(nil))
        let withHead = "<!doctype html><html><head><title>x</title></head><body></body></html>"
        let shimmed = PreviewSandbox.withStorageShim(withHead)
        XCTAssertTrue(shimmed.contains("localStorage"))
        XCTAssertTrue(shimmed.contains("<head><style>"))
        XCTAssertTrue(shimmed.contains("<title>x</title>"))
    }

    func testLocalTextTruncationAndInlineSvgFenceBehavior() async throws {
        let store = MemorySecureStore()
        let manager = await MainActor.run { NodeSessionManager() }
        let repo = await MainActor.run { PreviewRepository(nodeManager: manager, store: store) }
        let preview = try await repo.prepare(.inlineText(displayName: "notes.md", text: String(repeating: "a", count: 40_010), mime: "text/plain"))
        XCTAssertEqual(preview.kind, "text")
        XCTAssertEqual(preview.inlineText?.count, 40_000)
        XCTAssertTrue(preview.truncatedText)
        let svgFence = try await repo.prepare(.inlineText(displayName: "preview.svg", text: "<svg></svg>", mime: "text/plain"))
        XCTAssertEqual(svgFence.kind, "text")
        XCTAssertEqual(svgFence.inlineText, "<svg></svg>")
        XCTAssertFalse(svgFence.truncatedText)
        let local = PendingAttachment(name: "hello.txt", data: Data("hi world".utf8), mime: "text/plain")
        let localPreview = try await repo.prepare(.localFile(local))
        XCTAssertEqual(localPreview.kind, "text")
        XCTAssertEqual(localPreview.inlineText, "hi world")
        let local2 = PendingAttachment(name: "note.md", data: Data(("# Title\n\n```swift\nlet a = 1\n```").utf8), mime: nil)
        let mdPreview = try await repo.prepare(.localFile(local2))
        XCTAssertEqual(mdPreview.kind, "text")
        let blocks = MarkdownBlocks.parse(mdPreview.inlineText ?? "")
        XCTAssertEqual(blocks.count, 2)
        XCTAssertEqual(blocks[0], .heading(1, "Title"))
        XCTAssertEqual(blocks[1], .code(lang: "swift", text: "let a = 1"))
        let cols = MarkdownBlocks.parse("| A | B |\n|---|---|\n| 1 | 2 |")
        XCTAssertEqual(cols, [.table([["A", "B"], ["1", "2"]])])
    }

    func testDocxParserExtractsStructuredBlocksFromRestrictedZip() throws {
        let xml = """
        <?xml version="1.0" encoding="UTF-8"?>
        <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:body>
            <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>标题一</w:t></w:r></w:p>
            <w:p><w:r><w:t>普通段落</w:t></w:r></w:p>
            <w:tbl>
              <w:tr><w:tc><w:p><w:r><w:t>A1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B1</w:t></w:r></w:p></w:tc></w:tr>
              <w:tr><w:tc><w:p><w:r><w:t>A2</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B2</w:t></w:r></w:p></w:tc></w:tr>
            </w:tbl>
          </w:body>
        </w:document>
        """
        let zip = makeStoredZip([("word/document.xml", Data(xml.utf8))])
        let parsed = try OfficeParsers.parseDocx(zip)
        let expected: [DocxBlock] = [
            .heading(1, "标题一"),
            .paragraph("普通段落"),
            .table([["A1", "B1"], ["A2", "B2"]]),
        ]
        XCTAssertEqual(parsed.blocks, expected)
    }

    func testXlsxParserReadsSharedStringsAndClampsDimensions() throws {
        let workbook = """
        <workbook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
          <sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets>
        </workbook>
        """
        let rels = """
        <Relationships><Relationship Id="rId1" Type="worksheet" Target="worksheets/sheet1.xml"/></Relationships>
        """
        let shared = """
        <sst><si><t>Name</t></si><si><t>Value</t></si><si><t>Alice</t></si></sst>
        """
        let sheet = """
        <worksheet><sheetData>
          <row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row>
          <row r="2"><c r="A2" t="s"><v>2</v></c><c r="B2"><v>42</v></c></row>
        </sheetData></worksheet>
        """
        let zip = makeStoredZip([
            ("xl/workbook.xml", Data(workbook.utf8)),
            ("xl/_rels/workbook.xml.rels", Data(rels.utf8)),
            ("xl/sharedStrings.xml", Data(shared.utf8)),
            ("xl/worksheets/sheet1.xml", Data(sheet.utf8)),
        ])
        let parsed = try OfficeParsers.parseXlsx(zip)
        XCTAssertEqual(parsed.sheets.count, 1)
        XCTAssertEqual(parsed.sheets[0].name, "Sheet1")
        XCTAssertEqual(parsed.sheets[0].rows, [["Name", "Value"], ["Alice", "42"]])
        XCTAssertFalse(parsed.sheets[0].truncatedRows)
    }

    func testPptxParserReadsSlideText() throws {
        let presentation = """
        <p:presentation xmlns:p="p" xmlns:r="r"><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst></p:presentation>
        """
        let rels = """
        <Relationships><Relationship Id="rId1" Type="slide" Target="slides/slide1.xml"/></Relationships>
        """
        let slide = """
        <p:sld xmlns:p="p"><p:cSld><p:spTree>
          <p:sp><p:txBody><p:p><p:r><p:t>Hello Slide</p:t></p:r></p:p><p:p><p:r><p:t>Second line</p:t></p:r></p:p></p:txBody></p:sp>
        </p:spTree></p:cSld></p:sld>
        """
        let zip = makeStoredZip([
            ("ppt/presentation.xml", Data(presentation.utf8)),
            ("ppt/_rels/presentation.xml.rels", Data(rels.utf8)),
            ("ppt/slides/slide1.xml", Data(slide.utf8)),
        ])
        let parsed = try OfficeParsers.parsePptx(zip)
        XCTAssertEqual(parsed.slides.count, 1)
        XCTAssertEqual(parsed.slides[0].title, "Hello Slide")
        XCTAssertEqual(parsed.slides[0].paragraphs, ["Hello Slide", "Second line"])
    }

    func testOoxmlRejectsUnsafePathsInvalidZipAndDoctype() {
        XCTAssertThrowsError(try OfficeParsers.parseDocx(Data("not a zip".utf8)))
        let doctype = Data("<!DOCTYPE x [<!ENTITY e SYSTEM 'file:///etc/passwd'>]><document/>".utf8)
        XCTAssertThrowsError(try OfficeParsers.parseDocx(makeStoredZip([("word/document.xml", doctype)])))
        XCTAssertThrowsError(try OfficeParsers.parseDocx(makeStoredZip([("../evil.xml", Data("<x/>".utf8))])))
    }

    func testLightboxPinchFollowsFingerSpanRatio() {
        // Fingers start 80pt apart and move to 160pt → 2×, not back to 1×.
        XCTAssertEqual(
            ImageLightboxGestures.scaleForPinch(base: 1, currentDistance: 160, startDistance: 80),
            2
        )
        // A new pinch from that 2×, 100pt → 150pt → 3× of the original.
        XCTAssertEqual(
            ImageLightboxGestures.scaleForPinch(base: 2, currentDistance: 150, startDistance: 100),
            3
        )
        XCTAssertEqual(
            ImageLightboxGestures.scaleForPinch(base: 1, currentDistance: 40, startDistance: 80),
            0.5
        )
        XCTAssertEqual(ImageLightboxGestures.clampScale(32), 16)
        XCTAssertEqual(ImageLightboxGestures.clampScale(0.2), 0.2)
        XCTAssertEqual(ImageLightboxGestures.clampScale(0.01), 0.1)
    }

    func testLightboxPanAddsFingerTravelToCurrentOffset() {
        let first = ImageLightboxGestures.liveOffset(
            base: .zero,
            translation: CGSize(width: 40, height: -10)
        )
        let second = ImageLightboxGestures.liveOffset(
            base: first,
            translation: CGSize(width: 15, height: 5)
        )
        XCTAssertEqual(second.width, 55)
        XCTAssertEqual(second.height, -5)
    }

    func testLightboxFitUsesTheFullStage() {
        let fit = ImageLightboxGestures.fittedSize(
            CGSize(width: 4000, height: 2000),
            in: CGSize(width: 1600, height: 900)
        )
        XCTAssertEqual(fit.width, 1600, accuracy: 0.5)
        XCTAssertEqual(fit.height, 800, accuracy: 0.5)
        let small = ImageLightboxGestures.fittedSize(
            CGSize(width: 800, height: 600),
            in: CGSize(width: 1600, height: 900)
        )
        XCTAssertEqual(small.width, 1200, accuracy: 0.5)
        XCTAssertEqual(small.height, 900, accuracy: 0.5)
    }

    // MARK: - Stored ZIP fixture builder (no compression, no CRC validation by design)

    private func makeStoredZip(_ entries: [(String, Data)]) -> Data {
        var output = Data()
        var central = Data()
        func u16(_ v: Int) { output.append(contentsOf: [UInt8(v & 0xFF), UInt8((v >> 8) & 0xFF)]) }
        func u32(_ v: Int) { output.append(contentsOf: [UInt8(v & 0xFF), UInt8((v >> 8) & 0xFF), UInt8((v >> 16) & 0xFF), UInt8((v >> 24) & 0xFF)]) }
        func cu16(_ v: Int) { central.append(contentsOf: [UInt8(v & 0xFF), UInt8((v >> 8) & 0xFF)]) }
        func cu32(_ v: Int) { central.append(contentsOf: [UInt8(v & 0xFF), UInt8((v >> 8) & 0xFF), UInt8((v >> 16) & 0xFF), UInt8((v >> 24) & 0xFF)]) }
        for (name, data) in entries {
            let nameBytes = [UInt8](name.utf8)
            let offset = output.count
            u32(0x04034b50); u16(20); u16(0); u16(0); u16(0); u16(0)
            u32(0); u32(data.count); u32(data.count); u16(nameBytes.count); u16(0)
            output.append(contentsOf: nameBytes)
            output.append(data)
            cu32(0x02014b50); cu16(20); cu16(20); cu16(0); cu16(0); cu16(0); cu16(0)
            cu32(0); cu32(data.count); cu32(data.count); cu16(nameBytes.count); cu16(0); cu16(0)
            cu16(0); cu16(0); cu32(0); cu32(offset)
            central.append(contentsOf: nameBytes)
        }
        let centralOffset = output.count
        output.append(central)
        u32(0x06054b50); u16(0); u16(0); u16(entries.count); u16(entries.count)
        u32(central.count); u32(centralOffset); u16(0)
        return output
    }
}

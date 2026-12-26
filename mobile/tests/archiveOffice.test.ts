import {
  ZipError,
  createStoredZip,
  isUnsafeArchivePath,
  listLocalZip,
  openZip,
  parseRemoteArchiveList,
} from '../src/core/archive';
import { utf8Encode } from '../src/core/bytes';
import { parseDocx, parsePptx, parseXlsx } from '../src/core/office';

const enc = (value: string) => utf8Encode(value);
const zip = (files: Array<[string, string | Uint8Array]>) =>
  createStoredZip(
    files.map(([name, data]) => ({
      name,
      data: typeof data === 'string' ? enc(data) : data,
    })),
  );

describe('zip archive reader', () => {
  test('reads stored files, directories and unsafe paths', () => {
    const bytes = zip([
      ['docs/', ''],
      ['docs/readme.md', '# Hello'],
      ['../escape.txt', 'bad'],
      ['/abs.txt', 'bad2'],
    ]);
    const archive = openZip(bytes);
    expect(archive.entries.map(e => e.name)).toEqual(['docs/', 'docs/readme.md', '../escape.txt', '/abs.txt']);
    expect(archive.entries[0].directory).toBe(true);
    expect(archive.entries[2].unsafe).toBe(true);
    expect(archive.text('docs/readme.md')).toBe('# Hello');
    expect(() => archive.read('../escape.txt')).toThrow(ZipError);
    expect(isUnsafeArchivePath('a/../b')).toBe(true);
    expect(isUnsafeArchivePath('/a')).toBe(true);
    expect(isUnsafeArchivePath('C:\\a')).toBe(true);
    expect(isUnsafeArchivePath('ok/file.txt')).toBe(false);
    const listing = listLocalZip(bytes);
    expect(listing.format).toBe('zip');
    expect(listing.entries).toHaveLength(4);
    expect(listing.error).toBeUndefined();
  });

  test('rejects truncated/corrupt zips and parses remote metadata', () => {
    expect(() => openZip(new Uint8Array())).toThrow(ZipError);
    expect(() => openZip(new Uint8Array([1, 2, 3, 4]))).toThrow(ZipError);
    expect(listLocalZip(new Uint8Array([1, 2, 3, 4]))).toMatchObject({ error: 'corrupt' });
    const remote = parseRemoteArchiveList({
      format: 'tar',
      entries: [{ name: 'a.txt', size: 12, compressedSize: 8, directory: false, unsafe: true, symlink: false }],
      truncated: true,
      encrypted: false,
    });
    expect(remote.format).toBe('tar');
    expect(remote.entries[0].unsafe).toBe(true);
    expect(remote.truncated).toBe(true);
  });
});

describe('office parsers', () => {
  test('parses DOCX headings, paragraphs, lists, tables, images and ignores external rels', () => {
    const png = Uint8Array.from([137, 80, 78, 71, 1, 2, 3]);
    const documentXml = `<?xml version="1.0"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
<w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Title &amp; One</w:t></w:r></w:p>
<w:p><w:r><w:t>Hello </w:t></w:r><w:r><w:t>world</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Item A</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Item B</w:t></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>H1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>H2</w:t></w:r></w:p></w:tc></w:tr>
<w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:p><w:r><w:t>After</w:t></w:r><w:r><w:drawing><a:blip r:embed="rId5"/></w:drawing></w:r></w:p>
</w:body></w:document>`;
    const rels = `<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId5" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.png"/>
<Relationship Id="rId6" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.test/x" TargetMode="External"/>
</Relationships>`;
    const bytes = zip([
      ['word/document.xml', documentXml],
      ['word/_rels/document.xml.rels', rels],
      ['word/media/image1.png', png],
    ]);
    const parsed = parseDocx(bytes);
    expect(parsed.blocks).toContainEqual({ kind: 'heading', level: 1, text: 'Title & One' });
    expect(parsed.blocks).toContainEqual({ kind: 'paragraph', text: 'Hello world' });
    expect(parsed.blocks).toContainEqual({ kind: 'list', ordered: true, items: ['Item A', 'Item B'] });
    expect(parsed.blocks).toContainEqual({ kind: 'table', rows: [['H1', 'H2'], ['A', 'B']] });
    expect(parsed.blocks.some(b => b.kind === 'image' && b.mime === 'image/png' && b.name === 'image1.png')).toBe(true);
    expect(() => parseDocx(zip([['word/other.xml', 'x']]))).toThrow();
  });

  test('parses XLSX sheets, shared strings, inline strings, booleans, dates, formulas and truncation', () => {
    const rows: string[] = [];
    rows.push(
      '<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><t>Num</t></is></c><c r="C1"><v>10</v></c></row>',
      '<row r="2"><c r="A2" t="s"><v>1</v></c><c r="B2" s="1"><v>45292</v></c><c r="C2"><f>B1*2</f><v>20</v></c></row>',
      '<row r="3"><c r="A3" t="b"><v>1</v></c><c r="B3" t="e"><v>#DIV/0!</v></c></row>',
    );
    for (let r = 4; r <= 205; r++) {
      rows.push(`<row r="${r}"><c r="A${r}"><v>${r}</v></c></row>`);
    }
    const workbook = `<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>`;
    const rels = `<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="worksheet" Target="worksheets/sheet1.xml"/></Relationships>`;
    const shared = `<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><t>Name</t></si><si><t>日期</t></si></sst>`;
    const styles = `<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cellXfs><xf numFmtId="0"/><xf numFmtId="14"/></cellXfs></styleSheet>`;
    const sheet = `<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>${rows.join('')}</sheetData></worksheet>`;
    const bytes = zip([
      ['xl/workbook.xml', workbook],
      ['xl/_rels/workbook.xml.rels', rels],
      ['xl/sharedStrings.xml', shared],
      ['xl/styles.xml', styles],
      ['xl/worksheets/sheet1.xml', sheet],
    ]);
    const parsed = parseXlsx(bytes);
    expect(parsed.sheets).toHaveLength(1);
    const s = parsed.sheets[0];
    expect(s.name).toBe('Data');
    expect(s.rows).toHaveLength(200);
    expect(s.truncated).toBe(true);
    expect(s.rows[0].cells).toEqual([
      { col: 1, value: 'Name' },
      { col: 2, value: 'Num' },
      { col: 3, value: '10' },
    ]);
    expect(s.rows[1].cells[0].value).toBe('日期');
    expect(s.rows[1].cells[1].value).toMatch(/^2024-01-0/);
    expect(s.rows[1].cells[2].value).toBe('20');
    expect(s.rows[2].cells).toEqual([
      { col: 1, value: 'TRUE' },
      { col: 2, value: '#DIV/0!' },
    ]);
  });

  test('parses PPTX slide order, text, images and caps per-slide images', () => {
    const png = Uint8Array.from([137, 80, 78, 71, 9]);
    const presentation = `<?xml version="1.0"?><p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldIdLst><p:sldId id="256" r:id="rId2"/><p:sldId id="257" r:id="rId1"/></p:sldIdLst></p:presentation>`;
    const presRels = `<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="slide" Target="slides/slide1.xml"/><Relationship Id="rId2" Type="slide" Target="slides/slide2.xml"/></Relationships>`;
    const slide1 = `<?xml version="1.0"?><p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>Second</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>`;
    const slide2 = `<?xml version="1.0"?><p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>First &amp; One</a:t></a:r></a:p></p:txBody></p:sp><p:pic><p:blipFill><a:blip r:embed="rId5"/></p:blipFill></p:pic></p:spTree></p:cSld></p:sld>`;
    const slide2Rels = `<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId5" Type="image" Target="../media/image1.png"/></Relationships>`;
    const bytes = zip([
      ['ppt/presentation.xml', presentation],
      ['ppt/_rels/presentation.xml.rels', presRels],
      ['ppt/slides/slide1.xml', slide1],
      ['ppt/slides/slide2.xml', slide2],
      ['ppt/slides/_rels/slide2.xml.rels', slide2Rels],
      ['ppt/media/image1.png', png],
    ]);
    const parsed = parsePptx(bytes);
    expect(parsed.slides).toHaveLength(2);
    expect(parsed.slides[0].page).toBe(1);
    expect(parsed.slides[0].texts).toEqual(['First & One']);
    expect(parsed.slides[0].images).toHaveLength(1);
    expect(parsed.slides[0].images[0].mime).toBe('image/png');
    expect(parsed.slides[1].texts).toEqual(['Second']);
    expect(() => parsePptx(zip([['ppt/other.xml', 'x']]))).toThrow();
  });
});

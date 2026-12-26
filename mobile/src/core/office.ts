import { bytesToBase64 } from './bytes';
import { openZip, ZipArchive, ZipError } from './archive';
import { MAX_PPTX_IMAGES_PER_SLIDE, MAX_PPTX_SLIDES, MAX_XLSX_COLS, MAX_XLSX_ROWS } from './previewKind';

export class OfficeError extends Error {
  code: 'corrupt' | 'unsupported' | 'too_large' | 'empty';
  constructor(code: OfficeError['code'], message?: string) {
    super(message ?? code);
    this.name = 'OfficeError';
    this.code = code;
  }
}

function decodeXml(text: string): string {
  return text
    .replace(/&#x([0-9a-fA-F]+);/g, (_, hex) => {
      const cp = Number.parseInt(hex, 16);
      return Number.isFinite(cp) && cp > 0 && cp <= 0x10ffff ? String.fromCodePoint(cp) : '';
    })
    .replace(/&#(\d+);/g, (_, dec) => {
      const cp = Number.parseInt(dec, 10);
      return Number.isFinite(cp) && cp > 0 && cp <= 0x10ffff ? String.fromCodePoint(cp) : '';
    })
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'")
    .replace(/&amp;/g, '&');
}

export function parseXmlAttributes(raw: string): Record<string, string> {
  const attrs: Record<string, string> = {};
  const re = /([A-Za-z_][\w:.-]*)\s*=\s*("([^"]*)"|'([^']*)')/g;
  let match: RegExpExecArray | null;
  while ((match = re.exec(raw))) {
    attrs[match[1]] = decodeXml(match[3] ?? match[4] ?? '');
  }
  return attrs;
}

/** Return inner contents of elements with the given local (prefixed) name, nested-aware. */
export function findElementBodies(xml: string, tag: string): Array<{ attrs: string; body: string }> {
  const results: Array<{ attrs: string; body: string }> = [];
  const openRe = new RegExp(`<${tag}(?=[\\s>/])`, 'g');
  let match: RegExpExecArray | null;
  while ((match = openRe.exec(xml))) {
    const start = match.index;
    const tagEnd = xml.indexOf('>', start);
    if (tagEnd < 0) break;
    const selfClosing = xml[tagEnd - 1] === '/';
    const attrs = xml.slice(start + tag.length + 1, selfClosing ? tagEnd - 1 : tagEnd);
    if (selfClosing) {
      results.push({ attrs, body: '' });
      openRe.lastIndex = tagEnd + 1;
      continue;
    }
    let depth = 1;
    const tokenRe = new RegExp(`<(/?)${tag}(?=[\\s>/])[^>]*?(/?)>`, 'g');
    tokenRe.lastIndex = tagEnd + 1;
    let closeStart = -1;
    let closeEnd = -1;
    let token: RegExpExecArray | null;
    while ((token = tokenRe.exec(xml))) {
      const closing = token[1] === '/';
      const self = token[2] === '/';
      if (closing) {
        depth -= 1;
        if (depth === 0) {
          closeStart = token.index;
          closeEnd = token.index + token[0].length;
          break;
        }
      } else if (!self) {
        depth += 1;
      }
    }
    if (closeStart < 0) break;
    results.push({
      attrs,
      body: xml.slice(tagEnd + 1, closeStart),
    });
    openRe.lastIndex = closeEnd;
  }
  return results;
}

function normalizeZipTarget(baseDir: string, target: string): string {
  let value = target.replace(/\\/g, '/');
  if (value.startsWith('/')) value = value.slice(1);
  else {
    const parts = (baseDir ? `${baseDir}/` : '').split('/').filter(Boolean);
    for (const segment of value.split('/')) {
      if (segment === '..') parts.pop();
      else if (segment && segment !== '.') parts.push(segment);
    }
    value = parts.join('/');
  }
  return value;
}

function readRels(zip: ZipArchive, path: string, baseDir: string): Record<string, { target: string; external: boolean }> {
  const text = zip.text(path);
  const out: Record<string, { target: string; external: boolean }> = {};
  if (!text) return out;
  for (const { attrs } of findElementBodies(text, 'Relationship')) {
    const a = parseXmlAttributes(attrs);
    if (!a.Id) continue;
    out[a.Id] = {
      target: normalizeZipTarget(baseDir, a.Target ?? ''),
      external: (a.TargetMode ?? '').toLowerCase() === 'external',
    };
  }
  return out;
}

function zipOrThrow(bytes: Uint8Array): ZipArchive {
  try {
    return openZip(bytes);
  } catch (error) {
    if (error instanceof ZipError) {
      throw new OfficeError(error.code === 'empty' ? 'empty' : error.code === 'too_large' ? 'too_large' : 'corrupt');
    }
    throw new OfficeError('corrupt');
  }
}

function imageMime(name: string): string {
  const ext = name.toLowerCase().slice(name.lastIndexOf('.') + 1);
  if (ext === 'png') return 'image/png';
  if (ext === 'jpg' || ext === 'jpeg') return 'image/jpeg';
  if (ext === 'gif') return 'image/gif';
  if (ext === 'webp') return 'image/webp';
  if (ext === 'bmp') return 'image/bmp';
  if (ext === 'svg') return 'image/svg+xml';
  return 'application/octet-stream';
}

// ----------------------------------------------------------------- DOCX

export type DocxBlock =
  | { kind: 'heading'; level: number; text: string }
  | { kind: 'paragraph'; text: string }
  | { kind: 'list'; ordered: boolean; items: string[] }
  | { kind: 'table'; rows: string[][] }
  | { kind: 'image'; name: string; mime: string; base64: string };

export interface ParsedDocx {
  blocks: DocxBlock[];
}

function extractWordText(xml: string): string {
  let out = '';
  const tokenRe = /<w:(t|tab|br|cr)(?:\s[^>]*)?>([\s\S]*?)<\/w:\1>|<w:(tab|br|cr)\s*\/>/g;
  let match: RegExpExecArray | null;
  while ((match = tokenRe.exec(xml))) {
    if (match[1] === 't') out += decodeXml(match[2]);
    else if (match[1] === 'tab' || match[3] === 'tab') out += '\t';
    else out += '\n';
  }
  return out;
}

function docxParagraphStyle(pXml: string): { heading: number | null; list: boolean; ordered: boolean } {
  const pPr = findElementBodies(pXml, 'w:pPr')[0]?.body ?? '';
  const styleBody = findElementBodies(pPr, 'w:pStyle')[0]?.attrs ?? '';
  const styleAttrs = parseXmlAttributes(styleBody);
  const styleVal = styleAttrs['w:val'] ?? styleAttrs.val ?? '';
  let heading: number | null = null;
  const headingMatch = /heading\s*([1-6])/i.exec(styleVal);
  if (headingMatch) heading = Number(headingMatch[1]);
  else if (/^title$/i.test(styleVal)) heading = 1;
  const numPr = findElementBodies(pPr, 'w:numPr')[0];
  let list = false;
  const ordered = true;
  if (numPr) {
    list = true;
    const ilvl = findElementBodies(numPr.body, 'w:numId')[0]?.attrs ?? '';
    const numId = parseXmlAttributes(ilvl)['w:val'] ?? parseXmlAttributes(ilvl).val;
    // numId 0 disables numbering. Otherwise keep ordered as a readable default;
    // Word bullet definitions are not decoded, so bullet glyphs render as lists.
    if (numId === '0') list = false;
  }
  return { heading, list, ordered };
}

export function parseDocx(bytes: Uint8Array): ParsedDocx {
  const zip = zipOrThrow(bytes);
  const documentXml = zip.text('word/document.xml');
  if (!documentXml) throw new OfficeError('corrupt', 'missing word/document.xml');
  const rels = readRels(zip, 'word/_rels/document.xml.rels', 'word');
  const bodyMatch = /<w:body\b[^>]*>([\s\S]*)<\/w:body>/.exec(documentXml);
  const body = bodyMatch ? bodyMatch[1] : documentXml;
  const blocks: DocxBlock[] = [];
  let listBuffer: { ordered: boolean; items: string[] } | null = null;
  const flushList = () => {
    if (listBuffer) {
      blocks.push({ kind: 'list', ordered: listBuffer.ordered, items: listBuffer.items });
      listBuffer = null;
    }
  };
  const addImages = (xml: string) => {
    for (const { attrs } of findElementBodies(xml, 'a:blip')) {
      const id = parseXmlAttributes(attrs)['r:embed'] ?? parseXmlAttributes(attrs).embed;
      if (!id) continue;
      const rel = rels[id];
      if (!rel || rel.external) continue;
      const data = zip.read(rel.target);
      if (!data) continue;
      const name = rel.target.split('/').pop() ?? 'image';
      blocks.push({
        kind: 'image',
        name,
        mime: imageMime(name),
        base64: bytesToBase64(data),
      });
    }
  };
  // Walk top-level paragraphs and tables in document order.
  const topRe = /<w:p(?=[\s>/])|<w:tbl(?=[\s>/])|<w:sdt(?=[\s>/])/g;
  let lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = topRe.exec(body))) {
    if (match.index < lastIndex) continue;
    const tag = match[0].startsWith('<w:tbl')
      ? 'w:tbl'
      : match[0].startsWith('<w:sdt')
        ? 'w:sdt'
        : 'w:p';
    const [element] = findElementBodies(body.slice(match.index), tag);
    if (!element) continue;
    if (tag === 'w:sdt') {
      const inner = element.body;
      const p = findElementBodies(inner, 'w:p')[0];
      if (p) {
        const text = extractWordText(p.body);
        if (text.trim()) {
          flushList();
          blocks.push({ kind: 'paragraph', text });
        }
      }
    } else if (tag === 'w:tbl') {
      flushList();
      const rows: string[][] = [];
      for (const row of findElementBodies(element.body, 'w:tr')) {
        const cells: string[] = [];
        for (const cell of findElementBodies(row.body, 'w:tc')) {
          const paras = findElementBodies(cell.body, 'w:p')
            .map(p => extractWordText(p.body))
            .filter(text => text.trim().length > 0);
          cells.push(paras.join('\n'));
        }
        if (cells.length) rows.push(cells);
      }
      if (rows.length) blocks.push({ kind: 'table', rows });
    } else {
      const text = extractWordText(element.body);
      const style = docxParagraphStyle(element.body);
      if (style.list && text.trim()) {
        if (!listBuffer) listBuffer = { ordered: style.ordered, items: [] };
        listBuffer.items.push(text);
      } else {
        flushList();
        if (style.heading && text.trim()) {
          blocks.push({ kind: 'heading', level: style.heading, text });
        } else if (text.trim()) {
          blocks.push({ kind: 'paragraph', text });
        }
      }
      addImages(element.body);
    }
    lastIndex = match.index + element.body.length;
    topRe.lastIndex = lastIndex;
  }
  flushList();
  return { blocks };
}

// ----------------------------------------------------------------- XLSX

export interface XlsxCell {
  col: number;
  value: string;
}

export interface XlsxRow {
  rowNumber: number;
  cells: XlsxCell[];
}

export interface XlsxSheet {
  name: string;
  rows: XlsxRow[];
  maxCol: number;
  truncated: boolean;
}

export interface ParsedXlsx {
  sheets: XlsxSheet[];
}

function columnToIndex(letters: string): number {
  let index = 0;
  for (const ch of letters.toUpperCase()) {
    if (ch < 'A' || ch > 'Z') break;
    index = index * 26 + (ch.charCodeAt(0) - 64);
  }
  return index;
}

function indexToColumn(index: number): string {
  let n = index;
  let out = '';
  while (n > 0) {
    n -= 1;
    out = String.fromCharCode(65 + (n % 26)) + out;
    n = Math.floor(n / 26);
  }
  return out || 'A';
}

function isDateStyle(styleIndex: number, cellXfs: number[], dateFormats: Set<number>, customDateFormats: Map<number, string>): boolean {
  if (styleIndex < 0 || styleIndex >= cellXfs.length) return false;
  const numFmtId = cellXfs[styleIndex];
  if (dateFormats.has(numFmtId)) return true;
  const custom = customDateFormats.get(numFmtId);
  if (!custom) return false;
  const stripped = custom
    .replace(/"[^"]*"/g, '')
    .replace(/\[[^\]]*\]/g, '')
    .replace(/\\./g, '');
  return /[ymdhs]/i.test(stripped) && !/^general$/i.test(stripped);
}

function excelSerialToDate(serial: number): string {
  // Excel 1900 date system (with the intentional 1900 leap-year bug).
  const millis = Math.round((serial - 25569) * 86400 * 1000);
  const date = new Date(millis);
  if (Number.isNaN(date.getTime())) return String(serial);
  const iso = date.toISOString();
  const hasTime = Math.abs(serial - Math.floor(serial)) > 1e-9;
  return hasTime ? iso.slice(0, 19).replace('T', ' ') : iso.slice(0, 10);
}

export function parseXlsx(bytes: Uint8Array): ParsedXlsx {
  const zip = zipOrThrow(bytes);
  const workbook = zip.text('xl/workbook.xml');
  if (!workbook) throw new OfficeError('corrupt', 'missing xl/workbook.xml');
  const rels = readRels(zip, 'xl/_rels/workbook.xml.rels', 'xl');
  const sheetTags = [
    ...findElementBodies(workbook, 'sheet'),
  ].map(({ attrs }) => parseXmlAttributes(attrs));

  const sharedStrings: string[] = [];
  const sharedXml = zip.text('xl/sharedStrings.xml');
  if (sharedXml) {
    for (const { body } of findElementBodies(sharedXml, 'si')) {
      const text = findElementBodies(body, 't')
        .map(t => decodeXml(t.body))
        .join('');
      sharedStrings.push(text);
    }
  }

  const dateFormats = new Set<number>([14, 15, 16, 17, 18, 19, 20, 21, 22, 45, 46, 47]);
  const customDateFormats = new Map<number, string>();
  const cellXfs: number[] = [];
  const stylesXml = zip.text('xl/styles.xml');
  if (stylesXml) {
    const numFmtsBody = findElementBodies(stylesXml, 'numFmts')[0]?.body ?? '';
    for (const { attrs } of findElementBodies(numFmtsBody, 'numFmt')) {
      const a = parseXmlAttributes(attrs);
      const id = Number(a.numFmtId);
      if (Number.isFinite(id)) customDateFormats.set(id, a.formatCode ?? '');
    }
    const cellXfsBody = findElementBodies(stylesXml, 'cellXfs')[0]?.body ?? '';
    for (const { attrs } of findElementBodies(cellXfsBody, 'xf')) {
      const a = parseXmlAttributes(attrs);
      const id = Number(a.numFmtId);
      cellXfs.push(Number.isFinite(id) ? id : 0);
    }
  }

  const sheets: XlsxSheet[] = [];
  for (const sheet of sheetTags) {
    const name = sheet.name ?? 'Sheet';
    const rid = sheet['r:id'] ?? sheet.id ?? '';
    const rel = rels[rid];
    if (!rel || rel.external) continue;
    let xml = zip.text(rel.target);
    if (!xml) {
      // Some writers omit leading xl/ path differences.
      xml = zip.text(`xl/${rel.target.replace(/^xl\//, '')}`);
    }
    if (!xml) continue;
    const rows: XlsxRow[] = [];
    let maxCol = 0;
    let truncated = false;
    const rowElements = findElementBodies(xml, 'row');
    let rowIndex = 0;
    for (const rowEl of rowElements) {
      rowIndex += 1;
      const rowAttrs = parseXmlAttributes(rowEl.attrs);
      const rowNumber = Number(rowAttrs.r) || rowIndex;
      if (rows.length >= MAX_XLSX_ROWS) {
        truncated = true;
        break;
      }
      const cells: XlsxCell[] = [];
      for (const cellEl of findElementBodies(rowEl.body, 'c')) {
        const a = parseXmlAttributes(cellEl.attrs);
        if (!a.r) continue;
        const colLetters = /^[A-Za-z]+/.exec(a.r)?.[0] ?? 'A';
        const col = columnToIndex(colLetters);
        if (col > MAX_XLSX_COLS) {
          truncated = true;
          continue;
        }
        const type = a.t ?? '';
        const styleIndex = Number(a.s ?? '-1');
        let rawValue = '';
        const v = findElementBodies(cellEl.body, 'v')[0]?.body ?? '';
        if (type === 'inlineStr') {
          rawValue = findElementBodies(cellEl.body, 'is')[0]
            ? findElementBodies(findElementBodies(cellEl.body, 'is')[0].body, 't')
                .map(t => decodeXml(t.body))
                .join('')
            : '';
        } else if (type === 's') {
          const idx = Number(v);
          rawValue = Number.isInteger(idx) ? sharedStrings[idx] ?? '' : '';
        } else if (type === 'b') {
          rawValue = v === '1' ? 'TRUE' : 'FALSE';
        } else if (type === 'e') {
          rawValue = decodeXml(v);
        } else if (type === 'str') {
          rawValue = decodeXml(v);
        } else {
          const numeric = Number(v);
          if (v !== '' && Number.isFinite(numeric) && isDateStyle(styleIndex, cellXfs, dateFormats, customDateFormats)) {
            rawValue = excelSerialToDate(numeric);
          } else {
            rawValue = decodeXml(v);
          }
        }
        if (col > maxCol) maxCol = col;
        cells.push({ col, value: rawValue });
      }
      if (cells.length) {
        rows.push({ rowNumber, cells: cells.sort((x, y) => x.col - y.col) });
      }
    }
    sheets.push({ name, rows, maxCol, truncated });
  }
  if (!sheets.length) {
    // Workbook may declare no sheets; expose it as empty rather than corrupt.
    if (!sheetTags.length) sheets.push({ name: 'Sheet1', rows: [], maxCol: 0, truncated: false });
  }
  return { sheets };
}

export function columnLabel(index: number): string {
  return indexToColumn(index);
}

// ----------------------------------------------------------------- PPTX

export interface PptxImage {
  name: string;
  mime: string;
  base64: string;
}

export interface PptxSlide {
  page: number;
  texts: string[];
  images: PptxImage[];
  truncatedImages: boolean;
}

export interface ParsedPptx {
  slides: PptxSlide[];
  truncated: boolean;
}

export function parsePptx(bytes: Uint8Array): ParsedPptx {
  const zip = zipOrThrow(bytes);
  const presentation = zip.text('ppt/presentation.xml');
  if (!presentation) throw new OfficeError('corrupt', 'missing ppt/presentation.xml');
  const presRels = readRels(zip, 'ppt/_rels/presentation.xml.rels', 'ppt');
  const sldIdLst = findElementBodies(presentation, 'p:sldIdLst')[0]?.body ?? presentation;
  const slideRefs = findElementBodies(sldIdLst, 'p:sldId')
    .map(({ attrs }) => parseXmlAttributes(attrs)['r:id'] ?? parseXmlAttributes(attrs).id ?? '')
    .filter(Boolean);
  let slidePaths = slideRefs
    .map(rid => presRels[rid])
    .filter(rel => rel && !rel.external)
    .map(rel => rel.target);
  if (!slidePaths.length) {
    slidePaths = zip.entries
      .map(entry => entry.name)
      .filter(name => /^ppt\/slides\/slide\d+\.xml$/.test(name))
      .sort((a, b) => {
        const na = Number(/slide(\d+)\.xml/.exec(a)?.[1] ?? '0');
        const nb = Number(/slide(\d+)\.xml/.exec(b)?.[1] ?? '0');
        return na - nb;
      });
  }
  const truncated = slidePaths.length > MAX_PPTX_SLIDES;
  const slides: PptxSlide[] = [];
  for (const path of slidePaths.slice(0, MAX_PPTX_SLIDES)) {
    const xml = zip.text(path);
    if (!xml) continue;
    const slideDir = path.slice(0, path.lastIndexOf('/'));
    const slideFile = path.slice(path.lastIndexOf('/') + 1);
    const rels = readRels(zip, `${slideDir}/_rels/${slideFile}.rels`, slideDir);
    const texts = findElementBodies(xml, 'a:t')
      .map(t => decodeXml(t.body))
      .filter(text => text.length > 0);
    const images: PptxImage[] = [];
    let truncatedImages = false;
    for (const { attrs } of findElementBodies(xml, 'a:blip')) {
      const a = parseXmlAttributes(attrs);
      const id = a['r:embed'] ?? a.embed;
      if (!id) continue;
      const rel = rels[id];
      if (!rel || rel.external) continue;
      if (images.length >= MAX_PPTX_IMAGES_PER_SLIDE) {
        truncatedImages = true;
        break;
      }
      const data = zip.read(rel.target);
      if (!data) continue;
      const name = rel.target.split('/').pop() ?? 'image';
      images.push({
        name,
        mime: imageMime(name),
        base64: bytesToBase64(data),
      });
    }
    slides.push({
      page: slides.length + 1,
      texts,
      images,
      truncatedImages,
    });
  }
  return { slides, truncated };
}


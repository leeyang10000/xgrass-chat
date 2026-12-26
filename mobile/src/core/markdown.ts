import { previewKind } from './previewKind';

export type MarkdownBlock =
  | { kind: 'heading'; level: number; text: string }
  | { kind: 'paragraph'; text: string }
  | { kind: 'code'; info: string; code: string; closed: boolean; index: number }
  | {
      kind: 'list';
      ordered: boolean;
      items: Array<{ text: string; checked: boolean | null; marker: string }>;
    }
  | { kind: 'quote'; lines: string[] }
  | { kind: 'table'; headers: string[]; rows: string[][]; align: Array<'left' | 'center' | 'right'> }
  | { kind: 'hr' };

const FENCE_RE = /^(\s*)(`{3,}|~{3,})(.*)$/;
const HEADING_RE = /^(#{1,6})\s+(.+?)\s*#*\s*$/;
const HR_RE = /^\s*([-*_])(?:\s*\1){2,}\s*$/;
const UL_RE = /^(\s*)([-*+])\s+(.*)$/;
const OL_RE = /^(\s*)(\d+)[.)]\s+(.*)$/;
const TASK_RE = /^\[([ xX])\]\s+(.*)$/;
const TABLE_SEP_RE = /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$/;

function splitTableRow(line: string): string[] {
  let value = line.trim();
  if (value.startsWith('|')) value = value.slice(1);
  if (value.endsWith('|') && !value.endsWith('\\|')) value = value.slice(0, -1);
  const cells: string[] = [];
  let current = '';
  let escaped = false;
  let inCode = false;
  for (const ch of value) {
    if (escaped) {
      current += ch;
      escaped = false;
      continue;
    }
    if (ch === '\\') {
      current += ch;
      escaped = true;
      continue;
    }
    if (ch === '`') inCode = !inCode;
    if (ch === '|' && !inCode) {
      cells.push(current.trim());
      current = '';
    } else {
      current += ch;
    }
  }
  cells.push(current.trim());
  return cells;
}

/**
 * Parse Markdown into a small block AST suitable for RN rendering. Streaming
 * unclosed fences still emit a code block so following content never reflows
 * into a paragraph.
 */
export function parseMarkdown(source: string): MarkdownBlock[] {
  const normalized = source.replace(/\r\n?/g, '\n');
  const lines = normalized.split('\n');
  const blocks: MarkdownBlock[] = [];
  let i = 0;
  let fenceIndex = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) {
      i += 1;
      continue;
    }
    const fence = FENCE_RE.exec(line);
    if (fence) {
      const marker = fence[2][0];
      const markerLen = fence[2].length;
      const info = fence[3].trim();
      const codeLines: string[] = [];
      i += 1;
      let closed = false;
      while (i < lines.length) {
        const candidate = lines[i];
        const closeMatch = new RegExp(
          `^\\s*${marker === '`' ? '`' : '~'}{${markerLen},}\\s*$`,
        );
        if (closeMatch.test(candidate)) {
          closed = true;
          i += 1;
          break;
        }
        codeLines.push(candidate);
        i += 1;
      }
      blocks.push({
        kind: 'code',
        info,
        code: codeLines.join('\n'),
        closed,
        index: fenceIndex++,
      });
      continue;
    }
    const heading = HEADING_RE.exec(line);
    if (heading) {
      blocks.push({
        kind: 'heading',
        level: heading[1].length,
        text: heading[2].trim(),
      });
      i += 1;
      continue;
    }
    if (HR_RE.test(line)) {
      blocks.push({ kind: 'hr' });
      i += 1;
      continue;
    }
    // Table: header line followed by separator line.
    if (
      line.includes('|') &&
      i + 1 < lines.length &&
      TABLE_SEP_RE.test(lines[i + 1])
    ) {
      const headers = splitTableRow(line);
      const align = splitTableRow(lines[i + 1]).map(cell => {
        const left = cell.startsWith(':');
        const right = cell.endsWith(':');
        return left && right ? 'center' : right ? 'right' : 'left';
      });
      i += 2;
      const rows: string[][] = [];
      while (i < lines.length && lines[i].trim() && lines[i].includes('|')) {
        const cells = splitTableRow(lines[i]);
        while (cells.length < headers.length) cells.push('');
        rows.push(cells.slice(0, headers.length));
        i += 1;
      }
      blocks.push({ kind: 'table', headers, rows, align });
      continue;
    }
    if (/^\s*>/.test(line)) {
      const quoteLines: string[] = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) {
        quoteLines.push(lines[i].replace(/^\s*>\s?/, ''));
        i += 1;
      }
      blocks.push({ kind: 'quote', lines: quoteLines });
      continue;
    }
    const unordered = UL_RE.exec(line);
    const ordered = OL_RE.exec(line);
    if (unordered || ordered) {
      const isOrdered = Boolean(ordered);
      const items: Array<{ text: string; checked: boolean | null; marker: string }> = [];
      let j = i;
      while (j < lines.length) {
        const candidate = lines[j];
        const m = isOrdered ? OL_RE.exec(candidate) : UL_RE.exec(candidate);
        if (!m) {
          if (!candidate.trim()) break;
          // Continuation line for the previous item.
          if (items.length && /^\s{2,}/.test(candidate)) {
            items[items.length - 1].text += `\n${candidate.trim()}`;
            j += 1;
            continue;
          }
          break;
        }
        let text = m[3];
        let checked: boolean | null = null;
        if (!isOrdered) {
          const task = TASK_RE.exec(text);
          if (task) {
            checked = task[1].toLowerCase() === 'x';
            text = task[2];
          }
        }
        items.push({
          text,
          checked,
          marker: isOrdered ? `${m[2]}.` : m[2],
        });
        j += 1;
      }
      blocks.push({ kind: 'list', ordered: isOrdered, items });
      i = j;
      continue;
    }
    // Paragraph: consume until blank line or a block start.
    const para: string[] = [line];
    i += 1;
    while (i < lines.length) {
      const candidate = lines[i];
      if (
        !candidate.trim() ||
        FENCE_RE.test(candidate) ||
        HEADING_RE.test(candidate) ||
        HR_RE.test(candidate) ||
        /^\s*>/.test(candidate) ||
        UL_RE.test(candidate) ||
        OL_RE.test(candidate) ||
        (candidate.includes('|') &&
          i + 1 < lines.length &&
          TABLE_SEP_RE.test(lines[i + 1]))
      ) {
        break;
      }
      para.push(candidate);
      i += 1;
    }
    blocks.push({ kind: 'paragraph', text: para.join('\n') });
  }
  return blocks;
}

export type InlineToken =
  | { kind: 'text'; text: string }
  | { kind: 'strong'; children: InlineToken[] }
  | { kind: 'em'; children: InlineToken[] }
  | { kind: 'strike'; children: InlineToken[] }
  | { kind: 'code'; text: string }
  | { kind: 'link'; href: string; children: InlineToken[] }
  | { kind: 'image'; src: string; alt: string };

function tokenizeWithLinks(input: string): InlineToken[] {
  const tokens: InlineToken[] = [];
  let i = 0;
  let buffer = '';
  const pushText = () => {
    if (buffer) {
      tokens.push({ kind: 'text', text: buffer });
      buffer = '';
    }
  };
  while (i < input.length) {
    const ch = input[i];
    if (ch === '\\' && i + 1 < input.length) {
      const next = input[i + 1];
      if (/[\\`*_{}\[\]()#+\-.!~|>]/.test(next)) {
        buffer += next;
        i += 2;
        continue;
      }
    }
    if (ch === '`') {
      let run = 1;
      while (input[i + run] === '`') run += 1;
      const fence = '`'.repeat(run);
      const end = input.indexOf(fence, i + run);
      if (end > -1) {
        pushText();
        tokens.push({ kind: 'code', text: input.slice(i + run, end).trim() || input.slice(i + run, end) });
        i = end + run;
        continue;
      }
    }
    if (ch === '!' && input[i + 1] === '[') {
      const closeBracket = input.indexOf(']', i + 2);
      if (closeBracket > -1 && input[closeBracket + 1] === '(') {
        const closeParen = input.indexOf(')', closeBracket + 2);
        if (closeParen > -1) {
          pushText();
          tokens.push({
            kind: 'image',
            alt: input.slice(i + 2, closeBracket),
            src: input.slice(closeBracket + 2, closeParen).trim(),
          });
          i = closeParen + 1;
          continue;
        }
      }
    }
    if (ch === '[') {
      const closeBracket = input.indexOf(']', i + 1);
      if (closeBracket > -1 && input[closeBracket + 1] === '(') {
        const closeParen = input.indexOf(')', closeBracket + 2);
        if (closeParen > -1) {
          const href = input.slice(closeBracket + 2, closeParen).trim();
          pushText();
          tokens.push({
            kind: 'link',
            href,
            children: [{ kind: 'text', text: input.slice(i + 1, closeBracket) }],
          });
          i = closeParen + 1;
          continue;
        }
      }
    }
    if (input.startsWith('~~', i)) {
      const end = input.indexOf('~~', i + 2);
      if (end > i + 2) {
        pushText();
        tokens.push({
          kind: 'strike',
          children: tokenizeWithLinks(input.slice(i + 2, end)),
        });
        i = end + 2;
        continue;
      }
    }
    if (input.startsWith('**', i) || input.startsWith('__', i)) {
      const marker = input.slice(i, i + 2);
      const end = input.indexOf(marker, i + 2);
      if (end > i + 2) {
        pushText();
        tokens.push({
          kind: 'strong',
          children: tokenizeWithLinks(input.slice(i + 2, end)),
        });
        i = end + 2;
        continue;
      }
    }
    if (ch === '*' || ch === '_') {
      const end = input.indexOf(ch, i + 1);
      if (end > i + 1 && !/\s/.test(input[i + 1])) {
        pushText();
        tokens.push({
          kind: 'em',
          children: tokenizeWithLinks(input.slice(i + 1, end)),
        });
        i = end + 1;
        continue;
      }
    }
    buffer += ch;
    i += 1;
  }
  pushText();
  return tokens;
}

export function parseInlineMarkdown(text: string): InlineToken[] {
  // Links containing formatting are split at brackets in tokenizeWithLinks.
  return tokenizeWithLinks(text);
}

export const PEEK_LINES = 4;
export const PEEK_CHARS = 160;

export function peekFenceLiteral(code: string, lines = PEEK_LINES, chars = PEEK_CHARS): string {
  const trimmed = code.replace(/\n+$/, '');
  const parts = trimmed.split('\n');
  const peek = parts.slice(0, lines).join('\n');
  return parts.length <= lines ? peek.slice(0, chars) : peek;
}

export function isFenceLongEnoughToCollapse(code: string): boolean {
  const trimmed = code.replace(/\n+$/, '');
  if (!trimmed) return false;
  return trimmed.split('\n').length > PEEK_LINES || trimmed.length > PEEK_CHARS;
}

export function fenceKey(info: string, code: string): string {
  let hash = 0;
  for (let i = 0; i < code.length; i++) {
    hash = (hash * 31 + code.charCodeAt(i)) | 0;
  }
  return `${info}\u0000${hash}`;
}

const FRONTMATTER_RE = /^---\r?\n[\s\S]*?\r?\n---\r?\n?/;

export function stripFrontmatter(text: string): string {
  if (!text.startsWith('---')) return text;
  const match = FRONTMATTER_RE.exec(text);
  if (!match) return text;
  return text.slice(match[0].length);
}

export const FENCE_LANG_TO_EXT: Record<string, string> = {
  javascript: 'js',
  typescript: 'ts',
  python: 'py',
  ruby: 'rb',
  rust: 'rs',
  csharp: 'cs',
  'c++': 'cpp',
  markdown: 'md',
  shell: 'sh',
  shellscript: 'sh',
  bash: 'sh',
  zsh: 'sh',
  powershell: 'ps1',
  ps: 'ps1',
  batch: 'bat',
  make: 'makefile',
  makefile: 'makefile',
  kotlin: 'kt',
  plaintext: 'txt',
  text: 'txt',
  console: 'txt',
  output: 'txt',
  svg: 'svg',
};

export function isHtmlPreviewLang(lang: string | null | undefined): boolean {
  const key = (lang ?? '').trim().toLowerCase();
  return key === 'html' || key === 'htm';
}

export function fencePreviewName(lang: string | null | undefined): string {
  const key = (lang ?? '').trim().toLowerCase();
  if (!key) return 'preview.txt';
  if (FENCE_LANG_TO_EXT[key]) return `preview.${FENCE_LANG_TO_EXT[key]}`;
  if (
    ['svg', 'html', 'htm'].includes(key) ||
    ['js', 'jsx', 'ts', 'tsx', 'json', 'css', 'scss', 'xml', 'yaml', 'yml', 'sh', 'sql'].includes(key)
  ) {
    return `preview.${key}`;
  }
  return 'preview.txt';
}

export const ATTACHMENT_SCHEME = 'xgrass-att';

export type ResolvedMarkdownImage =
  | { kind: 'local'; path: string }
  | { kind: 'remote'; url: string };

export function resolveMarkdownImage(url: string): ResolvedMarkdownImage | null {
  const value = url.trim();
  if (!value) return null;
  if (/^javascript:/i.test(value) || /^data:/i.test(value) || /^vbscript:/i.test(value)) {
    return null;
  }
  if (/^file:/i.test(value)) {
    const rawPath = value.replace(/^file:\/\//i, '');
    let path = rawPath;
    try {
      path = decodeURIComponent(rawPath);
    } catch {
      // keep raw
    }
    path = path.replace(/^\/([a-zA-Z]:[\\/])/, '$1');
    return path && isImageName(path) ? { kind: 'local', path } : null;
  }
  if (value.startsWith('/') && !value.startsWith('//')) {
    return isImageName(value) ? { kind: 'local', path: value } : null;
  }
  if (/^[a-zA-Z]:[\\/]/.test(value) || /^\\\\[^\\]/.test(value)) {
    return isImageName(value) ? { kind: 'local', path: value } : null;
  }
  if (/^https?:\/\//i.test(value)) {
    return { kind: 'remote', url: value };
  }
  return null;
}

function isImageName(name: string): boolean {
  const clean = name.split('?')[0].split('#')[0];
  const ext = clean.includes('.') ? clean.slice(clean.lastIndexOf('.') + 1).toLowerCase() : '';
  return [
    'png',
    'jpg',
    'jpeg',
    'gif',
    'webp',
    'bmp',
    'svg',
    'avif',
    'ico',
  ].includes(ext);
}

export function attachmentDestination(path: string): string {
  return `${ATTACHMENT_SCHEME}://node?path=${encodeURIComponent(path)}`;
}

export function markdownImageDestination(url: string): string | null {
  if (url.trim().startsWith(`${ATTACHMENT_SCHEME}:`)) return url.trim();
  const resolved = resolveMarkdownImage(url);
  if (!resolved) return null;
  return resolved.kind === 'local'
    ? attachmentDestination(resolved.path)
    : resolved.url;
}

export function isSafeExternalLink(href: string): boolean {
  const value = href.trim().toLowerCase();
  return value.startsWith('https://') || value.startsWith('http://');
}

export function htmlEscape(text: string): string {
  return text
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

// PreviewKindClassifier reference for fence/preview classification parity.
export function markdownFenceKind(lang: string | null | undefined): string {
  return previewKind(fencePreviewName(lang));
}

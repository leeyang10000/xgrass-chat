/** Port of android/.../PreviewKind.kt and ui/src/preview.ts extension rules. */
export const IMAGE_EXTENSIONS = new Set([
  'png',
  'jpg',
  'jpeg',
  'gif',
  'webp',
  'bmp',
  'svg',
  'avif',
  'ico',
]);

export const AUDIO_EXTENSIONS = new Set([
  'mp3',
  'wav',
  'ogg',
  'oga',
  'm4a',
  'aac',
  'flac',
  'opus',
  'weba',
  'mid',
  'midi',
]);

export const VIDEO_EXTENSIONS = new Set([
  'mp4',
  'm4v',
  'webm',
  'mkv',
  'mov',
  'avi',
  'ogv',
  'wmv',
  'flv',
  '3gp',
]);

export const HTML_PREVIEW_EXTENSIONS = new Set(['html', 'htm']);
export const SVG_PREVIEW_EXTENSIONS = new Set(['svg']);

export const TEXT_EXTENSIONS = new Set([
  'txt',
  'text',
  'md',
  'markdown',
  'json',
  'jsonc',
  'toml',
  'yaml',
  'yml',
  'xml',
  'csv',
  'tsv',
  'log',
  'ini',
  'conf',
  'cfg',
  'env',
  'html',
  'htm',
  'css',
  'scss',
  'less',
  'js',
  'jsx',
  'ts',
  'tsx',
  'mjs',
  'cjs',
  'vue',
  'svelte',
  'py',
  'rs',
  'go',
  'java',
  'kt',
  'kts',
  'c',
  'cc',
  'cpp',
  'h',
  'hpp',
  'cs',
  'rb',
  'php',
  'swift',
  'sh',
  'bash',
  'zsh',
  'ps1',
  'bat',
  'sql',
  'r',
  'lua',
  'pl',
  'pm',
  'dart',
  'scala',
  'clj',
  'ex',
  'exs',
  'hs',
  'fs',
  'vb',
  'graphql',
  'gql',
  'proto',
  'hcl',
  'tf',
  'nix',
  'gradle',
  'makefile',
  'mk',
]);

const MIME_TYPES: Record<string, string> = {
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  gif: 'image/gif',
  webp: 'image/webp',
  bmp: 'image/bmp',
  svg: 'image/svg+xml',
  avif: 'image/avif',
  ico: 'image/x-icon',
  mp3: 'audio/mpeg',
  wav: 'audio/wav',
  ogg: 'audio/ogg',
  oga: 'audio/ogg',
  m4a: 'audio/mp4',
  aac: 'audio/aac',
  flac: 'audio/flac',
  opus: 'audio/ogg',
  weba: 'audio/webm',
  mid: 'audio/midi',
  midi: 'audio/midi',
  mp4: 'video/mp4',
  m4v: 'video/mp4',
  webm: 'video/webm',
  mkv: 'video/x-matroska',
  mov: 'video/quicktime',
  avi: 'video/x-msvideo',
  ogv: 'video/ogg',
  wmv: 'video/x-ms-wmv',
  flv: 'video/x-flv',
  '3gp': 'video/3gpp',
  pdf: 'application/pdf',
  docx: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
  xlsx: 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
  pptx: 'application/vnd.openxmlformats-officedocument.presentationml.presentation',
  zip: 'application/zip',
  tar: 'application/x-tar',
  tgz: 'application/gzip',
};

export type PreviewKind =
  | 'image'
  | 'audio'
  | 'video'
  | 'pdf'
  | 'docx'
  | 'xlsx'
  | 'pptx'
  | 'text'
  | 'markdown'
  | 'html'
  | 'svg'
  | 'archive'
  | 'file';

export function extensionOf(name: string): string {
  const clean = name.split('?')[0].split('#')[0];
  const slash = Math.max(clean.lastIndexOf('/'), clean.lastIndexOf('\\'));
  const base = clean.slice(slash + 1);
  const dot = base.lastIndexOf('.');
  if (dot <= 0 || dot === base.length - 1) return '';
  return base.slice(dot + 1).toLowerCase();
}

export function hasImageExtension(name: string): boolean {
  return IMAGE_EXTENSIONS.has(extensionOf(name));
}

export function mimeForExtension(name: string): string {
  return MIME_TYPES[extensionOf(name)] ?? '';
}

export function archiveFormat(name: string): string | null {
  const clean = name.split('?')[0].split('#')[0].toLowerCase();
  if (clean.endsWith('.tar.gz') || clean.endsWith('.tgz')) return 'tgz';
  if (clean.endsWith('.tar')) return 'tar';
  if (clean.endsWith('.zip')) return 'zip';
  if (clean.endsWith('.rar')) return 'rar';
  if (clean.endsWith('.7z')) return '7z';
  if (clean.endsWith('.tar.xz')) return 'tar.xz';
  if (clean.endsWith('.tar.bz2')) return 'tar.bz2';
  if (/\.(?:zip|tar|tgz|tar\.gz)\.\d{3,}$/.test(clean)) return 'split';
  if (/\.r\d{2,}$/.test(clean)) return 'split';
  return null;
}

export function isSupportedArchive(format: string | null): boolean {
  return format === 'zip' || format === 'tar' || format === 'tgz';
}

export function isUnsupportedArchive(name: string): boolean {
  const format = archiveFormat(name);
  return Boolean(format && !isSupportedArchive(format));
}

export function previewKind(name: string, mime = ''): PreviewKind {
  const ext = extensionOf(name);
  const m = mime.toLowerCase();
  if (isSupportedArchive(archiveFormat(name))) return 'archive';
  if (IMAGE_EXTENSIONS.has(ext) || m.startsWith('image/')) {
    if (ext === 'svg' || m === 'image/svg+xml') return 'svg';
    return 'image';
  }
  if (AUDIO_EXTENSIONS.has(ext) || m.startsWith('audio/')) return 'audio';
  if (VIDEO_EXTENSIONS.has(ext) || m.startsWith('video/')) return 'video';
  if (ext === 'pdf' || m === 'application/pdf') return 'pdf';
  if (
    ext === 'docx' ||
    m === 'application/vnd.openxmlformats-officedocument.wordprocessingml.document'
  ) {
    return 'docx';
  }
  if (
    ext === 'xlsx' ||
    m === 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet'
  ) {
    return 'xlsx';
  }
  if (
    ext === 'pptx' ||
    m === 'application/vnd.openxmlformats-officedocument.presentationml.presentation'
  ) {
    return 'pptx';
  }
  if (ext === 'html' || ext === 'htm') return 'html';
  if (
    TEXT_EXTENSIONS.has(ext) ||
    m.startsWith('text/') ||
    m.includes('json') ||
    m.includes('xml')
  ) {
    return ext === 'md' || ext === 'markdown' ? 'markdown' : 'text';
  }
  return 'file';
}

export function isMarkdown(name: string): boolean {
  const ext = extensionOf(name);
  return ext === 'md' || ext === 'markdown';
}

export function isHtml(name: string): boolean {
  return HTML_PREVIEW_EXTENSIONS.has(extensionOf(name));
}

export function isSvg(name: string): boolean {
  return SVG_PREVIEW_EXTENSIONS.has(extensionOf(name));
}

export function humanFileSize(bytes: number | null | undefined): string {
  if (bytes == null || !Number.isFinite(bytes) || bytes < 0) return '';
  if (bytes < 1024) return `${bytes} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let value = bytes / 1024;
  let index = 0;
  while (value >= 1024 && index < units.length - 1) {
    value /= 1024;
    index += 1;
  }
  const fixed = value >= 10 ? value.toFixed(0) : value.toFixed(1);
  return `${fixed.replace(/\.0$/, '')} ${units[index]}`;
}

export const MAX_DOCUMENT_BYTES = 64 * 1024 * 1024;
export const MAX_EXTERNAL_IMAGE_BYTES = 25 * 1024 * 1024;
export const MAX_TEXT_PREVIEW_CHARS = 40_000;
export const MAX_XLSX_ROWS = 200;
export const MAX_XLSX_COLS = 80;
export const MAX_PPTX_SLIDES = 300;
export const MAX_PPTX_IMAGES_PER_SLIDE = 8;
export const MAX_PDF_PAGES = 300;
export const MAX_LOCAL_ZIP_ENTRIES = 2048;
export const MAX_ATTACHMENT_BYTES = 20 * 1024 * 1024;
export const MAX_DRAFT_ATTACHMENTS = 8;

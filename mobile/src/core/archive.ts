import { inflateRaw } from 'pako';
import { utf8Decode, utf8Encode } from './bytes';
import { MAX_LOCAL_ZIP_ENTRIES } from './previewKind';

export interface ZipEntryInfo {
  name: string;
  size: number;
  compressedSize: number;
  directory: boolean;
  unsafe: boolean;
  symlink: boolean;
  encrypted: boolean;
  compressedMethod: number;
  localHeaderOffset: number;
  crc32: number;
}

export interface ZipArchive {
  entries: ZipEntryInfo[];
  truncated: boolean;
  encrypted: boolean;
  read(name: string): Uint8Array | null;
  text(name: string): string | null;
}

export class ZipError extends Error {
  code: 'corrupt' | 'encrypted' | 'unsupported' | 'too_large' | 'empty';
  constructor(code: ZipError['code'], message?: string) {
    super(message ?? code);
    this.name = 'ZipError';
    this.code = code;
  }
}

const EOCD_SIG = 0x06054b50;
const CENTRAL_SIG = 0x02014b50;
const LOCAL_SIG = 0x04034b50;

function view(bytes: Uint8Array): DataView {
  return new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

function findEocd(bytes: Uint8Array): number {
  const v = view(bytes);
  const start = Math.max(0, bytes.length - 65557);
  for (let i = bytes.length - 22; i >= start; i--) {
    if (v.getUint32(i, true) === EOCD_SIG) return i;
  }
  return -1;
}

export function isUnsafeArchivePath(name: string): boolean {
  const normalized = name.replace(/\\/g, '/');
  if (!normalized || normalized.includes('\u0000')) return true;
  if (normalized.startsWith('/')) return true;
  if (/^[a-zA-Z]:/.test(normalized)) return true;
  const segments = normalized.split('/');
  return segments.some(segment => segment === '..');
}

export function openZip(
  bytes: Uint8Array,
  options: { maxEntries?: number; maxEntryBytes?: number } = {},
): ZipArchive {
  if (!bytes.length) throw new ZipError('empty');
  const maxEntries = options.maxEntries ?? MAX_LOCAL_ZIP_ENTRIES;
  const maxEntryBytes = options.maxEntryBytes ?? 64 * 1024 * 1024;
  const eocd = findEocd(bytes);
  if (eocd < 0) throw new ZipError('corrupt');
  const v = view(bytes);
  const totalEntries = v.getUint16(eocd + 10, true);
  const centralSize = v.getUint32(eocd + 12, true);
  const centralOffset = v.getUint32(eocd + 16, true);
  if (
    totalEntries === 0xffff ||
    centralSize === 0xffffffff ||
    centralOffset === 0xffffffff
  ) {
    throw new ZipError('unsupported', 'ZIP64 is not supported');
  }
  if (centralOffset + centralSize > bytes.length) throw new ZipError('corrupt');
  const entries: ZipEntryInfo[] = [];
  let offset = centralOffset;
  let encrypted = false;
  for (let i = 0; i < totalEntries && offset + 46 <= bytes.length; i++) {
    if (i >= maxEntries) break;
    if (v.getUint32(offset, true) !== CENTRAL_SIG) throw new ZipError('corrupt');
    const flags = v.getUint16(offset + 8, true);
    const method = v.getUint16(offset + 10, true);
    const crc = v.getUint32(offset + 16, true);
    const compressedSize = v.getUint32(offset + 20, true);
    const size = v.getUint32(offset + 24, true);
    const nameLen = v.getUint16(offset + 28, true);
    const extraLen = v.getUint16(offset + 30, true);
    const commentLen = v.getUint16(offset + 32, true);
    const externalAttrs = v.getUint32(offset + 38, true);
    const localOffset = v.getUint32(offset + 42, true);
    if (offset + 46 + nameLen + extraLen + commentLen > bytes.length) {
      throw new ZipError('corrupt');
    }
    const nameBytes = bytes.subarray(offset + 46, offset + 46 + nameLen);
    const name = utf8Decode(nameBytes);
    const entryEncrypted = (flags & 0x1) !== 0;
    if (entryEncrypted) encrypted = true;
    const unixMode = (externalAttrs >>> 16) & 0xffff;
    const symlink = (unixMode & 0xf000) === 0xa000;
    const directory =
      name.endsWith('/') || (externalAttrs & 0x10) !== 0 || (unixMode & 0xf000) === 0x4000;
    entries.push({
      name,
      size,
      compressedSize,
      directory,
      unsafe: isUnsafeArchivePath(name),
      symlink,
      encrypted: entryEncrypted,
      compressedMethod: method,
      localHeaderOffset: localOffset,
      crc32: crc,
    });
    offset += 46 + nameLen + extraLen + commentLen;
  }
  const truncated = totalEntries > entries.length;
  const byName = new Map(entries.map(entry => [entry.name, entry]));

  const read = (name: string): Uint8Array | null => {
    const entry = byName.get(name);
    if (!entry || entry.directory) return null;
    if (entry.encrypted) throw new ZipError('encrypted');
    if (entry.unsafe || entry.symlink) throw new ZipError('unsupported', 'unsafe archive path');
    if (entry.size > maxEntryBytes) throw new ZipError('too_large');
    const local = entry.localHeaderOffset;
    if (local + 30 > bytes.length || v.getUint32(local, true) !== LOCAL_SIG) {
      throw new ZipError('corrupt');
    }
    const nameLen = v.getUint16(local + 26, true);
    const extraLen = v.getUint16(local + 28, true);
    const dataStart = local + 30 + nameLen + extraLen;
    const dataEnd = dataStart + entry.compressedSize;
    if (dataEnd > bytes.length) throw new ZipError('corrupt');
    const compressed = bytes.subarray(dataStart, dataEnd);
    if (entry.compressedMethod === 0) {
      if (entry.size !== entry.compressedSize) {
        // Some writers leave zero sizes; trust the stored bytes up to the limit.
        if (entry.size === 0 || entry.size === entry.compressedSize) return compressed.slice();
      }
      return compressed.slice();
    }
    if (entry.compressedMethod === 8) {
      const inflated = inflateRaw(compressed);
      if (inflated.length > maxEntryBytes) throw new ZipError('too_large');
      return inflated;
    }
    throw new ZipError('unsupported', `compression method ${entry.compressedMethod}`);
  };

  return {
    entries,
    truncated,
    encrypted,
    read,
    text(name: string): string | null {
      const data = read(name);
      return data ? utf8Decode(data) : null;
    },
  };
}

export interface ArchiveEntryView {
  name: string;
  size: number;
  compressedSize: number | null;
  directory: boolean;
  unsafe: boolean;
  symlink: boolean;
}

export interface ArchiveDirectory {
  format: string;
  entries: ArchiveEntryView[];
  truncated: boolean;
  encrypted: boolean;
  error?: string;
}

export function listLocalZip(bytes: Uint8Array): ArchiveDirectory {
  try {
    const zip = openZip(bytes);
    return {
      format: 'zip',
      entries: zip.entries.map(entry => ({
        name: entry.name,
        size: entry.size,
        compressedSize: entry.compressedSize,
        directory: entry.directory,
        unsafe: entry.unsafe,
        symlink: entry.symlink,
      })),
      truncated: zip.truncated,
      encrypted: zip.encrypted,
    };
  } catch (error) {
    const code = error instanceof ZipError ? error.code : 'corrupt';
    return {
      format: 'zip',
      entries: [],
      truncated: false,
      encrypted: code === 'encrypted',
      error: code,
    };
  }
}

/** Build a small stored (uncompressed) ZIP in tests and local exports. */
export function createStoredZip(
  files: Array<{ name: string; data: Uint8Array }>,
): Uint8Array {
  const parts: Uint8Array[] = [];
  const central: Uint8Array[] = [];
  let offset = 0;
  const crcTable = (() => {
    const table = new Uint32Array(256);
    for (let n = 0; n < 256; n++) {
      let c = n;
      for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
      table[n] = c >>> 0;
    }
    return table;
  })();
  const crc32 = (data: Uint8Array) => {
    let c = 0xffffffff;
    for (let i = 0; i < data.length; i++) c = crcTable[(c ^ data[i]) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  for (const file of files) {
    const nameBytes = utf8Encode(file.name);
    const crc = crc32(file.data);
    const local = new Uint8Array(30 + nameBytes.length);
    const lv = new DataView(local.buffer);
    lv.setUint32(0, LOCAL_SIG, true);
    lv.setUint16(4, 20, true);
    lv.setUint16(6, 0x0800, true);
    lv.setUint16(8, 0, true);
    lv.setUint16(10, 0, true);
    lv.setUint16(12, 0, true);
    lv.setUint32(14, crc, true);
    lv.setUint32(18, file.data.length, true);
    lv.setUint32(22, file.data.length, true);
    lv.setUint16(26, nameBytes.length, true);
    lv.setUint16(28, 0, true);
    local.set(nameBytes, 30);
    parts.push(local, file.data);
    const c = new Uint8Array(46 + nameBytes.length);
    const cv = new DataView(c.buffer);
    cv.setUint32(0, CENTRAL_SIG, true);
    cv.setUint16(4, 20, true);
    cv.setUint16(6, 20, true);
    cv.setUint16(8, 0x0800, true);
    cv.setUint16(10, 0, true);
    cv.setUint16(12, 0, true);
    cv.setUint16(14, 0, true);
    cv.setUint32(16, crc, true);
    cv.setUint32(20, file.data.length, true);
    cv.setUint32(24, file.data.length, true);
    cv.setUint16(28, nameBytes.length, true);
    cv.setUint16(30, 0, true);
    cv.setUint16(32, 0, true);
    cv.setUint16(34, 0, true);
    cv.setUint16(36, 0, true);
    cv.setUint32(38, 0, true);
    cv.setUint32(42, offset, true);
    c.set(nameBytes, 46);
    central.push(c);
    offset += local.length + file.data.length;
  }
  const centralSize = central.reduce((sum, part) => sum + part.length, 0);
  const end = new Uint8Array(22);
  const ev = new DataView(end.buffer);
  ev.setUint32(0, EOCD_SIG, true);
  ev.setUint16(4, 0, true);
  ev.setUint16(6, 0, true);
  ev.setUint16(8, files.length, true);
  ev.setUint16(10, files.length, true);
  ev.setUint32(12, centralSize, true);
  ev.setUint32(16, offset, true);
  ev.setUint16(20, 0, true);
  return concat(parts, central, [end]);
}

function concat(parts: Uint8Array[], central: Uint8Array[], end: Uint8Array[]): Uint8Array {
  const all = [...parts, ...central, ...end];
  const total = all.reduce((sum, part) => sum + part.length, 0);
  const out = new Uint8Array(total);
  let at = 0;
  for (const part of all) {
    out.set(part, at);
    at += part.length;
  }
  return out;
}

export function parseRemoteArchiveList(payload: Record<string, unknown>): ArchiveDirectory {
  const entries = Array.isArray(payload.entries) ? payload.entries : [];
  return {
    format: typeof payload.format === 'string' ? payload.format : '',
    entries: entries
      .filter((entry): entry is Record<string, unknown> => Boolean(entry) && typeof entry === 'object')
      .map(entry => ({
        name: typeof entry.name === 'string' ? entry.name : '',
        size: typeof entry.size === 'number' ? entry.size : 0,
        compressedSize: typeof entry.compressedSize === 'number' ? entry.compressedSize : null,
        directory: entry.directory === true,
        unsafe: entry.unsafe === true,
        symlink: entry.symlink === true,
      })),
    truncated: payload.truncated === true,
    encrypted: payload.encrypted === true,
  };
}

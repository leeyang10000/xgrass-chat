import {
  createStoredZip,
  listLocalZip,
  ArchiveDirectory,
} from './archive';
import {
  base64ToBytes,
  bytesToBase64,
  utf8Decode,
  utf8Encode,
} from './bytes';
import { HarnessError } from './errors';
import {
  MAX_DOCUMENT_BYTES,
  MAX_EXTERNAL_IMAGE_BYTES,
  MAX_TEXT_PREVIEW_CHARS,
  previewKind,
  PreviewKind,
  archiveFormat,
  isSupportedArchive,
  isUnsupportedArchive,
  isSvg,
  isHtml,
  mimeForExtension,
  isMarkdown,
  extensionOf,
} from './previewKind';
import {
  PreviewSource,
  PreviewRequest,
} from './models';
import { NodeSession } from './session';
import { HttpTransport } from './transport';

export interface PreviewCachePort {
  writeCacheFile?: (name: string, bytes: Uint8Array) => Promise<string>;
  clearCache?: () => Promise<void>;
}

export interface PreviewRepositoryDeps {
  currentSession: () => NodeSession | null;
  isSessionCurrent: (session: NodeSession) => boolean;
  transport: HttpTransport;
  cachePort?: PreviewCachePort;
  now?: () => number;
  newId?: () => string;
  accountTag?: () => string;
}

export interface PreparedPreview {
  id: string;
  source: PreviewSource;
  displayName: string;
  kind: PreviewKind;
  mime: string;
  size: number;
  bytes: Uint8Array | null;
  cachePath: string | null;
  text: string | null;
  truncatedText: boolean;
  archive: ArchiveDirectory | null;
  /** Node path for archive/media sources that stream instead of download. */
  sourcePath: string | null;
  /** Generation captured when prepared; stale previews are discarded on switch. */
  generation: number;
  /** For media: whether bytes were downloaded to cache. */
  mediaPath: string | null;
}

const PREVIEW_TEXT_LIMIT = MAX_TEXT_PREVIEW_CHARS;

function safeFileName(name: string): string {
  const base = name.split('/').pop()?.split('\\').pop() ?? 'file';
  const cleaned = base.replace(/[\x00-\x1f<>:"/\\|?*]/g, '_').trim().replace(/^\.+|\.+$/g, '');
  return (cleaned || 'file').slice(0, 120);
}

function safeSegment(value: string): string {
  return value.replace(/[^A-Za-z0-9._-]/g, '_').slice(0, 80) || '_';
}

function hashString(value: string): string {
  let h1 = 0x811c9dc5;
  let h2 = 0x9e3779b9;
  for (let i = 0; i < value.length; i++) {
    h1 = Math.imul(h1 ^ value.charCodeAt(i), 0x01000193);
    h2 = Math.imul(h2 ^ value.charCodeAt(i), 0x85ebca6b);
  }
  return `${(h1 >>> 0).toString(16).padStart(8, '0')}${(h2 >>> 0).toString(16).padStart(8, '0')}`;
}

function decoderFor(bytes: Uint8Array, maxBytes: number): { text: string; truncated: boolean } {
  let slice = bytes;
  let truncated = false;
  if (slice.byteLength > maxBytes) {
    slice = slice.subarray(0, maxBytes);
    truncated = true;
  }
  const text = utf8Decode(slice);
  if (text.length > PREVIEW_TEXT_LIMIT) {
    return { text: text.slice(0, PREVIEW_TEXT_LIMIT), truncated: true };
  }
  return { text, truncated };
}

type PreviewSourceWithId = PreviewSource & { id?: string };

export class PreviewRegistry {
  private readonly sources = new Map<string, PreviewSource>();
  private counter = 0;
  private readonly newId: () => string;

  constructor(newId?: () => string) {
    this.newId = newId ?? (() => `src-${++this.counter}-${Date.now()}`);
  }

  register(source: PreviewSource): string {
    const id = (source as PreviewSourceWithId).id || this.newId();
    const normalized = { ...source, id } as PreviewSource;
    this.sources.set(normalized.id, normalized);
    return normalized.id;
  }

  get(id: string): PreviewSource | null {
    return this.sources.get(id) ?? null;
  }

  remove(id: string) {
    this.sources.delete(id);
  }

  clear() {
    this.sources.clear();
  }
}

/**
 * Unified preview source preparation: size/kind checks, isolated cache naming,
 * generation fencing, no upload for pending local files, and no credentials for
 * external HTTPS images.
 */
export class PreviewRepository {
  readonly registry = new PreviewRegistry();
  private readonly deps: PreviewRepositoryDeps;
  private cacheEpoch = 0;

  constructor(deps: PreviewRepositoryDeps) {
    this.deps = deps;
  }

  private newId(): string {
    return this.deps.newId
      ? this.deps.newId()
      : `open-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
  }

  private accountTag(): string {
    return this.deps.accountTag ? this.deps.accountTag() : 'anon';
  }

  /** Called on committed node switch/logout; cancels in-flight results and clears isolated cache. */
  onSessionReset() {
    this.cacheEpoch += 1;
    this.registry.clear();
    const port = this.deps.cachePort;
    if (port?.clearCache) {
      void port.clearCache().catch(() => undefined);
    }
  }

  async clearAll() {
    this.onSessionReset();
  }

  private async maybeCache(name: string, bytes: Uint8Array, generation: number): Promise<string | null> {
    const port = this.deps.cachePort;
    if (!port?.writeCacheFile) return null;
    const safe = `${safeSegment(this.accountTag())}/${generation}/${safeFileName(name)}`;
    try {
      return await port.writeCacheFile(safe, bytes);
    } catch {
      return null;
    }
  }

  async prepare(source: PreviewSource): Promise<PreparedPreview> {
    const epoch = this.cacheEpoch;
    switch (source.kind) {
      case 'inline-text': {
        return this.prepareInline(source, epoch);
      }
      case 'pending-local': {
        return this.preparePendingLocal(source, epoch);
      }
      case 'node-attachment': {
        return this.prepareNodeAttachment(source, epoch);
      }
      case 'external-https-image': {
        return this.prepareExternalImage(source, epoch);
      }
    }
  }

  private prepareInline(
    source: Extract<PreviewSource, { kind: 'inline-text' }>,
    epoch: number,
  ): PreparedPreview {
    const kind = isSvg(source.displayName)
      ? 'text'
      : previewKind(source.displayName, source.mime);
    const truncated = source.text.length > PREVIEW_TEXT_LIMIT;
    const keepFull = (kind === 'html' || kind === 'svg') && source.text.length <= MAX_DOCUMENT_BYTES;
    const text = keepFull || !truncated ? source.text : source.text.slice(0, PREVIEW_TEXT_LIMIT);
    return {
      id: this.newId(),
      source,
      displayName: source.displayName,
      kind,
      mime: source.mime || mimeForExtension(source.displayName) || 'text/plain',
      size: source.text.length,
      bytes: null,
      cachePath: null,
      text,
      truncatedText: truncated,
      archive: null,
      sourcePath: null,
      generation: epoch,
      mediaPath: null,
    };
  }

  private async preparePendingLocal(
    source: Extract<PreviewSource, { kind: 'pending-local' }>,
    epoch: number,
  ): Promise<PreparedPreview> {
    const name = source.displayName || '文件';
    const mime = source.mime || mimeForExtension(name);
    const kind = previewKind(name, mime);
    const bytes = source.bytes;
    if (kind === 'audio' || kind === 'video') {
      const path = await this.maybeCache(name, bytes, epoch);
      return {
        id: this.newId(),
        source,
        displayName: name,
        kind,
        mime,
        size: bytes.byteLength,
        bytes,
        cachePath: path,
        text: null,
        truncatedText: false,
        archive: null,
        sourcePath: null,
        generation: epoch,
        mediaPath: path,
      };
    }
    if (kind === 'archive') {
      const format = archiveFormat(name);
      if (format !== 'zip') {
        return {
          id: this.newId(),
          source,
          displayName: name,
          kind: 'file',
          mime,
          size: bytes.byteLength,
          bytes,
          cachePath: null,
          text: null,
          truncatedText: false,
          archive: null,
          sourcePath: null,
          generation: epoch,
          mediaPath: null,
        };
      }
      if (bytes.byteLength > MAX_DOCUMENT_BYTES) {
        throw new HarnessError('文件过大，超过 64 MiB 上限', { code: 'too_large' });
      }
      return {
        id: this.newId(),
        source,
        displayName: name,
        kind: 'archive',
        mime,
        size: bytes.byteLength,
        bytes,
        cachePath: null,
        text: null,
        truncatedText: false,
        archive: listLocalZip(bytes),
        sourcePath: null,
        generation: epoch,
        mediaPath: null,
      };
    }
    if (archiveFormat(name) && isUnsupportedArchive(name)) {
      return {
        id: this.newId(),
        source,
        displayName: name,
        kind: 'file',
        mime,
        size: bytes.byteLength,
        bytes,
        cachePath: null,
        text: null,
        truncatedText: false,
        archive: null,
        sourcePath: null,
        generation: epoch,
        mediaPath: null,
      };
    }
    if (bytes.byteLength > MAX_DOCUMENT_BYTES) {
      throw new HarnessError('文件过大，超过 64 MiB 上限', { code: 'too_large' });
    }
    const cachePath = await this.maybeCache(name, bytes, epoch);
    if (kind === 'text' || kind === 'markdown' || kind === 'html' || kind === 'svg') {
      const maxBytes = kind === 'html' || kind === 'svg' ? MAX_DOCUMENT_BYTES : PREVIEW_TEXT_LIMIT * 4;
      const decoded = decoderFor(bytes, maxBytes);
      return {
        id: this.newId(),
        source,
        displayName: name,
        kind,
        mime,
        size: bytes.byteLength,
        bytes,
        cachePath,
        text: decoded.text,
        truncatedText: decoded.truncated || (kind === 'html' || kind === 'svg' ? bytes.byteLength > MAX_DOCUMENT_BYTES : false),
        archive: null,
        sourcePath: null,
        generation: epoch,
        mediaPath: null,
      };
    }
    return {
      id: this.newId(),
      source,
      displayName: name,
      kind,
      mime,
      size: bytes.byteLength,
      bytes,
      cachePath,
      text: null,
      truncatedText: false,
      archive: null,
      sourcePath: null,
      generation: epoch,
      mediaPath: null,
    };
  }

  private async prepareNodeAttachment(
    source: Extract<PreviewSource, { kind: 'node-attachment' }>,
    epoch: number,
  ): Promise<PreparedPreview> {
    const session = this.deps.currentSession();
    if (!session) throw new HarnessError('尚未连接节点', { code: 'not_connected', source: 'CLIENT' });
    const generation = session.ref.generation;
    const name = source.displayName || source.path.split('/').pop() || '文件';
    const mime = source.mime || mimeForExtension(name);
    const kind = previewKind(name, mime);
    const stale = () =>
      epoch !== this.cacheEpoch ||
      session.ref.generation !== generation ||
      !this.deps.isSessionCurrent(session);

    if (kind === 'audio' || kind === 'video') {
      return {
        id: this.newId(),
        source,
        displayName: name,
        kind,
        mime,
        size: source.size ?? 0,
        bytes: null,
        cachePath: null,
        text: null,
        truncatedText: false,
        archive: null,
        sourcePath: source.path,
        generation,
        mediaPath: null,
      };
    }
    if (kind === 'archive') {
      try {
        const listing = await session.client.archiveList(source.path);
        if (stale()) {
          throw new HarnessError('节点已切换，预览已取消', {
            code: 'stale_connection',
            stale: true,
            aborted: true,
          });
        }
        return {
          id: this.newId(),
          source,
          displayName: name,
          kind: 'archive',
          mime,
          size: source.size ?? 0,
          bytes: null,
          cachePath: null,
          text: null,
          truncatedText: false,
          archive: listing,
          sourcePath: source.path,
          generation,
          mediaPath: null,
        };
      } catch (error) {
        if (error instanceof HarnessError && error.isNodeAuthRejected) {
          throw error;
        }
        throw error;
      }
    }
    if (isUnsupportedArchive(name)) {
      return {
        id: this.newId(),
        source,
        displayName: name,
        kind: 'file',
        mime,
        size: source.size ?? 0,
        bytes: null,
        cachePath: null,
        text: null,
        truncatedText: false,
        archive: null,
        sourcePath: source.path,
        generation,
        mediaPath: null,
      };
    }
    const result = await session.client.fetchAttachmentBytes(source.path, {
      maxBytes: MAX_DOCUMENT_BYTES,
    });
    if (stale()) {
      throw new HarnessError('节点已切换，预览已取消', {
        code: 'stale_connection',
        stale: true,
        aborted: true,
      });
    }
    const bytes = result.bytes;
    const cachePath = await this.maybeCache(
      `${safeSegment(session.ref.harnessId)}-g${generation}-${safeFileName(name)}`,
      bytes,
      generation,
    );
    if (stale()) {
      throw new HarnessError('节点已切换，预览已取消', {
        code: 'stale_connection',
        stale: true,
        aborted: true,
      });
    }
    const resolvedMime = mime || result.contentType || 'application/octet-stream';
    if (kind === 'text' || kind === 'markdown' || kind === 'html' || kind === 'svg') {
      const maxBytes = kind === 'html' || kind === 'svg' ? MAX_DOCUMENT_BYTES : PREVIEW_TEXT_LIMIT * 4;
      const decoded = decoderFor(bytes, maxBytes);
      const keepFull = kind === 'html' || kind === 'svg';
      return {
        id: this.newId(),
        source,
        displayName: name,
        kind,
        mime: resolvedMime,
        size: bytes.byteLength,
        bytes,
        cachePath,
        text: keepFull ? utf8Decode(bytes) : decoded.text,
        truncatedText: decoded.truncated || (keepFull && utf8Decode(bytes).length > PREVIEW_TEXT_LIMIT),
        archive: null,
        sourcePath: source.path,
        generation,
        mediaPath: null,
      };
    }
    return {
      id: this.newId(),
      source,
      displayName: name,
      kind,
      mime: resolvedMime,
      size: bytes.byteLength,
      bytes,
      cachePath,
      text: null,
      truncatedText: false,
      archive: null,
      sourcePath: source.path,
      generation,
      mediaPath: null,
    };
  }

  private async prepareExternalImage(
    source: Extract<PreviewSource, { kind: 'external-https-image' }>,
    epoch: number,
  ): Promise<PreparedPreview> {
    let url: URL;
    try {
      url = new URL(source.url);
    } catch {
      throw new HarnessError('外链图片地址无效', { code: 'invalid_url', source: 'CLIENT' });
    }
    if (url.protocol !== 'https:') {
      throw new HarnessError('外链图片只允许 HTTPS', { code: 'insecure_origin', source: 'CLIENT' });
    }
    const response = await this.deps.transport.request({
      method: 'GET',
      url: source.url,
      headers: { Accept: 'image/*' },
      timeoutMs: 20_000,
      followRedirects: false,
      allowLoopbackHttp: false,
      phase: 'ATTACHMENT',
    });
    if (response.status < 200 || response.status >= 300) {
      throw new HarnessError(`外部图片加载失败（HTTP ${response.status}）`, {
        status: response.status,
        code: `http_${response.status}`,
        phase: 'ATTACHMENT',
      });
    }
    const declared = Number(
      Object.entries(response.headers).find(([k]) => k.toLowerCase() === 'content-length')?.[1] ?? '-1',
    );
    if (declared > MAX_EXTERNAL_IMAGE_BYTES) {
      throw new HarnessError('外链图片超过 25 MiB 上限', { code: 'too_large', phase: 'ATTACHMENT' });
    }
    let bytes: Uint8Array;
    if (response.bodyBase64 != null) {
      bytes = base64ToBytes(response.bodyBase64);
    } else {
      bytes = utf8Encode(response.bodyText);
    }
    if (bytes.byteLength > MAX_EXTERNAL_IMAGE_BYTES) {
      throw new HarnessError('外链图片超过 25 MiB 上限', { code: 'too_large', phase: 'ATTACHMENT' });
    }
    if (epoch !== this.cacheEpoch) {
      throw new HarnessError('会话已切换，预览已取消', { code: 'stale_connection', stale: true, aborted: true });
    }
    const contentType =
      Object.entries(response.headers).find(([k]) => k.toLowerCase() === 'content-type')?.[1] ??
      mimeForExtension(source.displayName) ??
      'image/png';
    const mime = contentType.split(';')[0].trim() || 'image/png';
    const cachePath = await this.maybeCache(source.displayName, bytes, 0);
    return {
      id: this.newId(),
      source,
      displayName: source.displayName || '图片',
      kind: mime === 'image/svg+xml' || isSvg(source.displayName) ? 'svg' : 'image',
      mime,
      size: bytes.byteLength,
      bytes,
      cachePath,
      text: null,
      truncatedText: false,
      archive: null,
      sourcePath: null,
      generation: 0,
      mediaPath: null,
    };
  }

  /**
   * Download a node media attachment into the isolated cache using auth headers.
   * The native download preserves Range/206 semantics when requested by callers.
   */
  async prepareMediaFile(prepared: PreparedPreview, options: { range?: string } = {}): Promise<PreparedPreview> {
    if (prepared.mediaPath) return prepared;
    if (!prepared.sourcePath) return prepared;
    const session = this.deps.currentSession();
    if (!session) throw new HarnessError('尚未连接节点', { code: 'not_connected', source: 'CLIENT' });
    if (session.ref.generation !== prepared.generation) {
      throw new HarnessError('节点已切换，预览已取消', { code: 'stale_connection', stale: true, aborted: true });
    }
    const safeName = safeFileName(prepared.displayName);
    const result = await session.client.downloadAttachment(prepared.sourcePath, {
      maxBytes: Number.MAX_SAFE_INTEGER,
      fileName: safeName,
    });
    return {
      ...prepared,
      mediaPath: result.path,
      cachePath: result.path ?? prepared.cachePath,
      size: result.size || prepared.size,
      mime: prepared.mime || result.contentType || mimeForExtension(prepared.displayName),
    };
  }

  async exportToCache(prepared: PreparedPreview): Promise<string | null> {
    if (prepared.cachePath) return prepared.cachePath;
    if (prepared.bytes) {
      const path = await this.maybeCache(prepared.displayName, prepared.bytes, prepared.generation);
      return path;
    }
    if (prepared.sourcePath) {
      const downloaded = await this.prepareMediaFile(prepared);
      return downloaded.mediaPath ?? downloaded.cachePath;
    }
    return null;
  }

  dataUri(prepared: PreparedPreview): string | null {
    if (!prepared.bytes) return null;
    const mime = prepared.mime || mimeForExtension(prepared.displayName) || 'application/octet-stream';
    return `data:${mime};base64,${bytesToBase64(prepared.bytes)}`;
  }

  /** Build a node attachment source for history/task/plan/markdown links. */
  static nodeSource(
    path: string,
    options: {
      displayName?: string;
      size?: number | null;
      mime?: string | null;
      source?: Extract<PreviewSource, { kind: 'node-attachment' }>['source'];
      id?: string;
    } = {},
  ): PreviewSource {
    const displayName =
      options.displayName ||
      path.split('/').pop()?.split('\\').pop() ||
      path;
    return {
      kind: 'node-attachment',
      id: options.id ?? `node:${path}`,
      displayName,
      path,
      source: options.source ?? 'history',
      size: options.size ?? null,
      mime:
        options.mime ||
        mimeForExtension(displayName) ||
        (isMarkdown(displayName) ? 'text/markdown' : null),
    };
  }

  static inlineSource(
    displayName: string,
    text: string,
    mime = 'text/plain',
    id?: string,
  ): PreviewSource {
    return {
      kind: 'inline-text',
      id: id ?? `inline:${hashString(`${displayName}:${text.slice(0, 64)}`)}`,
      displayName,
      text,
      mime,
    };
  }

  static externalImageSource(url: string, displayName?: string, id?: string): PreviewSource {
    const fallback = url.split('/').pop()?.split('?')[0] || '图片';
    return {
      kind: 'external-https-image',
      id: id ?? `https:${hashString(url)}`,
      displayName: displayName || fallback,
      url,
      size: null,
    };
  }

  static createZipForTests(files: Array<{ name: string; data: Uint8Array }>): Uint8Array {
    return createStoredZip(files);
  }
}

export function previewExtension(name: string): string {
  return extensionOf(name);
}

export function previewRequestForSource(source: PreviewSource, focusSeq?: number): PreviewRequest {
  return { source, focusSeq };
}

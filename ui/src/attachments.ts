/**
 * Authenticated attachment loading with generation-scoped Blob object URLs.
 * - Remote attachments are fetched with the node Bearer header and converted to
 *   a Blob URL (never a node key in an <img> query string).
 * - Switching nodes / clearing the connection revokes every created URL.
 * - External image URLs never pass through this module.
 */
import {
  addGenerationListener,
  getConnectionGeneration,
  isNodeConfigured,
} from "./connection.ts";
import { encodeAttachmentQuery, fetchAttachment } from "./harnessClient.ts";

interface CachedAttachment {
  url: string;
  generation: number;
}

const cache = new Map<string, CachedAttachment>();
const pending = new Map<string, Promise<string>>();
const listeners = new Set<() => void>();

function keyFor(path: string): string {
  return `${getConnectionGeneration()}:${path}`;
}

function notify(): void {
  for (const listener of Array.from(listeners)) {
    try {
      listener();
    } catch {
      // ignore listener errors
    }
  }
}

export function legacyAttachmentUrl(path: string): string {
  return `/api/attachment?path=${encodeAttachmentQuery(path)}`;
}

/** Synchronous URL for rendering: cached blob URL, legacy route, or empty. */
export function getAttachmentUrl(path: string | undefined): string {
  if (!path) return "";
  if (!isNodeConfigured()) return legacyAttachmentUrl(path);
  return cache.get(keyFor(path))?.url ?? "";
}

export function subscribeAttachmentUrls(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function releaseAttachmentUrls(): void {
  for (const entry of cache.values()) {
    try {
      URL.revokeObjectURL(entry.url);
    } catch {
      // ignore
    }
  }
  cache.clear();
  pending.clear();
  notify();
}

addGenerationListener(() => {
  releaseAttachmentUrls();
});

/** Fetch an attachment with the selected node's Bearer auth. */
export async function ensureAttachmentUrl(path: string): Promise<string> {
  if (!path) return "";
  if (!isNodeConfigured()) return legacyAttachmentUrl(path);
  const key = keyFor(path);
  const cached = cache.get(key);
  if (cached) return cached.url;
  const inFlight = pending.get(key);
  if (inFlight) return inFlight;
  const generation = getConnectionGeneration();
  let promise!: Promise<string>;
  promise = (async () => {
    try {
      const result = await fetchAttachment(path);
      if (getConnectionGeneration() !== generation) {
        // The node changed while the bytes were in flight; never cache them.
        return "";
      }
      const blob = new Blob([result.bytes], { type: result.contentType });
      const url = URL.createObjectURL(blob);
      cache.set(key, { url, generation });
      notify();
      return url;
    } finally {
      if (pending.get(key) === promise) pending.delete(key);
    }
  })();
  pending.set(key, promise);
  return promise;
}

export async function attachmentBytes(path: string): Promise<ArrayBuffer> {
  if (!isNodeConfigured()) {
    const response = await fetch(legacyAttachmentUrl(path));
    if (!response.ok) {
      throw new Error(`HTTP ${response.status}`);
    }
    return response.arrayBuffer();
  }
  const result = await fetchAttachment(path);
  return result.bytes;
}

/** Exposed for tests. */
export function attachmentCacheSize(): number {
  return cache.size;
}

/** Persist the chat composer draft (text, quotes, @-mentions, and file bytes). */

import type { WorkspaceMention } from "../types.ts";
import { fileFromLocalPath, localFileMeta } from "./localAttachment.ts";

export const COMPOSER_DRAFT_DB = "xgrass-composer-draft";
export const COMPOSER_DRAFT_STORE = "drafts";
const LOCAL_PREFIX = "xgrass.composerDraft:";
const DRAFT_VERSION = 1 as const;

export interface ComposerDraftSnapshot {
  text: string;
  files: File[];
  mentions: WorkspaceMention[];
  quotes: string[];
}

export interface StoredComposerFile {
  name: string;
  type: string;
  lastModified: number;
  blob: Blob;
  localPath?: string;
  size?: number;
}

export interface StoredComposerDraft {
  v: typeof DRAFT_VERSION;
  text: string;
  mentions: WorkspaceMention[];
  quotes: string[];
  files: StoredComposerFile[];
  updatedAt: number;
}

export interface ComposerDraftStore {
  get(key: string): Promise<StoredComposerDraft | null>;
  set(key: string, value: StoredComposerDraft): Promise<void>;
  delete(key: string): Promise<void>;
}

export interface ComposerDraftLocalStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

interface LocalComposerDraft {
  v: typeof DRAFT_VERSION;
  text: string;
  mentions: WorkspaceMention[];
  quotes: string[];
}

let fileStore: ComposerDraftStore | null = null;
let localStore: ComposerDraftLocalStorage | null | undefined;

export function chatComposerDraftKey(nodeId: string): string {
  return `chat:${nodeId}`;
}

export function taskComposerDraftKey(nodeId: string, taskId: number): string {
  return `task:${nodeId}:${taskId}`;
}

export function emptyComposerDraft(): ComposerDraftSnapshot {
  return { text: "", files: [], mentions: [], quotes: [] };
}

export function isEmptyComposerDraft(snapshot: ComposerDraftSnapshot): boolean {
  return (
    snapshot.text === "" &&
    snapshot.files.length === 0 &&
    snapshot.mentions.length === 0 &&
    snapshot.quotes.length === 0
  );
}

export function filesSignature(files: File[]): string {
  return files
    .map((file) => {
      const local = localFileMeta(file);
      const size = local?.size ?? file.size;
      const path = local?.path ?? "";
      return `${file.name}:${size}:${file.lastModified}:${file.type}:${path}`;
    })
    .join("|");
}

export function setComposerDraftStore(store: ComposerDraftStore | null): void {
  fileStore = store;
}

export function setComposerDraftLocalStorage(
  storage: ComposerDraftLocalStorage | null | undefined,
): void {
  localStore = storage;
}

function resolveLocalStorage(): ComposerDraftLocalStorage | null {
  if (localStore !== undefined) return localStore;
  try {
    const storage = globalThis.localStorage;
    return storage ?? null;
  } catch {
    return null;
  }
}

function localKey(key: string): string {
  return `${LOCAL_PREFIX}${encodeURIComponent(key)}`;
}

export function cloneMentions(mentions: WorkspaceMention[]): WorkspaceMention[] {
  const next: WorkspaceMention[] = [];
  for (const mention of mentions) {
    if (!mention || typeof mention.path !== "string") continue;
    if (mention.kind !== "file" && mention.kind !== "dir") continue;
    next.push({ path: mention.path, kind: mention.kind });
  }
  return next;
}

export function cloneQuotes(quotes: string[]): string[] {
  return quotes.filter((quote) => typeof quote === "string");
}

function parseLocalDraft(raw: string | null): LocalComposerDraft | null {
  if (!raw) return null;
  try {
    const parsed = JSON.parse(raw) as Partial<LocalComposerDraft>;
    if (parsed?.v !== DRAFT_VERSION || typeof parsed.text !== "string") return null;
    return {
      v: DRAFT_VERSION,
      text: parsed.text,
      mentions: cloneMentions(Array.isArray(parsed.mentions) ? parsed.mentions : []),
      quotes: cloneQuotes(Array.isArray(parsed.quotes) ? parsed.quotes : []),
    };
  } catch {
    return null;
  }
}

export function readLocalComposerDraft(key: string): ComposerDraftSnapshot | null {
  const storage = resolveLocalStorage();
  if (!storage) return null;
  let raw: string | null = null;
  try {
    raw = storage.getItem(localKey(key));
  } catch {
    return null;
  }
  const parsed = parseLocalDraft(raw);
  if (!parsed) return null;
  return {
    text: parsed.text,
    files: [],
    mentions: parsed.mentions,
    quotes: parsed.quotes,
  };
}

function writeLocalComposerDraft(key: string, snapshot: ComposerDraftSnapshot): void {
  const storage = resolveLocalStorage();
  if (!storage) return;
  const payload: LocalComposerDraft = {
    v: DRAFT_VERSION,
    text: snapshot.text,
    mentions: cloneMentions(snapshot.mentions),
    quotes: cloneQuotes(snapshot.quotes),
  };
  try {
    if (isEmptyComposerDraft(snapshot)) storage.removeItem(localKey(key));
    else storage.setItem(localKey(key), JSON.stringify(payload));
  } catch {
    // Quota or private mode: IndexedDB still keeps a copy.
  }
}

function clearLocalComposerDraft(key: string): void {
  const storage = resolveLocalStorage();
  if (!storage) return;
  try {
    storage.removeItem(localKey(key));
  } catch {
    // ignore
  }
}

async function filesToStored(files: File[]): Promise<StoredComposerFile[]> {
  const stored: StoredComposerFile[] = [];
  for (const file of files) {
    try {
      const local = localFileMeta(file);
      stored.push({
        name: file.name,
        type: file.type,
        lastModified: file.lastModified,
        blob: local ? new Blob() : file,
        localPath: local?.path,
        size: local?.size,
      });
    } catch {
      // Skip a file that cannot be snapshotted.
    }
  }
  return stored;
}

export function storedFilesToFiles(files: StoredComposerFile[]): File[] {
  const next: File[] = [];
  for (const file of files) {
    if (!file || typeof file.name !== "string") continue;
    try {
      if (typeof file.localPath === "string" && file.localPath) {
        next.push(
          fileFromLocalPath(
            file.localPath,
            file.name,
            typeof file.size === "number" ? file.size : 0,
            typeof file.type === "string" ? file.type : "",
          ),
        );
        continue;
      }
      if (!file.blob) continue;
      const restored = new File([file.blob], file.name, {
        type: typeof file.type === "string" ? file.type : "",
        lastModified:
          typeof file.lastModified === "number" ? file.lastModified : Date.now(),
      });
      next.push(restored);
    } catch {
      // Skip a blob the runtime cannot wrap.
    }
  }
  return next;
}

function isStoredDraft(value: unknown): value is StoredComposerDraft {
  if (!value || typeof value !== "object") return false;
  const record = value as StoredComposerDraft;
  return (
    record.v === DRAFT_VERSION &&
    typeof record.text === "string" &&
    Array.isArray(record.mentions) &&
    Array.isArray(record.quotes) &&
    Array.isArray(record.files)
  );
}

export function createMemoryComposerDraftStore(): ComposerDraftStore {
  const data = new Map<string, StoredComposerDraft>();
  return {
    async get(key) {
      return data.get(key) ?? null;
    },
    async set(key, value) {
      data.set(key, value);
    },
    async delete(key) {
      data.delete(key);
    },
  };
}

function indexedDbStore(): ComposerDraftStore {
  const open = (): Promise<IDBDatabase> =>
    new Promise((resolve, reject) => {
      const request = indexedDB.open(COMPOSER_DRAFT_DB, 1);
      request.onupgradeneeded = () => {
        const db = request.result;
        if (!db.objectStoreNames.contains(COMPOSER_DRAFT_STORE)) {
          db.createObjectStore(COMPOSER_DRAFT_STORE);
        }
      };
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error ?? new Error("indexedDB open failed"));
    });

  const withStore = async <T,>(
    mode: IDBTransactionMode,
    run: (store: IDBObjectStore) => IDBRequest<T>,
  ): Promise<T> => {
    const db = await open();
    try {
      return await new Promise<T>((resolve, reject) => {
        const tx = db.transaction(COMPOSER_DRAFT_STORE, mode);
        const request = run(tx.objectStore(COMPOSER_DRAFT_STORE));
        request.onsuccess = () => resolve(request.result);
        request.onerror = () =>
          reject(request.error ?? new Error("indexedDB request failed"));
      });
    } finally {
      db.close();
    }
  };

  return {
    async get(key) {
      const value = await withStore("readonly", (store) => store.get(key));
      return isStoredDraft(value) ? value : null;
    },
    async set(key, value) {
      await withStore("readwrite", (store) => store.put(value, key));
    },
    async delete(key) {
      await withStore("readwrite", (store) => store.delete(key));
    },
  };
}

function resolveFileStore(): ComposerDraftStore | null {
  if (fileStore) return fileStore;
  try {
    if (typeof indexedDB === "undefined") return null;
    fileStore = indexedDbStore();
    return fileStore;
  } catch {
    return null;
  }
}

export async function persistComposerDraft(
  key: string,
  snapshot: ComposerDraftSnapshot,
  options: { filesChanged?: boolean; localOnly?: boolean } = {},
): Promise<void> {
  if (isEmptyComposerDraft(snapshot)) {
    clearLocalComposerDraft(key);
    const store = resolveFileStore();
    if (store) await store.delete(key).catch(() => {});
    return;
  }
  writeLocalComposerDraft(key, snapshot);
  if (options.localOnly) return;
  const store = resolveFileStore();
  if (!store) return;
  try {
    const existing = options.filesChanged ? null : await store.get(key);
    const files =
      existing && !options.filesChanged
        ? existing.files
        : await filesToStored(snapshot.files);
    await store.set(key, {
      v: DRAFT_VERSION,
      text: snapshot.text,
      mentions: cloneMentions(snapshot.mentions),
      quotes: cloneQuotes(snapshot.quotes),
      files,
      updatedAt: Date.now(),
    });
  } catch {
    // Quota or a locked profile: keep the localStorage copy.
  }
}

export async function loadComposerDraft(
  key: string,
): Promise<ComposerDraftSnapshot | null> {
  const local = readLocalComposerDraft(key);
  const store = resolveFileStore();
  const stored = store ? await store.get(key).catch(() => null) : null;
  if (!local && !stored) return null;
  return {
    text: local?.text ?? stored?.text ?? "",
    mentions: local?.mentions ?? cloneMentions(stored?.mentions ?? []),
    quotes: local?.quotes ?? cloneQuotes(stored?.quotes ?? []),
    files: stored ? storedFilesToFiles(stored.files) : [],
  };
}

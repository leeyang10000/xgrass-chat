/**
 * App logo loading core: pure helpers plus a dependency-injected store.
 *
 * The Harness serves each app's logo at `GET /api/apps/logo?key=&rev=` as a
 * square opaque PNG. This module owns everything that is not React or DOM:
 * URL construction, `rev` validation, the bounded cache, request coalescing,
 * capped retry/backoff and blob URL lifetime. It has no imports so it can be
 * unit-tested with `node --test`; `appLogo.ts` wires the real transport.
 */

/** `rev` is an opaque id: `[A-Za-z0-9._-]`, at most 64 characters. */
export const APP_LOGO_REV_MAX = 64;
/** Logos are 512x512 PNGs; anything above this is not a logo. */
export const APP_LOGO_MAX_BYTES = 2 * 1024 * 1024;
/** Upper bound of cached logos (blob URLs). In-use entries are never evicted. */
export const APP_LOGO_CACHE_MAX = 64;
/** Delay before retry 1, 2, 3 after a transient failure; then give up. */
export const APP_LOGO_RETRY_DELAYS_MS: readonly number[] = [1000, 3000, 9000];
/** After retries are exhausted, a new subscriber may try again after this. */
export const APP_LOGO_FAILURE_COOLDOWN_MS = 60_000;

const REV_PATTERN = /^[A-Za-z0-9._-]+$/;
const PERMANENT_STATUSES = new Set([400, 404, 410, 413, 415]);

/** Returns the rev when it satisfies the host contract, otherwise null. */
export function normalizeLogoRev(value: unknown): string | null {
  if (typeof value !== "string") return null;
  if (value.length === 0 || value.length > APP_LOGO_REV_MAX) return null;
  return REV_PATTERN.test(value) ? value : null;
}

/** Request path (resolved against the node origin by the transport). */
export function appLogoPath(key: string, rev?: string | null): string {
  const base = `/api/apps/logo?key=${encodeURIComponent(key)}`;
  const safeRev = normalizeLogoRev(rev);
  return safeRev ? `${base}&rev=${safeRev}` : base;
}

/** Cache identity: `key + rev`. `@` inside a key is percent-encoded, so it is unambiguous. */
export function appLogoCacheKey(key: string, rev: string | null | undefined): string {
  return `${encodeURIComponent(key)}@${rev ?? ""}`;
}

const PNG_SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

export function isPngBytes(bytes: ArrayBuffer | Uint8Array): boolean {
  const view = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  if (view.length < PNG_SIGNATURE.length) return false;
  return PNG_SIGNATURE.every((byte, index) => view[index] === byte);
}

export type LogoFailureKind = "aborted" | "permanent" | "transient";

/** Duck-typed so it works for HarnessError, AbortError and plain test errors. */
export function classifyLogoFailure(error: unknown): LogoFailureKind {
  if (!error || typeof error !== "object") return "transient";
  const e = error as {
    name?: unknown;
    code?: unknown;
    status?: unknown;
    aborted?: unknown;
    stale?: unknown;
  };
  if (e.aborted === true || e.stale === true || e.name === "AbortError") {
    return "aborted";
  }
  if (e.code === "invalid_logo") return "permanent";
  if (typeof e.status === "number" && PERMANENT_STATUSES.has(e.status)) {
    return "permanent";
  }
  return "transient";
}

/**
 * Oldest-first keys to drop so that `entries.size <= max`. Entries that are
 * still referenced by a mounted component are never selected, so a visible
 * logo's blob URL is never revoked underneath it.
 */
export function pickEvictions(
  entries: ReadonlyMap<string, { refs: number }>,
  max: number,
): string[] {
  const over = entries.size - max;
  if (over <= 0) return [];
  const out: string[] = [];
  for (const [key, entry] of entries) {
    if (out.length >= over) break;
    if (entry.refs === 0) out.push(key);
  }
  return out;
}

export type AppLogoStatus = "idle" | "loading" | "ready" | "failed";

export interface AppLogoSnapshot {
  readonly status: AppLogoStatus;
  readonly url: string | null;
}

export const APP_LOGO_IDLE: AppLogoSnapshot = Object.freeze({
  status: "idle",
  url: null,
});

export interface AppLogoDeps {
  /** Authenticated GET; must reject with an error carrying `status` on non-2xx. */
  fetchLogo(path: string, signal: AbortSignal): Promise<ArrayBuffer>;
  createUrl(bytes: ArrayBuffer): string;
  revokeUrl(url: string): void;
  setTimer(fn: () => void, ms: number): unknown;
  clearTimer(handle: unknown): void;
  now(): number;
  maxEntries?: number;
}

export interface AppLogoStore {
  /** Stable object identity until the entry's state changes. */
  getSnapshot(key: string, rev: string): AppLogoSnapshot;
  /** Starts (or joins) the load. The returned function releases the subscription. */
  subscribe(key: string, rev: string, listener: () => void): () => void;
  /** The `<img>` could not decode the blob: stop showing it, do not retry. */
  reportBroken(key: string, rev: string): void;
  /** Connection changed: drop all bytes, reload what is still on screen. */
  reset(): void;
  size(): number;
}

interface Entry {
  cacheKey: string;
  key: string;
  rev: string;
  refs: number;
  listeners: Set<() => void>;
  snapshot: AppLogoSnapshot;
  controller: AbortController | null;
  timer: unknown;
  attempts: number;
  failedAt: number;
  permanent: boolean;
  /** A newer rev of the same app exists; revoke as soon as nobody uses it. */
  stale: boolean;
}

function invalidLogoError(): Error {
  return Object.assign(new Error("invalid app logo"), { code: "invalid_logo" });
}

export function createAppLogoStore(deps: AppLogoDeps): AppLogoStore {
  const maxEntries = deps.maxEntries ?? APP_LOGO_CACHE_MAX;
  const entries = new Map<string, Entry>();

  function emit(entry: Entry): void {
    for (const listener of Array.from(entry.listeners)) {
      try {
        listener();
      } catch {
        // a faulty listener must not break the others
      }
    }
  }

  function setSnapshot(
    entry: Entry,
    status: AppLogoStatus,
    url: string | null,
  ): void {
    if (entry.snapshot.status === status && entry.snapshot.url === url) return;
    entry.snapshot = { status, url };
    emit(entry);
  }

  function cancelWork(entry: Entry): void {
    if (entry.controller) {
      entry.controller.abort();
      entry.controller = null;
    }
    if (entry.timer !== null) {
      deps.clearTimer(entry.timer);
      entry.timer = null;
    }
  }

  function dispose(entry: Entry): void {
    cancelWork(entry);
    const url = entry.snapshot.url;
    entry.snapshot = APP_LOGO_IDLE;
    if (url) deps.revokeUrl(url);
    if (entries.get(entry.cacheKey) === entry) entries.delete(entry.cacheKey);
  }

  function enforceCap(): void {
    for (const cacheKey of pickEvictions(entries, maxEntries)) {
      const entry = entries.get(cacheKey);
      if (entry) dispose(entry);
    }
  }

  function fail(entry: Entry, permanent: boolean): void {
    entry.permanent = permanent;
    entry.failedAt = deps.now();
    setSnapshot(entry, "failed", null);
  }

  function scheduleRetry(entry: Entry): void {
    const delay = APP_LOGO_RETRY_DELAYS_MS[entry.attempts];
    if (delay === undefined) {
      fail(entry, false);
      return;
    }
    entry.attempts += 1;
    // Stays "loading": the emoji is shown, nothing flickers between attempts.
    entry.timer = deps.setTimer(() => {
      entry.timer = null;
      if (entry.refs > 0 && entry.snapshot.status === "loading") begin(entry);
    }, delay);
  }

  async function run(entry: Entry, controller: AbortController): Promise<void> {
    try {
      const bytes = await deps.fetchLogo(
        appLogoPath(entry.key, entry.rev),
        controller.signal,
      );
      if (entry.controller !== controller) return;
      if (
        !bytes ||
        bytes.byteLength === 0 ||
        bytes.byteLength > APP_LOGO_MAX_BYTES ||
        !isPngBytes(bytes)
      ) {
        throw invalidLogoError();
      }
      const url = deps.createUrl(bytes);
      entry.controller = null;
      entry.attempts = 0;
      entry.permanent = false;
      setSnapshot(entry, "ready", url);
      enforceCap();
    } catch (error) {
      if (entry.controller !== controller) return;
      entry.controller = null;
      const kind = classifyLogoFailure(error);
      if (kind === "aborted") {
        setSnapshot(entry, "idle", null);
      } else if (kind === "permanent") {
        fail(entry, true);
      } else {
        scheduleRetry(entry);
      }
    }
  }

  /** One network attempt; does not touch the retry counter. */
  function begin(entry: Entry): void {
    if (entry.timer !== null) {
      deps.clearTimer(entry.timer);
      entry.timer = null;
    }
    const controller = new AbortController();
    entry.controller = controller;
    setSnapshot(entry, "loading", null);
    void run(entry, controller);
  }

  function shouldLoad(entry: Entry): boolean {
    if (entry.snapshot.status === "idle") return true;
    return (
      entry.snapshot.status === "failed" &&
      !entry.permanent &&
      deps.now() - entry.failedAt >= APP_LOGO_FAILURE_COOLDOWN_MS
    );
  }

  function retireOtherRevs(current: Entry): void {
    for (const other of Array.from(entries.values())) {
      if (other === current || other.key !== current.key) continue;
      if (other.rev === current.rev) continue;
      if (other.refs === 0) dispose(other);
      else other.stale = true;
    }
  }

  function onUnreferenced(entry: Entry): void {
    cancelWork(entry);
    if (entry.snapshot.status === "loading") entry.snapshot = APP_LOGO_IDLE;
    if (entry.stale || entry.snapshot.status === "idle") dispose(entry);
    else enforceCap();
  }

  const noop = () => {};

  return {
    getSnapshot(key, rev) {
      return entries.get(appLogoCacheKey(key, rev))?.snapshot ?? APP_LOGO_IDLE;
    },
    subscribe(key, rev, listener) {
      if (!key || normalizeLogoRev(rev) === null) return noop;
      const cacheKey = appLogoCacheKey(key, rev);
      let entry = entries.get(cacheKey);
      if (entry) {
        // Touch for LRU order.
        entries.delete(cacheKey);
        entries.set(cacheKey, entry);
      } else {
        entry = {
          cacheKey,
          key,
          rev,
          refs: 0,
          listeners: new Set(),
          snapshot: APP_LOGO_IDLE,
          controller: null,
          timer: null,
          attempts: 0,
          failedAt: 0,
          permanent: false,
          stale: false,
        };
        entries.set(cacheKey, entry);
      }
      const current = entry;
      current.refs += 1;
      current.stale = false;
      retireOtherRevs(current);
      if (shouldLoad(current)) {
        current.attempts = 0;
        begin(current);
      }
      current.listeners.add(listener);
      let active = true;
      return () => {
        if (!active) return;
        active = false;
        current.listeners.delete(listener);
        current.refs -= 1;
        if (current.refs === 0) onUnreferenced(current);
      };
    },
    reportBroken(key, rev) {
      const entry = entries.get(appLogoCacheKey(key, rev));
      if (!entry) return;
      const url = entry.snapshot.url;
      entry.permanent = true;
      entry.failedAt = deps.now();
      setSnapshot(entry, "failed", null);
      if (url) deps.revokeUrl(url);
    },
    reset() {
      for (const entry of Array.from(entries.values())) {
        if (entry.refs === 0) {
          dispose(entry);
          continue;
        }
        cancelWork(entry);
        const url = entry.snapshot.url;
        entry.attempts = 0;
        entry.permanent = false;
        setSnapshot(entry, "idle", null);
        if (url) deps.revokeUrl(url);
        begin(entry);
      }
    },
    size() {
      return entries.size;
    },
  };
}

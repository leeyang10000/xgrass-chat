import type {
  AppActivityEvent,
  AppDiagnostic,
  AppListPayload,
  AppMessageRecord,
  AppOpenRecord,
  AppSummary,
  McpServerInfo,
  SkillInfo,
} from "./types";

import { normalizeLogoRev } from "./lib/appLogoCore.ts";

export const MIN_APP_SPLIT_RATIO = 0.25;
export const MAX_APP_SPLIT_RATIO = 0.75;
export const DEFAULT_APP_SPLIT_RATIO = 0.5;

export function clampAppSplitRatio(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_APP_SPLIT_RATIO;
  return Math.min(MAX_APP_SPLIT_RATIO, Math.max(MIN_APP_SPLIT_RATIO, value));
}

/** Normalize an untyped settings/event value into the persisted 25%–75% range. */
export function normalizeAppSplitRatio(value: unknown): number {
  if (typeof value === "number" && Number.isFinite(value)) {
    return clampAppSplitRatio(value);
  }
  if (typeof value === "string" && value.trim() !== "") {
    const parsed = Number(value);
    if (Number.isFinite(parsed)) return clampAppSplitRatio(parsed);
  }
  return DEFAULT_APP_SPLIT_RATIO;
}

/**
 * Pointer x is the chat pane's right edge. `appSplitRatio` is the right-hand
 * app pane, so invert: dragging right shrinks the app column.
 */
export function splitRatioFromPointer(
  clientX: number,
  left: number,
  width: number,
): number {
  if (!(width > 0)) return DEFAULT_APP_SPLIT_RATIO;
  return clampAppSplitRatio(1 - (clientX - left) / width);
}

/** Keyboard: ArrowLeft moves the splitter left (app pane grows). */
export function splitRatioForKey(current: number, key: string): number | null {
  switch (key) {
    case "ArrowLeft":
      return clampAppSplitRatio(current + 0.02);
    case "ArrowRight":
      return clampAppSplitRatio(current - 0.02);
    case "Home":
      return MIN_APP_SPLIT_RATIO;
    case "End":
      return MAX_APP_SPLIT_RATIO;
    default:
      return null;
  }
}

export function isDevApp(app: Pick<AppSummary, "channel">): boolean {
  return app.channel === "dev";
}

/** Seeded bundled app (`.builtin`); cannot be uninstalled or replaced. */
export function isBuiltinApp(app: Pick<AppSummary, "builtin">): boolean {
  return Boolean(app.builtin);
}

/** Launchpad only offers uninstall for non-builtin apps. */
export function appUninstallable(app: Pick<AppSummary, "builtin">): boolean {
  return !isBuiltinApp(app);
}

/** Launchpad only offers export for non-builtin apps. */
export function appExportable(app: Pick<AppSummary, "builtin">): boolean {
  return !isBuiltinApp(app);
}

/** Settings rows supplied by a running app are read-only. */
export function isAppSourcedMcp(
  server: Pick<McpServerInfo, "source">,
): boolean {
  return server.source === "app";
}

export function isAppSourcedSkill(
  skill: Pick<SkillInfo, "source">,
): boolean {
  return skill.source === "app";
}

/** Host-bundled skills are read-only and always injected for workers. */
export function isBuiltinSkill(skill: Pick<SkillInfo, "source">): boolean {
  return skill.source === "builtin";
}

/**
 * Sandbox for the host AppPane iframe. Nested page frames inherit these flags.
 * `allow-popups` lets `target=_blank` / `window.open` reach the desktop shell,
 * which turns them into in-app Browser tabs instead of swallowing the click.
 */
export const APP_PANE_FRAME_SANDBOX =
  "allow-scripts allow-same-origin allow-forms allow-downloads allow-popups";

/** Valid opaque logo revision, or null when the host has no verified logo. */
export function appLogoRev(
  app: { logo?: string | null } | null | undefined,
): string | null {
  return normalizeLogoRev(app?.logo);
}

/**
 * App messages carry only `appKey`: take the logo revision from the loaded app
 * list. An app that is not in the list yields null, so the card keeps its emoji
 * instead of requesting a logo that may not exist.
 */
export function findAppLogoRev(
  apps: readonly { key: string; logo?: string | null }[] | null | undefined,
  appKey: string,
): string | null {
  if (!apps) return null;
  return appLogoRev(apps.find((app) => app.key === appKey));
}

/** Short emoji/glyph from a manifest `icon`; paths and URLs are rejected. */
export function appEmojiIcon(icon: string | null | undefined): string | null {
  const trimmed = icon?.trim();
  if (!trimmed) return null;
  if ([...trimmed].length > 2) return null;
  if (/[\\/.:]/.test(trimmed)) return null;
  return trimmed;
}

/** Locale key for the app category label; empty/unknown falls back to "other". */
export function appCategoryLabel(category: string | null | undefined): string {
  const trimmed = category?.trim();
  return trimmed ? trimmed : "other";
}

/**
 * Host category key translated through `apps.category.{key}`. Known categories
 * translate; unknown keys keep their original literal text.
 */
export function appCategoryText(
  category: string | null | undefined,
  t: (key: string) => string,
): string {
  const trimmed = category?.trim();
  if (!trimmed || trimmed === "other") return t("apps.categoryOther");
  const key = `apps.category.${trimmed}`;
  const translated = t(key);
  return translated === key ? trimmed : translated;
}

/** Display name/description from app.json i18n[locale], falling back to top level. */
export function localizedAppText(
  app: Pick<AppSummary, "name" | "description" | "i18n">,
  locale: string,
): { name: string; description: string } {
  const entry = app.i18n?.[locale];
  const name = entry?.name?.trim();
  const description = entry?.description?.trim();
  return {
    name: name || app.name,
    description: description || app.description,
  };
}

export function appStatusKey(status: AppSummary["status"]): string {
  switch (status) {
    case "running":
      return "apps.status.running";
    case "error":
      return "apps.status.error";
    case "uninstalled":
      return "apps.status.uninstalled";
    default:
      return "apps.status.stopped";
  }
}

export function emptyAppList(): AppListPayload {
  return { apps: [], diagnostics: [] };
}

/** Host/relay may return 200 with an empty body (`null`) or a partial object. */
export function normalizeAppListPayload(value: unknown): AppListPayload {
  if (!value || typeof value !== "object") return emptyAppList();
  const record = value as { apps?: unknown; diagnostics?: unknown };
  return {
    apps: Array.isArray(record.apps) ? record.apps : [],
    diagnostics: Array.isArray(record.diagnostics) ? record.diagnostics : [],
  };
}

export function upsertApps(
  apps: readonly AppSummary[],
  summary: AppSummary,
): AppSummary[] {
  if (summary.status === "uninstalled") {
    return apps.filter((app) => app.key !== summary.key);
  }
  const index = apps.findIndex((app) => app.key === summary.key);
  if (index === -1) return [...apps, summary];
  const next = [...apps];
  next[index] = { ...next[index], ...summary };
  return next;
}

/** Keep only unique non-empty categories so the filter row stays short. */
export function appCategories(apps: readonly AppSummary[]): string[] {
  const seen = new Set<string>();
  for (const app of apps) {
    const category = app.category?.trim();
    if (category) seen.add(category);
  }
  return Array.from(seen).sort((left, right) => left.localeCompare(right));
}

/** Search and category filtering for the Launchpad grid. */
export function filterApps(
  apps: readonly AppSummary[],
  query: string,
  category: string,
): AppSummary[] {
  const needle = query.trim().toLowerCase();
  return apps.filter((app) => {
    if (category) {
      const own = app.category?.trim() ?? "";
      if (own !== category) return false;
    }
    if (!needle) return true;
    const localized = Object.values(app.i18n ?? {}).flatMap((entry) => [
      entry?.name ?? "",
      entry?.description ?? "",
    ]);
    return [app.name, app.id, app.description, ...localized, app.category ?? "", app.key]
      .join("\n")
      .toLowerCase()
      .includes(needle);
  });
}

export function normalizeAppMessageRecord(raw: unknown): AppMessageRecord | null {
  if (!raw || typeof raw !== "object") return null;
  const record = raw as Record<string, unknown>;
  if (
    typeof record.id !== "string" ||
    !record.id ||
    typeof record.appKey !== "string" ||
    typeof record.appId !== "string" ||
    typeof record.appName !== "string" ||
    typeof record.text !== "string"
  ) {
    return null;
  }
  const channel = record.appChannel === "dev" ? "dev" : "release";
  const timestamp =
    typeof record.timestamp === "number" && Number.isFinite(record.timestamp)
      ? record.timestamp
      : 0;
  return {
    id: record.id,
    appKey: record.appKey,
    appId: record.appId,
    appName: record.appName,
    appIcon: typeof record.appIcon === "string" ? record.appIcon : undefined,
    appChannel: channel,
    appTaskId:
      typeof record.appTaskId === "number" ? record.appTaskId : undefined,
    text: record.text,
    markdown: typeof record.markdown === "string" ? record.markdown : undefined,
    metadata:
      record.metadata && typeof record.metadata === "object"
        ? (record.metadata as Record<string, unknown>)
        : undefined,
    timestamp,
  };
}

export function normalizeAppMessages(raw: unknown): AppMessageRecord[] {
  if (!Array.isArray(raw)) return [];
  const merged: AppMessageRecord[] = [];
  for (const value of raw) {
    const record = normalizeAppMessageRecord(value);
    if (record) merged.push(record);
  }
  return mergeAppMessages([], merged);
}

/** Deduplicate app message records by id, keeping first-seen order. */
export function mergeAppMessages(
  existing: readonly AppMessageRecord[] | undefined,
  incoming: readonly AppMessageRecord[],
): AppMessageRecord[] {
  const result = existing ? [...existing] : [];
  const ids = new Set(result.map((record) => record.id));
  for (const record of incoming) {
    if (ids.has(record.id)) continue;
    ids.add(record.id);
    result.push(record);
  }
  return result;
}

export interface AppPlatformState {
  apps: AppSummary[];
  diagnostics: AppDiagnostic[];
  /** Open app instances in open order; each keeps its own iframe alive. */
  open: AppTabRecord[];
  /** instanceId of the selected tab; always one of `open` when non-empty. */
  selectedKey: string | null;
  splitRatio: number;
}

export type AppProxyPhase =
  | "establishing"
  | "loading"
  | "loaded"
  | "failed";

/** UI fallback if native handshake/entry timeout events are dropped. */
export const APP_PROXY_STALL_MS = {
  establishing: 8_000,
  loading: 12_000,
} as const;

/** Per-instance native loopback proxy binding for remote desktop connections. */
export interface AppProxyBinding {
  handle: string;
  launchUrl: string;
  origin: string;
  nodeId: string;
  generation: number;
  launchSeq: number;
  sessionId?: string | null;
  phase: AppProxyPhase;
  errorCode?: string | null;
}

/** One open host tab: backend open record plus a frontend instance id. */
export interface AppTabRecord extends AppOpenRecord {
  instanceId: string;
  /** Waiting for an open/refresh RPC to deliver a launch ticket. */
  opening?: boolean;
  /** Localized, already-sanitized failure attached to this tab. */
  openError?: string | null;
  /** Present only for remote desktop connections using the native proxy. */
  proxy?: AppProxyBinding;
}

/**
 * Packaged Tauri serves the shell from `http://tauri.localhost` while app
 * iframes load loopback HTTP. That pair is cross-site, so the native proxy
 * holds the HttpOnly app session cookie instead of the WebView. Bootstrap
 * tokens cannot open apps.
 */
export function shouldUseDesktopAppProxy(
  isTauri: boolean,
  connection:
    | { local?: boolean; source?: string; tokenKind?: string }
    | null
    | undefined,
): boolean {
  if (!isTauri || !connection) return false;
  if (connection.tokenKind === "bootstrap") return false;
  return true;
}

/** Localized copy key for native proxy failure codes (never server text). */
export function appProxyErrorReasonKey(code: unknown): string {
  switch (code) {
    case "certificate_untrusted":
      return "apps.proxyError.certificate";
    case "origin_mismatch":
      return "apps.proxyError.originMismatch";
    case "session_invalid":
    case "session_expired":
      return "apps.proxyError.sessionExpired";
    case "app_not_started":
      return "apps.proxyError.appNotStarted";
    case "service_unavailable":
      return "apps.proxyError.serviceUnavailable";
    case "timeout":
      return "apps.proxyError.timeout";
    case "network_error":
      return "apps.proxyError.network";
    default:
      return "apps.proxyError.unknown";
  }
}

/** Status banner for remote desktop launches; hide terminal loaded/failed states. */
export function visibleAppProxyPhase(
  record: Pick<AppTabRecord, "opening" | "proxy">,
  options: { requireProxy: boolean; hasFrame: boolean; hasError: boolean },
): "requesting" | "establishing" | "loading" | null {
  const phase = record.proxy?.phase;
  if (options.hasError) return null;
  if (phase === "establishing" || phase === "loading") return phase;
  if (phase === "loaded" || phase === "failed") return null;
  if (!options.requireProxy) return null;
  if (record.opening) return "requesting";
  if (!record.proxy && !options.hasFrame) return "establishing";
  return null;
}

/** Validated local launch-page URL for a native proxy binding. */
export function resolveProxyLaunchPageUrl(
  proxy: Pick<AppProxyBinding, "launchUrl" | "origin"> | null | undefined,
): string | null {
  if (!proxy || typeof proxy.launchUrl !== "string" || typeof proxy.origin !== "string") {
    return null;
  }
  let parsed: URL;
  try {
    parsed = new URL(proxy.launchUrl);
  } catch {
    return null;
  }
  if (parsed.protocol !== "http:" || parsed.hostname !== "127.0.0.1" || !parsed.port) {
    return null;
  }
  if (parsed.origin !== proxy.origin) return null;
  if (parsed.search || parsed.hash) return null;
  if (!/^\/n\/[A-Za-z0-9_-]+\/apps\/__launch$/.test(parsed.pathname)) {
    return null;
  }
  return parsed.toString();
}

/** Default true: apps open a fresh host tab on every Launchpad click. */
export function isMultiInstanceApp(
  app: Pick<AppSummary, "multiInstance"> | null | undefined,
): boolean {
  return app?.multiInstance !== false;
}

/** Frontend-only instance id used as React key / select / close handle. */
export function createAppInstanceId(): string {
  const webCrypto = globalThis.crypto;
  if (webCrypto && typeof webCrypto.randomUUID === "function") {
    return webCrypto.randomUUID();
  }
  return `app-${Date.now().toString(36)}-${Math.random()
    .toString(36)
    .slice(2, 10)}`;
}

export const EMPTY_APP_PLATFORM_STATE: AppPlatformState = {
  apps: [],
  diagnostics: [],
  open: [],
  selectedKey: null,
  splitRatio: DEFAULT_APP_SPLIT_RATIO,
};

export type AppPlatformAction =
  | { type: "list"; payload: AppListPayload }
  | { type: "catalog"; apps: AppSummary[] }
  /** `instanceId` opens a new instance; omitted is the `app-open` event path. */
  | {
      type: "opened";
      record: AppOpenRecord;
      instanceId?: string;
      /** Worker opens focus an existing same-key instance (or create one). */
      source?: "worker";
      /** Explicit refresh may replace an existing usable launch ticket. */
      replaceTicket?: boolean;
      /** Matched SSE arrived while the matching RPC ticket is still pending. */
      awaitingTicket?: boolean;
      /** Native proxy binding created for this ticket. */
      proxy?: AppProxyBinding;
    }
  | { type: "opening"; instanceId: string }
  | { type: "proxy"; instanceId: string; proxy: AppProxyBinding }
  | {
      type: "proxy-status";
      instanceId: string;
      handle: string;
      nodeId: string;
      generation: number;
      launchSeq: number;
      phase: AppProxyPhase;
      sessionId?: string | null;
      errorCode?: string | null;
      httpStatus?: number | null;
    }
  | { type: "open-failed"; instanceId: string; message: string | null }
  | { type: "closed"; key: string }
  | { type: "select"; key: string }
  | { type: "summary"; summary: AppSummary }
  | { type: "ratio"; ratio: number }
  | { type: "settings"; ratio: unknown }
  | { type: "reset" };

function nonEmptyString(value: string | undefined): string | undefined {
  return typeof value === "string" && value.trim() !== "" ? value : undefined;
}

/**
 * SSE `app-open` never carries a usable launch ticket. Tickets are one-time
 * and bound to the opener's Origin. User/Launchpad opens do not broadcast a
 * page; worker events are a show request. A client that actually displays
 * the iframe POSTs `/api/apps/open` for its own ticket.
 */
export function appOpenRecordForEvent(
  record: AppOpenRecord,
  _source?: string | null,
): AppOpenRecord {
  if (
    record.launch_ticket === undefined &&
    record.launch_url === undefined &&
    record.ticket_expires_at === undefined
  ) {
    return record;
  }
  return {
    ...record,
    launch_url: undefined,
    launch_ticket: undefined,
    ticket_expires_at: undefined,
  };
}

/** Non-blank launch ticket whose optional ISO expiry is still in the future. */
export function hasUsableLaunchTicket(
  record: Pick<AppOpenRecord, "launch_ticket" | "ticket_expires_at">,
  now = Date.now(),
): boolean {
  if (nonEmptyString(record.launch_ticket) === undefined) return false;
  const raw = nonEmptyString(record.ticket_expires_at);
  if (raw === undefined) return true;
  const expires = Date.parse(raw);
  return !Number.isFinite(expires) || expires > now;
}

export interface AppLaunchAutoRefreshContext {
  selected: boolean;
  visible: boolean;
  /** This instance already asked for a fresh ticket once. */
  attempted: boolean;
  refreshing?: boolean;
  now?: number;
}

/**
 * A selected, visible tab that is not already opening and has no usable launch
 * ticket (for example after a hot UI update) should request one fresh ticket.
 * Callers dedupe by instanceId so a failed refresh never loops.
 */
export function shouldAutoRefreshAppLaunch(
  record:
    | Pick<
        AppTabRecord,
        "opening" | "launch_ticket" | "ticket_expires_at" | "proxy"
      >
    | null
    | undefined,
  context: AppLaunchAutoRefreshContext,
): boolean {
  if (!record) return false;
  if (!context.selected || !context.visible) return false;
  if (context.attempted || context.refreshing) return false;
  if (record.opening) return false;
  // An already established proxy session keeps using its in-memory cookie even
  // after the one-time launch ticket expires; never auto-refresh it.
  if (record.proxy) return false;
  return !hasUsableLaunchTicket(record, context.now);
}

/** Retry a failed native proxy at most once automatically. */
export function shouldAutoRecoverAppProxy(
  record: Pick<AppTabRecord, "proxy"> | null | undefined,
  context: {
    selected: boolean;
    visible: boolean;
    attempted: boolean;
    refreshing?: boolean;
  },
): boolean {
  if (!record?.proxy || record.proxy.phase !== "failed") return false;
  if (!context.selected || !context.visible) return false;
  if (context.attempted || context.refreshing) return false;
  return !["certificate_untrusted", "origin_mismatch"].includes(
    record.proxy.errorCode ?? "",
  );
}

export interface MergeOpenRecordOptions {
  replaceTicket?: boolean;
  /** The matched SSE created/updated this tab while its RPC ticket is pending. */
  awaitingTicket?: boolean;
}

export function mergeOpenRecord(
  existing: AppTabRecord,
  record: AppOpenRecord,
  options?: MergeOpenRecordOptions,
): AppTabRecord {
  // A later `app-open` event may carry a freshly issued ticket. Keep the
  // existing usable ticket so the mounted launch iframe and its one-time
  // exchange are not invalidated; only an explicit refresh may swap it.
  const incomingTicket = nonEmptyString(record.launch_ticket);
  const acceptTicket =
    incomingTicket !== undefined &&
    (options?.replaceTicket === true || !hasUsableLaunchTicket(existing));
  const next: AppTabRecord = {
    ...existing,
    app: { ...existing.app, ...record.app },
    url: record.url,
    launch_url: acceptTicket
      ? (nonEmptyString(record.launch_url) ?? existing.launch_url)
      : existing.launch_url,
    launch_ticket: acceptTicket ? incomingTicket : existing.launch_ticket,
    ticket_expires_at: acceptTicket
      ? record.ticket_expires_at
      : existing.ticket_expires_at,
  };
  if (acceptTicket) {
    next.opening = false;
    next.openError = null;
  } else if (options?.awaitingTicket) {
    next.opening = true;
    next.openError = null;
  }
  return next;
}

/**
 * Pending user-initiated app open/refresh request. `rpcSettled` and
 * `sseSettled` are tracked independently so either side may arrive first.
 * Cancelled entries stay as tombstones long enough to swallow a late SSE/RPC
 * from the closed tab or a previous node connection.
 */
export interface PendingAppOpen {
  instanceId: string;
  appKey: string;
  generation: number;
  rpcSettled: boolean;
  rpcSucceeded: boolean;
  sseSettled: boolean;
  cancelled: boolean;
  createdAt: number;
  /** In-flight promise shared by coalesced duplicate clicks (App-only). */
  promise?: Promise<void>;
}

export const PENDING_APP_OPEN_TTL_MS = 120_000;

export function createPendingAppOpen(
  appKey: string,
  instanceId: string,
  generation = 0,
  now = Date.now(),
): PendingAppOpen {
  return {
    instanceId,
    appKey,
    generation,
    rpcSettled: false,
    rpcSucceeded: false,
    sseSettled: false,
    cancelled: false,
    createdAt: now,
  };
}

export function beginPendingAppOpen(
  entries: readonly PendingAppOpen[],
  appKey: string,
  instanceId: string,
  generation: number,
  now = Date.now(),
): PendingAppOpen[] {
  return [...entries, createPendingAppOpen(appKey, instanceId, generation, now)];
}

/** Active RPC request for this exact instance, if any. */
export function pendingAppOpenForRpc(
  entries: readonly PendingAppOpen[],
  instanceId: string,
): PendingAppOpen | undefined {
  return entries.find(
    (entry) =>
      entry.instanceId === instanceId && !entry.cancelled && !entry.rpcSettled,
  );
}

/** First user request for this key still waiting for its matching SSE event. */
export function pendingAppOpenForEvent(
  entries: readonly PendingAppOpen[],
  appKey: string,
): PendingAppOpen | undefined {
  return entries.find(
    (entry) => entry.appKey === appKey && !entry.sseSettled,
  );
}

export interface PendingEventOutcome {
  entries: PendingAppOpen[];
  entry: PendingAppOpen | null;
  awaitingRpc: boolean;
  /** The entry belonged to a closed tab or old connection; discard the event. */
  discard: boolean;
}

export function consumePendingAppOpenEvent(
  entries: readonly PendingAppOpen[],
  appKey: string,
): PendingEventOutcome {
  const index = entries.findIndex(
    (entry) => entry.appKey === appKey && !entry.sseSettled,
  );
  if (index === -1) {
    return {
      entries: [...entries],
      entry: null,
      awaitingRpc: false,
      discard: false,
    };
  }
  const updated: PendingAppOpen = { ...entries[index], sseSettled: true };
  const next = [...entries];
  if (updated.rpcSettled) next.splice(index, 1);
  else next[index] = updated;
  return {
    entries: next,
    entry: updated,
    awaitingRpc: !updated.rpcSettled,
    discard: updated.cancelled,
  };
}

export interface PendingRpcOutcome {
  entries: PendingAppOpen[];
  entry: PendingAppOpen | null;
  accepted: boolean;
}

export function settlePendingAppOpenRpc(
  entries: readonly PendingAppOpen[],
  instanceId: string,
  requestGeneration: number,
  succeeded: boolean,
  currentGeneration = requestGeneration,
  now = Date.now(),
): PendingRpcOutcome {
  const index = entries.findIndex((entry) => entry.instanceId === instanceId);
  if (index === -1) {
    return { entries: [...entries], entry: null, accepted: false };
  }
  const existing = entries[index];
  const updated: PendingAppOpen = {
    ...existing,
    rpcSettled: true,
    rpcSucceeded: succeeded,
  };
  const generationMatches =
    existing.generation === requestGeneration &&
    requestGeneration === currentGeneration;
  const accepted = !existing.cancelled && generationMatches;
  const keepForMatch =
    !updated.sseSettled && generationMatches && (existing.cancelled || succeeded);
  const next = [...entries];
  if (keepForMatch) next[index] = updated;
  else next.splice(index, 1);
  return {
    entries: next,
    entry: keepForMatch ? updated : { ...updated, createdAt: existing.createdAt },
    accepted,
  };
}

/** Close-tab cancellation: keep tombstones until the matching SSE/RPC drains. */
export function cancelPendingAppOpens(
  entries: readonly PendingAppOpen[],
  instanceId: string,
): PendingAppOpen[] {
  return entries
    .map((entry) =>
      entry.instanceId === instanceId ? { ...entry, cancelled: true } : entry,
    )
    .filter(
      (entry) =>
        !(entry.cancelled && entry.rpcSettled && entry.sseSettled),
    );
}

/** Bound stale tombstones and completed requests waiting for a lost SSE. */
export function prunePendingAppOpens(
  entries: readonly PendingAppOpen[],
  now = Date.now(),
  ttlMs = PENDING_APP_OPEN_TTL_MS,
): PendingAppOpen[] {
  return entries.filter((entry) => {
    const settled = entry.rpcSettled || entry.cancelled;
    return !settled || now - entry.createdAt <= ttlMs;
  });
}

export type AppOpenPlan =
  | { mode: "coalesce"; instanceId: string }
  | { mode: "select"; instanceId: string }
  | { mode: "request"; instanceId: string; existing: boolean };

/**
 * Decide what a user open click should do. Singleton requests in flight
 * coalesce; an already-running singleton that previously received a ticket
 * only focuses its tab even after that one-time ticket expires. A running
 * tab that never got a ticket, or a stopped singleton whose ticket is gone,
 * asks for one fresh ticket on that same instance instead of creating a
 * duplicate tab.
 */
export function planAppOpen(input: {
  key: string;
  apps: readonly AppSummary[];
  open: readonly AppTabRecord[];
  pending: readonly PendingAppOpen[];
  newInstanceId: string;
}): AppOpenPlan {
  const { key, apps, open, pending, newInstanceId } = input;
  const existingForKey = open.filter((record) => record.app.key === key);
  const summary =
    apps.find((app) => app.key === key) ?? existingForKey[0]?.app;
  const singleton = !isMultiInstanceApp(summary);
  if (singleton) {
    const inFlight = pending.find(
      (entry) =>
        entry.appKey === key &&
        !entry.cancelled &&
        !entry.rpcSettled,
    );
    if (inFlight) {
      return { mode: "coalesce", instanceId: inFlight.instanceId };
    }
    const existing = existingForKey[0];
    if (existing) {
      // A running singleton that already received a one-time ticket only
      // needs focus: the iframe exchanged that ticket even after it expires.
      // A running tab that never got a ticket (SSE-only / stripped event) is
      // still broken, so request one on the same instance instead of selecting
      // the error pane.
      if (
        existing.app.status === "running" &&
        nonEmptyString(existing.launch_ticket)
      ) {
        return { mode: "select", instanceId: existing.instanceId };
      }
      if (!hasUsableLaunchTicket(existing)) {
        return {
          mode: "request",
          instanceId: existing.instanceId,
          existing: true,
        };
      }
      return { mode: "select", instanceId: existing.instanceId };
    }
  }
  return { mode: "request", instanceId: newInstanceId, existing: false };
}

export interface WorkerAppOpenTicketPlan {
  instanceId: string;
  needsTicket: boolean;
  isNewTab: boolean;
}

/**
 * Worker `app-open` SSE never carries a usable ticket. Reuse the focused or
 * latest matching tab; a fresh tab always needs `/api/apps/open`.
 */
export function planWorkerAppOpenTicket(
  open: readonly AppTabRecord[],
  selectedKey: string | null,
  record: Pick<AppOpenRecord, "app">,
  newInstanceId: string,
): WorkerAppOpenTicketPlan {
  const matches = open.filter(
    (existing) => existing.app.key === record.app.key,
  );
  if (matches.length === 0) {
    return { instanceId: newInstanceId, needsTicket: true, isNewTab: true };
  }
  const selectedIsSame =
    selectedKey !== null &&
    matches.some((existing) => existing.instanceId === selectedKey);
  const target = selectedIsSame
    ? matches.find((existing) => existing.instanceId === selectedKey)!
    : matches[matches.length - 1];
  return {
    instanceId: target.instanceId,
    needsTicket: !hasUsableLaunchTicket(target),
    isNewTab: false,
  };
}

/** Remove URL/query/fragment credentials before showing an open failure. */
export function redactAppErrorText(text: string): string {
  return String(text ?? "")
    .replace(/[a-z][a-z0-9+.-]*:\/\/[^\s"'<>]+/gi, "[url]")
    .replace(/\/apps\/[^\s"'<>]*/gi, "[path]")
    .replace(/\/api\/[^\s"'<>]*/gi, "[path]")
    .replace(/\b([A-Za-z0-9_.~-]*Access=)[^&#\s"'<>]*/gi, "$1[redacted]");
}

export function appErrorMessage(failure: unknown): string {
  const raw =
    failure instanceof Error ? failure.message : String(failure ?? "");
  return redactAppErrorText(raw);
}

/**
 * React key for a launch iframe. Ticket changes must not remount the frame;
 * only a changed source URL or an explicit refresh nonce may replace it.
 */
export function launchIframeKey(
  frameSrc: string,
  nonce: number | undefined,
): string {
  return `${frameSrc}-${nonce ?? 0}`;
}

/**
 * Per-instance delivery gate. A newly mounted iframe may always receive a
 * ticket. The same frame may be retried (`repeat`) while handshake is still
 * pending, because postMessage can be dropped before the launch page listens.
 */
export function shouldDeliverLaunchTicket(
  sentFrame: unknown,
  frame: unknown,
  options?: { repeat?: boolean },
): boolean {
  if (!frame) return false;
  if (options?.repeat) return true;
  return sentFrame !== frame;
}

function launchFrameIdentity(src: string): string | null {
  try {
    const parsed = new URL(src);
    return `${parsed.origin}${parsed.pathname}`;
  } catch {
    return null;
  }
}

/** Pick the nearest surviving tab (by instanceId) after the selected one disappears. */
function adjacentKey(
  previous: readonly AppTabRecord[],
  next: readonly AppTabRecord[],
  removedKey: string | null,
): string | null {
  if (next.length === 0) return null;
  const nextKeys = new Set(next.map((record) => record.instanceId));
  const index = previous.findIndex((record) => record.instanceId === removedKey);
  if (index !== -1) {
    for (let cursor = index - 1; cursor >= 0; cursor -= 1) {
      const key = previous[cursor].instanceId;
      if (nextKeys.has(key)) return key;
    }
    for (let cursor = index + 1; cursor < previous.length; cursor += 1) {
      const key = previous[cursor].instanceId;
      if (nextKeys.has(key)) return key;
    }
  }
  return next[0].instanceId;
}

/**
 * Drop tabs whose app left the catalog / was uninstalled (all instances of
 * that app key) and refresh the rest from the new summaries. Stopped/error
 * apps keep their tabs.
 */
function reconcileOpen(
  previous: readonly AppTabRecord[],
  selectedKey: string | null,
  apps: readonly AppSummary[],
): { open: AppTabRecord[]; selectedKey: string | null } {
  const byKey = new Map(
    apps
      .filter((app) => app.status !== "uninstalled")
      .map((app) => [app.key, app] as const),
  );
  const open: AppTabRecord[] = [];
  for (const record of previous) {
    const app = byKey.get(record.app.key);
    if (!app) continue;
    open.push({ ...record, app: { ...record.app, ...app } });
  }
  if (open.length === 0) return { open, selectedKey: null };
  if (
    selectedKey !== null &&
    open.some((record) => record.instanceId === selectedKey)
  ) {
    return { open, selectedKey };
  }
  return {
    open,
    selectedKey: adjacentKey(previous, open, selectedKey),
  };
}

export function appPlatformReducer(
  state: AppPlatformState,
  action: AppPlatformAction,
): AppPlatformState {
  switch (action.type) {
    case "reset":
      return { ...EMPTY_APP_PLATFORM_STATE, splitRatio: state.splitRatio };
    case "list": {
      const payload = normalizeAppListPayload(action.payload);
      const reconciled = reconcileOpen(state.open, state.selectedKey, payload.apps);
      return {
        ...state,
        apps: payload.apps,
        diagnostics: payload.diagnostics,
        ...reconciled,
      };
    }
    case "catalog": {
      const apps = action.apps ?? [];
      const reconciled = reconcileOpen(state.open, state.selectedKey, apps);
      return {
        ...state,
        apps,
        ...reconciled,
      };
    }
    case "opened": {
      const record = { ...action.record };
      const apps = upsertApps(state.apps, record.app);
      const awaitingTicket = action.awaitingTicket === true;
      const withProxy = (tab: AppTabRecord): AppTabRecord =>
        action.proxy
          ? { ...tab, proxy: action.proxy, opening: false, openError: null }
          : tab;
      const initialTab = (instanceId: string): AppTabRecord =>
        withProxy({
          ...record,
          instanceId,
          ...(awaitingTicket ? { opening: true, openError: null } : {}),
        });
      if (action.source === "worker") {
        const matches = state.open.filter(
          (existing) => existing.app.key === record.app.key,
        );
        if (matches.length > 0) {
          const selectedIsSame =
            state.selectedKey !== null &&
            matches.some((existing) => existing.instanceId === state.selectedKey);
          const target = selectedIsSame
            ? matches.find((existing) => existing.instanceId === state.selectedKey)!
            : matches[matches.length - 1];
          // Keep every existing iframe and instanceId alive; the URL stays
          // identical for a running app (and only changes after a restart or
          // manifest URL change so the new run capability reaches the frame).
          const open = state.open.map((existing) =>
            existing.app.key === record.app.key
              ? withProxy(mergeOpenRecord(existing, record))
              : existing,
          );
          return {
            ...state,
            apps,
            open,
            selectedKey: target.instanceId,
          };
        }
        const instanceId = action.instanceId ?? createAppInstanceId();
        return {
          ...state,
          apps,
          open: [...state.open, initialTab(instanceId)],
          selectedKey: instanceId,
        };
      }
      const existingForKey = state.open.find(
        (existing) => existing.app.key === record.app.key,
      );
      // `app-open` events carry no instanceId and may duplicate the RPC
      // return. Refresh existing tabs and only append when the event is the
      // sole opener (no matching user request).
      if (!action.instanceId) {
        if (existingForKey) {
          const open = state.open.map((existing) =>
            existing.app.key === record.app.key
              ? withProxy(mergeOpenRecord(existing, record, { awaitingTicket }))
              : existing,
          );
          const singleton =
            !isMultiInstanceApp(existingForKey.app) ||
            !isMultiInstanceApp(record.app);
          return {
            ...state,
            apps,
            open,
            selectedKey: singleton
              ? existingForKey.instanceId
              : state.selectedKey,
          };
        }
        const instanceId = createAppInstanceId();
        return {
          ...state,
          apps,
          open: [...state.open, initialTab(instanceId)],
          selectedKey: instanceId,
        };
      }
      // Singleton apps only ever focus their existing tab.
      if (!isMultiInstanceApp(record.app) && existingForKey) {
        const open = state.open.map((existing) =>
          existing.instanceId === existingForKey.instanceId
            ? withProxy(
                mergeOpenRecord(existing, record, {
                  replaceTicket: action.replaceTicket === true,
                  awaitingTicket,
                }),
              )
            : existing,
        );
        return {
          ...state,
          apps,
          open,
          selectedKey: existingForKey.instanceId,
        };
      }
      const existingInstance = state.open.find(
        (existing) => existing.instanceId === action.instanceId,
      );
      if (existingInstance) {
        const open = state.open.map((existing) =>
          existing.instanceId === action.instanceId
            ? withProxy(
                mergeOpenRecord(existing, record, {
                  replaceTicket: action.replaceTicket === true,
                  awaitingTicket,
                }),
              )
            : existing,
        );
        return { ...state, apps, open, selectedKey: action.instanceId! };
      }
      return {
        ...state,
        apps,
        open: [...state.open, initialTab(action.instanceId)],
        selectedKey: action.instanceId,
      };
    }
    case "opening": {
      if (!state.open.some((record) => record.instanceId === action.instanceId)) {
        return state;
      }
      return {
        ...state,
        open: state.open.map((record) =>
          record.instanceId === action.instanceId
            ? { ...record, opening: true, openError: null }
            : record,
        ),
      };
    }
    case "proxy": {
      if (!state.open.some((record) => record.instanceId === action.instanceId)) {
        return state;
      }
      return {
        ...state,
        open: state.open.map((record) =>
          record.instanceId === action.instanceId
            ? {
                ...record,
                proxy: action.proxy,
                opening: false,
                openError: null,
              }
            : record,
        ),
      };
    }
    case "proxy-status": {
      const target = state.open.find(
        (record) => record.instanceId === action.instanceId,
      );
      if (
        !target?.proxy ||
        target.proxy.handle !== action.handle ||
        target.proxy.nodeId !== action.nodeId ||
        target.proxy.generation !== action.generation ||
        target.proxy.launchSeq !== action.launchSeq
      ) {
        return state;
      }
      const proxy: AppProxyBinding = {
        ...target.proxy,
        phase: action.phase,
        sessionId: action.sessionId ?? target.proxy.sessionId,
        errorCode:
          action.phase === "failed"
            ? action.errorCode ?? "launch_failed"
            : null,
      };
      return {
        ...state,
        open: state.open.map((record) =>
          record.instanceId === action.instanceId ? { ...record, proxy } : record,
        ),
      };
    }
    case "open-failed": {
      if (!state.open.some((record) => record.instanceId === action.instanceId)) {
        return state;
      }
      return {
        ...state,
        open: state.open.map((record) =>
          record.instanceId === action.instanceId
            ? { ...record, opening: false, openError: action.message }
            : record,
        ),
      };
    }
    case "closed": {
      const index = state.open.findIndex(
        (record) => record.instanceId === action.key,
      );
      if (index === -1) return state;
      const open = state.open.filter(
        (record) => record.instanceId !== action.key,
      );
      const selectedKey =
        state.selectedKey === action.key
          ? adjacentKey(state.open, open, action.key)
          : state.selectedKey;
      return { ...state, open, selectedKey };
    }
    case "select": {
      if (state.selectedKey === action.key) return state;
      if (!state.open.some((record) => record.instanceId === action.key)) {
        return state;
      }
      return { ...state, selectedKey: action.key };
    }
    case "summary": {
      const summary = action.summary;
      const apps = upsertApps(state.apps, summary);
      if (summary.status === "uninstalled") {
        const reconciled = reconcileOpen(state.open, state.selectedKey, apps);
        return { ...state, apps, ...reconciled };
      }
      const open = state.open.map((record) =>
        record.app.key === summary.key
          ? { ...record, app: { ...record.app, ...summary } }
          : record,
      );
      return { ...state, apps, open };
    }
    case "ratio":
      return { ...state, splitRatio: clampAppSplitRatio(action.ratio) };
    case "settings":
      return { ...state, splitRatio: normalizeAppSplitRatio(action.ratio) };
    default:
      return state;
  }
}

export interface AppActivityCache {
  /** In-flight calls keyed by callId, in start order. */
  active: AppActivityEvent[];
  /** Newest completed events first, bounded for lightweight host feedback. */
  recent: AppActivityEvent[];
}

/** Merge one public app activity event into the host-side cache. */
export function applyAppActivity(
  cache: Readonly<Record<string, AppActivityCache>>,
  appKey: string,
  event: AppActivityEvent,
): Record<string, AppActivityCache> {
  const current = cache[appKey] ?? { active: [], recent: [] };
  if (event.phase === "started") {
    const active = current.active.filter(
      (item) => item.callId !== event.callId,
    );
    active.push(event);
    return { ...cache, [appKey]: { active, recent: current.recent } };
  }
  const alreadyCompleted = current.recent.some(
    (item) =>
      item.callId === event.callId &&
      item.phase === event.phase &&
      item.ts === event.ts,
  );
  if (alreadyCompleted) return cache;
  const active = current.active.filter((item) => item.callId !== event.callId);
  const recent = [event, ...current.recent].slice(0, 8);
  return { ...cache, [appKey]: { active, recent } };
}

/** Drop cached host feedback for an app that is no longer running. */
export function clearAppActivity(
  cache: Readonly<Record<string, AppActivityCache>>,
  appKey: string,
): Record<string, AppActivityCache> {
  if (!(appKey in cache)) return cache as Record<string, AppActivityCache>;
  const next = { ...cache };
  delete next[appKey];
  return next;
}

export const TASKS_APP_KEY = "release:tasks";
export const LIBRARY_APP_KEY = "release:library";
export const KNOWLEDGE_APP_KEY = "release:knowledge";
export const BROWSER_APP_KEY = "release:browser";
export const OPEN_KNOWLEDGE_IMPORT_MESSAGE = "xgrass.openKnowledgeImport";
export const OPEN_LIBRARY_TASK_MESSAGE = "xgrass.openLibraryTask";
export const TASKS_ACTIVE_MESSAGE = "xgrass.tasksActive";
export const TASKS_OPEN_PREVIEW_MESSAGE = "xgrass.openTaskPreview";
export const APP_VISIBILITY_MESSAGE = "xgrass.app.visibility";

export interface TasksOpenTaskPreview {
  taskId: number;
  focusSeq?: number;
}

export interface TasksActiveMessage {
  type: typeof TASKS_ACTIVE_MESSAGE;
  active: boolean;
}

export function tasksActiveMessage(active: boolean): TasksActiveMessage {
  return { type: TASKS_ACTIVE_MESSAGE, active };
}

export interface AppVisibilityMessage {
  type: typeof APP_VISIBILITY_MESSAGE;
  visible: boolean;
}

export function appVisibilityMessage(visible: boolean): AppVisibilityMessage {
  return { type: APP_VISIBILITY_MESSAGE, visible };
}

/** Positive safe integer or null; strings/floats/negatives/unsafe values reject. */
export function positiveSafeTaskId(value: unknown): number | null {
  return typeof value === "number" &&
    Number.isSafeInteger(value) &&
    value > 0
    ? value
    : null;
}

function runningInTauriShell(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/**
 * True when `origin` is the chat webview (packaged `tauri.localhost` or the
 * Tauri `devUrl`), not a Harness node. Pointing the app iframe at that origin
 * boots a nested copy of the shell SPA and shows the host login form.
 */
export function isChatShellOrigin(origin: string | null | undefined): boolean {
  const raw = typeof origin === "string" ? origin.trim() : "";
  if (!raw) return false;
  let parsed: URL;
  try {
    parsed = new URL(raw);
  } catch {
    return false;
  }
  const host = parsed.hostname.toLowerCase();
  if (host === "tauri.localhost") return true;
  if (
    parsed.port === "1420" &&
    (host === "127.0.0.1" || host === "localhost")
  ) {
    return true;
  }
  return (
    runningInTauriShell() &&
    typeof location !== "undefined" &&
    Boolean(location.origin) &&
    parsed.origin === location.origin
  );
}

/** Native desktop proxy launch page: `http://127.0.0.1:<port>/n/<token>/apps/__launch`. */
export function isNativeProxyLaunchSrc(src: string): boolean {
  try {
    const parsed = new URL(src);
    return (
      parsed.protocol === "http:" &&
      parsed.hostname === "127.0.0.1" &&
      Boolean(parsed.port) &&
      /^\/n\/[A-Za-z0-9_-]+\/apps\/__launch$/.test(parsed.pathname)
    );
  } catch {
    return false;
  }
}

/**
 * Resolve an app URL onto the selected node connection base. The input must
 * be a relative `/apps/...` path or an absolute http(s) URL whose pathname
 * contains `/apps/`; any host/scheme on the input is discarded so a stale
 * loopback or chat-SPA URL can never select the iframe origin. For absolute
 * URLs the path is sliced from the first `/apps/` onward (matching the Host's
 * `launch_apps_prefix` rule), so an already-resolved relay URL such as
 * `https://chat-nodes.../n/<label>/apps/__launch` is re-resolved idempotently
 * while an attacker-supplied `/n/other` prefix is dropped. The node base may
 * carry a relay path prefix (`https://chat-nodes.../n/<label>`), which is
 * preserved by joining relative to a trailing-slash base. Do not use
 * `new URL("/apps/__launch", "https://host/n/label/")`: a leading slash makes
 * the URL parser drop `/n/label` and land on the SPA root `/apps/__launch`.
 */
export function resolveNodeAppUrl(
  pathOrUrl: string,
  origin: string | null | undefined,
): string | null {
  const rawOrigin = typeof origin === "string" ? origin.trim() : "";
  if (!rawOrigin || typeof pathOrUrl !== "string") return null;
  let base: URL;
  try {
    base = new URL(rawOrigin);
  } catch {
    return null;
  }
  if (isChatShellOrigin(base.origin)) return null;
  if (
    (base.protocol !== "http:" && base.protocol !== "https:") ||
    base.origin === "null" ||
    base.username ||
    base.password ||
    base.search ||
    base.hash
  ) {
    return null;
  }
  const basePath = base.pathname.endsWith("/")
    ? base.pathname
    : `${base.pathname}/`;
  const baseUrl = `${base.origin}${basePath}`;

  const raw = pathOrUrl.trim();
  let path: string;
  if (/^[a-z][a-z0-9+.-]*:/i.test(raw)) {
    let parsed: URL;
    try {
      parsed = new URL(raw);
    } catch {
      return null;
    }
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return null;
    }
    const appsIndex = parsed.pathname.indexOf("/apps/");
    if (appsIndex === -1) return null;
    path = `${parsed.pathname.slice(appsIndex)}${parsed.search}${parsed.hash}`;
  } else if (raw.startsWith("/apps/")) {
    path = raw;
  } else {
    return null;
  }

  let resolved: URL;
  try {
    resolved = new URL(path.replace(/^\//, ""), baseUrl);
  } catch {
    return null;
  }
  if (!resolved.href.startsWith(baseUrl)) return null;
  const parentProtocol =
    typeof location !== "undefined" ? location.protocol : "";
  if (parentProtocol === "https:" && resolved.protocol === "http:") {
    return null;
  }
  return resolved.toString();
}

/** Gateway origin of a record URL, or null for invalid/non-http(s) URLs. */
export function gatewayOriginFromUrl(url: unknown): string | null {
  if (typeof url !== "string" || !url.trim()) return null;
  try {
    const parsed = new URL(url);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return null;
    }
    if (!parsed.origin || parsed.origin === "null") return null;
    return parsed.origin;
  } catch {
    return null;
  }
}

/**
 * Host appearance stamped onto `/apps/__launch` before the iframe starts, so
 * the first document can paint light/dark without waiting on /host/settings.
 */
export type LaunchAppearance = {
  theme?: string;
  palette?: string;
  locale?: string;
  fontSize?: number;
};

/**
 * Append the host theme to a launch URL. Unknown values are ignored so a
 * hostile query cannot force an unexpected palette or size.
 */
export function withLaunchAppearance(
  url: string,
  appearance: LaunchAppearance | null | undefined,
): string {
  if (!appearance) return url;
  const theme = appearance.theme;
  if (theme !== "light" && theme !== "dark" && theme !== "system") return url;
  try {
    const parsed = new URL(url);
    parsed.searchParams.set("xgTheme", theme);
    const palette = appearance.palette;
    if (typeof palette === "string" && palette && palette !== "neutral") {
      parsed.searchParams.set("xgPalette", palette);
    } else {
      parsed.searchParams.delete("xgPalette");
    }
    if (appearance.locale === "zh" || appearance.locale === "en") {
      parsed.searchParams.set("xgLocale", appearance.locale);
    }
    const size = Number(appearance.fontSize);
    if (size === 12 || size === 13 || size === 14 || size === 15 || size === 16 || size === 18) {
      parsed.searchParams.set("xgFontSize", String(size));
    }
    return parsed.toString();
  } catch {
    return url;
  }
}

/**
 * Pin the iframe src after first paint so a later host theme switch does not
 * remount a running app. Live appearance still follows `/host/settings`.
 */
export function freezeLaunchFrameSrc(
  frozen: Map<string, string>,
  slot: string,
  src: string | null,
): string | null {
  if (!src) {
    frozen.delete(slot);
    return null;
  }
  let parsedSrc: URL | null = null;
  try {
    parsedSrc = new URL(src);
  } catch {
    frozen.delete(slot);
    return null;
  }
  if (isChatShellOrigin(parsedSrc.origin)) {
    const existing = frozen.get(slot);
    if (existing && isNativeProxyLaunchSrc(existing)) return existing;
    frozen.delete(slot);
    return null;
  }
  const existing = frozen.get(slot);
  if (existing) {
    const existingId = launchFrameIdentity(existing);
    const nextId = launchFrameIdentity(src);
    if (existingId && existingId === nextId) return existing;
    if (isNativeProxyLaunchSrc(src)) {
      frozen.set(slot, src);
      return src;
    }
    return existing;
  }
  frozen.set(slot, src);
  return src;
}

/**
 * Resolve only the dedicated `/apps/__launch` page onto the node origin.
 * Direct app entry URLs (including the valid `/ui/ui/index.html` static page)
 * must never be mounted in the app pane because they bypass ticket exchange.
 */
export function resolveLaunchPageUrl(
  launchUrl: string | null | undefined,
  origin: string | null | undefined,
): string | null {
  if (typeof launchUrl !== "string" || !launchUrl.trim()) return null;
  const resolved = resolveNodeAppUrl(launchUrl, origin);
  if (!resolved) return null;
  try {
    const parsed = new URL(resolved);
    const appsIndex = parsed.pathname.indexOf("/apps/");
    if (
      appsIndex === -1 ||
      parsed.pathname.slice(appsIndex) !== "/apps/__launch" ||
      parsed.search ||
      parsed.hash
    ) {
      return null;
    }
    return resolved;
  } catch {
    return null;
  }
}

export interface AppPaneLaunchState {
  frameSrc: string | null;
  loading: boolean;
  /** Locale key when no explicit error message applies. */
  reasonKey: string | null;
  /** Localized/sanitized explicit error text, never a raw URL. */
  error: string | null;
  retryable: boolean;
}

export function resolveAppPaneLaunch(
  record: Pick<
    AppTabRecord,
    "launch_url" | "launch_ticket" | "opening" | "openError" | "proxy"
  >,
  origin: string | null | undefined,
  localError?: string | null,
  options?: { requireProxy?: boolean },
): AppPaneLaunchState {
  const hasTicket = nonEmptyString(record.launch_ticket) !== undefined;
  const hasLaunchUrl = nonEmptyString(record.launch_url) !== undefined;
  const proxySrc = resolveProxyLaunchPageUrl(record.proxy);
  const frameSrc = proxySrc
    ? proxySrc
    : options?.requireProxy
      ? null
      : hasTicket && hasLaunchUrl
        ? resolveLaunchPageUrl(record.launch_url, origin)
        : null;
  if (options?.requireProxy && record.proxy?.phase === "failed") {
    return {
      frameSrc: null,
      loading: false,
      reasonKey: appProxyErrorReasonKey(record.proxy.errorCode),
      error: null,
      retryable: true,
    };
  }
  const error = localError ?? record.openError ?? null;
  if (error) {
    return { frameSrc, loading: false, reasonKey: null, error, retryable: true };
  }
  if (options?.requireProxy && !record.proxy) {
    if (record.opening || (hasTicket && hasLaunchUrl)) {
      return {
        frameSrc: null,
        loading: true,
        reasonKey: null,
        error: null,
        retryable: false,
      };
    }
    return {
      frameSrc: null,
      loading: false,
      reasonKey:
        hasTicket && hasLaunchUrl ? "apps.launchInvalid" : "apps.launchMissing",
      error: null,
      retryable: true,
    };
  }
  if (!frameSrc) {
    if (record.opening) {
      return {
        frameSrc: null,
        loading: true,
        reasonKey: null,
        error: null,
        retryable: false,
      };
    }
    return {
      frameSrc: null,
      loading: false,
      reasonKey:
        hasTicket && hasLaunchUrl ? "apps.launchInvalid" : "apps.launchMissing",
      error: null,
      retryable: true,
    };
  }
  return {
    frameSrc,
    loading: false,
    reasonKey: null,
    error: null,
    retryable: false,
  };
}

/** Localized copy for launch-page error codes without echoing server text. */
export function launchErrorReasonKey(code: unknown): string {
  if (code === "invalid_launch_ticket") return "apps.launchExpired";
  if (code === "network_error") return "apps.launchNetworkFailed";
  switch (code) {
    case "certificate_untrusted":
    case "origin_mismatch":
    case "session_invalid":
    case "app_not_started":
    case "service_unavailable":
    case "timeout":
      return appProxyErrorReasonKey(code);
    default:
      return "apps.launchFailed";
  }
}

/** Validate the iframe payload `{type:"xgrass.openTaskPreview", taskId, focusSeq?}`. */
export function parseTasksOpenPreviewPayload(
  data: unknown,
): TasksOpenTaskPreview | null {
  if (!data || typeof data !== "object" || Array.isArray(data)) return null;
  const record = data as Record<string, unknown>;
  if (record.type !== TASKS_OPEN_PREVIEW_MESSAGE) return null;
  const taskId = positiveSafeTaskId(record.taskId);
  if (taskId === null) return null;
  if (record.focusSeq === undefined) return { taskId };
  const focusSeq = positiveSafeTaskId(record.focusSeq);
  if (focusSeq === null) return null;
  return { taskId, focusSeq };
}

export interface TasksPreviewMessageContext {
  /** Whether the record belongs to the currently selected (visible) tab. */
  selected: boolean;
  record: Pick<AppOpenRecord, "url" | "app"> | null | undefined;
  /** `iframe.contentWindow` of the currently mounted frame for that instance. */
  expectedSource: unknown;
  /** Actual iframe origin (proxy origin when present); defaults to record url. */
  expectedOrigin?: string | null;
}

export interface TasksPreviewMessageEvent {
  source: unknown;
  origin: unknown;
  data: unknown;
}

/**
 * Strict host-side validation for Tasks iframe preview requests. The gateway
 * origin is shared by multiple apps, so origin alone (or app key alone) is
 * never enough: the selected instance, builtin + release:tasks identity, the
 * live iframe window, the record URL origin and payload must all agree.
 */
export function parseTasksPreviewMessage(
  event: TasksPreviewMessageEvent | null | undefined,
  context: TasksPreviewMessageContext | null | undefined,
): TasksOpenTaskPreview | null {
  if (!event || typeof event !== "object" || !context) return null;
  if (context.selected !== true) return null;
  const record = context.record;
  if (!record || !record.app) return null;
  if (record.app.builtin !== true) return null;
  if (record.app.key !== TASKS_APP_KEY && record.app.key !== LIBRARY_APP_KEY) {
    return null;
  }
  if (!context.expectedSource || event.source !== context.expectedSource) {
    return null;
  }
  const origin =
    context.expectedOrigin !== undefined
      ? context.expectedOrigin
      : gatewayOriginFromUrl(record.url);
  if (!origin || typeof event.origin !== "string" || event.origin !== origin) {
    return null;
  }
  return parseTasksOpenPreviewPayload(event.data);
}

/** Alias with the vocabulary used by callers/tests. */
export const validateTasksPreviewMessage = parseTasksPreviewMessage;

export interface OpenKnowledgeImportPayload {
  artifactId: string;
  filename: string;
  taskId?: number;
}

/** Strict validation for Library -> host "save to Knowledge" requests. */
export function parseOpenKnowledgeImportMessage(
  event: TasksPreviewMessageEvent | null | undefined,
  context: TasksPreviewMessageContext | null | undefined,
): OpenKnowledgeImportPayload | null {
  if (!event || typeof event !== "object" || !context) return null;
  if (context.selected !== true) return null;
  const record = context.record;
  if (!record || !record.app) return null;
  if (record.app.builtin !== true || record.app.key !== LIBRARY_APP_KEY) return null;
  if (!context.expectedSource || event.source !== context.expectedSource) return null;
  const origin =
    context.expectedOrigin !== undefined
      ? context.expectedOrigin
      : gatewayOriginFromUrl(record.url);
  if (!origin || typeof event.origin !== "string" || event.origin !== origin) {
    return null;
  }
  const data = event.data;
  if (!data || typeof data !== "object" || Array.isArray(data)) return null;
  const payload = data as Record<string, unknown>;
  if (payload.type !== OPEN_KNOWLEDGE_IMPORT_MESSAGE) return null;
  if (typeof payload.artifactId !== "string") return null;
  const artifactId = payload.artifactId.trim();
  if (!artifactId || artifactId.length > 160) return null;
  if (!/^[A-Za-z0-9._:-]+$/.test(artifactId)) return null;
  const filename = typeof payload.filename === "string" ? payload.filename.slice(0, 240) : "";
  const taskId = positiveSafeTaskId(payload.taskId);
  return taskId === null
    ? { artifactId, filename }
    : { artifactId, filename, taskId };
}

/** Strict validation for Tasks -> host "view delivered files" requests. */
export function parseOpenLibraryTaskMessage(
  event: TasksPreviewMessageEvent | null | undefined,
  context: TasksPreviewMessageContext | null | undefined,
): number | null {
  if (!event || typeof event !== "object" || !context) return null;
  if (context.selected !== true) return null;
  const record = context.record;
  if (!record || !record.app) return null;
  if (record.app.builtin !== true || record.app.key !== TASKS_APP_KEY) return null;
  if (!context.expectedSource || event.source !== context.expectedSource) return null;
  const origin =
    context.expectedOrigin !== undefined
      ? context.expectedOrigin
      : gatewayOriginFromUrl(record.url);
  if (!origin || typeof event.origin !== "string" || event.origin !== origin) return null;
  const data = event.data;
  if (!data || typeof data !== "object" || Array.isArray(data)) return null;
  const payload = data as Record<string, unknown>;
  if (payload.type !== OPEN_LIBRARY_TASK_MESSAGE) return null;
  return positiveSafeTaskId(payload.taskId);
}

export interface TasksFocusSeqState {
  /** Remembered in host memory only to detect a new app run; never printed. */
  url: string | null;
  maxSeq: number;
}

export function emptyTasksFocusSeqState(): TasksFocusSeqState {
  return { url: null, maxSeq: 0 };
}

/**
 * Accept a focus-path message's `focusSeq` once per app run. A changed run URL
 * (stop/restart issues a fresh per-run capability) resets the high-water mark.
 * Manual clicks carry no `focusSeq` and skip this filter entirely.
 */
export function acceptTasksFocusSeq(
  state: TasksFocusSeqState,
  recordUrl: string,
  focusSeq: number,
): { state: TasksFocusSeqState; accepted: boolean } {
  if (
    typeof focusSeq !== "number" ||
    !Number.isSafeInteger(focusSeq) ||
    focusSeq <= 0
  ) {
    return { state, accepted: false };
  }
  if (state.url !== recordUrl) {
    return {
      state: { url: recordUrl, maxSeq: focusSeq },
      accepted: true,
    };
  }
  if (focusSeq <= state.maxSeq) {
    return { state, accepted: false };
  }
  return {
    state: { url: recordUrl, maxSeq: focusSeq },
    accepted: true,
  };
}

/** Task ids already used by dev apps (fallback for the import task picker). */
export function devTaskIds(apps: readonly AppSummary[]): number[] {
  const ids = new Set<number>();
  for (const app of apps) {
    if (app.channel === "dev" && typeof app.taskId === "number") {
      ids.add(app.taskId);
    }
  }
  return Array.from(ids).sort((left, right) => right - left);
}

import type {
  AppDiagnostic,
  AppListPayload,
  AppMessageRecord,
  AppOpenRecord,
  AppSummary,
} from "./types";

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

/** Pointer x in the split body rect -> clamped ratio. */
export function splitRatioFromPointer(
  clientX: number,
  left: number,
  width: number,
): number {
  if (!(width > 0)) return DEFAULT_APP_SPLIT_RATIO;
  return clampAppSplitRatio((clientX - left) / width);
}

/** Keyboard adjustment for the separator (Arrow/Home/End), 2% steps. */
export function splitRatioForKey(current: number, key: string): number | null {
  switch (key) {
    case "ArrowLeft":
      return clampAppSplitRatio(current - 0.02);
    case "ArrowRight":
      return clampAppSplitRatio(current + 0.02);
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
    return [app.name, app.id, app.description, app.category ?? "", app.key]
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
  active: AppOpenRecord | null;
  splitRatio: number;
}

export const EMPTY_APP_PLATFORM_STATE: AppPlatformState = {
  apps: [],
  diagnostics: [],
  active: null,
  splitRatio: DEFAULT_APP_SPLIT_RATIO,
};

export type AppPlatformAction =
  | { type: "list"; payload: AppListPayload }
  | { type: "catalog"; apps: AppSummary[] }
  | { type: "opened"; record: AppOpenRecord }
  | { type: "closed" }
  | { type: "summary"; summary: AppSummary }
  | { type: "ratio"; ratio: number }
  | { type: "settings"; ratio: unknown };

export function appPlatformReducer(
  state: AppPlatformState,
  action: AppPlatformAction,
): AppPlatformState {
  switch (action.type) {
    case "list": {
      const apps = action.payload.apps ?? [];
      const activeKey = state.active?.app.key;
      const activeExists =
        activeKey !== undefined &&
        apps.some(
          (app) => app.key === activeKey && app.status !== "uninstalled",
        );
      let active = state.active;
      if (active && activeExists) {
        active = {
          ...active,
          app: apps.find((app) => app.key === active?.app.key) ?? active.app,
        };
      } else if (active && !activeExists && activeKey !== undefined) {
        active = null;
      }
      return {
        ...state,
        apps,
        diagnostics: action.payload.diagnostics ?? [],
        active,
      };
    }
    case "catalog": {
      const apps = action.apps ?? [];
      const activeKey = state.active?.app.key;
      if (activeKey === undefined) {
        return { ...state, apps };
      }
      const found = apps.find(
        (app) => app.key === activeKey && app.status !== "uninstalled",
      );
      return {
        ...state,
        apps,
        active: found ? { ...state.active!, app: found } : null,
      };
    }
    case "opened": {
      const record = action.record;
      return {
        ...state,
        apps: upsertApps(state.apps, record.app),
        active: { ...record },
      };
    }
    case "closed":
      return state.active ? { ...state, active: null } : state;
    case "summary": {
      const summary = action.summary;
      const apps = upsertApps(state.apps, summary);
      let active = state.active;
      if (active && active.app.key === summary.key) {
        active =
          summary.status === "uninstalled"
            ? null
            : { ...active, app: { ...active.app, ...summary } };
      }
      return { ...state, apps, active };
    }
    case "ratio":
      return { ...state, splitRatio: clampAppSplitRatio(action.ratio) };
    case "settings":
      return { ...state, splitRatio: normalizeAppSplitRatio(action.ratio) };
    default:
      return state;
  }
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

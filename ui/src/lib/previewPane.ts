/**
 * Desktop file previews share the right-hand app pane. Each open preview is a
 * tab keyed by path, blob URL, File identity, or embedded content.
 */

export const PREVIEW_TAB_PREFIX = "preview:";

export type PreviewMode = "dialog" | "tab";
export const DEFAULT_PREVIEW_MODE: PreviewMode = "tab";

/** Desktop setting; anything other than `dialog` is a right-pane tab. */
export function normalizePreviewMode(value: unknown): PreviewMode {
  return value === "dialog" ? "dialog" : DEFAULT_PREVIEW_MODE;
}

export type PreviewSource = {
  name: string;
  size?: number;
  src?: string;
  file?: File;
  path?: string;
  mime?: string;
  content?: string;
};

export type PreviewTab = PreviewSource & { id: string };

export type PreviewPaneState = {
  tabs: PreviewTab[];
  /** Set while a preview tab is selected; null leaves the app tab selected. */
  selectedId: string | null;
};

export type PreviewPaneAction =
  | { type: "open"; source: PreviewSource }
  | { type: "select"; id: string | null }
  | { type: "close"; id: string; fallbackPreviewId?: string | null }
  | { type: "clear" };

export const EMPTY_PREVIEW_PANE: PreviewPaneState = {
  tabs: [],
  selectedId: null,
};

export function isPreviewTabId(id: string): boolean {
  return id.startsWith(PREVIEW_TAB_PREFIX);
}

/** FNV-1a so identical fence/plan bodies reopen the same tab. */
export function hashPreviewText(value: string): string {
  let hash = 2166136261;
  for (let index = 0; index < value.length; index += 1) {
    hash ^= value.charCodeAt(index);
    hash = Math.imul(hash, 16777619);
  }
  return (hash >>> 0).toString(36);
}

export function previewTabId(source: PreviewSource): string {
  const path = source.path?.trim();
  if (path) return `${PREVIEW_TAB_PREFIX}path:${path}`;
  if (source.file) {
    return `${PREVIEW_TAB_PREFIX}file:${source.file.name}:${source.file.size}:${source.file.lastModified}`;
  }
  const src = source.src?.trim();
  if (src) return `${PREVIEW_TAB_PREFIX}src:${src}`;
  if (source.content !== undefined) {
    return `${PREVIEW_TAB_PREFIX}content:${source.name}:${hashPreviewText(source.content)}`;
  }
  return `${PREVIEW_TAB_PREFIX}name:${source.name}`;
}

function mergeTab(previous: PreviewTab, source: PreviewSource, id: string): PreviewTab {
  return {
    ...previous,
    ...source,
    id,
    file: source.file ?? previous.file,
  };
}

/**
 * Combined app+preview tab order matches the pane: apps first, then previews.
 * Closing the selected tab prefers the neighbour on the left.
 */
export function adjacentPaneTabId(
  appIds: readonly string[],
  previewIds: readonly string[],
  removedId: string,
): string | null {
  const ids = [...appIds, ...previewIds];
  if (ids.length <= 1) return null;
  const index = ids.indexOf(removedId);
  const remaining = ids.filter((id) => id !== removedId);
  if (remaining.length === 0) return null;
  if (index <= 0) return remaining[0] ?? null;
  return remaining[Math.min(index - 1, remaining.length - 1)] ?? null;
}

export function previewPaneReducer(
  state: PreviewPaneState,
  action: PreviewPaneAction,
): PreviewPaneState {
  switch (action.type) {
    case "open": {
      const id = previewTabId(action.source);
      const existing = state.tabs.findIndex((tab) => tab.id === id);
      if (existing >= 0) {
        const tabs = state.tabs.slice();
        const previous = tabs[existing];
        if (!previous) return { ...state, selectedId: id };
        tabs[existing] = mergeTab(previous, action.source, id);
        return { tabs, selectedId: id };
      }
      return {
        tabs: [...state.tabs, { ...action.source, id }],
        selectedId: id,
      };
    }
    case "select": {
      if (action.id === null) {
        if (state.selectedId === null) return state;
        return { ...state, selectedId: null };
      }
      if (!state.tabs.some((tab) => tab.id === action.id)) return state;
      if (state.selectedId === action.id) return state;
      return { ...state, selectedId: action.id };
    }
    case "close": {
      const tabs = state.tabs.filter((tab) => tab.id !== action.id);
      if (tabs.length === state.tabs.length) return state;
      if (tabs.length === 0) return EMPTY_PREVIEW_PANE;
      if (state.selectedId !== action.id) return { tabs, selectedId: state.selectedId };
      const fallback =
        action.fallbackPreviewId &&
        tabs.some((tab) => tab.id === action.fallbackPreviewId)
          ? action.fallbackPreviewId
          : null;
      return { tabs, selectedId: fallback };
    }
    case "clear":
      return state.tabs.length === 0 && state.selectedId === null
        ? state
        : EMPTY_PREVIEW_PANE;
    default:
      return state;
  }
}

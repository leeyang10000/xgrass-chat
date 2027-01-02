import { useEffect, useRef } from "react";

/** Portaled dialogs share .app with the titlebar, so Tab must stay inside the active layer. */
export function useDialogFocus(open: boolean) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const dialog = ref.current;
    if (!open || !dialog) return;
    const previous = document.activeElement;
    const controls = () =>
      Array.from(dialog.querySelectorAll<HTMLElement>(
        'button, input, select, textarea, a[href], [tabindex], [contenteditable="true"]',
      )).filter((el) => el.tabIndex >= 0 && !el.matches(":disabled") && el.getClientRects().length);
    if (!dialog.contains(previous)) controls()[0]?.focus({ preventScroll: true });
    const keepFocus = (event: KeyboardEvent) => {
      if (event.key !== "Tab" || event.defaultPrevented || !(event.target instanceof Element)) return;
      if (event.target.closest('[aria-modal="true"]') !== dialog) return;
      const items = controls();
      const first = items[0];
      const last = items[items.length - 1];
      if (event.target !== (event.shiftKey ? first : last)) return;
      event.preventDefault();
      (event.shiftKey ? last : first)?.focus();
    };
    dialog.addEventListener("keydown", keepFocus);
    return () => {
      dialog.removeEventListener("keydown", keepFocus);
      if (previous instanceof HTMLElement && previous.isConnected) previous.focus({ preventScroll: true });
    };
  }, [open]);
  return ref;
}

type SavedDragNode = {
  node: HTMLElement;
  value: string | null;
};

let activeLayers = 0;
let savedDragNodes: SavedDragNode[] = [];

function lockChrome() {
  const root = document.documentElement;
  root.classList.add("dialog-open");
  // Native drag regions make WebView2 punch a compositor hole that a sibling
  // overlay cannot paint over. Remove the attribute (not only the CSS) while
  // any full-screen layer is open, then restore it on close.
  const dragged = Array.from(
    document.querySelectorAll<HTMLElement>("[data-tauri-drag-region]"),
  );
  savedDragNodes = dragged.map((node) => ({
    node,
    value: node.getAttribute("data-tauri-drag-region"),
  }));
  for (const item of savedDragNodes) {
    item.node.removeAttribute("data-tauri-drag-region");
    item.node.style.setProperty("-webkit-app-region", "no-drag");
  }
}

function unlockChrome() {
  document.documentElement.classList.remove("dialog-open");
  for (const item of savedDragNodes) {
    if (item.value !== null) {
      item.node.setAttribute("data-tauri-drag-region", item.value);
    }
    item.node.style.removeProperty("-webkit-app-region");
  }
  savedDragNodes = [];
}

/**
 * Shared chrome lock for settings, launchpad and full-screen previews:
 * flatten the topbar stacking context and strip native drag regions while a
 * layer is open. Reference-counted so overlapping layers restore only once.
 */
export function useDialogChrome(active: boolean) {
  useEffect(() => {
    if (!active) return;
    activeLayers += 1;
    if (activeLayers === 1) lockChrome();
    return () => {
      activeLayers = Math.max(0, activeLayers - 1);
      if (activeLayers === 0) unlockChrome();
    };
  }, [active]);
}

/** Full-screen overlays portal into `.app` so they paint above the topbar. */
export function dialogPortalTarget(): Element {
  return document.querySelector(".app") ?? document.body;
}

type EscapeLayer = { id: symbol; onEscape: () => void };
const escapeLayers: EscapeLayer[] = [];
let escapeListenerInstalled = false;

function handleEscape(event: KeyboardEvent) {
  if (event.key !== "Escape" || event.isComposing) return;
  const top = escapeLayers[escapeLayers.length - 1];
  if (!top) return;
  event.preventDefault();
  event.stopImmediatePropagation();
  top.onEscape();
}

/**
 * Register one dismissible layer in the window-capture Escape stack. Only the
 * topmost layer handles each Escape, so readers close before their preview,
 * previews before panels, and panels before the task dialog.
 */
export function pushEscapeLayer(onEscape: () => void): () => void {
  if (typeof window === "undefined") return () => {};
  if (!escapeListenerInstalled) {
    window.addEventListener("keydown", handleEscape, true);
    escapeListenerInstalled = true;
  }
  const layer: EscapeLayer = { id: Symbol("escape-layer"), onEscape };
  escapeLayers.push(layer);
  return () => {
    const index = escapeLayers.findIndex((item) => item.id === layer.id);
    if (index !== -1) escapeLayers.splice(index, 1);
  };
}

/** Hook wrapper around {@link pushEscapeLayer}; `active` gates registration. */
export function useEscapeLayer(active: boolean, onEscape: () => void) {
  const callback = useRef(onEscape);
  callback.current = onEscape;
  useEffect(() => {
    if (!active) return;
    return pushEscapeLayer(() => callback.current());
  }, [active]);
}

/** Stacking host for citation hover-card portals above task dialogs. */
export function citationFloatingTarget(): HTMLElement {
  const existing = document.getElementById("citation-floating-layer");
  if (existing) return existing;
  const layer = document.createElement("div");
  layer.id = "citation-floating-layer";
  layer.className = "citation-floating-layer";
  (document.querySelector(".app") ?? document.body).appendChild(layer);
  return layer;
}

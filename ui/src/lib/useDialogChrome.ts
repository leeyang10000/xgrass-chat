import { useEffect } from "react";

type SavedDragNode = {
  node: HTMLElement;
  hadAttribute: boolean;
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
    hadAttribute: node.hasAttribute("data-tauri-drag-region"),
  }));
  for (const item of savedDragNodes) {
    item.node.removeAttribute("data-tauri-drag-region");
    item.node.style.setProperty("-webkit-app-region", "no-drag");
  }
}

function unlockChrome() {
  document.documentElement.classList.remove("dialog-open");
  for (const item of savedDragNodes) {
    if (item.hadAttribute) {
      item.node.setAttribute("data-tauri-drag-region", "");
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

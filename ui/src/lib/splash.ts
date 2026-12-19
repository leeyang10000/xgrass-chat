const MIN_MS = 400;
const MAX_MS = 8000;
const FADE_MS = 180;

const startedAt = performance.now();

export function dismissSplash(): void {
  const el = document.getElementById("xg-splash");
  if (!el || el.dataset.xgDismissing) return;
  el.dataset.xgDismissing = "1";
  const wait = Math.max(0, MIN_MS - (performance.now() - startedAt));
  window.setTimeout(() => {
    const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (reduce) {
      el.remove();
      return;
    }
    el.classList.add("is-leaving");
    window.setTimeout(() => el.remove(), FADE_MS);
  }, wait);
}

export function armSplashWatchdog(): () => void {
  const id = window.setTimeout(() => dismissSplash(), MAX_MS);
  return () => window.clearTimeout(id);
}

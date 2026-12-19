import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { ReactNode } from "react";
import { flushSync } from "react-dom";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { transport } from "../transport";
import {
  applyPalette,
  detectPalette,
  normalizePalette,
  paletteChanged,
  PALETTE_KEY,
} from "./palettes";
import type { PaletteId } from "./palettes";

export type ThemePreference = "light" | "dark" | "system";
export type ResolvedTheme = "light" | "dark";

export const THEME_KEY = "xgrass.theme";

/** Viewport point (CSS px) the light/dark reveal circle grows from. */
export interface ThemeTransitionOrigin {
  x: number;
  y: number;
}

interface ThemeContextValue {
  theme: ThemePreference;
  resolvedTheme: ResolvedTheme;
  setTheme: (theme: ThemePreference) => void;
  /** Switch preference with the circular View Transitions reveal. */
  runThemeTransition: (
    theme: ThemePreference,
    origin?: ThemeTransitionOrigin,
  ) => void;
  palette: PaletteId;
  setPalette: (palette: PaletteId) => void;
  /** Switch palette with the same circular reveal as light/dark. */
  runPaletteTransition: (
    palette: PaletteId,
    origin?: ThemeTransitionOrigin,
  ) => void;
}

/* Matches the 450ms reveal the app uses everywhere. */
const VIEW_TRANSITION_DURATION = 450;

const ThemeContext = createContext<ThemeContextValue | null>(null);

const DARK_QUERY = "(prefers-color-scheme: dark)";

function systemPrefersDark(): boolean {
  return window.matchMedia(DARK_QUERY).matches;
}

export function normalizeTheme(value: unknown): ThemePreference {
  return value === "light" || value === "dark" || value === "system"
    ? value
    : "system";
}

export function detectTheme(): ThemePreference {
  try {
    return normalizeTheme(localStorage.getItem(THEME_KEY));
  } catch {
    return "system";
  }
}

function resolveTheme(preference: ThemePreference): ResolvedTheme {
  if (preference === "system") return systemPrefersDark() ? "dark" : "light";
  return preference;
}

function applyTheme(theme: ResolvedTheme) {
  const root = document.documentElement;
  root.classList.toggle("dark", theme === "dark");
  root.style.colorScheme = theme;
}

function prefersReducedMotion(): boolean {
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/**
 * After unpinning the window theme, WebView2 may still report the pinned
 * `prefers-color-scheme` for a beat. Wait for the media query to move, or
 * time out if the OS scheme already matched the pin (nothing will fire).
 */
function waitForUnpinnedScheme(previousDark: boolean): Promise<boolean> {
  const media = window.matchMedia(DARK_QUERY);
  if (media.matches !== previousDark) return Promise.resolve(media.matches);
  return new Promise((resolve) => {
    const finish = (value: boolean) => {
      media.removeEventListener("change", onChange);
      window.clearTimeout(timer);
      resolve(value);
    };
    const onChange = (event: MediaQueryListEvent) => finish(event.matches);
    media.addEventListener("change", onChange);
    const timer = window.setTimeout(() => finish(media.matches), 80);
  });
}

/**
 * View Transitions put a snapshot over the whole page, so the browser routes
 * clicks in that window to the root element instead of the widgets below.
 * Dialogs must not read those synthetic outside presses as "dismiss".
 */
export function isAppearanceTransitioning(): boolean {
  try {
    return document.documentElement.matches(":active-view-transition");
  } catch {
    return false;
  }
}

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [theme, setThemeState] = useState<ThemePreference>(() => {
    const initial = detectTheme();
    applyTheme(resolveTheme(initial));
    return initial;
  });
  const [systemDark, setSystemDark] = useState(systemPrefersDark);
  const [palette, setPaletteState] = useState<PaletteId>(() => {
    const initial = detectPalette();
    applyPalette(initial);
    return initial;
  });

  const resolvedTheme: ResolvedTheme =
    theme === "system" ? (systemDark ? "dark" : "light") : theme;
  const resolvedThemeRef = useRef<ResolvedTheme>(resolvedTheme);
  const paletteRef = useRef<PaletteId>(palette);
  const themeRef = useRef<ThemePreference>(theme);
  // Incremented per preference click so an in-flight Tauri `setTheme(null)`
  // cannot apply after the user has already picked something else.
  const themeRequest = useRef(0);
  // The first DB read must win over whatever localStorage had; only after
  // that may local changes be written back.
  const hydrated = useRef(false);

  useEffect(() => {
    const media = window.matchMedia(DARK_QUERY);
    const onChange = (event: MediaQueryListEvent) => {
      // Explicit light/dark pins the native window theme, which also
      // overrides `prefers-color-scheme`. Only follow media changes while the
      // preference is actually "system"; otherwise the pinned value would
      // poison `systemDark` and make switching back skip the reveal.
      if (themeRef.current === "system") setSystemDark(event.matches);
    };
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, []);

  // Layout effects, not passive: a View Transition snapshots the "new" frame
  // as soon as the update callback returns, so `.dark` / `data-palette` must
  // already be on the DOM by then.
  useLayoutEffect(() => {
    applyTheme(resolvedTheme);
    resolvedThemeRef.current = resolvedTheme;
  }, [resolvedTheme]);

  useLayoutEffect(() => {
    applyPalette(palette);
    paletteRef.current = palette;
  }, [palette]);

  useLayoutEffect(() => {
    themeRef.current = theme;
  }, [theme]);

  // Align with the selected node's database once per connection; never send
  // settings requests before a node is connected (or in bootstrap mode).
  const hydratedGeneration = useRef<number | null>(null);
  useEffect(() => {
    let disposed = false;
    const hydrate = () => {
      const connection = transport.getConnection();
      if (!connection || connection.tokenKind !== "api") return;
      const generation = transport.getConnectionGeneration();
      if (hydratedGeneration.current === generation) return;
      hydratedGeneration.current = generation;
      transport
        .getSettings()
        .then((view) => {
          if (disposed || transport.getConnectionGeneration() !== generation) {
            return;
          }
          if (view.theme) setThemeState(normalizeTheme(view.theme));
          if (view.palette) setPaletteState(normalizePalette(view.palette));
          hydrated.current = true;
          if (!view.theme || !view.palette) {
            void transport
              .saveAppearance({
                theme: normalizeTheme(view.theme ?? themeRef.current),
                palette: normalizePalette(view.palette ?? paletteRef.current),
              })
              .catch(() => {});
          }
        })
        .catch(() => {
          // Node unavailable: keep local storage for this generation.
          if (!disposed) hydrated.current = true;
        });
    };
    hydrate();
    const unsubscribe = transport.subscribeConnection(() => {
      hydrated.current = false;
      hydrate();
    });
    return () => {
      disposed = true;
      unsubscribe();
    };
  }, []);

  useEffect(() => {
    try {
      localStorage.setItem(THEME_KEY, theme);
    } catch {
      // Storage can be unavailable in private modes.
    }
    if (!hydrated.current) return;
    void transport.saveAppearance({ theme, palette }).catch(() => {});
  }, [theme, palette]);

  useEffect(() => {
    try {
      localStorage.setItem(PALETTE_KEY, palette);
    } catch {
      // Ignore storage failures.
    }
  }, [palette]);

  // WebView2 reports the OS preference through `prefers-color-scheme`.
  // Explicit light / dark must also reach the native window.
  useEffect(() => {
    if (!transport.isTauri) return;
    let disposed = false;
    void (async () => {
      try {
        if (disposed) return;
        await getCurrentWindow().setTheme(theme === "system" ? null : theme);
      } catch {
        // Older shells without window.setTheme: CSS still follows the app.
      }
    })();
    return () => {
      disposed = true;
    };
  }, [theme]);

  const setTheme = useCallback(
    (next: ThemePreference) => setThemeState(next),
    [],
  );

  // Reveal a new appearance with a circle growing from `origin`. Light/dark
  // and palette switches share this so both read as the same gesture. Without
  // View Transitions or with reduced motion the mutation is applied plainly.
  const runAppearanceTransition = useCallback(
    (origin: ThemeTransitionOrigin | undefined, mutate: () => void) => {
      if (
        typeof document.startViewTransition !== "function" ||
        prefersReducedMotion()
      ) {
        mutate();
        return;
      }

      const x = origin?.x ?? window.innerWidth / 2;
      const y = origin?.y ?? window.innerHeight / 2;
      // Radius reaching the farthest viewport corner from the origin.
      const radius = Math.hypot(
        Math.max(x, window.innerWidth - x),
        Math.max(y, window.innerHeight - y),
      );

      const transition = document.startViewTransition(() => {
        // Commit the preference synchronously so the layout effects write the
        // new tokens before the browser captures the "new" snapshot.
        flushSync(mutate);
      });

      void transition.ready
        .then(() => {
          document.documentElement.animate(
            {
              clipPath: [
                `circle(0px at ${x}px ${y}px)`,
                `circle(${radius}px at ${x}px ${y}px)`,
              ],
            },
            {
              duration: VIEW_TRANSITION_DURATION,
              easing: "ease-in-out",
              pseudoElement: "::view-transition-new(root)",
            },
          );
        })
        .catch(() => {
          // Superseded by a newer transition; the appearance is already on.
        });
    },
    [],
  );

  // Switching to "system" while the resolved scheme stays put only updates
  // the preference. An explicit light/dark has already pinned the native
  // window theme, so "follow" must unpin it before comparing against the real
  // OS scheme — otherwise the comparison sees the pinned value and skips the
  // reveal even though the page is about to change.
  const runThemeTransition = useCallback(
    (next: ThemePreference, origin?: ThemeTransitionOrigin) => {
      if (next === themeRef.current) return;
      const request = ++themeRequest.current;

      const applySystem = (realDark: boolean) => {
        if (themeRequest.current !== request) return;
        const real: ResolvedTheme = realDark ? "dark" : "light";
        if (real === resolvedThemeRef.current) {
          setSystemDark(realDark);
          setThemeState("system");
          return;
        }
        runAppearanceTransition(origin, () => {
          setSystemDark(realDark);
          setThemeState("system");
        });
      };

      if (next === "system") {
        if (!transport.isTauri) {
          applySystem(systemPrefersDark());
          return;
        }
        void (async () => {
          const previousDark = systemPrefersDark();
          const win = getCurrentWindow();
          try {
            await win.setTheme(null);
          } catch {
            // Older shell without window.setTheme: read the media query as-is.
            if (themeRequest.current !== request) return;
            applySystem(systemPrefersDark());
            return;
          }
          let realDark = previousDark;
          try {
            const native = await win.theme();
            if (native === "light" || native === "dark") {
              const nativeDark = native === "dark";
              // A value that still matches the pin may be stale; wait for the
              // media query to move. A different value is the real OS scheme.
              realDark =
                nativeDark !== previousDark
                  ? nativeDark
                  : await waitForUnpinnedScheme(previousDark);
            } else {
              realDark = await waitForUnpinnedScheme(previousDark);
            }
          } catch {
            realDark = await waitForUnpinnedScheme(previousDark);
          }
          if (themeRequest.current !== request) return;
          applySystem(realDark);
        })();
        return;
      }

      if (resolveTheme(next) === resolvedThemeRef.current) {
        setThemeState(next);
        return;
      }
      runAppearanceTransition(origin, () => setThemeState(next));
    },
    [runAppearanceTransition],
  );

  const setPalette = useCallback(
    (next: PaletteId) => setPaletteState(next),
    [],
  );

  // Already-selected palettes are a no-op: no state change, no reveal.
  const runPaletteTransition = useCallback(
    (next: PaletteId, origin?: ThemeTransitionOrigin) => {
      if (!paletteChanged(paletteRef.current, next)) return;
      runAppearanceTransition(origin, () => setPaletteState(next));
    },
    [runAppearanceTransition],
  );

  const value = useMemo(
    () => ({
      theme,
      resolvedTheme,
      setTheme,
      runThemeTransition,
      palette,
      setPalette,
      runPaletteTransition,
    }),
    [
      theme,
      resolvedTheme,
      setTheme,
      runThemeTransition,
      palette,
      setPalette,
      runPaletteTransition,
    ],
  );

  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme() {
  const context = useContext(ThemeContext);
  if (!context) throw new Error("useTheme must be used inside ThemeProvider");
  return context;
}

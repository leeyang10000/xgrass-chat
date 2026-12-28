/**
 * Canvas colour presets, orthogonal to light / dark. Each palette maps to a
 * block of CSS tokens in styles.css via `html[data-palette="…"]`.
 *
 * `neutral` is the current Orca canvas and has no `data-palette` attribute.
 */
export type PaletteId =
  | "neutral"
  | "warm"
  | "forest"
  | "ocean"
  | "dusk"
  | "graphite";

export interface PaletteSwatch {
  canvas: string;
  card: string;
  accent: string;
}

export interface PaletteDefinition extends PaletteSwatch {
  id: PaletteId;
  label: string;
  /** Swatch colours for the settings grid in dark mode. */
  dark: PaletteSwatch;
}

export const PALETTES: readonly PaletteDefinition[] = [
  {
    id: "neutral",
    label: "中性",
    canvas: "#ffffff",
    card: "#ffffff",
    accent: "#0969da",
    dark: { canvas: "#0a0a0a", card: "#171717", accent: "#4493f8" },
  },
  {
    id: "warm",
    label: "暖纸",
    canvas: "#f6efdf",
    card: "#fffcf4",
    accent: "#7a5330",
    dark: { canvas: "#221b15", card: "#342a22", accent: "#eee3d2" },
  },
  {
    id: "forest",
    label: "森绿",
    canvas: "#e9efe4",
    card: "#fbfdf8",
    accent: "#3f6b47",
    dark: { canvas: "#171f18", card: "#253027", accent: "#cfe5d1" },
  },
  {
    id: "ocean",
    label: "海青",
    canvas: "#e4eef2",
    card: "#fafdfe",
    accent: "#2f6473",
    dark: { canvas: "#131e23", card: "#212f35", accent: "#c6e4ef" },
  },
  {
    id: "dusk",
    label: "暮色",
    canvas: "#f2e9ee",
    card: "#fdf9fb",
    accent: "#7c4a62",
    dark: { canvas: "#211a20", card: "#332931", accent: "#ecd6e9" },
  },
  {
    id: "graphite",
    label: "石墨",
    canvas: "#e7eaef",
    card: "#fafbfc",
    accent: "#3c4658",
    dark: { canvas: "#171b20", card: "#262c33", accent: "#ecf1f5" },
  },
];

export const PALETTE_KEY = "xgrass.palette";

const PALETTE_IDS = new Set<string>(PALETTES.map((palette) => palette.id));

export function isPaletteId(value: unknown): value is PaletteId {
  return typeof value === "string" && PALETTE_IDS.has(value);
}

export const DEFAULT_PALETTE: PaletteId = "neutral";

/** Unknown or missing storage values fall back to the default palette. */
export function normalizePalette(value: unknown): PaletteId {
  return isPaletteId(value) ? value : DEFAULT_PALETTE;
}

/** A palette switch only reveals when the id actually changes. */
export function paletteChanged(current: PaletteId, next: PaletteId): boolean {
  return current !== next;
}

export function detectPalette(): PaletteId {
  try {
    if (typeof localStorage === "undefined") return DEFAULT_PALETTE;
    return normalizePalette(localStorage.getItem(PALETTE_KEY));
  } catch {
    return DEFAULT_PALETTE;
  }
}

export function applyPalette(id: PaletteId) {
  const root = document.documentElement;
  if (id === "neutral") {
    root.removeAttribute("data-palette");
    return;
  }
  root.dataset.palette = id;
}

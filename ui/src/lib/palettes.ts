/** Installed apps still expect the retired palette field in host settings. */
export const DEFAULT_PALETTE = "neutral";

export function normalizePalette(_value: unknown): typeof DEFAULT_PALETTE {
  return DEFAULT_PALETTE;
}

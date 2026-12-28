import { transport } from "../transport";
import type { AppearanceInput } from "../types";
import { normalizePalette } from "./palettes";

/** Built-in apps read `/host/settings`, not this window's localStorage. */
export function persistHostAppearance(patch: AppearanceInput): void {
  void transport.saveAppearance({ ...patch, palette: normalizePalette(patch.palette) }).catch(() => {
    // Sidecar may be down; the chrome already applied the change locally.
  });
}

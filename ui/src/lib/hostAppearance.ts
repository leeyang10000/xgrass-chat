import { transport } from "../transport";
import type { AppearanceInput } from "../types";
import { normalizePalette } from "./palettes";

/**
 * Push the chrome the user is looking at to the node. Built-in apps read
 * appearance from `/host/settings`, not from this window's localStorage, so a
 * palette/theme/locale/font change that stays on the device leaves Library
 * and the other apps on a stale snapshot.
 */
export function persistHostAppearance(patch: AppearanceInput): void {
  const body =
    patch.palette === undefined
      ? patch
      : { ...patch, palette: normalizePalette(patch.palette) };
  void transport.saveAppearance(body).catch(() => {
    // Sidecar may be down; the chrome already applied the change locally.
  });
}

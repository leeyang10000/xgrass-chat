import type { ReactNode } from "react";
import { Puzzle } from "lucide-react";
import { appEmojiIcon } from "../apps";

/**
 * App logo. The glyph always comes from the Harness manifest `icon`
 * (`apps_list.icon` / `appMessages[].appIcon`); the client keeps no per-app
 * artwork of its own. Apps without a usable glyph fall back to a puzzle mark.
 */
export function BuiltInAppIcon({
  app,
  variant = "launcher",
  size,
  fallback,
}: {
  app: { icon?: string | null };
  variant?: "launcher" | "tab";
  size?: number;
  fallback?: ReactNode;
}) {
  const px = size ?? (variant === "tab" ? 15 : 24);
  const glyph = appEmojiIcon(app.icon);
  if (glyph) {
    return (
      <span
        className="builtin-app-emoji"
        data-variant={variant}
        style={{ fontSize: Math.round(px * 0.9) }}
        aria-hidden="true"
      >
        {glyph}
      </span>
    );
  }
  if (fallback) return <>{fallback}</>;
  return <Puzzle size={px} strokeWidth={1.7} aria-hidden="true" />;
}

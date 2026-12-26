import type { ReactNode } from "react";
import { Puzzle } from "lucide-react";
import type { AppSummary } from "../types";
import { appEmojiIcon, builtInAppKind, type BuiltInAppKind } from "../apps";

export type { BuiltInAppKind };
export { builtInAppKind };

function glyphFor(kind: BuiltInAppKind): ReactNode {
  switch (kind) {
    case "library":
      // File tray: a document resting in an open tray.
      return (
        <>
          <path d="M7.5 8.5h6L15 12H5.5l2-3.5Z" fill="currentColor" opacity="0.22" />
          <path d="M5.5 12v5.5h9V12" />
          <path d="M3.5 12h13" />
          <path d="M9.5 8.5V5h5v7" />
          <path d="M9.5 8.5h5" />
        </>
      );
    case "knowledge":
      // Layered books / stacked volumes.
      return (
        <>
          <rect x="4" y="5" width="11" height="3.2" rx="1" />
          <rect x="5.5" y="9.2" width="9.5" height="3.2" rx="1" />
          <rect x="7" y="13.4" width="9" height="3.2" rx="1" />
          <path d="M7 6.6h4.5M8.5 10.8h4" />
        </>
      );
    case "tasks":
      // Checklist.
      return (
        <>
          <path d="M5 7l1.5 1.5L9 6" />
          <path d="M5 12l1.5 1.5L9 11" />
          <path d="M5 17l1.5 1.5L9 16" />
          <path d="M11.5 7.5h6M11.5 12.5h6M11.5 17.5h6" />
        </>
      );
    case "browser":
      // Browser window with toolbar.
      return (
        <>
          <rect x="3.5" y="5" width="17" height="14" rx="2" />
          <path d="M3.5 9.5h17" />
          <circle cx="6.3" cy="7.3" r="0.7" fill="currentColor" stroke="none" />
          <circle cx="8.6" cy="7.3" r="0.7" fill="currentColor" stroke="none" />
          <path d="M7 13h6M7 16h9" />
        </>
      );
    case "terminal":
      // Terminal prompt.
      return (
        <>
          <rect x="3.5" y="5" width="17" height="14" rx="2" />
          <path d="M7 10l3 2.5L7 15" />
          <path d="M12 15h5" />
        </>
      );
  }
}

/**
 * Unified vector identity for the five built-in apps. The launcher shows a
 * colored tile; tabs use the simplified monochrome glyph. Third-party apps
 * keep the existing emoji/puzzle fallback.
 */
export function BuiltInAppIcon({
  app,
  variant = "launcher",
  size,
  fallback,
}: {
  app: Pick<AppSummary, "id" | "icon" | "builtin">;
  variant?: "launcher" | "tab";
  size?: number;
  fallback?: ReactNode;
}) {
  const kind = builtInAppKind(app);
  if (!kind) {
    const glyph = appEmojiIcon(app.icon);
    if (glyph) {
      return (
        <span className="builtin-app-emoji" aria-hidden="true">
          {glyph}
        </span>
      );
    }
    if (fallback) return <>{fallback}</>;
    const iconSize = size ?? (variant === "tab" ? 13 : 22);
    return <Puzzle size={iconSize} strokeWidth={1.7} aria-hidden="true" />;
  }
  const iconSize = size ?? (variant === "tab" ? 15 : 24);
  return (
    <span
      className="builtin-app-icon"
      data-kind={kind}
      data-variant={variant}
      aria-hidden="true"
    >
      <svg
        width={iconSize}
        height={iconSize}
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth={variant === "tab" ? 1.8 : 1.65}
        strokeLinecap="round"
        strokeLinejoin="round"
      >
        {glyphFor(kind)}
      </svg>
    </span>
  );
}

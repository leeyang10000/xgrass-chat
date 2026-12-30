import { useEffect, useRef, useState, type ReactNode } from "react";
import { Puzzle } from "lucide-react";
import { appEmojiIcon } from "../apps";
import { normalizeLogoRev } from "../lib/appLogoCore.ts";
import { reportAppLogoBroken, useAppLogoUrl } from "../lib/useAppLogo.ts";

/**
 * App logo. The artwork comes from the Harness: the app package ships a PNG
 * (`app.json` `logo`) and the host serves it at `GET /api/apps/logo`; the
 * client keeps no per-app artwork of its own. `logo` is the opaque revision
 * from `AppSummary.logo` and is only present when the host verified the file.
 *
 * Layering: the fallback glyph (manifest `icon` emoji, then `fallback`, then a
 * puzzle mark) is always rendered and sizes the slot, so loading, failure and
 * apps without a logo never shift layout and never show a broken image. Once
 * the PNG has decoded it is stacked on top and clipped by the parent plate.
 * The PNG is an opaque full-bleed square with its own background, so no tinted
 * plate is drawn behind it (styles.css removes the host plate with
 * `:has(.builtin-app-logo[data-shown])`).
 *
 * Variants: `launcher` and `card` fill their positioned parent; `tab` is a
 * `size` px square centred in its parent.
 */
export type BuiltInAppIconVariant = "launcher" | "tab" | "card";

export function BuiltInAppIcon({
  app,
  appKey,
  logo,
  variant = "launcher",
  size,
  fallback,
}: {
  app: { icon?: string | null; key?: string; logo?: string | null };
  /** App key used to fetch the logo; defaults to `app.key`. */
  appKey?: string | null;
  /** Logo revision; defaults to `app.logo`. Null/undefined = no logo. */
  logo?: string | null;
  variant?: BuiltInAppIconVariant;
  size?: number;
  fallback?: ReactNode;
}) {
  const px = size ?? (variant === "tab" ? 15 : 24);
  const key = appKey ?? app.key ?? null;
  const rev = normalizeLogoRev(logo !== undefined ? logo : app.logo);
  const url = useAppLogoUrl(key, rev);
  const [loadedUrl, setLoadedUrl] = useState<string | null>(null);
  const [brokenUrl, setBrokenUrl] = useState<string | null>(null);
  const imgRef = useRef<HTMLImageElement | null>(null);

  // A cached blob can already be complete before React attached `onLoad`.
  useEffect(() => {
    const img = imgRef.current;
    if (url && img && img.complete && img.naturalWidth > 0) setLoadedUrl(url);
  }, [url]);

  const glyph = appEmojiIcon(app.icon);
  const base = glyph ? (
    <span
      className="builtin-app-emoji"
      data-variant={variant}
      style={{ fontSize: Math.round(px * 0.9) }}
      aria-hidden="true"
    >
      {glyph}
    </span>
  ) : fallback ? (
    <>{fallback}</>
  ) : (
    <Puzzle size={px} strokeWidth={1.7} aria-hidden="true" />
  );

  if (!url || brokenUrl === url) return base;
  return (
    <>
      {base}
      <span
        className="builtin-app-logo"
        data-variant={variant}
        data-shown={loadedUrl === url ? "true" : undefined}
        style={variant === "tab" ? { width: px, height: px } : undefined}
        aria-hidden="true"
      >
        <img
          ref={imgRef}
          src={url}
          alt=""
          aria-hidden="true"
          decoding="async"
          draggable={false}
          onLoad={() => setLoadedUrl(url)}
          onError={() => {
            setBrokenUrl(url);
            if (key && rev) reportAppLogoBroken(key, rev);
          }}
        />
      </span>
    </>
  );
}

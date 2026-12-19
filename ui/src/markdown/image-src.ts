/**
 * Resolve a Markdown image destination to something the webview can load.
 *
 * Remote HTTP(S) URLs pass through unchanged. Absolute local paths (`/Users/…`,
 * `C:\…`, `file://…`) resolve through the shell's attachment route for every
 * supported image extension, so names with spaces or Chinese characters work
 * from the web shell and the desktop asset protocol alike. Link sanitization
 * is untouched: local paths still never become clickable anchors.
 */
import { normalizeUri } from "micromark-util-sanitize-uri";
import { hasImageExtension } from "../preview.ts";
import { transport } from "../transport.ts";

const WINDOWS_ABSOLUTE = /^[a-z]:[\\/]/i;
const UNC_ABSOLUTE = /^\\\\[^\\]/;

export function localImagePathFor(url: string): string | undefined {
    return localImagePath(url);
}

function localImagePath(url: string): string | undefined {
  const value = url.trim();
  if (!value) return undefined;
  if (/^file:\/\//i.test(value)) {
    try {
      const parsed = new URL(value);
      const pathname = decodeURIComponent(parsed.pathname);
      const path = parsed.hostname
        ? `//${parsed.hostname}${pathname}`
        : pathname.replace(/^\/([a-z]:[\\/])/i, "$1");
      return hasImageExtension(path) ? path : undefined;
    } catch {
      return undefined;
    }
  }
  // A protocol-relative `//host/path` is not a filesystem path.
  if (value.startsWith("/") && !value.startsWith("//")) {
    return hasImageExtension(value) ? value : undefined;
  }
  if (WINDOWS_ABSOLUTE.test(value) || UNC_ABSOLUTE.test(value)) {
    return hasImageExtension(value) ? value : undefined;
  }
  return undefined;
}

/** The `src` an image node should render, or undefined to keep the alt text. */
export function imageSrc(url: string): string | undefined {
  const local = localImagePath(url);
  if (local !== undefined) return transport.attachmentSrc(local);
  try {
    const normalized = normalizeUri(url);
    const protocol = new URL(normalized).protocol;
    return protocol === "http:" || protocol === "https:" ? normalized : undefined;
  } catch {
    return undefined;
  }
}

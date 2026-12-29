import { extensionOf, mimeForExtension, previewKind } from "../preview.ts";

const TAB_MIME: Record<string, string> = {
  html: "text/html;charset=utf-8",
  htm: "text/html;charset=utf-8",
  pdf: "application/pdf",
  json: "application/json",
  jsonc: "application/json",
  txt: "text/plain;charset=utf-8",
  text: "text/plain;charset=utf-8",
  md: "text/markdown;charset=utf-8",
  markdown: "text/markdown;charset=utf-8",
  css: "text/css;charset=utf-8",
  xml: "application/xml",
  svg: "image/svg+xml",
};

export type TabFileSource = {
  path?: string;
  file?: File;
  bytes?: ArrayBuffer | Uint8Array;
  text?: string;
  name: string;
  mime?: string;
};

/** MIME so the browser renders HTML/PDF/images instead of downloading them. */
export function blobTypeForTab(name: string, mime = ""): string {
  const ext = extensionOf(name);
  const mapped = TAB_MIME[ext];
  if (mapped) return mapped;
  if (mime && mime !== "application/octet-stream") return mime;
  const fromExt = mimeForExtension(name);
  if (fromExt) return fromExt;
  if (previewKind(name, mime) === "text") return "text/plain;charset=utf-8";
  return "application/octet-stream";
}

export function blobForTab(source: TabFileSource): Blob {
  const type = blobTypeForTab(source.name, source.mime);
  if (source.text != null) return new Blob([source.text], { type });
  if (source.bytes) {
    const view =
      source.bytes instanceof Uint8Array ? source.bytes : new Uint8Array(source.bytes);
    return new Blob([view], { type });
  }
  throw new Error("没有可打开的内容");
}

export type PlaceholderTab = {
  location: { replace(url: string): void };
  close(): void;
  opener: unknown;
};

/** Open a blank tab in the click handler so the popup blocker allows it. */
export function openPlaceholderTab(
  open: (url: string, target: string) => Window | null = (url, target) => {
    const opener = globalThis.window?.open;
    if (typeof opener !== "function") return null;
    return opener.call(globalThis.window, url, target);
  },
): PlaceholderTab | null {
  const tab = open("about:blank", "_blank");
  return tab as PlaceholderTab | null;
}

/**
 * Navigate a placeholder tab to a blob URL. Blob origins stay opaque, so the
 * artifact cannot read the shell's tokens the way `document.write` would.
 */
export function assignTabBlob(
  tab: Pick<PlaceholderTab, "location" | "opener">,
  blob: Blob,
  createObjectURL: (blob: Blob) => string = (value) => URL.createObjectURL(value),
  revokeObjectURL: (url: string) => void = (url) => URL.revokeObjectURL(url),
  schedule: (fn: () => void, ms: number) => unknown = (fn, ms) => setTimeout(fn, ms),
): string {
  const url = createObjectURL(blob);
  tab.location.replace(url);
  try {
    tab.opener = null;
  } catch {
    // Some environments expose a read-only opener.
  }
  const timer = schedule(() => {
    try {
      revokeObjectURL(url);
    } catch {
      // The tab may still be using the URL; ignoring a late revoke is fine.
    }
  }, 60_000);
  if (timer && typeof timer === "object" && "unref" in timer && typeof timer.unref === "function") {
    timer.unref();
  }
  return url;
}

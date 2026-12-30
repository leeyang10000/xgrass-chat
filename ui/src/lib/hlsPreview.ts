/** Logical HLS playlist path for a node attachment. */
export function hlsPlaylistPath(encodedPath: string): string {
  return `/api/attachment/hls?path=${encodedPath}`;
}

/**
 * Map an hls.js request URL (page-origin absolute, lan-proxy, or already
 * relative) back to the node `/api/attachment/hls…` path `nodeFetch` accepts.
 */
export function hlsPathFromUrl(url: string): string {
  const marker = "/api/attachment/hls";
  try {
    const parsed = new URL(url, "http://hls.local");
    if (parsed.pathname.includes("/lan-proxy")) {
      const nested = parsed.searchParams.get("path") ?? "";
      if (nested.startsWith(marker) || nested.startsWith("/api/attachment/hls")) {
        return nested;
      }
    }
    const at = parsed.pathname.indexOf(marker);
    if (at >= 0) {
      return `${parsed.pathname.slice(at)}${parsed.search}`;
    }
  } catch {
    // Fall through to relative forms.
  }
  const q = url.indexOf(marker);
  if (q >= 0) {
    return url.slice(q);
  }
  if (url.startsWith("/api/attachment/hls")) {
    return url;
  }
  throw new Error("invalid hls url");
}

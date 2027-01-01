import Hls, {
  type HlsConfig,
  type Loader,
  type LoaderCallbacks,
  type LoaderConfiguration,
  type LoaderContext,
  type LoaderStats,
} from "hls.js";
import { encodeAttachmentQuery, nodeFetch } from "../harnessClient";
import { hlsPathFromUrl, hlsPlaylistPath } from "./hlsPreview";

/** Authenticated playlist URL for a node attachment path. */
export function nodeHlsPlaylist(path: string): string {
  return hlsPlaylistPath(encodeAttachmentQuery(path));
}

/**
 * hls.js loader that sends every playlist and segment through `nodeFetch`
 * so Bearer / relay tickets attach. `<video src>` cannot do that.
 */
export class NodeHlsLoader implements Loader<LoaderContext> {
  context: LoaderContext | null = null;
  stats: LoaderStats = emptyLoaderStats();
  private abortController: AbortController | null = null;
  private timeoutId: ReturnType<typeof setTimeout> | null = null;

  constructor(_config: HlsConfig) {}

  destroy(): void {
    this.abort();
  }

  abort(): void {
    this.stats.aborted = true;
    this.abortController?.abort();
    this.abortController = null;
    if (this.timeoutId !== null) {
      clearTimeout(this.timeoutId);
      this.timeoutId = null;
    }
  }

  load(
    context: LoaderContext,
    config: LoaderConfiguration,
    callbacks: LoaderCallbacks<LoaderContext>,
  ): void {
    this.context = context;
    this.stats = emptyLoaderStats();
    this.stats.loading.start = performance.now();
    this.abortController = new AbortController();
    const timeout = config.loadPolicy?.maxLoadTimeMs || config.timeout || 60_000;
    this.timeoutId = setTimeout(() => {
      this.abort();
      callbacks.onTimeout(this.stats, context, null);
    }, timeout);

    const path = hlsPathFromUrl(context.url);
    void nodeFetch(path, {
      accept: "*/*",
      signal: this.abortController.signal,
    })
      .then(async (response) => {
        this.stats.loading.first = performance.now();
        const data =
          context.responseType === "arraybuffer"
            ? await response.arrayBuffer()
            : await response.text();
        this.stats.loaded = typeof data === "string" ? data.length : data.byteLength;
        this.stats.total = this.stats.loaded;
        this.stats.loading.end = performance.now();
        if (this.timeoutId !== null) {
          clearTimeout(this.timeoutId);
          this.timeoutId = null;
        }
        callbacks.onSuccess(
          { url: context.url, data, code: response.status },
          this.stats,
          context,
          null,
        );
      })
      .catch((failure: unknown) => {
        if (this.timeoutId !== null) {
          clearTimeout(this.timeoutId);
          this.timeoutId = null;
        }
        if (this.stats.aborted) return;
        const code =
          failure && typeof failure === "object" && "status" in failure
            ? Number((failure as { status?: number }).status) || 0
            : 0;
        const text = failure instanceof Error ? failure.message : "hls load failed";
        callbacks.onError({ code, text }, context, null, this.stats);
      });
  }
}

export function createNodeHls(): Hls {
  return new Hls({
    enableWorker: true,
    lowLatencyMode: false,
    liveDurationInfinity: false,
    maxBufferLength: 30,
    loader: NodeHlsLoader,
  });
}

function emptyLoaderStats(): LoaderStats {
  return {
    aborted: false,
    loaded: 0,
    retry: 0,
    total: 0,
    chunkCount: 0,
    bwEstimate: 0,
    loading: { start: 0, first: 0, end: 0 },
    parsing: { start: 0, end: 0 },
    buffering: { start: 0, first: 0, end: 0 },
  };
}

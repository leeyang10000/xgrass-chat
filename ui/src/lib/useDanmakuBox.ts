import { useCallback, useEffect, useRef, useState } from "react";
import { searchDanmaku, syncDanmaku } from "./cueTracks";
import type { DanmakuHit } from "./danmakuBox";

export type DanmakuBoxStatus = "idle" | "searching" | "syncing" | "empty" | "error" | "ready";

export function useDanmakuBox(
  path: string | undefined,
  tracksReady: boolean,
  hasSidecar: boolean,
  reloadTracks: () => void,
): {
  open: boolean;
  toggle: () => void;
  close: () => void;
  query: string;
  setQuery: (value: string) => void;
  results: DanmakuHit[];
  suggestedId: string | null;
  status: DanmakuBoxStatus;
  error: string | null;
  syncingId: string | null;
  pick: (hit: DanmakuHit) => void;
} {
  const [open, setOpen] = useState(false);
  const [query, setQueryState] = useState("");
  const [results, setResults] = useState<DanmakuHit[]>([]);
  const [suggestedId, setSuggestedId] = useState<string | null>(null);
  const [status, setStatus] = useState<DanmakuBoxStatus>("idle");
  const [error, setError] = useState<string | null>(null);
  const [syncingId, setSyncingId] = useState<string | null>(null);
  const autoKey = useRef<string | null>(null);
  const lastPath = useRef<string | undefined>(undefined);
  const abortRef = useRef<AbortController | null>(null);
  const skipDebounce = useRef(false);

  const runSearch = useCallback(
    async (nextQuery: string, auto: boolean) => {
      if (!path) return;
      abortRef.current?.abort();
      const controller = new AbortController();
      abortRef.current = controller;
      setStatus("searching");
      setError(null);
      try {
        const body = await searchDanmaku(path, nextQuery, controller.signal);
        if (controller.signal.aborted) return;
        setResults(body.results);
        setSuggestedId(body.suggested?.id ?? null);
        if (body.results.length === 0) {
          setStatus("empty");
          return;
        }
        setStatus("ready");
        if (auto && body.suggested && !hasSidecar) {
          setSyncingId(body.suggested.id);
          setStatus("syncing");
          try {
            await syncDanmaku(path, body.suggested.repo, body.suggested.file);
            if (controller.signal.aborted) return;
            reloadTracks();
            setOpen(false);
            setStatus("ready");
          } catch {
            if (controller.signal.aborted) return;
            skipDebounce.current = true;
            setOpen(true);
            setStatus("error");
            setError("sync");
          } finally {
            setSyncingId(null);
          }
          return;
        }
        if (auto && body.results.length > 0) {
          skipDebounce.current = true;
          setOpen(true);
        }
      } catch (failure) {
        if (controller.signal.aborted) return;
        setStatus("error");
        setError(failure instanceof Error ? failure.message : "search");
        if (!auto) {
          skipDebounce.current = true;
          setOpen(true);
        }
      }
    },
    [hasSidecar, path, reloadTracks],
  );

  useEffect(() => {
    if (lastPath.current === path) return;
    lastPath.current = path;
    autoKey.current = null;
    abortRef.current?.abort();
    setOpen(false);
    setQueryState("");
    setResults([]);
    setSuggestedId(null);
    setStatus("idle");
    setError(null);
    setSyncingId(null);
  }, [path]);

  useEffect(() => {
    if (!path || !tracksReady || hasSidecar) return;
    if (autoKey.current === path) return;
    autoKey.current = path;
    void runSearch("", true);
  }, [hasSidecar, path, runSearch, tracksReady]);

  useEffect(() => {
    if (!open || !path) return;
    if (skipDebounce.current) {
      skipDebounce.current = false;
      return;
    }
    const handle = window.setTimeout(() => {
      void runSearch(query, false);
    }, 400);
    return () => window.clearTimeout(handle);
  }, [open, path, query, runSearch]);

  const pick = useCallback(
    (hit: DanmakuHit) => {
      if (!path) return;
      abortRef.current?.abort();
      setSyncingId(hit.id);
      setStatus("syncing");
      setError(null);
      void syncDanmaku(path, hit.repo, hit.file)
        .then(() => {
          reloadTracks();
          setOpen(false);
          setStatus("ready");
        })
        .catch(() => {
          setStatus("error");
          setError("sync");
        })
        .finally(() => setSyncingId(null));
    },
    [path, reloadTracks],
  );

  return {
    open,
    toggle: () => {
      if (!path) return;
      setOpen((value) => !value);
    },
    close: () => setOpen(false),
    query,
    setQuery: setQueryState,
    results,
    suggestedId,
    status,
    error,
    syncingId,
    pick,
  };
}

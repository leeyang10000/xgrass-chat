import { useEffect, useLayoutEffect, useRef } from "react";
import type { WorkspaceMention } from "../types.ts";
import {
  type ComposerDraftSnapshot,
  emptyComposerDraft,
  filesSignature,
  loadComposerDraft,
  persistComposerDraft,
  readLocalComposerDraft,
} from "./composerDraft.ts";

const IDB_DEBOUNCE_MS = 300;

/** Restore a composer on mount / node change, and keep the latest draft on disk. */
export function useComposerDraft(options: {
  storageKey: string | null;
  value: string;
  files: File[];
  mentions: WorkspaceMention[];
  quotes: string[];
  onRestore: (snapshot: ComposerDraftSnapshot) => void;
}): void {
  const { storageKey, value, files, mentions, quotes, onRestore } = options;
  const snapshotRef = useRef<ComposerDraftSnapshot>({
    text: value,
    files,
    mentions,
    quotes,
  });
  snapshotRef.current = { text: value, files, mentions, quotes };
  const onRestoreRef = useRef(onRestore);
  onRestoreRef.current = onRestore;
  const keyRef = useRef<string | null>(storageKey);
  const skipPersistRef = useRef(true);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const filesSigRef = useRef("");

  useLayoutEffect(() => {
    const previousKey = keyRef.current;
    const previousSnap = snapshotRef.current;
    keyRef.current = storageKey;
    skipPersistRef.current = true;
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
    if (previousKey && previousKey !== storageKey) {
      void persistComposerDraft(previousKey, previousSnap, { filesChanged: true });
    }
    if (!storageKey) {
      onRestoreRef.current(emptyComposerDraft());
      filesSigRef.current = "";
      return;
    }
    const local = readLocalComposerDraft(storageKey);
    onRestoreRef.current(local ?? emptyComposerDraft());
    filesSigRef.current = filesSignature((local ?? emptyComposerDraft()).files);
    void loadComposerDraft(storageKey).then((full) => {
      if (keyRef.current !== storageKey || !full) return;
      const current = snapshotRef.current;
      const nextFiles = current.files.length > 0 ? current.files : full.files;
      onRestoreRef.current({
        text: current.text,
        mentions: current.mentions,
        quotes: current.quotes,
        files: nextFiles,
      });
      filesSigRef.current = filesSignature(nextFiles);
    });
  }, [storageKey]);

  useEffect(() => {
    if (skipPersistRef.current) {
      skipPersistRef.current = false;
      return;
    }
    if (!storageKey) return;
    const snapshot = snapshotRef.current;
    const filesChanged = filesSignature(snapshot.files) !== filesSigRef.current;
    void persistComposerDraft(storageKey, snapshot, {
      filesChanged,
      localOnly: !filesChanged,
    });
    if (filesChanged) {
      filesSigRef.current = filesSignature(snapshot.files);
      if (timerRef.current !== null) {
        clearTimeout(timerRef.current);
        timerRef.current = null;
      }
      return;
    }
    if (timerRef.current !== null) clearTimeout(timerRef.current);
    timerRef.current = setTimeout(() => {
      timerRef.current = null;
      if (keyRef.current !== storageKey) return;
      void persistComposerDraft(storageKey, snapshotRef.current, {
        filesChanged: false,
      });
    }, IDB_DEBOUNCE_MS);
  }, [storageKey, value, files, mentions, quotes]);

  useEffect(() => {
    const flush = () => {
      if (!keyRef.current) return;
      void persistComposerDraft(keyRef.current, snapshotRef.current, {
        filesChanged: true,
      });
    };
    const onHide = () => {
      if (document.visibilityState === "hidden") flush();
    };
    window.addEventListener("pagehide", flush);
    window.addEventListener("freeze", flush);
    document.addEventListener("visibilitychange", onHide);
    return () => {
      window.removeEventListener("pagehide", flush);
      window.removeEventListener("freeze", flush);
      document.removeEventListener("visibilitychange", onHide);
      if (timerRef.current !== null) clearTimeout(timerRef.current);
    };
  }, []);
}

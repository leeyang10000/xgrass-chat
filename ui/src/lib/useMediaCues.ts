import { useEffect, useMemo, useState } from "react";
import {
  initialCueTrackId,
  initialDanmakuTrackId,
  loadCueTracks,
  loadParsedCues,
  loadParsedDanmaku,
} from "./cueTracks";
import {
  captionTracks,
  danmakuTracks,
  type CueTrack,
  type MediaCue,
} from "./mediaCues";
import type { DanmakuItem } from "./mediaDanmaku";

export function useMediaCues(path: string | undefined): {
  tracks: CueTrack[];
  trackId: string | "off";
  setTrackId: (id: string | "off") => void;
  cues: MediaCue[];
  danmakuTracks: CueTrack[];
  danmakuOn: boolean;
  setDanmakuOn: (on: boolean) => void;
  danmakuItems: DanmakuItem[];
} {
  const [allTracks, setAllTracks] = useState<CueTrack[]>([]);
  const [trackId, setTrackId] = useState<string | "off">("off");
  const [cues, setCues] = useState<MediaCue[]>([]);
  const [danmakuId, setDanmakuId] = useState<string | "off">("off");
  const [danmakuItems, setDanmakuItems] = useState<DanmakuItem[]>([]);
  const captions = useMemo(() => captionTracks(allTracks), [allTracks]);
  const danmaku = useMemo(() => danmakuTracks(allTracks), [allTracks]);

  useEffect(() => {
    if (!path) {
      setAllTracks([]);
      setTrackId("off");
      setCues([]);
      setDanmakuId("off");
      setDanmakuItems([]);
      return;
    }
    let cancelled = false;
    void loadCueTracks(path)
      .then((list) => {
        if (cancelled) return;
        setAllTracks(list);
        setTrackId(initialCueTrackId(list));
        setDanmakuId(initialDanmakuTrackId(list));
      })
      .catch(() => {
        if (cancelled) return;
        setAllTracks([]);
        setTrackId("off");
        setCues([]);
        setDanmakuId("off");
        setDanmakuItems([]);
      });
    return () => {
      cancelled = true;
    };
  }, [path]);

  useEffect(() => {
    if (!path || trackId === "off") {
      setCues([]);
      return;
    }
    let cancelled = false;
    void loadParsedCues(path, trackId)
      .then((parsed) => {
        if (!cancelled) setCues(parsed);
      })
      .catch(() => {
        if (!cancelled) setCues([]);
      });
    return () => {
      cancelled = true;
    };
  }, [path, trackId]);

  useEffect(() => {
    if (!path || danmakuId === "off") {
      setDanmakuItems([]);
      return;
    }
    let cancelled = false;
    void loadParsedDanmaku(path, danmakuId)
      .then((parsed) => {
        if (!cancelled) setDanmakuItems(parsed);
      })
      .catch(() => {
        if (!cancelled) setDanmakuItems([]);
      });
    return () => {
      cancelled = true;
    };
  }, [path, danmakuId]);

  return {
    tracks: captions,
    trackId,
    setTrackId,
    cues,
    danmakuTracks: danmaku,
    danmakuOn: danmakuId !== "off",
    setDanmakuOn: (on) => setDanmakuId(on ? (danmaku[0]?.id ?? "off") : "off"),
    danmakuItems,
  };
}

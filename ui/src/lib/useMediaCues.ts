import { useEffect, useState } from "react";
import { initialCueTrackId, loadCueTracks, loadParsedCues } from "./cueTracks";
import type { CueTrack, MediaCue } from "./mediaCues";

export function useMediaCues(path: string | undefined): {
  tracks: CueTrack[];
  trackId: string | "off";
  setTrackId: (id: string | "off") => void;
  cues: MediaCue[];
} {
  const [tracks, setTracks] = useState<CueTrack[]>([]);
  const [trackId, setTrackId] = useState<string | "off">("off");
  const [cues, setCues] = useState<MediaCue[]>([]);

  useEffect(() => {
    if (!path) {
      setTracks([]);
      setTrackId("off");
      setCues([]);
      return;
    }
    let cancelled = false;
    void loadCueTracks(path)
      .then((list) => {
        if (cancelled) return;
        setTracks(list);
        setTrackId(initialCueTrackId(list));
      })
      .catch(() => {
        if (cancelled) return;
        setTracks([]);
        setTrackId("off");
        setCues([]);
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

  return { tracks, trackId, setTrackId, cues };
}

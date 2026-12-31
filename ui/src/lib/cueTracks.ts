import { encodeAttachmentQuery, nodeFetch, requestJson } from "../harnessClient";
import {
  defaultCueTrack,
  defaultDanmakuTrack,
  parseCueSource,
  type CueTrack,
  type CueTrackList,
  type MediaCue,
} from "./mediaCues";
import { parseDanmakuSource, type DanmakuItem } from "./mediaDanmaku";

export async function loadCueTracks(path: string): Promise<CueTrack[]> {
  const data = await requestJson<CueTrackList>(
    `/api/attachment/cues?path=${encodeAttachmentQuery(path)}`,
  );
  return Array.isArray(data.tracks) ? data.tracks : [];
}

export async function loadCueFile(path: string, id: string): Promise<string> {
  const response = await nodeFetch(
    `/api/attachment/cues/file?path=${encodeAttachmentQuery(path)}&id=${encodeURIComponent(id)}`,
    { accept: "text/plain" },
  );
  return response.text();
}

export function initialCueTrackId(tracks: readonly CueTrack[]): string | "off" {
  return defaultCueTrack(tracks)?.id ?? "off";
}

export function initialDanmakuTrackId(tracks: readonly CueTrack[]): string | "off" {
  return defaultDanmakuTrack(tracks)?.id ?? "off";
}

export async function loadParsedCues(path: string, id: string): Promise<MediaCue[]> {
  const source = await loadCueFile(path, id);
  return parseCueSource(source, id);
}

export async function loadParsedDanmaku(path: string, id: string): Promise<DanmakuItem[]> {
  const source = await loadCueFile(path, id);
  return parseDanmakuSource(source, id);
}

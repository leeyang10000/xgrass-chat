import { encodeAttachmentQuery, nodeFetch, requestJson } from "../harnessClient";
import {
  defaultCueTrack,
  defaultDanmakuTrack,
  parseCueSource,
  type CueTrack,
  type CueTrackList,
  type MediaCue,
} from "./mediaCues";
import {
  parseDanmakuSearch,
  validDanmakuTarget,
  type DanmakuSearchResponse,
} from "./danmakuBox";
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

export async function searchDanmaku(
  path: string,
  q?: string,
  signal?: AbortSignal,
): Promise<DanmakuSearchResponse> {
  const query = q?.trim() ? `&q=${encodeURIComponent(q.trim())}` : "";
  const data = await requestJson<unknown>(
    `/api/attachment/danmaku/search?path=${encodeAttachmentQuery(path)}${query}`,
    { signal },
  );
  return parseDanmakuSearch(data);
}

export async function syncDanmaku(
  path: string,
  repo: string,
  file: string,
): Promise<CueTrack> {
  if (!validDanmakuTarget(repo, file)) {
    throw new Error("invalid_danmaku_target");
  }
  const data = await requestJson<{ track?: CueTrack }>(`/api/attachment/danmaku/sync`, {
    method: "POST",
    body: { path, repo, file },
  });
  const track = data.track;
  if (!track || typeof track.id !== "string" || !track.id) {
    throw new Error("danmaku_write");
  }
  return track;
}

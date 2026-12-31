/** Timed lyric/caption line. `end` is exclusive. */
export type MediaCue = {
  start: number;
  end: number;
  text: string;
};

export type CueTrackKind = "sidecar" | "embedded" | "danmaku";

export type CueTrack = {
  id: string;
  kind: CueTrackKind;
  label: string;
  lang?: string | null;
};

export type CueTrackList = {
  tracks: CueTrack[];
};

const VTT_TIME =
  /^(?:(\d{2,}):)?(\d{2}):(\d{2})[.,](\d{1,3})$/;
const SRT_BLOCK_TIME =
  /(\d{2}):(\d{2}):(\d{2})[,.](\d{1,3})\s*-->\s*(\d{2}):(\d{2}):(\d{2})[,.](\d{1,3})/;
const LRC_LINE = /\[(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?\]/g;

export function parseCueTime(raw: string): number | null {
  const trimmed = raw.trim();
  const match = VTT_TIME.exec(trimmed);
  if (!match) return null;
  const hours = Number(match[1] ?? "0");
  const minutes = Number(match[2]);
  const seconds = Number(match[3]);
  const fraction = match[4].padEnd(3, "0").slice(0, 3);
  if (![hours, minutes, seconds].every(Number.isFinite)) return null;
  return hours * 3600 + minutes * 60 + seconds + Number(fraction) / 1000;
}

function pushCue(cues: MediaCue[], start: number, end: number, text: string) {
  const cleaned = text.replace(/<\/?[^>]+>/g, "").replace(/\r/g, "").trim();
  if (!cleaned || !Number.isFinite(start) || start < 0) return;
  const stop = Number.isFinite(end) && end > start ? end : start + 0.01;
  cues.push({ start, end: stop, text: cleaned });
}

export function parseWebVtt(source: string): MediaCue[] {
  const cues: MediaCue[] = [];
  const blocks = source.replace(/^\uFEFF/, "").split(/\n{2,}/);
  for (const block of blocks) {
    const lines = block.split("\n").map((line) => line.trimEnd());
    const timeLine = lines.find((line) => line.includes("-->"));
    if (!timeLine) continue;
    const [startRaw, rest] = timeLine.split("-->");
    if (!rest) continue;
    const endRaw = rest.trim().split(/\s+/)[0] ?? "";
    const start = parseCueTime(startRaw ?? "");
    const end = parseCueTime(endRaw);
    if (start === null || end === null) continue;
    const text = lines
      .slice(lines.indexOf(timeLine) + 1)
      .filter((line) => line.trim() && !/^\d+$/.test(line.trim()))
      .join("\n");
    pushCue(cues, start, end, text);
  }
  return cues;
}

export function parseSrt(source: string): MediaCue[] {
  const cues: MediaCue[] = [];
  const blocks = source.replace(/^\uFEFF/, "").split(/\n{2,}/);
  for (const block of blocks) {
    const match = SRT_BLOCK_TIME.exec(block);
    if (!match) continue;
    const start =
      Number(match[1]) * 3600 +
      Number(match[2]) * 60 +
      Number(match[3]) +
      Number(match[4].padEnd(3, "0").slice(0, 3)) / 1000;
    const end =
      Number(match[5]) * 3600 +
      Number(match[6]) * 60 +
      Number(match[7]) +
      Number(match[8].padEnd(3, "0").slice(0, 3)) / 1000;
    const after = block.slice((match.index ?? 0) + match[0].length);
    pushCue(cues, start, end, after.replace(/^\s+/, ""));
  }
  return cues;
}

export function parseLrc(source: string): MediaCue[] {
  const pending: { start: number; text: string }[] = [];
  for (const raw of source.replace(/^\uFEFF/, "").split(/\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith("[ti:") || line.startsWith("[ar:") || line.startsWith("[al:")) {
      continue;
    }
    const stamps: number[] = [];
    LRC_LINE.lastIndex = 0;
    let match: RegExpExecArray | null;
    let last = 0;
    while ((match = LRC_LINE.exec(line))) {
      last = match.index + match[0].length;
      const minutes = Number(match[1]);
      const seconds = Number(match[2]);
      const fractionRaw = match[3] ?? "0";
      const fraction =
        fractionRaw.length <= 2
          ? Number(fractionRaw.padEnd(2, "0")) / 100
          : Number(fractionRaw.padEnd(3, "0").slice(0, 3)) / 1000;
      stamps.push(minutes * 60 + seconds + fraction);
    }
    const text = line.slice(last).trim();
    if (!text) continue;
    for (const start of stamps) pending.push({ start, text });
  }
  pending.sort((a, b) => a.start - b.start);
  return pending.map((item, index) => ({
    start: item.start,
    end: pending[index + 1]?.start ?? Number.POSITIVE_INFINITY,
    text: item.text,
  }));
}

export function parseCueSource(source: string, hint = ""): MediaCue[] {
  const trimmed = source.trimStart();
  const lower = hint.toLowerCase();
  if (lower.includes("lrc") || /^\s*\[\d{1,3}:\d{2}/.test(trimmed)) return parseLrc(source);
  if (
    lower.includes("srt") ||
    /^\s*\d+\s*\n\d{2}:\d{2}:\d{2},/.test(source.replace(/^\uFEFF/, ""))
  ) {
    return parseSrt(source);
  }
  if (lower.includes("vtt") || lower.includes("embedded:") || trimmed.startsWith("WEBVTT")) {
    return parseWebVtt(source);
  }
  if (lower.includes("uslt")) {
    if (/\[\d{1,3}:\d{2}/.test(source)) return parseLrc(source);
    const text = source.trim();
    return text ? [{ start: 0, end: Number.POSITIVE_INFINITY, text }] : [];
  }
  if (SRT_BLOCK_TIME.test(source)) return parseSrt(source);
  if (source.includes("-->")) return parseWebVtt(source);
  return parseLrc(source);
}

export function activeCueIndex(cues: readonly MediaCue[], time: number): number {
  if (!Number.isFinite(time) || cues.length === 0) return -1;
  let found = -1;
  for (let index = 0; index < cues.length; index += 1) {
    const cue = cues[index];
    if (time + 1e-6 < cue.start) break;
    if (time < cue.end) found = index;
  }
  return found;
}

export function lyricsWindow(
  cues: readonly MediaCue[],
  time: number,
): { previous: string; current: string; next: string; index: number } {
  const index = activeCueIndex(cues, time);
  return {
    index,
    previous: index > 0 ? (cues[index - 1]?.text ?? "") : "",
    current: index >= 0 ? (cues[index]?.text ?? "") : "",
    next: index >= 0 ? (cues[index + 1]?.text ?? "") : (cues[0]?.text ?? ""),
  };
}

export function captionTracks(tracks: readonly CueTrack[]): CueTrack[] {
  return tracks.filter((track) => track.kind !== "danmaku");
}

export function danmakuTracks(tracks: readonly CueTrack[]): CueTrack[] {
  return tracks.filter((track) => track.kind === "danmaku");
}

export function defaultCueTrack(tracks: readonly CueTrack[]): CueTrack | null {
  const captions = captionTracks(tracks);
  return captions.find((track) => track.kind === "sidecar") ?? captions[0] ?? null;
}

export function defaultDanmakuTrack(tracks: readonly CueTrack[]): CueTrack | null {
  return danmakuTracks(tracks)[0] ?? null;
}

export function sidecarExtOf(id: string): string | null {
  const match = /^sidecar:(vtt|srt|lrc|xml|json)$/.exec(id);
  return match?.[1] ?? null;
}

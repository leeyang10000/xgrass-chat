const DURATION_TAG = "#EXT-X-XGRASS-DURATION:";

/** Packaged media length from an HLS playlist, even before ENDLIST. */
export function playlistDurationSeconds(manifest: string): number {
  let tagged = 0;
  let extinf = 0;
  for (const line of manifest.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (trimmed.startsWith(DURATION_TAG)) {
      const value = Number(trimmed.slice(DURATION_TAG.length));
      if (Number.isFinite(value) && value > 0) tagged = value;
      continue;
    }
    if (!trimmed.startsWith("#EXTINF:")) continue;
    const value = Number(trimmed.slice(8).split(",")[0]);
    if (Number.isFinite(value) && value > 0) extinf += value;
  }
  return Math.max(tagged, extinf);
}

export function mediaSeekableEnd(media: HTMLMediaElement): number {
  try {
    if (media.seekable.length === 0) return 0;
    const end = media.seekable.end(media.seekable.length - 1);
    return Number.isFinite(end) && end > 0 ? end : 0;
  } catch {
    return 0;
  }
}

export function elementDurationSeconds(media: HTMLMediaElement): number {
  const value = media.duration;
  return Number.isFinite(value) && value > 0 ? value : 0;
}

/** Prefer the native clock, then seekable range, then playlist, then current time. */
export function resolveMediaDuration(parts: {
  mediaDuration?: number;
  seekableEnd?: number;
  playlistDuration?: number;
  current?: number;
}): number {
  let max = 0;
  for (const value of [parts.mediaDuration, parts.seekableEnd, parts.playlistDuration, parts.current]) {
    if (typeof value === "number" && Number.isFinite(value) && value > 0 && value > max) {
      max = value;
    }
  }
  return max;
}

/** Playback clock for A/V chrome. Hours only appear past 60 minutes. */
export function formatMediaClock(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return "00:00";
  const total = Math.floor(seconds);
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const secs = total % 60;
  const mm = String(minutes).padStart(2, "0");
  const ss = String(secs).padStart(2, "0");
  return hours > 0 ? `${hours}:${mm}:${ss}` : `${mm}:${ss}`;
}

export const PLAYBACK_RATES = [0.5, 0.75, 1, 1.25, 1.5, 2] as const;

export function formatPlaybackRate(rate: number): string {
  return rate === 1 ? "1x" : `${rate}x`;
}

/** Menu labels match common player chrome: 2.0x / 1.0x / 0.75x. */
export function formatSpeedLabel(rate: number): string {
  if (!Number.isFinite(rate)) return "1.0x";
  const body = Number.isInteger(rate) ? `${rate}.0` : String(rate);
  return `${body}x`;
}

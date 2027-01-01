/** Playback chrome that survives across files in this browser. */

export const PLAYER_CHROME_KEY = "xgrass.playerChrome";

export type PlayerRatio = "auto" | "4:3" | "16:9";
export type PlayerPlaybackMode = "continue" | "pause";

export type PlayerChromeSettings = {
  mirror: boolean;
  loop: boolean;
  autoplay: boolean;
  playbackMode: PlayerPlaybackMode;
  ratio: PlayerRatio;
  hideBars: boolean;
  lightsOff: boolean;
};

export const DEFAULT_PLAYER_CHROME: PlayerChromeSettings = {
  mirror: false,
  loop: false,
  autoplay: false,
  playbackMode: "pause",
  ratio: "auto",
  hideBars: false,
  lightsOff: false,
};

function asBool(value: unknown, fallback: boolean): boolean {
  return typeof value === "boolean" ? value : fallback;
}

function asRatio(value: unknown): PlayerRatio {
  return value === "4:3" || value === "16:9" ? value : "auto";
}

function asPlaybackMode(value: unknown): PlayerPlaybackMode {
  return value === "continue" ? "continue" : "pause";
}

export function normalizePlayerChrome(value: unknown): PlayerChromeSettings {
  const raw = value && typeof value === "object" ? (value as Record<string, unknown>) : {};
  return {
    mirror: asBool(raw.mirror, false),
    loop: asBool(raw.loop, false),
    autoplay: asBool(raw.autoplay, false),
    playbackMode: asPlaybackMode(raw.playbackMode),
    ratio: asRatio(raw.ratio),
    hideBars: asBool(raw.hideBars, false),
    lightsOff: asBool(raw.lightsOff, false),
  };
}

export function loadPlayerChrome(): PlayerChromeSettings {
  try {
    const raw = localStorage.getItem(PLAYER_CHROME_KEY);
    if (!raw) return { ...DEFAULT_PLAYER_CHROME };
    return normalizePlayerChrome(JSON.parse(raw) as unknown);
  } catch {
    return { ...DEFAULT_PLAYER_CHROME };
  }
}

export function savePlayerChrome(settings: PlayerChromeSettings): void {
  try {
    localStorage.setItem(PLAYER_CHROME_KEY, JSON.stringify(normalizePlayerChrome(settings)));
  } catch {
    /* quota / private mode */
  }
}

export function pictureInPictureSupported(): boolean {
  return typeof document !== "undefined" && Boolean(document.pictureInPictureEnabled);
}

export function applyPlayerChrome(
  video: HTMLVideoElement,
  host: HTMLElement,
  root: HTMLElement | null,
  settings: PlayerChromeSettings,
): void {
  video.loop = settings.loop;
  host.classList.toggle("is-mirror", settings.mirror);
  host.classList.toggle("is-hide-bars", settings.hideBars);
  host.classList.toggle("is-ratio-4-3", settings.ratio === "4:3");
  host.classList.toggle("is-ratio-16-9", settings.ratio === "16:9");
  root?.classList.toggle("is-lights-off", settings.lightsOff);
  root
    ?.closest(".attachment-preview-overlay, .attachment-preview-pane")
    ?.classList.toggle("is-player-lights-off", settings.lightsOff);
}

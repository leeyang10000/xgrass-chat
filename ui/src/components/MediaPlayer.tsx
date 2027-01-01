import { useEffect, useRef, useState, type MouseEvent as ReactMouseEvent } from "react";
import { createPortal } from "react-dom";
import { getCurrentWindow } from "@tauri-apps/api/window";
import DPlayer from "dplayer";
import Hls from "hls.js";
import { Check, Copy, ExternalLink, Lock, LockOpen, Play, X } from "lucide-react";
import { isTauri } from "../desktopBridge";
import { useLocale } from "../lib/locale";
import { formatMediaClock, PLAYBACK_RATES } from "../lib/mediaClock";
import {
  elementDurationSeconds,
  mediaSeekableEnd,
  resolveMediaDuration,
} from "../lib/mediaDuration";
import { lyricsWindow } from "../lib/mediaCues";
import { DanmakuLayer } from "./DanmakuLayer";
import { createNodeHls, nodeHlsPlaylist } from "../lib/nodeHlsLoader";
import { createOwnedFullscreen, type OwnedFullscreen } from "../lib/ownedFullscreen";
import { createPlayerClickGate, type PlayerClickGate } from "../lib/playerClick";
import { useMediaCues } from "../lib/useMediaCues";
import { CueTrackMenu } from "./CueTrackMenu";
import { DanmakuSearchPanel } from "./DanmakuSearchPanel";
import { DanmakuSearchIcon, DanmakuToggleIcon } from "./DanmakuToggleIcon";
import { useDanmakuBox } from "../lib/useDanmakuBox";

/**
 * DPlayer chrome overlays the picture: a full-width progress bar sits
 * above one control row (play + clock on the left, the rest on the
 * right) and auto-hides. `<video src>` cannot send the node Bearer, so
 * hls.js uses `NodeHlsLoader`.
 */
export function MediaPlayer({
  name,
  path,
  src,
  onSrcError,
  onClose,
  onOpen,
  onCopy,
  copied = false,
  openLabel,
}: {
  name: string;
  path?: string;
  src?: string;
  onSrcError?: () => void;
  onClose?: () => void;
  onOpen?: () => void;
  onCopy?: () => void;
  copied?: boolean;
  openLabel?: string;
}) {
  const { t, locale } = useLocale();
  const rootRef = useRef<HTMLDivElement | null>(null);
  const hostRef = useRef<HTMLDivElement | null>(null);
  const playerRef = useRef<DPlayer | null>(null);
  const gateRef = useRef<PlayerClickGate | null>(null);
  const fullscreenRef = useRef<OwnedFullscreen | null>(null);
  const [paused, setPaused] = useState(true);
  const [locked, setLocked] = useState(false);
  const [showUnlock, setShowUnlock] = useState(false);
  const [nativeFs, setNativeFs] = useState(false);
  const [current, setCurrent] = useState(0);
  const playlistDurationRef = useRef(0);
  const lockedRef = useRef(false);
  lockedRef.current = locked;
  const [cueOpen, setCueOpen] = useState(false);
  const [cueDock, setCueDock] = useState<HTMLElement | null>(null);
  const cues = useMediaCues(path);
  const hasSidecar = cues.danmakuTracks.length > 0;
  const danmakuBox = useDanmakuBox(path, cues.tracksReady, hasSidecar, cues.reload);
  const caption = lyricsWindow(cues.cues, current).current;

  useEffect(() => {
    if (!cueOpen) return;
    const close = () => setCueOpen(false);
    window.addEventListener("pointerdown", close);
    return () => window.removeEventListener("pointerdown", close);
  }, [cueOpen]);

  useEffect(() => {
    const host = hostRef.current;
    const root = rootRef.current;
    if (!host) return;
    const url = path ? nodeHlsPlaylist(path) : src;
    if (!url) return;

    const theme =
      getComputedStyle(document.documentElement).getPropertyValue("--blue").trim() || undefined;
    const player = new DPlayer({
      container: host,
      autoplay: false,
      screenshot: false,
      hotkey: true,
      preload: "metadata",
      mutex: true,
      playbackSpeed: [...PLAYBACK_RATES],
      lang: locale === "en" ? "en" : "zh-cn",
      theme,
      video: path
        ? {
            url,
            type: "customHls",
            customType: {
              customHls(video, instance) {
                if (!Hls.isSupported()) {
                  instance.notice(t("attachment.hlsFailed"), 4000, 0.9);
                  return;
                }
                const hls = createNodeHls();
                hls.loadSource(video.src);
                hls.attachMedia(video);
                hls.on(Hls.Events.LEVEL_LOADED, (_event, data) => {
                  playlistDurationRef.current = Math.max(
                    playlistDurationRef.current,
                    data.details?.totalduration ?? 0,
                  );
                });
                hls.on(Hls.Events.ERROR, (_event, data) => {
                  if (!data.fatal) return;
                  if (data.type === Hls.ErrorTypes.NETWORK_ERROR) {
                    hls.startLoad();
                    return;
                  }
                  if (data.type === Hls.ErrorTypes.MEDIA_ERROR) {
                    hls.recoverMediaError();
                    return;
                  }
                  instance.notice(t("attachment.hlsFailed"), 4000, 0.9);
                  hls.destroy();
                });
                instance.on("destroy", () => hls.destroy());
              },
            },
          }
        : { url, type: "normal" },
    });
    playerRef.current = player;
    setPaused(true);

    const iconsRight = host.querySelector(".dplayer-icons-right");
    const dock = document.createElement("div");
    dock.className = "media-player-cue-dock";
    const speedBtn = document.createElement("button");
    speedBtn.type = "button";
    speedBtn.className = "dplayer-icon media-player-speed";
    speedBtn.setAttribute("aria-label", t("player.speed"));
    const speedText = document.createElement("span");
    speedText.className = "media-player-speed-label";
    speedBtn.append(speedText);
    const volume = host.querySelector(".dplayer-volume");
    const full = host.querySelector(".dplayer-full");
    if (iconsRight) {
      iconsRight.insertBefore(speedBtn, iconsRight.firstChild);
      if (volume) iconsRight.insertBefore(volume, speedBtn.nextSibling);
      iconsRight.append(dock);
      if (full) iconsRight.append(full);
      setCueDock(dock);
    }
    playlistDurationRef.current = 0;
    const ptime = host.querySelector(".dplayer-ptime");
    const dtime = host.querySelector(".dplayer-dtime");
    const iconsLeft = host.querySelector(".dplayer-icons-left");
    if (ptime && dtime && !ptime.parentElement?.classList.contains("dplayer-time") && iconsLeft) {
      const clock = document.createElement("span");
      clock.className = "dplayer-time";
      clock.append(ptime, document.createTextNode(" / "), dtime);
      const play = iconsLeft.querySelector(".dplayer-play-icon");
      if (play?.nextSibling) iconsLeft.insertBefore(clock, play.nextSibling);
      else iconsLeft.append(clock);
    }
    const onPlay = () => setPaused(false);
    const onPause = () => setPaused(true);
    const syncClock = () => {
      const video = player.video;
      const now = video.currentTime;
      setCurrent(now);
      const duration = resolveMediaDuration({
        mediaDuration: elementDurationSeconds(video),
        seekableEnd: mediaSeekableEnd(video),
        playlistDuration: playlistDurationRef.current,
        current: now,
      });
      if (dtime) dtime.textContent = formatMediaClock(duration);
      if (ptime) ptime.textContent = formatMediaClock(now);
    };
    player.on("play", onPlay);
    player.on("pause", onPause);
    player.video.addEventListener("timeupdate", syncClock);
    player.video.addEventListener("durationchange", syncClock);
    player.video.addEventListener("progress", syncClock);
    player.on("error", () => {
      if (src) onSrcError?.();
      else player.notice(t("attachment.hlsFailed"), 4000, 0.9);
    });

    const settingBox = host.querySelector(".dplayer-setting-box");
    const speedPanel = host.querySelector(".dplayer-setting-speed-panel");
    const speedLabel = host.querySelector(".dplayer-setting-speed .dplayer-label");
    if (speedLabel) speedLabel.textContent = t("player.speed");
    const onSpeedBack = (event: Event) => {
      event.preventDefault();
      event.stopPropagation();
      settingBox?.classList.remove("dplayer-setting-box-speed", "dplayer-setting-box-narrow");
    };
    const onSpeedOpen = (event: Event) => {
      event.preventDefault();
      event.stopPropagation();
      const open =
        settingBox?.classList.contains("dplayer-setting-box-open") &&
        settingBox?.classList.contains("dplayer-setting-box-speed");
      if (open) {
        settingBox?.classList.remove(
          "dplayer-setting-box-open",
          "dplayer-setting-box-speed",
          "dplayer-setting-box-narrow",
        );
        return;
      }
      settingBox?.classList.add(
        "dplayer-setting-box-open",
        "dplayer-setting-box-speed",
        "dplayer-setting-box-narrow",
      );
    };
    speedBtn.addEventListener("click", onSpeedOpen);
    let speedBack: HTMLButtonElement | null = null;
    if (speedPanel) {
      speedBack = document.createElement("button");
      speedBack.type = "button";
      speedBack.className = "dplayer-setting-speed-back";
      speedBack.setAttribute("aria-label", t("common.back"));
      speedBack.innerHTML = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M15 18l-6-6 6-6"/></svg><span>${t("common.back")}</span>`;
      speedBack.addEventListener("click", onSpeedBack);
      speedPanel.prepend(speedBack);
    }
    const syncSpeed = () => {
      const rate = player.video.playbackRate;
      speedText.textContent = rate === 1 ? t("player.speed") : `${rate}x`;
      host.querySelectorAll(".dplayer-setting-speed-item").forEach((item) => {
        item.classList.toggle("is-current", Number(item.getAttribute("data-speed")) === rate);
      });
    };
    player.video.addEventListener("ratechange", syncSpeed);
    syncSpeed();

    const overlay = root?.closest(
      ".attachment-preview-overlay, .attachment-preview-pane",
    );
    const applyFsClass = (on: boolean) => {
      setNativeFs(on);
      root?.classList.toggle("is-native-fullscreen", on);
      overlay?.classList.toggle("is-player-fullscreen", on);
    };

    const fullscreen = isTauri
      ? createOwnedFullscreen({
          enabled: true,
          windowApi: getCurrentWindow(),
          onChange: applyFsClass,
        })
      : null;
    fullscreenRef.current = fullscreen;

    const gate = isTauri
      ? createPlayerClickGate({
          onClick: () => {
            if (player.video.paused) void player.video.play();
            else player.video.pause();
          },
          onDblClick: () => {
            void fullscreen?.toggle();
          },
        })
      : null;
    gateRef.current = gate;

    const wrap = host.querySelector(".dplayer-video-wrap");
    const onWrapClick = (event: Event) => {
      if (lockedRef.current) {
        event.stopImmediatePropagation();
        event.preventDefault();
        setShowUnlock(true);
        return;
      }
      if (!gate) return;
      event.stopImmediatePropagation();
      event.preventDefault();
      gate.handleClick(event instanceof MouseEvent ? event.detail : 1);
    };
    const onWrapDblClick = (event: Event) => {
      if (lockedRef.current) {
        event.stopImmediatePropagation();
        event.preventDefault();
        return;
      }
      if (!gate) return;
      event.stopImmediatePropagation();
      event.preventDefault();
      gate.handleDblClick();
    };
    if (gate && wrap) {
      wrap.addEventListener("click", onWrapClick, true);
      wrap.addEventListener("dblclick", onWrapDblClick, true);
    }

    if (isTauri && player.fullScreen && fullscreen) {
      player.fullScreen.request = () => {
        void fullscreen.enter();
      };
      player.fullScreen.cancel = () => {
        void fullscreen.exit();
      };
      player.fullScreen.toggle = () => {
        void fullscreen.toggle();
      };
      player.fullScreen.isFullScreen = () => fullscreen.isActive();
    }

    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || !fullscreen?.isActive()) return;
      event.preventDefault();
      event.stopPropagation();
      void fullscreen.exit();
    };
    window.addEventListener("keydown", onKey, true);

    let stopResize: (() => void) | undefined;
    if (isTauri && fullscreen) {
      void getCurrentWindow()
        .onResized(() => {
          void fullscreen.syncFromWindow();
        })
        .then((unlisten) => {
          stopResize = unlisten;
        })
        .catch(() => {});
    }

    return () => {
      wrap?.removeEventListener("click", onWrapClick, true);
      wrap?.removeEventListener("dblclick", onWrapDblClick, true);
      window.removeEventListener("keydown", onKey, true);
      stopResize?.();
      player.video.removeEventListener("timeupdate", syncClock);
      player.video.removeEventListener("durationchange", syncClock);
      player.video.removeEventListener("progress", syncClock);
      player.video.removeEventListener("ratechange", syncSpeed);
      speedBtn.removeEventListener("click", onSpeedOpen);
      speedBack?.removeEventListener("click", onSpeedBack);
      gate?.dispose();
      void fullscreen?.dispose();
      applyFsClass(false);
      gateRef.current = null;
      fullscreenRef.current = null;
      playerRef.current = null;
      setCueDock(null);
      dock.remove();
      player.destroy();
      host.replaceChildren();
    };
  }, [locale, onSrcError, path, src, t]);

  useEffect(() => {
    if (!locked || !showUnlock) return;
    const timer = window.setTimeout(() => setShowUnlock(false), 3000);
    return () => window.clearTimeout(timer);
  }, [locked, showUnlock]);

  useEffect(() => {
    setLocked(false);
    setShowUnlock(false);
  }, [path, src]);

  const onBezelClick = (event: ReactMouseEvent<HTMLButtonElement>) => {
    const gate = gateRef.current;
    if (gate) {
      event.preventDefault();
      gate.handleClick(event.detail);
      return;
    }
    void playerRef.current?.video.play();
  };

  const onBezelDblClick = (event: ReactMouseEvent<HTMLButtonElement>) => {
    if (!gateRef.current) return;
    event.preventDefault();
    gateRef.current.handleDblClick();
  };

  return (
    <div
      ref={rootRef}
      className={`media-player${nativeFs ? " is-native-fullscreen" : ""}${cueOpen ? " is-cue-menu-open" : ""}${locked ? " is-locked" : ""}`}
      data-kind="video"
    >
      <div className="media-player-top">
        <span className="media-player-title" title={name}>
          {name}
        </span>
        {onOpen ? (
          <button
            type="button"
            className="media-player-top-btn"
            aria-label={openLabel ?? t("attachment.openTab")}
            title={openLabel ?? t("attachment.openTab")}
            onClick={onOpen}
          >
            <ExternalLink size={14} strokeWidth={1.8} aria-hidden="true" />
          </button>
        ) : null}
        {onCopy ? (
          <button
            type="button"
            className="media-player-top-btn"
            aria-label={copied ? t("common.copied") : t("plan.copyPath")}
            title={copied ? t("common.copied") : t("plan.copyPath")}
            onClick={onCopy}
          >
            {copied ? (
              <Check size={14} strokeWidth={1.9} aria-hidden="true" />
            ) : (
              <Copy size={14} strokeWidth={1.8} aria-hidden="true" />
            )}
          </button>
        ) : null}
        {onClose ? (
          <button
            type="button"
            className="media-player-top-btn"
            aria-label={t("attachment.closePreview")}
            title={t("common.close")}
            onClick={onClose}
          >
            <X size={15} strokeWidth={1.9} aria-hidden="true" />
          </button>
        ) : null}
      </div>
      {paused && !locked ? (
        <button
          type="button"
          className="media-player-bezel"
          aria-label={t("player.play")}
          onClick={onBezelClick}
          onDoubleClick={onBezelDblClick}
        >
          <Play size={22} fill="currentColor" aria-hidden="true" />
        </button>
      ) : null}
      {!locked || showUnlock ? (
        <button
          type="button"
          className={`media-player-lock${locked ? " is-unlock" : ""}`}
          aria-label={locked ? t("player.unlock") : t("player.lock")}
          title={locked ? t("player.unlock") : t("player.lock")}
          onClick={() => {
            if (locked) {
              setLocked(false);
              setShowUnlock(false);
              return;
            }
            setLocked(true);
            setShowUnlock(false);
          }}
        >
          {locked ? (
            <LockOpen size={16} strokeWidth={1.9} aria-hidden="true" />
          ) : (
            <Lock size={16} strokeWidth={1.9} aria-hidden="true" />
          )}
        </button>
      ) : null}
      {caption ? (
        <div className="media-player-captions" aria-live="polite">
          {caption}
        </div>
      ) : null}
      <DanmakuLayer
        items={cues.danmakuItems}
        time={current}
        paused={paused}
        enabled={cues.danmakuOn}
      />
      {danmakuBox.open ? (
        <DanmakuSearchPanel
          query={danmakuBox.query}
          onQuery={danmakuBox.setQuery}
          onSearch={danmakuBox.search}
          results={danmakuBox.results}
          suggestedId={danmakuBox.suggestedId}
          status={danmakuBox.status}
          syncingId={danmakuBox.syncingId}
          onSelect={danmakuBox.pick}
          onClose={danmakuBox.close}
        />
      ) : null}
      {cueDock
        ? createPortal(
            <>
              <button
                type="button"
                className="dplayer-icon"
                aria-pressed={cues.danmakuOn}
                aria-label={cues.danmakuOn ? t("player.danmakuHide") : t("player.danmakuShow")}
                title={
                  hasSidecar
                    ? cues.danmakuOn
                      ? t("player.danmakuHide")
                      : t("player.danmakuShow")
                    : t("player.danmakuMissing")
                }
                disabled={!hasSidecar}
                onClick={() => cues.setDanmakuOn(!cues.danmakuOn)}
              >
                <span className="dplayer-icon-content">
                  <DanmakuToggleIcon on={cues.danmakuOn && hasSidecar} />
                </span>
              </button>
              {path ? (
                <button
                  type="button"
                  className="dplayer-icon"
                  aria-expanded={danmakuBox.open}
                  aria-label={t("player.danmakuSearch")}
                  title={t("player.danmakuSearch")}
                  onClick={() => danmakuBox.toggle()}
                >
                  <span className="dplayer-icon-content">
                    <DanmakuSearchIcon />
                  </span>
                </button>
              ) : null}
              <CueTrackMenu
                kind="captions"
                tracks={cues.tracks}
                trackId={cues.trackId}
                open={cueOpen}
                onToggle={() => setCueOpen((open) => !open)}
                onSelect={(id) => {
                  cues.setTrackId(id);
                  setCueOpen(false);
                }}
              />
            </>,
            cueDock,
          )
        : null}
      <div ref={hostRef} className="media-player-host" />
    </div>
  );
}

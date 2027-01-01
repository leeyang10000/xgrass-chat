import { useEffect, useRef, useState, type MouseEvent as ReactMouseEvent } from "react";
import { createPortal } from "react-dom";
import { getCurrentWindow } from "@tauri-apps/api/window";
import DPlayer from "dplayer";
import Hls from "hls.js";
import { Check, Copy, ExternalLink, Play, X } from "lucide-react";
import { isTauri } from "../desktopBridge";
import { useLocale } from "../lib/locale";
import { formatMediaClock, formatSpeedLabel, PLAYBACK_RATES } from "../lib/mediaClock";
import {
  elementDurationSeconds,
  mediaSeekableEnd,
  resolveMediaDuration,
} from "../lib/mediaDuration";
import { lyricsWindow } from "../lib/mediaCues";
import {
  applyPlayerChrome,
  loadPlayerChrome,
  pictureInPictureSupported,
  savePlayerChrome,
  type PlayerChromeSettings,
} from "../lib/playerChrome";
import { DanmakuLayer } from "./DanmakuLayer";
import { createNodeHls, nodeHlsPlaylist } from "../lib/nodeHlsLoader";
import { createOwnedFullscreen, type OwnedFullscreen } from "../lib/ownedFullscreen";
import { createPlayerClickGate, playbackClickAction, type PlayerClickGate } from "../lib/playerClick";
import { useMediaCues } from "../lib/useMediaCues";
import { CueTrackMenu } from "./CueTrackMenu";
import { DanmakuSearchPanel } from "./DanmakuSearchPanel";
import { DanmakuSearchIcon, DanmakuToggleIcon } from "./DanmakuToggleIcon";
import { useDanmakuBox } from "../lib/useDanmakuBox";
import { PlayerSettingsPanel, type PlayerSettingsPage } from "./PlayerSettingsPanel";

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
  const dismissOverlaysRef = useRef<() => boolean>(() => false);
  const fullscreenRef = useRef<OwnedFullscreen | null>(null);
  const [paused, setPaused] = useState(true);
  const [nativeFs, setNativeFs] = useState(false);
  const [current, setCurrent] = useState(0);
  const playlistDurationRef = useRef(0);
  const [cueOpen, setCueOpen] = useState(false);
  const [cueDock, setCueDock] = useState<HTMLElement | null>(null);
  const [settingDock, setSettingDock] = useState<HTMLElement | null>(null);
  const [settings, setSettings] = useState<PlayerChromeSettings>(loadPlayerChrome);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsPage, setSettingsPage] = useState<PlayerSettingsPage>("main");
  const [pipActive, setPipActive] = useState(false);
  const cues = useMediaCues(path);
  const hasSidecar = cues.danmakuTracks.length > 0;
  const danmakuBox = useDanmakuBox(path, cues.tracksReady, hasSidecar, cues.reload);
  const caption = lyricsWindow(cues.cues, current).current;
  const settingsOpenRef = useRef(settingsOpen);
  const cueOpenRef = useRef(cueOpen);
  settingsOpenRef.current = settingsOpen;
  cueOpenRef.current = cueOpen;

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
    const speedWrap = document.createElement("div");
    speedWrap.className = "media-player-speed-menu";
    const speedBtn = document.createElement("button");
    speedBtn.type = "button";
    speedBtn.className = "dplayer-icon media-player-speed";
    speedBtn.setAttribute("aria-label", t("player.speed"));
    speedBtn.setAttribute("aria-haspopup", "listbox");
    const speedText = document.createElement("span");
    speedText.className = "media-player-speed-label";
    speedBtn.append(speedText);
    speedWrap.append(speedBtn);
    const volume = host.querySelector(".dplayer-volume");
    const full = host.querySelector(".dplayer-full");
    const setting = host.querySelector(".dplayer-setting");
    if (setting instanceof HTMLElement) {
      setting.classList.add("media-player-setting");
      setSettingDock(setting);
    }
    if (iconsRight) {
      iconsRight.insertBefore(speedWrap, iconsRight.firstChild);
      if (volume) iconsRight.insertBefore(volume, speedWrap.nextSibling);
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

    const speedPanel = host.querySelector(".dplayer-setting-speed-panel");
    const closeSpeed = () => {
      speedWrap.classList.remove("is-open");
      speedBtn.setAttribute("aria-expanded", "false");
    };
    const onSpeedOpen = (event: Event) => {
      event.preventDefault();
      event.stopPropagation();
      const open = !speedWrap.classList.contains("is-open");
      speedWrap.classList.toggle("is-open", open);
      speedBtn.setAttribute("aria-expanded", open ? "true" : "false");
      volume?.classList.remove("is-open");
      if (open) {
        setSettingsOpen(false);
        setSettingsPage("main");
      }
    };
    speedBtn.addEventListener("click", onSpeedOpen);
    if (speedPanel) {
      speedPanel.classList.add("media-player-speed-panel");
      speedWrap.append(speedPanel);
      const items = Array.from(speedPanel.querySelectorAll(".dplayer-setting-speed-item"));
      items
        .sort(
          (a, b) =>
            Number(b.getAttribute("data-speed")) - Number(a.getAttribute("data-speed")),
        )
        .forEach((item) => {
          item.textContent = formatSpeedLabel(Number(item.getAttribute("data-speed")));
          speedPanel.append(item);
        });
    }
    const onSpeedPick = (event: Event) => {
      const item = event.target instanceof Element
        ? event.target.closest(".dplayer-setting-speed-item")
        : null;
      if (item) closeSpeed();
    };
    speedPanel?.addEventListener("click", onSpeedPick);
    const syncSpeed = () => {
      const rate = player.video.playbackRate;
      speedText.textContent = rate === 1 ? t("player.speed") : `${rate}x`;
      host.querySelectorAll(".dplayer-setting-speed-item").forEach((item) => {
        item.classList.toggle("is-current", Number(item.getAttribute("data-speed")) === rate);
      });
    };
    player.video.addEventListener("ratechange", syncSpeed);
    syncSpeed();

    const volumeEl = volume instanceof HTMLElement ? volume : null;
    const volumePopup = document.createElement("div");
    volumePopup.className = "media-player-volume-popup";
    const volumeValue = document.createElement("div");
    volumeValue.className = "media-player-volume-value";
    const volumeTrack = document.createElement("div");
    volumeTrack.className = "media-player-volume-track";
    volumeTrack.tabIndex = 0;
    volumeTrack.setAttribute("role", "slider");
    volumeTrack.setAttribute("aria-label", t("player.volume"));
    volumeTrack.setAttribute("aria-valuemin", "0");
    volumeTrack.setAttribute("aria-valuemax", "100");
    const volumeFill = document.createElement("div");
    volumeFill.className = "media-player-volume-fill";
    const volumeThumb = document.createElement("div");
    volumeThumb.className = "media-player-volume-thumb";
    volumeTrack.append(volumeFill, volumeThumb);
    volumePopup.append(volumeValue, volumeTrack);
    volumeEl?.classList.add("media-player-volume");
    volumeEl?.append(volumePopup);
    const volumeOf = () => (player.video.muted ? 0 : player.video.volume);
    const setVolume = (ratio: number) => {
      const next = Math.max(0, Math.min(1, ratio));
      player.video.muted = next === 0;
      player.video.volume = next;
    };
    const syncVolume = () => {
      const pct = Math.round(volumeOf() * 100);
      volumeValue.textContent = String(pct);
      volumeTrack.style.setProperty("--vol", String(pct));
      volumeFill.style.height = `${pct}%`;
      volumeTrack.setAttribute("aria-valuenow", String(pct));
      volumeTrack.setAttribute("aria-valuetext", `${pct}%`);
    };
    const volumeFromPointer = (event: PointerEvent) => {
      const rect = volumeTrack.getBoundingClientRect();
      if (rect.height <= 0) return;
      setVolume(1 - (event.clientY - rect.top) / rect.height);
    };
    let volumeDragging = false;
    const onVolumePointerDown = (event: PointerEvent) => {
      event.preventDefault();
      event.stopPropagation();
      volumeDragging = true;
      volumeTrack.setPointerCapture(event.pointerId);
      volumeFromPointer(event);
    };
    const onVolumePointerMove = (event: PointerEvent) => {
      if (!volumeDragging) return;
      volumeFromPointer(event);
    };
    const onVolumePointerUp = () => {
      volumeDragging = false;
    };
    const onVolumeKey = (event: KeyboardEvent) => {
      const step = event.key === "PageUp" || event.key === "PageDown" ? 0.1 : 0.05;
      if (event.key === "ArrowUp" || event.key === "PageUp") {
        event.preventDefault();
        setVolume(volumeOf() + step);
      } else if (event.key === "ArrowDown" || event.key === "PageDown") {
        event.preventDefault();
        setVolume(volumeOf() - step);
      } else if (event.key === "Home") {
        event.preventDefault();
        setVolume(1);
      } else if (event.key === "End") {
        event.preventDefault();
        setVolume(0);
      }
    };
    const onVolumeWheel = (event: WheelEvent) => {
      event.preventDefault();
      setVolume(volumeOf() + (event.deltaY < 0 ? 0.05 : -0.05));
    };
    const volumeIcon = volumeEl?.querySelector(".dplayer-volume-icon, .dplayer-icon");
    const onVolumeToggle = (event: Event) => {
      if (!window.matchMedia("(pointer: coarse)").matches) return;
      event.preventDefault();
      event.stopPropagation();
      event.stopImmediatePropagation();
      const open = !volumeEl?.classList.contains("is-open");
      volumeEl?.classList.toggle("is-open", open);
      if (open) closeSpeed();
    };
    volumeTrack.addEventListener("pointerdown", onVolumePointerDown);
    volumeTrack.addEventListener("pointermove", onVolumePointerMove);
    volumeTrack.addEventListener("pointerup", onVolumePointerUp);
    volumeTrack.addEventListener("keydown", onVolumeKey);
    volumeEl?.addEventListener("wheel", onVolumeWheel, { passive: false });
    volumeIcon?.addEventListener("click", onVolumeToggle, true);
    player.video.addEventListener("volumechange", syncVolume);
    syncVolume();

    const settingIcon = host.querySelector(".dplayer-setting-icon");
    settingIcon?.setAttribute("aria-label", t("player.settings"));
    settingIcon?.setAttribute("aria-haspopup", "menu");
    settingIcon?.setAttribute("aria-expanded", "false");
    const onSettingClick = (event: Event) => {
      event.preventDefault();
      event.stopPropagation();
      event.stopImmediatePropagation();
      closeSpeed();
      volumeEl?.classList.remove("is-open");
      if (!window.matchMedia("(pointer: coarse)").matches) return;
      setSettingsOpen((open) => !open);
      setSettingsPage("main");
    };
    const onSettingEnter = () => {
      closeSpeed();
      volumeEl?.classList.remove("is-open");
      setCueOpen(false);
    };
    const onSettingLeave = () => {
      if (settingsOpenRef.current) return;
      setSettingsPage("main");
    };
    settingIcon?.addEventListener("click", onSettingClick, true);
    if (setting instanceof HTMLElement) {
      setting.addEventListener("mouseenter", onSettingEnter);
      setting.addEventListener("mouseleave", onSettingLeave);
    }

    const overlayOpen = () =>
      speedWrap.classList.contains("is-open") ||
      Boolean(volumeEl?.classList.contains("is-open")) ||
      settingsOpenRef.current ||
      cueOpenRef.current;
    const dismissOverlays = () => {
      if (!overlayOpen()) return false;
      closeSpeed();
      volumeEl?.classList.remove("is-open");
      setSettingsOpen(false);
      setSettingsPage("main");
      setCueOpen(false);
      return true;
    };
    dismissOverlaysRef.current = dismissOverlays;
    const onDocPointer = (event: Event) => {
      const target = event.target;
      if (!(target instanceof Node)) return;
      if (speedWrap.contains(target) || volumeEl?.contains(target) || setting?.contains(target)) {
        return;
      }
      const wrapEl = host.querySelector(".dplayer-video-wrap");
      const bezel = root?.querySelector(".media-player-bezel");
      if (
        (wrapEl instanceof Node && wrapEl.contains(target)) ||
        (bezel instanceof Node && bezel.contains(target))
      ) {
        return;
      }
      dismissOverlays();
    };
    window.addEventListener("pointerdown", onDocPointer);

    const chrome = loadPlayerChrome();
    applyPlayerChrome(player.video, host, root, chrome);
    if (chrome.autoplay) {
      const kick = () => {
        void player.video.play();
      };
      if (player.video.readyState >= 2) kick();
      else player.video.addEventListener("canplay", kick, { once: true });
    }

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
      if (playbackClickAction(overlayOpen()) === "dismiss") {
        dismissOverlays();
        event.stopImmediatePropagation();
        event.preventDefault();
        return;
      }
      if (!gate) return;
      event.stopImmediatePropagation();
      event.preventDefault();
      gate.handleClick(event instanceof MouseEvent ? event.detail : 1);
    };
    const onWrapDblClick = (event: Event) => {
      if (!gate) return;
      event.stopImmediatePropagation();
      event.preventDefault();
      gate.handleDblClick();
    };
    if (wrap) {
      wrap.addEventListener("click", onWrapClick, true);
      if (gate) wrap.addEventListener("dblclick", onWrapDblClick, true);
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
      if (gate) wrap?.removeEventListener("dblclick", onWrapDblClick, true);
      window.removeEventListener("keydown", onKey, true);
      stopResize?.();
      player.video.removeEventListener("timeupdate", syncClock);
      player.video.removeEventListener("durationchange", syncClock);
      player.video.removeEventListener("progress", syncClock);
      player.video.removeEventListener("ratechange", syncSpeed);
      player.video.removeEventListener("volumechange", syncVolume);
      speedBtn.removeEventListener("click", onSpeedOpen);
      speedPanel?.removeEventListener("click", onSpeedPick);
      volumeTrack.removeEventListener("pointerdown", onVolumePointerDown);
      volumeTrack.removeEventListener("pointermove", onVolumePointerMove);
      volumeTrack.removeEventListener("pointerup", onVolumePointerUp);
      volumeTrack.removeEventListener("keydown", onVolumeKey);
      volumeEl?.removeEventListener("wheel", onVolumeWheel);
      volumeIcon?.removeEventListener("click", onVolumeToggle, true);
      settingIcon?.removeEventListener("click", onSettingClick, true);
      if (setting instanceof HTMLElement) {
        setting.removeEventListener("mouseenter", onSettingEnter);
        setting.removeEventListener("mouseleave", onSettingLeave);
      }
      window.removeEventListener("pointerdown", onDocPointer);
      gate?.dispose();
      void fullscreen?.dispose();
      applyFsClass(false);
      root?.classList.remove("is-lights-off");
      overlay?.classList.remove("is-player-lights-off");
      gateRef.current = null;
      dismissOverlaysRef.current = () => false;
      fullscreenRef.current = null;
      playerRef.current = null;
      setCueDock(null);
      setSettingDock(null);
      setSettingsOpen(false);
      dock.remove();
      player.destroy();
      host.replaceChildren();
    };
  }, [locale, onSrcError, path, src, t]);

  useEffect(() => {
    setSettingsOpen(false);
    setSettingsPage("main");
    setPipActive(false);
  }, [path, src]);

  useEffect(() => {
    const wrap = hostRef.current?.querySelector(".media-player-setting");
    wrap?.classList.toggle("is-open", settingsOpen);
    wrap
      ?.querySelector(".dplayer-setting-icon")
      ?.setAttribute("aria-expanded", settingsOpen ? "true" : "false");
  }, [settingsOpen, settingDock]);

  useEffect(() => {
    const player = playerRef.current;
    const host = hostRef.current;
    if (!player || !host) return;
    applyPlayerChrome(player.video, host, rootRef.current, settings);
  }, [settings]);

  useEffect(() => {
    const video = playerRef.current?.video;
    if (!video) return;
    const onEnter = () => setPipActive(true);
    const onLeave = () => setPipActive(false);
    video.addEventListener("enterpictureinpicture", onEnter);
    video.addEventListener("leavepictureinpicture", onLeave);
    setPipActive(document.pictureInPictureElement === video);
    return () => {
      video.removeEventListener("enterpictureinpicture", onEnter);
      video.removeEventListener("leavepictureinpicture", onLeave);
    };
  }, [path, src, settingDock]);

  const onBezelClick = (event: ReactMouseEvent<HTMLButtonElement>) => {
    if (dismissOverlaysRef.current()) {
      event.preventDefault();
      return;
    }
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
      className={`media-player${nativeFs ? " is-native-fullscreen" : ""}${cueOpen ? " is-cue-menu-open" : ""}${settingsOpen ? " is-settings-open" : ""}`}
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
      {paused ? (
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
      {settingDock
        ? createPortal(
            <PlayerSettingsPanel
              settings={settings}
              page={settingsPage}
              pipActive={pipActive}
              pipSupported={pictureInPictureSupported()}
              onPage={setSettingsPage}
              onChange={(patch) => {
                setSettings((prev) => {
                  const next = { ...prev, ...patch };
                  savePlayerChrome(next);
                  return next;
                });
              }}
              onPip={(on) => {
                const video = playerRef.current?.video;
                if (!video || !pictureInPictureSupported()) return;
                if (on) void video.requestPictureInPicture().catch(() => {});
                else if (document.pictureInPictureElement === video) {
                  void document.exitPictureInPicture().catch(() => {});
                }
              }}
            />,
            settingDock,
          )
        : null}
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

import { useEffect, useRef, useState } from "react";
import DPlayer from "dplayer";
import Hls from "hls.js";
import { Check, Copy, ExternalLink, Play, X } from "lucide-react";
import { useLocale } from "../lib/locale";
import { createNodeHls, nodeHlsPlaylist } from "../lib/nodeHlsLoader";

/**
 * DPlayer chrome: video on top, full-width progress + controls docked
 * below. `<video src>` cannot send the node Bearer, so hls.js uses
 * `NodeHlsLoader`.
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
  const hostRef = useRef<HTMLDivElement | null>(null);
  const playerRef = useRef<DPlayer | null>(null);
  const [paused, setPaused] = useState(true);

  useEffect(() => {
    const host = hostRef.current;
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
    const onPlay = () => setPaused(false);
    const onPause = () => setPaused(true);
    player.on("play", onPlay);
    player.on("pause", onPause);
    player.on("error", () => {
      if (src) onSrcError?.();
      else player.notice(t("attachment.hlsFailed"), 4000, 0.9);
    });

    return () => {
      playerRef.current = null;
      player.destroy();
      host.replaceChildren();
    };
  }, [locale, onSrcError, path, src, t]);

  return (
    <div className="media-player" data-kind="video">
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
          onClick={() => {
            void playerRef.current?.video.play();
          }}
        >
          <Play size={28} fill="currentColor" aria-hidden="true" />
        </button>
      ) : null}
      <div ref={hostRef} className="media-player-host" />
    </div>
  );
}

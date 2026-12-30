import { useEffect, useRef } from "react";
import DPlayer from "dplayer";
import Hls from "hls.js";
import { Music } from "lucide-react";
import { useLocale } from "../lib/locale";
import { createNodeHls, nodeHlsPlaylist } from "../lib/nodeHlsLoader";

/**
 * DPlayer chrome over authenticated HLS (node path) or a local blob URL.
 * `<video src>` cannot send the node Bearer, so hls.js uses `NodeHlsLoader`.
 */
export function MediaPlayer({
  kind,
  name,
  path,
  src,
  onSrcError,
}: {
  kind: "audio" | "video";
  name: string;
  path?: string;
  src?: string;
  onSrcError?: () => void;
}) {
  const { t, locale } = useLocale();
  const hostRef = useRef<HTMLDivElement | null>(null);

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
    player.on("error", () => {
      if (src) onSrcError?.();
      else player.notice(t("attachment.hlsFailed"), 4000, 0.9);
    });

    return () => {
      player.destroy();
      host.replaceChildren();
    };
  }, [kind, locale, name, onSrcError, path, src, t]);

  return (
    <div className="media-player" data-kind={kind}>
      {kind === "audio" ? (
        <div className="media-player-poster">
          <Music size={36} strokeWidth={1.6} aria-hidden="true" />
          <span className="media-player-poster-name">{name}</span>
          {path ? <span className="media-player-poster-meta">{t("attachment.hlsStreaming")}</span> : null}
        </div>
      ) : null}
      <div ref={hostRef} className="media-player-host" />
    </div>
  );
}

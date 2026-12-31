import { useEffect, useRef, useState } from "react";
import Hls from "hls.js";
import { Check, Copy, ExternalLink, Music, Pause, Play, X } from "lucide-react";
import { useLocale } from "../lib/locale";
import {
  formatMediaClock,
  formatPlaybackRate,
  PLAYBACK_RATES,
} from "../lib/mediaClock";
import { createNodeHls, nodeHlsPlaylist } from "../lib/nodeHlsLoader";

/**
 * Compact zymPlayer-style card over the same authenticated HLS (or blob)
 * pipeline as video. Not DPlayer: audio must not expose fullscreen / PiP.
 */
export function AudioPlayer({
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
  const { t } = useLocale();
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const [expanded, setExpanded] = useState(false);
  const [playing, setPlaying] = useState(false);
  const [current, setCurrent] = useState(0);
  const [duration, setDuration] = useState(0);
  const [volume, setVolume] = useState(0.8);
  const [rate, setRate] = useState(1);
  const [error, setError] = useState(false);
  const [speedOpen, setSpeedOpen] = useState(false);

  useEffect(() => {
    const audio = audioRef.current;
    if (!audio) return;
    const url = path ? nodeHlsPlaylist(path) : src;
    if (!url) return;
    let hls: Hls | null = null;
    setError(false);
    if (path) {
      if (!Hls.isSupported()) {
        setError(true);
        return;
      }
      hls = createNodeHls();
      hls.loadSource(url);
      hls.attachMedia(audio);
      hls.on(Hls.Events.ERROR, (_event, data) => {
        if (!data.fatal) return;
        if (data.type === Hls.ErrorTypes.NETWORK_ERROR) {
          hls?.startLoad();
          return;
        }
        if (data.type === Hls.ErrorTypes.MEDIA_ERROR) {
          hls?.recoverMediaError();
          return;
        }
        setError(true);
      });
    } else {
      audio.src = url;
    }
    audio.volume = volume;
    audio.playbackRate = rate;
    return () => {
      hls?.destroy();
      audio.removeAttribute("src");
      audio.load();
    };
  }, [path, src]);

  useEffect(() => {
    const audio = audioRef.current;
    if (audio) audio.volume = volume;
  }, [volume]);

  useEffect(() => {
    const audio = audioRef.current;
    if (audio) audio.playbackRate = rate;
  }, [rate]);

  useEffect(() => {
    if (!speedOpen) return;
    const close = () => setSpeedOpen(false);
    window.addEventListener("pointerdown", close);
    return () => window.removeEventListener("pointerdown", close);
  }, [speedOpen]);

  const togglePlay = () => {
    const audio = audioRef.current;
    if (!audio) return;
    if (audio.paused) void audio.play();
    else audio.pause();
  };

  const onTime = () => {
    const audio = audioRef.current;
    if (!audio) return;
    setCurrent(audio.currentTime);
    if (Number.isFinite(audio.duration)) setDuration(audio.duration);
  };

  return (
    <div className={`audio-player${expanded ? " is-expanded" : ""}`}>
      <audio
        ref={audioRef}
        preload="metadata"
        onPlay={() => setPlaying(true)}
        onPause={() => setPlaying(false)}
        onTimeUpdate={onTime}
        onLoadedMetadata={onTime}
        onEnded={() => setPlaying(false)}
        onError={() => {
          setError(true);
          onSrcError?.();
        }}
      />
      <div className="audio-player-chrome">
        <div className="audio-player-stage">
          <button
            type="button"
            className="audio-player-cover"
            aria-label={t("player.expandCover")}
            aria-pressed={expanded}
            onClick={() => setExpanded((open) => !open)}
          >
            <Music size={expanded ? 64 : 28} strokeWidth={1.5} aria-hidden="true" />
          </button>
          <div className="audio-player-head">
            <span className="audio-player-title" title={name}>
              {name}
            </span>
            <div className="audio-player-actions">
              {onOpen ? (
                <button
                  type="button"
                  className="audio-player-icon"
                  aria-label={openLabel ?? t("attachment.openTab")}
                  onClick={onOpen}
                >
                  <ExternalLink size={14} strokeWidth={1.8} aria-hidden="true" />
                </button>
              ) : null}
              {onCopy ? (
                <button
                  type="button"
                  className="audio-player-icon"
                  aria-label={copied ? t("common.copied") : t("plan.copyPath")}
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
                  className="audio-player-icon"
                  aria-label={t("attachment.closePreview")}
                  onClick={onClose}
                >
                  <X size={15} strokeWidth={1.9} aria-hidden="true" />
                </button>
              ) : null}
            </div>
            {path ? (
              <p className="audio-player-meta">{t("attachment.hlsStreaming")}</p>
            ) : null}
            {error ? <p className="audio-player-error">{t("attachment.hlsFailed")}</p> : null}
          </div>
        </div>
        <div className="audio-player-dock">
          <input
            type="range"
            className="audio-player-seek"
            min={0}
            max={Math.max(duration, 0.001)}
            step={0.1}
            value={Math.min(current, duration || 0)}
            disabled={duration <= 0}
            aria-label={t("player.seek")}
            onChange={(event) => {
              const next = Number(event.currentTarget.value);
              const audio = audioRef.current;
              if (audio) audio.currentTime = next;
              setCurrent(next);
            }}
          />
          <div className="audio-player-row">
            <button
              type="button"
              className="audio-player-play"
              aria-label={playing ? t("player.pause") : t("player.play")}
              onClick={togglePlay}
            >
              {playing ? (
                <Pause size={16} fill="currentColor" aria-hidden="true" />
              ) : (
                <Play size={16} fill="currentColor" aria-hidden="true" />
              )}
            </button>
            <span className="audio-player-clock">
              {formatMediaClock(current)} / {formatMediaClock(duration)}
            </span>
            <input
              type="range"
              className="audio-player-volume"
              min={0}
              max={1}
              step={0.01}
              value={volume}
              aria-label={t("player.volume")}
              onChange={(event) => setVolume(Number(event.currentTarget.value))}
            />
            <div
              className="audio-player-speed"
              onPointerDown={(event) => event.stopPropagation()}
            >
              <button
                type="button"
                className="audio-player-speed-btn"
                aria-label={t("player.speed")}
                aria-expanded={speedOpen}
                aria-haspopup="listbox"
                onClick={() => setSpeedOpen((open) => !open)}
              >
                {formatPlaybackRate(rate)}
              </button>
              {speedOpen ? (
                <ul className="audio-player-speed-menu" role="listbox">
                  {PLAYBACK_RATES.map((item) => (
                    <li key={item}>
                      <button
                        type="button"
                        role="option"
                        aria-selected={item === rate}
                        onClick={() => {
                          setRate(item);
                          setSpeedOpen(false);
                        }}
                      >
                        {formatPlaybackRate(item)}
                      </button>
                    </li>
                  ))}
                </ul>
              ) : null}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

import { useEffect, useRef, useState } from "react";
import Hls from "hls.js";
import { Check, Copy, ExternalLink, Music, Pause, Play, Volume2, X } from "lucide-react";
import { useLocale } from "../lib/locale";
import {
  formatMediaClock,
  formatPlaybackRate,
  PLAYBACK_RATES,
} from "../lib/mediaClock";
import {
  elementDurationSeconds,
  mediaSeekableEnd,
  resolveMediaDuration,
} from "../lib/mediaDuration";
import { lyricsWindow } from "../lib/mediaCues";
import { createNodeHls, nodeHlsPlaylist } from "../lib/nodeHlsLoader";
import { useMediaCues } from "../lib/useMediaCues";
import { CueTrackMenu } from "./CueTrackMenu";

/**
 * Now-playing card over the same authenticated HLS (or blob) pipeline as
 * video. Not DPlayer: audio must not expose fullscreen / PiP.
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
  const [expanded, setExpanded] = useState(true);
  const [playing, setPlaying] = useState(false);
  const [current, setCurrent] = useState(0);
  const [duration, setDuration] = useState(0);
  const playlistDurationRef = useRef(0);
  const [volume, setVolume] = useState(0.8);
  const [rate, setRate] = useState(1);
  const [error, setError] = useState(false);
  const [speedOpen, setSpeedOpen] = useState(false);
  const [cueOpen, setCueOpen] = useState(false);
  const cues = useMediaCues(path);
  const lyrics = lyricsWindow(cues.cues, current);

  useEffect(() => {
    const audio = audioRef.current;
    if (!audio) return;
    const url = path ? nodeHlsPlaylist(path) : src;
    if (!url) return;
    let hls: Hls | null = null;
    setError(false);
    playlistDurationRef.current = 0;
    setDuration(0);
    setCurrent(0);
    if (path) {
      if (!Hls.isSupported()) {
        setError(true);
        return;
      }
      hls = createNodeHls();
      hls.loadSource(url);
      hls.attachMedia(audio);
      hls.on(Hls.Events.LEVEL_LOADED, (_event, data) => {
        playlistDurationRef.current = Math.max(
          playlistDurationRef.current,
          data.details?.totalduration ?? 0,
        );
        const now = audio.currentTime;
        setCurrent(now);
        setDuration(
          resolveMediaDuration({
            mediaDuration: elementDurationSeconds(audio),
            seekableEnd: mediaSeekableEnd(audio),
            playlistDuration: playlistDurationRef.current,
            current: now,
          }),
        );
      });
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
    if (!speedOpen && !cueOpen) return;
    const close = () => {
      setSpeedOpen(false);
      setCueOpen(false);
    };
    window.addEventListener("pointerdown", close);
    return () => window.removeEventListener("pointerdown", close);
  }, [speedOpen, cueOpen]);

  const togglePlay = () => {
    const audio = audioRef.current;
    if (!audio) return;
    if (audio.paused) void audio.play();
    else audio.pause();
  };

  const seekTo = (next: number) => {
    const audio = audioRef.current;
    const max = Math.max(duration, 0);
    const clamped = max > 0 ? Math.min(Math.max(0, next), max) : Math.max(0, next);
    if (audio) audio.currentTime = clamped;
    setCurrent(clamped);
  };

  const syncClock = () => {
    const audio = audioRef.current;
    if (!audio) return;
    const now = audio.currentTime;
    setCurrent(now);
    setDuration(
      resolveMediaDuration({
        mediaDuration: elementDurationSeconds(audio),
        seekableEnd: mediaSeekableEnd(audio),
        playlistDuration: playlistDurationRef.current,
        current: now,
      }),
    );
  };

  return (
    <div className={`audio-player${expanded ? " is-expanded" : ""}`}>
      <audio
        ref={audioRef}
        preload="metadata"
        onPlay={() => setPlaying(true)}
        onPause={() => setPlaying(false)}
        onTimeUpdate={syncClock}
        onLoadedMetadata={syncClock}
        onDurationChange={syncClock}
        onProgress={syncClock}
        onEnded={() => setPlaying(false)}
        onError={() => {
          setError(true);
          onSrcError?.();
        }}
      />
      <div className="audio-player-top">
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
      </div>
      <div className="audio-player-chrome">
        <div className="audio-player-stage">
          <button
            type="button"
            className="audio-player-cover"
            aria-label={expanded ? t("player.collapseCover") : t("player.expandCover")}
            aria-pressed={expanded}
            onClick={() => setExpanded((open) => !open)}
          >
            <Music size={expanded ? 64 : 28} strokeWidth={1.5} aria-hidden="true" />
          </button>
          <div className="audio-player-copy">
            <span className="audio-player-title" title={name}>
              {name}
            </span>
            {!expanded && lyrics.current ? (
              <p className="audio-player-lyric-inline">{lyrics.current}</p>
            ) : null}
            {error ? <p className="audio-player-error">{t("attachment.hlsFailed")}</p> : null}
          </div>
        </div>
        {expanded && cues.cues.length > 0 ? (
          <div className="audio-player-lyrics" aria-live="polite">
            <div
              className="audio-player-lyrics-inner"
              style={{
                ["--lyric-index" as string]: String(Math.max(lyrics.index, 0)),
              }}
            >
              {cues.cues.map((cue, index) => (
                <button
                  key={`${cue.start}-${index}`}
                  type="button"
                  className={`audio-player-lyric${index === lyrics.index ? " is-current" : ""}`}
                  onClick={() => seekTo(cue.start)}
                >
                  {cue.text}
                </button>
              ))}
            </div>
          </div>
        ) : null}
        <div className="audio-player-dock">
          <div className="audio-player-timeline">
            <span className="audio-player-time">{formatMediaClock(current)}</span>
            <input
              type="range"
              className="audio-player-seek"
              min={0}
              max={Math.max(duration, 0.001)}
              step={0.1}
              value={Math.min(current, duration || 0)}
              disabled={duration <= 0}
              aria-label={t("player.seek")}
              onChange={(event) => seekTo(Number(event.currentTarget.value))}
            />
            <span className="audio-player-time">{formatMediaClock(duration)}</span>
          </div>
          <div className="audio-player-row">
            <div className="audio-player-side">
              <Volume2 size={14} strokeWidth={1.8} aria-hidden="true" />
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
            </div>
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
            <div className="audio-player-side audio-player-side-end">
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
                  onClick={() => {
                    setCueOpen(false);
                    setSpeedOpen((open) => !open);
                  }}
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
              <CueTrackMenu
                kind="lyrics"
                tracks={cues.tracks}
                trackId={cues.trackId}
                open={cueOpen}
                onToggle={() => {
                  setSpeedOpen(false);
                  setCueOpen((open) => !open);
                }}
                onSelect={(id) => {
                  cues.setTrackId(id);
                  setCueOpen(false);
                }}
              />
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

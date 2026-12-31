import type { CueTrack } from "../lib/mediaCues";
import { useLocale } from "../lib/locale";

export function CueTrackMenu({
  kind,
  tracks,
  trackId,
  open,
  onToggle,
  onSelect,
}: {
  kind: "lyrics" | "captions";
  tracks: CueTrack[];
  trackId: string | "off";
  open: boolean;
  onToggle: () => void;
  onSelect: (id: string | "off") => void;
}) {
  const { t } = useLocale();
  if (tracks.length === 0) return null;
  const label = kind === "lyrics" ? t("player.lyrics") : t("player.captions");
  return (
    <div className="player-cue-menu" onPointerDown={(event) => event.stopPropagation()}>
      <button
        type="button"
        className="player-cue-btn"
        aria-label={label}
        aria-expanded={open}
        aria-haspopup="listbox"
        onClick={onToggle}
      >
        {label}
      </button>
      {open ? (
        <ul className="player-cue-list" role="listbox">
          <li>
            <button
              type="button"
              role="option"
              aria-selected={trackId === "off"}
              onClick={() => onSelect("off")}
            >
              {t("player.cuesOff")}
            </button>
          </li>
          {tracks.map((track) => {
            const source =
              track.kind === "sidecar" ? t("player.cueSidecar") : t("player.cueEmbedded");
            return (
              <li key={track.id}>
                <button
                  type="button"
                  role="option"
                  aria-selected={trackId === track.id}
                  onClick={() => onSelect(track.id)}
                >
                  {track.label}
                  {track.lang ? ` · ${track.lang}` : ""} · {source}
                </button>
              </li>
            );
          })}
        </ul>
      ) : null}
    </div>
  );
}

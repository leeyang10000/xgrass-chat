import { useLocale } from "../lib/locale";
import { formatDanmakuSize, type DanmakuHit } from "../lib/danmakuBox";
import type { DanmakuBoxStatus } from "../lib/useDanmakuBox";

export function DanmakuSearchPanel({
  query,
  onQuery,
  results,
  suggestedId,
  status,
  syncingId,
  onSelect,
  onClose,
}: {
  query: string;
  onQuery: (value: string) => void;
  results: DanmakuHit[];
  suggestedId: string | null;
  status: DanmakuBoxStatus;
  syncingId: string | null;
  onSelect: (hit: DanmakuHit) => void;
  onClose: () => void;
}) {
  const { t } = useLocale();
  const hint =
    status === "searching"
      ? t("player.danmakuSearching")
      : status === "syncing"
        ? t("player.danmakuSyncing")
        : status === "error"
          ? t("player.danmakuSearchFailed")
          : status === "empty"
            ? t("player.danmakuSearchEmpty")
            : t("player.danmakuSearchHint");
  return (
    <div
      className="media-player-danmaku-search"
      role="dialog"
      aria-label={t("player.danmakuSearch")}
      onPointerDown={(event) => event.stopPropagation()}
      onClick={(event) => event.stopPropagation()}
      onKeyDown={(event) => event.stopPropagation()}
    >
      <div className="media-player-danmaku-search-head">
        <label className="media-player-danmaku-search-label" htmlFor="danmaku-search-q">
          {t("player.danmakuSearch")}
        </label>
        <button type="button" className="player-cue-btn" onClick={onClose}>
          {t("common.close")}
        </button>
      </div>
      <input
        id="danmaku-search-q"
        className="media-player-danmaku-search-input"
        type="search"
        value={query}
        onChange={(event) => onQuery(event.target.value)}
        placeholder={t("player.danmakuSearchHint")}
        autoComplete="off"
        spellCheck={false}
      />
      <p className="media-player-danmaku-search-hint" role="status">
        {hint}
      </p>
      {results.length > 0 ? (
        <ul className="media-player-danmaku-hits">
          {results.map((hit) => {
            const suggested = hit.id === suggestedId;
            const busy = syncingId === hit.id;
            const meta = [hit.from, formatDanmakuSize(hit.size), hit.package ? t("player.danmakuPackage") : ""]
              .filter(Boolean)
              .join(" · ");
            return (
              <li key={hit.id}>
                <button
                  type="button"
                  className={`media-player-danmaku-hit${suggested ? " is-suggested" : ""}`}
                  disabled={Boolean(syncingId)}
                  onClick={() => onSelect(hit)}
                >
                  <span className="media-player-danmaku-hit-name">
                    {hit.name}
                    {suggested ? (
                      <span className="media-player-danmaku-hit-badge">{t("player.danmakuSuggested")}</span>
                    ) : null}
                  </span>
                  <span className="media-player-danmaku-hit-meta">
                    {busy ? t("player.danmakuSyncing") : meta}
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
      ) : null}
    </div>
  );
}

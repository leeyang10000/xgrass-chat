import { useEffect, useRef } from "react";
import { createPortal } from "react-dom";
import { X } from "lucide-react";
import { useLocale } from "../lib/locale";
import { formatDanmakuSize, type DanmakuHit } from "../lib/danmakuBox";
import { dialogPortalTarget, useDialogChrome, useDialogFocus } from "../lib/useDialogChrome";
import type { DanmakuBoxStatus } from "../lib/useDanmakuBox";

export function DanmakuSearchPanel({
  query,
  onQuery,
  onSearch,
  results,
  suggestedId,
  status,
  syncingId,
  onSelect,
  onClose,
}: {
  query: string;
  onQuery: (value: string) => void;
  onSearch: () => void;
  results: DanmakuHit[];
  suggestedId: string | null;
  status: DanmakuBoxStatus;
  syncingId: string | null;
  onSelect: (hit: DanmakuHit) => void;
  onClose: () => void;
}) {
  const { t } = useLocale();
  useDialogChrome(true);
  const dialogRef = useDialogFocus(true);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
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
  const busy = status === "searching" || status === "syncing";

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      onCloseRef.current();
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, []);

  return createPortal(
    <div
      className="dialog-overlay media-player-danmaku-overlay"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        ref={dialogRef}
        className="media-player-danmaku-modal"
        role="dialog"
        aria-modal="true"
        aria-labelledby="danmaku-search-title"
        onMouseDown={(event) => event.stopPropagation()}
        onClick={(event) => event.stopPropagation()}
        onKeyDown={(event) => event.stopPropagation()}
      >
        <div className="media-player-danmaku-search-head">
          <h2 id="danmaku-search-title" className="media-player-danmaku-search-label">
            {t("player.danmakuSearch")}
          </h2>
          <button type="button" className="player-cue-btn" onClick={onClose} aria-label={t("common.close")}>
            <X size={15} strokeWidth={1.9} aria-hidden="true" />
          </button>
        </div>
        <form
          className="media-player-danmaku-search-row"
          onSubmit={(event) => {
            event.preventDefault();
            onSearch();
          }}
        >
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
          <button type="submit" className="media-player-danmaku-search-go" disabled={busy}>
            {t("player.danmakuSearchSubmit")}
          </button>
        </form>
        <p className="media-player-danmaku-search-hint" role="status">
          {hint}
        </p>
        {results.length > 0 ? (
          <ul className="media-player-danmaku-hits">
            {results.map((hit) => {
              const suggested = hit.id === suggestedId;
              const rowBusy = syncingId === hit.id;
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
                      {rowBusy ? t("player.danmakuSyncing") : meta}
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        ) : null}
      </div>
    </div>,
    dialogPortalTarget(),
  );
}

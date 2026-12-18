import { useRef, useState } from "react";
import type { KeyboardEvent, PointerEvent } from "react";
import { Puzzle, RefreshCw, X } from "lucide-react";
import type { AppOpenRecord } from "../types";
import { isDevApp, splitRatioForKey, splitRatioFromPointer } from "../apps";
import { useLocale } from "../lib/locale";

export interface AppPaneProps {
  record: AppOpenRecord;
  /** Split ratio 0.25–0.75; the chat column keeps the remainder. */
  ratio: number;
  onRatioChange: (ratio: number) => void;
  onRatioCommit: (ratio: number) => void;
  onClose: () => void;
  onRefresh?: () => Promise<void> | void;
}

/**
 * Right-hand app pane. The iframe src is only ever the backend-returned
 * gateway URL; close hides the pane without stopping the app runtime.
 */
export function AppPane({
  record,
  ratio,
  onRatioChange,
  onRatioCommit,
  onClose,
  onRefresh,
}: AppPaneProps) {
  const { t } = useLocale();
  const wrapRef = useRef<HTMLElement>(null);
  const dragRectRef = useRef<{
    left: number;
    width: number;
  } | null>(null);
  const latestRatioRef = useRef(ratio);
  latestRatioRef.current = ratio;
  const [dragging, setDragging] = useState(false);
  const [nonce, setNonce] = useState(0);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const dev = isDevApp(record.app);

  const beginDrag = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    const body = wrapRef.current?.parentElement;
    if (!body) return;
    const rect = body.getBoundingClientRect();
    if (rect.width <= 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    dragRectRef.current = { left: rect.left, width: rect.width };
    setDragging(true);
  };

  const moveDrag = (event: PointerEvent<HTMLDivElement>) => {
    const rect = dragRectRef.current;
    if (!rect) return;
    const next = splitRatioFromPointer(event.clientX, rect.left, rect.width);
    latestRatioRef.current = next;
    onRatioChange(next);
  };

  const endDrag = (event: PointerEvent<HTMLDivElement>) => {
    if (!dragRectRef.current) return;
    dragRectRef.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    setDragging(false);
    onRatioCommit(latestRatioRef.current);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const next = splitRatioForKey(ratio, event.key);
    if (next === null) return;
    event.preventDefault();
    latestRatioRef.current = next;
    onRatioChange(next);
    onRatioCommit(next);
  };

  const refresh = async () => {
    if (refreshing) return;
    setRefreshing(true);
    setError(null);
    try {
      await onRefresh?.();
      setNonce((value) => value + 1);
    } catch (failure) {
      const messageText =
        failure instanceof Error ? failure.message : String(failure ?? "");
      setError(t("apps.openFailed", { message: messageText }));
    } finally {
      setRefreshing(false);
    }
  };

  return (
    <aside
      ref={wrapRef}
      className="app-pane-wrap"
      data-dragging={dragging || undefined}
      style={{ width: `${Math.round(ratio * 1000) / 10}%` }}
    >
      <div
        className="app-pane-resizer"
        role="separator"
        aria-orientation="vertical"
        aria-label={t("apps.resizer")}
        aria-valuemin={25}
        aria-valuemax={75}
        aria-valuenow={Math.round(ratio * 100)}
        tabIndex={0}
        onPointerDown={beginDrag}
        onPointerMove={moveDrag}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        onKeyDown={onKeyDown}
      />
      <section className="app-pane" aria-label={t("apps.panel")}>
        <header className="app-pane-head">
          <span className="app-pane-icon" aria-hidden="true">
            <Puzzle size={16} strokeWidth={1.75} />
          </span>
          <span className="app-pane-identity">
            <span className="app-pane-name" title={record.app.name}>
              {record.app.name}
            </span>
            <span
              className="app-pane-channel"
              data-channel={record.app.channel}
            >
              {dev ? t("apps.dev") : t("apps.release")}
            </span>
          </span>
          <span className="app-pane-actions">
            <button
              type="button"
              className="app-pane-btn"
              aria-label={t("apps.refreshFrame")}
              title={t("apps.refreshFrame")}
              onClick={() => void refresh()}
              disabled={refreshing}
            >
              <RefreshCw
                size={15}
                strokeWidth={1.75}
                aria-hidden="true"
                className={refreshing ? "spin" : undefined}
              />
            </button>
            <button
              type="button"
              className="app-pane-btn"
              aria-label={t("apps.closePane")}
              title={t("apps.closePane")}
              onClick={onClose}
            >
              <X size={16} strokeWidth={1.8} aria-hidden="true" />
            </button>
          </span>
        </header>
        {error ? <div className="app-pane-error">{error}</div> : null}
        <iframe
          key={`${record.url}-${nonce}`}
          className="app-pane-frame"
          src={record.url}
          title={t("apps.frameTitle", { name: record.app.name })}
          sandbox="allow-scripts allow-same-origin allow-forms allow-downloads"
          referrerPolicy="no-referrer"
        />
      </section>
    </aside>
  );
}

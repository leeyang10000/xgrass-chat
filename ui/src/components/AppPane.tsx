import { useRef, useState } from "react";
import type { KeyboardEvent, PointerEvent } from "react";
import { Puzzle, RefreshCw, X } from "lucide-react";
import {
  appEmojiIcon,
  isDevApp,
  splitRatioForKey,
  splitRatioFromPointer,
  type AppTabRecord,
} from "../apps";
import { useLocale } from "../lib/locale";

export interface AppPaneProps {
  records: AppTabRecord[];
  /** Selected instanceId (not app.key): every instance keeps its own tab. */
  selectedKey: string | null;
  /** Split ratio 0.25–0.75; the chat column keeps the remainder. */
  ratio: number;
  onRatioChange: (ratio: number) => void;
  onRatioCommit: (ratio: number) => void;
  onSelect: (instanceId: string) => void;
  onCloseTab: (instanceId: string) => void;
  onRefresh?: (instanceId: string) => Promise<void> | void;
}

/**
 * Right-hand app pane with one tab per open app instance. Every instance keeps
 * its own iframe mounted (hidden when not selected) so switching tabs preserves
 * state. Iframe src is only ever the backend-returned gateway URL; closing a
 * tab hides its pane without stopping the app runtime.
 */
export function AppPane({
  records,
  selectedKey,
  ratio,
  onRatioChange,
  onRatioCommit,
  onSelect,
  onCloseTab,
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
  const [nonces, setNonces] = useState<Record<string, number>>({});
  const [errors, setErrors] = useState<Record<string, string | null>>({});
  const [refreshingKey, setRefreshingKey] = useState<string | null>(null);

  const current =
    records.find((record) => record.instanceId === selectedKey) ?? records[0];
  if (!current) return null;
  const currentKey = current.instanceId;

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

  const refresh = async (instanceId: string) => {
    if (refreshingKey) return;
    setRefreshingKey(instanceId);
    setErrors((value) => ({ ...value, [instanceId]: null }));
    try {
      await onRefresh?.(instanceId);
      setNonces((value) => ({
        ...value,
        [instanceId]: (value[instanceId] ?? 0) + 1,
      }));
    } catch (failure) {
      const messageText =
        failure instanceof Error ? failure.message : String(failure ?? "");
      setErrors((value) => ({
        ...value,
        [instanceId]: t("apps.openFailed", { message: messageText }),
      }));
    } finally {
      setRefreshingKey(null);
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
          <div
            className="app-pane-tabs"
            role="tablist"
            aria-label={t("apps.tabs")}
          >
            {records.map((record) => {
              const instanceId = record.instanceId;
              const selected = instanceId === selectedKey;
              const dev = isDevApp(record.app);
              const glyph = appEmojiIcon(record.app.icon);
              return (
                <div
                  key={instanceId}
                  className="app-pane-tab"
                  data-selected={selected || undefined}
                  role="presentation"
                >
                  <button
                    type="button"
                    role="tab"
                    aria-selected={selected}
                    className="app-pane-tab-main"
                    title={t("apps.switchTo", { name: record.app.name })}
                    onClick={() => onSelect(instanceId)}
                  >
                    <span className="app-pane-tab-icon" aria-hidden="true">
                      {glyph ?? (
                        <Puzzle size={13} strokeWidth={1.75} />
                      )}
                    </span>
                    <span
                      className="app-pane-tab-name"
                      title={record.app.name}
                    >
                      {record.app.name}
                    </span>
                    {dev ? (
                      <span
                        className="app-pane-channel"
                        data-channel="dev"
                        title={t("apps.dev")}
                      >
                        {t("apps.dev")}
                      </span>
                    ) : null}
                  </button>
                  <button
                    type="button"
                    className="app-pane-tab-close"
                    aria-label={t("apps.closeTab", {
                      name: record.app.name,
                    })}
                    title={t("apps.closeTab", { name: record.app.name })}
                    onClick={(event) => {
                      event.stopPropagation();
                      onCloseTab(instanceId);
                    }}
                  >
                    <X size={13} strokeWidth={1.9} aria-hidden="true" />
                  </button>
                </div>
              );
            })}
          </div>
          <span className="app-pane-actions">
            <button
              type="button"
              className="app-pane-btn"
              aria-label={t("apps.refreshFrame")}
              title={t("apps.refreshFrame")}
              onClick={() => void refresh(currentKey)}
              disabled={refreshingKey !== null}
            >
              <RefreshCw
                size={15}
                strokeWidth={1.75}
                aria-hidden="true"
                className={refreshingKey === currentKey ? "spin" : undefined}
              />
            </button>
          </span>
        </header>
        {records.map((record) => {
          const instanceId = record.instanceId;
          const selected = instanceId === selectedKey;
          const error = errors[instanceId];
          return (
            <div
              key={instanceId}
              className="app-pane-panel"
              role="tabpanel"
              aria-hidden={!selected}
              style={{ display: selected ? "flex" : "none" }}
            >
              {error ? <div className="app-pane-error">{error}</div> : null}
              <iframe
                key={`${record.url}-${nonces[instanceId] ?? 0}`}
                className="app-pane-frame"
                src={record.url}
                title={t("apps.frameTitle", { name: record.app.name })}
                sandbox="allow-scripts allow-same-origin allow-forms allow-downloads"
                referrerPolicy="no-referrer"
              />
            </div>
          );
        })}
      </section>
    </aside>
  );
}

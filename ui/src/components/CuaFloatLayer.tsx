import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import {
  cuaPreviewClose,
  cuaPreviewFrameUrl,
  cuaPreviewList,
  cuaPreviewRetry,
  cuaPreviewSetSize,
  cuaPreviewSetVisible,
  isTauri,
  onCuaPreviews,
  type CuaPreviewPointer,
  type CuaPreviewView,
} from "../desktopBridge";
import {
  pointerIsDrag,
  pointerMotionStyle,
  pointerSourceSize,
} from "../lib/cuaPreviewPointer";
import { useLocale } from "../lib/locale";

interface Placement {
  x: number;
  y: number;
  longEdge: number;
}

const MIN_LONG_EDGE = 240;
const MAX_LONG_EDGE = 720;
const DEFAULT_LONG_EDGE = 360;

function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), max);
}

function viewLongEdge(preview: CuaPreviewView): number {
  return Math.max(preview.width || 16, preview.height || 9);
}

function previewDimensions(
  preview: CuaPreviewView,
  longEdge: number,
): { width: number; height: number } {
  const sourceW = Math.max(1, preview.width || 16);
  const sourceH = Math.max(1, preview.height || 9);
  const scale = longEdge / Math.max(sourceW, sourceH);
  return {
    width: Math.max(1, Math.round(sourceW * scale)),
    height: Math.max(1, Math.round(sourceH * scale)),
  };
}

/**
 * Native CUA window previews. The webview only receives short-lived preview
 * IDs and revision numbers; each frame is fetched as JPEG from the private
 * `cua-preview` protocol and rendered read-only. Closing a preview stops that
 * window's capture for this session while the task keeps running.
 */
export function CuaFloatLayer({
  activeTaskIds,
}: {
  activeTaskIds?: number[];
}) {
  const { t } = useLocale();
  const [previews, setPreviews] = useState<CuaPreviewView[]>([]);
  const allowedTasks = useMemo(
    () => (activeTaskIds ? new Set(activeTaskIds) : null),
    [activeTaskIds],
  );
  const visiblePreviews = useMemo(() => {
    if (!allowedTasks) return previews;
    return previews.filter((preview) => allowedTasks.has(preview.taskId));
  }, [previews, allowedTasks]);
  const [placements, setPlacements] = useState<Record<string, Placement>>({});
  const [hovered, setHovered] = useState<string | null>(null);
  const layerRef = useRef<HTMLDivElement>(null);
  const latestRef = useRef<CuaPreviewView[]>([]);
  latestRef.current = visiblePreviews;

  useEffect(() => {
    if (!isTauri) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void cuaPreviewList().then((items) => {
      if (!disposed) setPreviews(items);
    });
    void onCuaPreviews((items) => {
      if (!disposed) setPreviews(items);
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  // Pause capture for previews that belong to another chat session.
  useEffect(() => {
    if (!isTauri || !allowedTasks) return;
    for (const preview of previews) {
      const visible = allowedTasks.has(preview.taskId);
      void cuaPreviewSetVisible(preview.id, visible && document.visibilityState === "visible").catch(
        () => {},
      );
    }
  }, [allowedTasks, previews]);

  // Drop placement state for previews that ended or were dismissed.
  useEffect(() => {
    const ids = new Set(visiblePreviews.map((preview) => preview.id));
    setPlacements((current) => {
      const next: Record<string, Placement> = {};
      let changed = false;
      for (const [id, placement] of Object.entries(current)) {
        if (ids.has(id)) next[id] = placement;
        else changed = true;
      }
      return changed ? next : current;
    });
  }, [visiblePreviews]);

  // Pause capture while the webview/document is hidden.
  useEffect(() => {
    if (!isTauri) return;
    const apply = () => {
      const visible = document.visibilityState === "visible";
      for (const preview of latestRef.current) {
        void cuaPreviewSetVisible(preview.id, visible).catch(() => {});
      }
      if (allowedTasks) {
        for (const preview of previews) {
          if (!allowedTasks.has(preview.taskId)) {
            void cuaPreviewSetVisible(preview.id, false).catch(() => {});
          }
        }
      }
    };
    document.addEventListener("visibilitychange", apply);
    apply();
    return () => document.removeEventListener("visibilitychange", apply);
  }, [allowedTasks, previews]);

  const placementFor = useCallback(
    (preview: CuaPreviewView, index: number): Placement => {
      const existing = placements[preview.id];
      if (existing) return existing;
      return {
        x: 24 + index * 28,
        y: 68 + index * 28,
        longEdge: DEFAULT_LONG_EDGE,
      };
    },
    [placements],
  );

  const updatePlacement = useCallback(
    (id: string, next: Placement) => {
      setPlacements((current) => ({ ...current, [id]: next }));
    },
    [],
  );

  const constrain = useCallback((preview: CuaPreviewView, placement: Placement): Placement => {
    const maxWidth = Math.max(120, window.innerWidth * 0.6);
    const maxHeight = Math.max(120, window.innerHeight * 0.6);
    const effectiveMax = Math.max(
      MIN_LONG_EDGE,
      Math.min(
        MAX_LONG_EDGE,
        Math.max(maxWidth, maxHeight, viewLongEdge(preview)),
      ),
    );
    const longEdge = clamp(placement.longEdge, MIN_LONG_EDGE, effectiveMax);
    const dims = previewDimensions(preview, longEdge);
    const x = clamp(placement.x, 0, Math.max(0, window.innerWidth - dims.width));
    const y = clamp(placement.y, 0, Math.max(0, window.innerHeight - dims.height - 30));
    return { x, y, longEdge };
  }, []);

  // Keep previews inside the window when the window resizes.
  useEffect(() => {
    const onResize = () => {
      setPlacements((current) => {
        const next: Record<string, Placement> = { ...current };
        for (const preview of latestRef.current) {
          const placement = next[preview.id];
          if (placement) next[preview.id] = constrain(preview, placement);
        }
        return next;
      });
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, [constrain]);

  // Report settled capture size after resizing (debounced 120 ms).
  useEffect(() => {
    const timers: number[] = [];
    for (const preview of visiblePreviews) {
      const placement = placements[preview.id];
      if (!placement) continue;
      const timersId = window.setTimeout(() => {
        const dpr = window.devicePixelRatio || 1;
        const longEdge = placement.longEdge;
        void cuaPreviewSetSize(preview.id, Math.round(longEdge * dpr)).catch(() => {});
      }, 120);
      timers.push(timersId);
    }
    return () => timers.forEach((timer) => window.clearTimeout(timer));
  }, [visiblePreviews, placements]);

  const items = visiblePreviews;
  if (!isTauri || items.length === 0) return null;

  const close = (id: string) => {
    void cuaPreviewClose(id).catch(() => {});
  };

  const startDrag = (
    event: ReactPointerEvent,
    preview: CuaPreviewView,
    placement: Placement,
  ) => {
    if (event.button !== 0) return;
    event.preventDefault();
    const target = event.currentTarget as HTMLElement;
    target.setPointerCapture(event.pointerId);
    const startX = event.clientX;
    const startY = event.clientY;
    const origin = { ...placement };
    const move = (moveEvent: PointerEvent) => {
      updatePlacement(
        preview.id,
        constrain(preview, {
          ...origin,
          x: origin.x + moveEvent.clientX - startX,
          y: origin.y + moveEvent.clientY - startY,
        }),
      );
    };
    const up = () => {
      target.removeEventListener("pointermove", move);
      target.removeEventListener("pointerup", up);
      target.removeEventListener("pointercancel", up);
    };
    target.addEventListener("pointermove", move);
    target.addEventListener("pointerup", up);
    target.addEventListener("pointercancel", up);
  };

  const startResize = (
    event: ReactPointerEvent,
    preview: CuaPreviewView,
    placement: Placement,
  ) => {
    if (event.button !== 0) return;
    event.preventDefault();
    const target = event.currentTarget as HTMLElement;
    target.setPointerCapture(event.pointerId);
    const startX = event.clientX;
    const startY = event.clientY;
    const dims = previewDimensions(preview, placement.longEdge);
    const ratio = dims.width / dims.height;
    const origin = { ...placement };
    const move = (moveEvent: PointerEvent) => {
      const dx = moveEvent.clientX - startX;
      const dy = moveEvent.clientY - startY;
      const delta =
        ratio >= 1 ? dx : dy;
      const nextLongEdge = origin.longEdge + delta * 2;
      updatePlacement(
        preview.id,
        constrain(preview, { ...origin, longEdge: nextLongEdge }),
      );
    };
    const up = () => {
      target.removeEventListener("pointermove", move);
      target.removeEventListener("pointerup", up);
      target.removeEventListener("pointercancel", up);
    };
    target.addEventListener("pointermove", move);
    target.addEventListener("pointerup", up);
    target.addEventListener("pointercancel", up);
  };

  const moveByKeyboard = (
    event: ReactKeyboardEvent,
    preview: CuaPreviewView,
    placement: Placement,
  ) => {
    const step = event.shiftKey ? 24 : 8;
    switch (event.key) {
      case "ArrowLeft":
        updatePlacement(preview.id, constrain(preview, { ...placement, x: placement.x - step }));
        break;
      case "ArrowRight":
        updatePlacement(preview.id, constrain(preview, { ...placement, x: placement.x + step }));
        break;
      case "ArrowUp":
        updatePlacement(preview.id, constrain(preview, { ...placement, y: placement.y - step }));
        break;
      case "ArrowDown":
        updatePlacement(preview.id, constrain(preview, { ...placement, y: placement.y + step }));
        break;
      case "-":
      case "_":
        updatePlacement(
          preview.id,
          constrain(preview, { ...placement, longEdge: placement.longEdge - 24 }),
        );
        break;
      case "+":
      case "=":
        updatePlacement(
          preview.id,
          constrain(preview, { ...placement, longEdge: placement.longEdge + 24 }),
        );
        break;
      case "Escape":
        return;
      default:
        return;
    }
    event.preventDefault();
  };

  return (
    <div ref={layerRef} className="cua-float-layer" aria-live="polite">
      {items.map((preview, index) => {
        const placement = constrain(preview, placementFor(preview, index));
        const dims = previewDimensions(preview, placement.longEdge);
        const title = preview.title || preview.appName || t("cuaPreview.window");
        const showChrome = hovered === preview.id;
        return (
          <section
            key={preview.id}
            className="cua-float"
            data-preview-id={preview.id}
            data-state={preview.state}
            style={{ left: placement.x, top: placement.y, width: dims.width }}
            aria-label={t("cuaPreview.title", { title })}
            tabIndex={0}
            onMouseEnter={() => setHovered(preview.id)}
            onMouseLeave={() => setHovered((current) => (current === preview.id ? null : current))}
            onFocus={() => setHovered(preview.id)}
            onBlur={(event) => {
              if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
                setHovered((current) => (current === preview.id ? null : current));
              }
            }}
            onKeyDown={(event) => moveByKeyboard(event, preview, placement)}
          >
            <header
              className="cua-float-head"
              data-visible={showChrome || preview.state === "error" ? "true" : "false"}
              onPointerDown={(event) => startDrag(event, preview, placement)}
            >
              <span className="cua-float-title" title={title}>
                {preview.appName || t("cuaPreview.window")}
              </span>
              <div className="cua-float-actions">
                <button
                  type="button"
                  className="cua-float-button"
                  aria-label={t("cuaPreview.smaller")}
                  title={t("cuaPreview.smaller")}
                  onClick={() =>
                    updatePlacement(
                      preview.id,
                      constrain(preview, { ...placement, longEdge: placement.longEdge - 24 }),
                    )
                  }
                >
                  −
                </button>
                <button
                  type="button"
                  className="cua-float-button"
                  aria-label={t("cuaPreview.larger")}
                  title={t("cuaPreview.larger")}
                  onClick={() =>
                    updatePlacement(
                      preview.id,
                      constrain(preview, { ...placement, longEdge: placement.longEdge + 24 }),
                    )
                  }
                >
                  +
                </button>
                <button
                  type="button"
                  className="cua-float-button"
                  aria-label={t("cuaPreview.close")}
                  title={t("cuaPreview.close")}
                  onClick={() => close(preview.id)}
                >
                  ×
                </button>
              </div>
            </header>
            <div
              className="cua-float-frame"
              style={{ height: dims.height }}
            >
              {preview.state === "error" ? (
                <div className="cua-float-message" role="status">
                  <span>{t("cuaPreview.unavailableTaskRunning")}</span>
                  {preview.reason ? (
                    <span className="cua-float-reason">{preview.reason}</span>
                  ) : null}
                  <div className="cua-float-message-actions">
                    <button
                      type="button"
                      className="cua-float-link"
                      onClick={() => void cuaPreviewRetry(preview.id).catch(() => {})}
                    >
                      {t("cuaPreview.retry")}
                    </button>
                    <button
                      type="button"
                      className="cua-float-link"
                      onClick={() => close(preview.id)}
                    >
                      {t("cuaPreview.close")}
                    </button>
                  </div>
                </div>
              ) : preview.state !== "live" || preview.revision === 0 ? (
                <div className="cua-float-message" role="status">
                  {t("cuaPreview.loading")}
                </div>
              ) : (
                <>
                  <img
                    className="cua-float-image"
                    src={cuaPreviewFrameUrl(preview.id, preview.revision)}
                    alt={t("cuaPreview.imageAlt", { title })}
                    draggable={false}
                  />
                  {preview.pointer ? (
                    <PreviewPointerOverlay
                      key={preview.pointer.sequence}
                      cue={preview.pointer}
                      fallbackWidth={preview.width}
                      fallbackHeight={preview.height}
                    />
                  ) : null}
                </>
              )}
            </div>
            <div
              className="cua-float-resize"
              role="slider"
              aria-label={t("cuaPreview.resize")}
              aria-valuemin={MIN_LONG_EDGE}
              aria-valuemax={MAX_LONG_EDGE}
              aria-valuenow={placement.longEdge}
              tabIndex={0}
              onPointerDown={(event) => startResize(event, preview, placement)}
              onKeyDown={(event) => {
                event.stopPropagation();
                if (event.key === "ArrowLeft" || event.key === "ArrowUp") {
                  event.preventDefault();
                  updatePlacement(
                    preview.id,
                    constrain(preview, { ...placement, longEdge: placement.longEdge - 24 }),
                  );
                } else if (event.key === "ArrowRight" || event.key === "ArrowDown") {
                  event.preventDefault();
                  updatePlacement(
                    preview.id,
                    constrain(preview, { ...placement, longEdge: placement.longEdge + 24 }),
                  );
                }
              }}
            />
          </section>
        );
      })}
    </div>
  );
}

function PreviewPointerOverlay({
  cue,
  fallbackWidth,
  fallbackHeight,
}: {
  cue: CuaPreviewPointer;
  fallbackWidth: number;
  fallbackHeight: number;
}) {
  const { width, height } = pointerSourceSize(cue, fallbackWidth, fallbackHeight);
  const drag = pointerIsDrag(cue);
  const staticCue = cue.reducedMotion;
  return (
    <div
      className="cua-preview-pointer"
      style={pointerMotionStyle(cue, fallbackWidth, fallbackHeight)}
      data-static={staticCue ? "true" : undefined}
      aria-hidden="true"
    >
      {drag ? (
        <svg
          className="cua-preview-pointer-trace"
          viewBox={`0 0 ${width} ${height}`}
          preserveAspectRatio="none"
        >
          <line
            x1={cue.x}
            y1={cue.y}
            x2={cue.toX}
            y2={cue.toY}
            vectorEffect="non-scaling-stroke"
          />
        </svg>
      ) : null}
      <div className="cua-preview-pointer-travel">
        {cue.clicks > 0 ? <span className="cua-preview-pointer-ripple" /> : null}
        {cue.clicks > 1 ? <span className="cua-preview-pointer-ripple" /> : null}
        <div className={drag ? "cua-preview-pointer-slide" : undefined}>
          <span
            className="cua-preview-pointer-tip"
            data-pressed={cue.clicks > 0 ? "true" : undefined}
            data-double={cue.clicks > 1 ? "true" : undefined}
          >
            <svg viewBox="0 0 12 18" aria-hidden="true">
              <path d="M1 1 L11 8.4 L6.4 9.5 L8.6 16.8 L6.4 17.7 L4.1 10.3 L1 12 Z" />
            </svg>
          </span>
        </div>
      </div>
    </div>
  );
}

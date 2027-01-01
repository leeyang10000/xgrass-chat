import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
  type SyntheticEvent,
} from "react";
import { createPortal } from "react-dom";
import { X } from "lucide-react";
import {
  clampZoom,
  cssPixelSize,
  fittedImageSize,
  pointerCentroid,
  pointerSpan,
  stageContentSize,
  zoomAroundPoint,
  zoomFromPinchRatio,
  zoomFromWheelDelta,
  type ImageView,
} from "../lib/imageLightbox";
import { useLocale } from "../lib/locale";
import { dialogPortalTarget, useDialogChrome } from "../lib/useDialogChrome";

/** Hold this long and the image arms for panning even without movement. */
const LONG_PRESS_MS = 350;
/** Movement beyond this many pixels starts panning immediately. */
const DRAG_THRESHOLD = 3;

type View = ImageView;

type Press = {
  pointerId: number;
  startX: number;
  startY: number;
  lastX: number;
  lastY: number;
  baseX: number;
  baseY: number;
  timer: number;
  active: boolean;
};

type Pan = {
  pointerId: number;
  startX: number;
  startY: number;
  baseX: number;
  baseY: number;
};

type Pinch = {
  startDist: number;
  baseZoom: number;
};

type Point = { x: number; y: number };

/**
 * Full-screen image preview matching the harness chat lightbox — a dimmed
 * backdrop with a contained, rounded image and a circular close button.
 * Pinch (trackpad gesture or two pointers) follows finger span 1:1 between
 * 0.1× and 16×; wheel zooms with the cursor as the anchor. Dragging (or
 * holding ~350ms) pans. Esc, the backdrop, and the close button all dismiss
 * it, and focus returns to the opener on unmount.
 */
export function ImageLightbox({
  src,
  alt = "",
  onClose,
}: {
  src: string;
  alt?: string;
  onClose: () => void;
}) {
  const { t } = useLocale();
  useDialogChrome(true);
  const closeRef = useRef<HTMLButtonElement>(null);
  const restoreRef = useRef<HTMLElement | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  useEffect(() => {
    restoreRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    closeRef.current?.focus();
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        onCloseRef.current();
      }
      if (event.key === "Tab") {
        event.preventDefault();
        closeRef.current?.focus();
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      restoreRef.current?.focus();
    };
  }, []);

  useEffect(() => {
    const previous = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    return () => {
      document.body.style.overflow = previous;
    };
  }, []);

  return createPortal(
    <div className="image-lightbox" role="dialog" aria-modal="true" aria-label={alt || t("image.preview")}>
      <ImageZoomStage src={src} alt={alt} onBackgroundTap={onClose} />
      <button
        ref={closeRef}
        type="button"
        className="image-lightbox-close"
        title={t("common.close")}
        aria-label={t("common.close")}
        onClick={onClose}
      >
        <X size={16} strokeWidth={1.9} aria-hidden="true" />
      </button>
    </div>,
    dialogPortalTarget(),
  );
}

/** Zoomable image stage used by the lightbox and the attachment preview. */
export function ImageZoomStage({
  src,
  alt = "",
  onBackgroundTap,
  onError,
  embedded = false,
  active = true,
}: {
  src: string;
  alt?: string;
  onBackgroundTap?: () => void;
  onError?: (event: SyntheticEvent<HTMLImageElement>) => void;
  embedded?: boolean;
  /** False while the pane tab is `display:none`; skip 0×0 measures. */
  active?: boolean;
}) {
  const [view, setView] = useState<View>({ zoom: 1, x: 0, y: 0 });
  const [panning, setPanning] = useState(false);
  const [natural, setNatural] = useState<{ w: number; h: number } | null>(null);
  const [stage, setStage] = useState<{ w: number; h: number }>({ w: 0, h: 0 });
  const viewRef = useRef(view);
  viewRef.current = view;
  const stageRef = useRef<HTMLDivElement>(null);
  const imageRef = useRef<HTMLImageElement>(null);
  const pressRef = useRef<Press | null>(null);
  const panRef = useRef<Pan | null>(null);
  const pointersRef = useRef(new Map<number, Point>());
  const pinchRef = useRef<Pinch | null>(null);

  const dpr = typeof window === "undefined" ? 1 : window.devicePixelRatio || 1;
  const css = natural ? cssPixelSize(natural.w, natural.h, dpr) : null;
  const frame = useMemo(() => {
    const size = natural ? cssPixelSize(natural.w, natural.h, dpr) : null;
    return size ? fittedImageSize(size.width, size.height, stage.w, stage.h, 1) : null;
  }, [dpr, natural, stage.h, stage.w]);
  const fitScale = css && frame ? frame.width / css.width : 1;
  const visualScale = fitScale * view.zoom;

  const applyView = (next: View) => {
    viewRef.current = next;
    setView(next);
  };

  const readNatural = () => {
    const img = imageRef.current;
    if (!img || img.naturalWidth <= 0 || img.naturalHeight <= 0) return;
    setNatural({ w: img.naturalWidth, h: img.naturalHeight });
  };

  useLayoutEffect(() => {
    viewRef.current = { zoom: 1, x: 0, y: 0 };
    setView({ zoom: 1, x: 0, y: 0 });
    const img = imageRef.current;
    if (img && img.complete && img.naturalWidth > 0) {
      setNatural({ w: img.naturalWidth, h: img.naturalHeight });
    } else {
      setNatural(null);
    }
  }, [src]);

  useLayoutEffect(() => {
    const stageEl = stageRef.current;
    if (!stageEl) return;
    const measure = () => {
      if (!active) return;
      const next = stageContentSize(stageEl);
      if (!(next.width > 0) || !(next.height > 0)) return;
      setStage((current) =>
        current.w === next.width && current.h === next.height
          ? current
          : { w: next.width, h: next.height },
      );
    };
    measure();
    const frame = window.requestAnimationFrame(() => {
      measure();
    });
    const observer = new ResizeObserver(measure);
    observer.observe(stageEl);
    return () => {
      window.cancelAnimationFrame(frame);
      observer.disconnect();
    };
  }, [active, src]);

  useEffect(
    () => () => {
      if (pressRef.current) window.clearTimeout(pressRef.current.timer);
    },
    [],
  );

  // Native listeners so preventDefault actually stops page zoom / scroll.
  // viewRef is mutated inside the handler so high-frequency wheel/pinch ticks
  // accumulate instead of overwriting each other before React paints.
  useEffect(() => {
    const stageEl = stageRef.current;
    if (!stageEl) return;
    let gesturing = false;
    let gestureBase = 1;

    const pointOnStage = (clientX: number, clientY: number) => {
      const rect = stageEl.getBoundingClientRect();
      return {
        x: clientX - (rect.left + rect.width / 2),
        y: clientY - (rect.top + rect.height / 2),
      };
    };

    const zoomTo = (nextZoom: number, clientX: number, clientY: number) => {
      const current = viewRef.current;
      const point = pointOnStage(clientX, clientY);
      const next = zoomAroundPoint(current, nextZoom, point.x, point.y);
      if (next.zoom === current.zoom && next.x === current.x && next.y === current.y) return;
      viewRef.current = next;
      setView(next);
    };

    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      if (gesturing) return;
      const current = viewRef.current;
      zoomTo(
        zoomFromWheelDelta(current.zoom, event.deltaY, event.deltaMode, event.ctrlKey),
        event.clientX,
        event.clientY,
      );
    };

    const onGestureStart = (event: Event) => {
      event.preventDefault();
      gesturing = true;
      gestureBase = viewRef.current.zoom;
    };
    const onGestureChange = (event: Event) => {
      event.preventDefault();
      const ge = event as Event & { scale: number; clientX: number; clientY: number };
      zoomTo(zoomFromPinchRatio(gestureBase, ge.scale || 1), ge.clientX, ge.clientY);
    };
    const onGestureEnd = (event: Event) => {
      event.preventDefault();
      gesturing = false;
    };

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "+" && event.key !== "=" && event.key !== "-" && event.key !== "_") return;
      const target = event.target;
      if (
        target instanceof HTMLElement &&
        (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable)
      ) {
        return;
      }
      event.preventDefault();
      const rect = stageEl.getBoundingClientRect();
      const factor = event.key === "-" || event.key === "_" ? 1 / 1.25 : 1.25;
      zoomTo(
        clampZoom(viewRef.current.zoom * factor),
        rect.left + rect.width / 2,
        rect.top + rect.height / 2,
      );
    };

    stageEl.addEventListener("wheel", onWheel, { passive: false });
    stageEl.addEventListener("gesturestart", onGestureStart, { passive: false });
    stageEl.addEventListener("gesturechange", onGestureChange, { passive: false });
    stageEl.addEventListener("gestureend", onGestureEnd, { passive: false });
    stageEl.addEventListener("gesturecancel", onGestureEnd, { passive: false });
    window.addEventListener("keydown", onKeyDown);
    return () => {
      stageEl.removeEventListener("wheel", onWheel);
      stageEl.removeEventListener("gesturestart", onGestureStart);
      stageEl.removeEventListener("gesturechange", onGestureChange);
      stageEl.removeEventListener("gestureend", onGestureEnd);
      stageEl.removeEventListener("gesturecancel", onGestureEnd);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, []);

  const clearPinchIfNeeded = () => {
    if (pointersRef.current.size < 2) pinchRef.current = null;
  };

  const endPress = (event: ReactPointerEvent<HTMLDivElement>) => {
    pointersRef.current.delete(event.pointerId);
    clearPinchIfNeeded();
    if (pointersRef.current.size > 0) {
      const stageEl = stageRef.current;
      if (stageEl?.hasPointerCapture(event.pointerId)) {
        stageEl.releasePointerCapture(event.pointerId);
      }
      return;
    }
    const press = pressRef.current;
    if (press) window.clearTimeout(press.timer);
    pressRef.current = null;
    panRef.current = null;
    setPanning(false);
    const stageEl = stageRef.current;
    if (stageEl?.hasPointerCapture(event.pointerId)) {
      stageEl.releasePointerCapture(event.pointerId);
    }
  };

  const startPress = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 || !stageRef.current) return;
    event.preventDefault();
    const pointerId = event.pointerId;
    pointersRef.current.set(pointerId, { x: event.clientX, y: event.clientY });
    try {
      stageRef.current.setPointerCapture(pointerId);
    } catch {
      // Pointer capture is best effort; the handlers still see local moves.
    }
    if (pointersRef.current.size >= 2) {
      if (pressRef.current) window.clearTimeout(pressRef.current.timer);
      pressRef.current = null;
      panRef.current = null;
      setPanning(false);
      const pts = [...pointersRef.current.values()];
      pinchRef.current = {
        startDist: pointerSpan(pts[0], pts[1]),
        baseZoom: viewRef.current.zoom,
      };
      return;
    }
    if (pressRef.current) window.clearTimeout(pressRef.current.timer);
    const timer = window.setTimeout(() => {
      const press = pressRef.current;
      if (!press || press.pointerId !== pointerId || press.active) return;
      press.active = true;
      panRef.current = {
        pointerId,
        startX: press.lastX,
        startY: press.lastY,
        baseX: press.baseX,
        baseY: press.baseY,
      };
      setPanning(true);
    }, LONG_PRESS_MS);
    pressRef.current = {
      pointerId,
      startX: event.clientX,
      startY: event.clientY,
      lastX: event.clientX,
      lastY: event.clientY,
      baseX: viewRef.current.x,
      baseY: viewRef.current.y,
      timer,
      active: false,
    };
  };

  const movePress = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (pointersRef.current.has(event.pointerId)) {
      pointersRef.current.set(event.pointerId, { x: event.clientX, y: event.clientY });
    }
    const pinch = pinchRef.current;
    if (pinch && pointersRef.current.size >= 2) {
      const pts = [...pointersRef.current.values()];
      const dist = pointerSpan(pts[0], pts[1]);
      const center = pointerCentroid(pts[0], pts[1]);
      const stageEl = stageRef.current;
      if (!stageEl || pinch.startDist <= 0) return;
      const rect = stageEl.getBoundingClientRect();
      const next = zoomAroundPoint(
        viewRef.current,
        zoomFromPinchRatio(pinch.baseZoom, dist / pinch.startDist),
        center.x - (rect.left + rect.width / 2),
        center.y - (rect.top + rect.height / 2),
      );
      applyView(next);
      return;
    }
    const press = pressRef.current;
    if (!press || press.pointerId !== event.pointerId) return;
    press.lastX = event.clientX;
    press.lastY = event.clientY;
    if (!press.active) {
      const movedX = event.clientX - press.startX;
      const movedY = event.clientY - press.startY;
      if (Math.abs(movedX) <= DRAG_THRESHOLD && Math.abs(movedY) <= DRAG_THRESHOLD) {
        return;
      }
      window.clearTimeout(press.timer);
      press.active = true;
      panRef.current = {
        pointerId: press.pointerId,
        startX: press.startX,
        startY: press.startY,
        baseX: press.baseX,
        baseY: press.baseY,
      };
      setPanning(true);
    }
    const pan = panRef.current;
    if (!pan) return;
    applyView({
      ...viewRef.current,
      x: pan.baseX + (event.clientX - pan.startX),
      y: pan.baseY + (event.clientY - pan.startY),
    });
  };

  const handleStagePointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.target === event.currentTarget) {
      if (!embedded && pointersRef.current.size === 0) onBackgroundTap?.();
      return;
    }
    if (event.target !== imageRef.current) return;
    startPress(event);
  };

  return (
    <div
      ref={stageRef}
      className={`image-lightbox-stage${embedded ? " image-zoom-embedded" : ""}${panning ? " is-panning" : ""}`}
      onPointerDown={handleStagePointerDown}
      onPointerMove={movePress}
      onPointerUp={endPress}
      onPointerCancel={endPress}
    >
      <div
        className="image-lightbox-frame"
        style={{
          width: frame ? `${frame.width}px` : undefined,
          height: frame ? `${frame.height}px` : undefined,
          visibility: frame && css ? "visible" : "hidden",
          transform: `translate3d(${view.x}px, ${view.y}px, 0)`,
        }}
      >
        <img
          ref={imageRef}
          className="image-lightbox-image"
          src={src}
          alt={alt}
          draggable={false}
          style={
            css
              ? {
                  width: `${css.width}px`,
                  height: `${css.height}px`,
                  transform: `translate(-50%, -50%) scale(${visualScale})`,
                }
              : undefined
          }
          onLoad={readNatural}
          onError={onError}
          onDragStart={(event) => event.preventDefault()}
        />
      </div>
    </div>
  );
}

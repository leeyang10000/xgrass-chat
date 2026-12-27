import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { createPortal } from "react-dom";
import { X } from "lucide-react";
import {
  cssPixelSize,
  fittedImageSize,
  stageContentSize,
  zoomFromWheelDelta,
} from "../lib/imageLightbox";
import { useLocale } from "../lib/locale";
import { dialogPortalTarget, useDialogChrome } from "../lib/useDialogChrome";

/** Hold this long and the image arms for panning even without movement. */
const LONG_PRESS_MS = 350;
/** Movement beyond this many pixels starts panning immediately. */
const DRAG_THRESHOLD = 3;

type View = { zoom: number; x: number; y: number };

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

/**
 * Full-screen image preview matching the harness chat lightbox — a dimmed
 * backdrop with a contained, rounded image and a circular close button.
 * Wheel zooms between 0.5× and 4× with a GPU scale of the source-sized
 * bitmap so motion follows the trackpad; dragging (or holding ~350ms) pans.
 * Esc, the backdrop, and the close button all dismiss it, and focus returns
 * to the opener on unmount.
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
  const [view, setView] = useState<View>({ zoom: 1, x: 0, y: 0 });
  const [panning, setPanning] = useState(false);
  const [natural, setNatural] = useState<{ w: number; h: number } | null>(null);
  const [stage, setStage] = useState<{ w: number; h: number }>({ w: 0, h: 0 });
  const viewRef = useRef(view);
  viewRef.current = view;
  const closeRef = useRef<HTMLButtonElement>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const imageRef = useRef<HTMLImageElement>(null);
  const restoreRef = useRef<HTMLElement | null>(null);
  const pressRef = useRef<Press | null>(null);
  const panRef = useRef<Pan | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  const dpr =
    typeof window === "undefined" ? 1 : window.devicePixelRatio || 1;
  const css = natural ? cssPixelSize(natural.w, natural.h, dpr) : null;
  const frame = useMemo(() => {
    const size = natural ? cssPixelSize(natural.w, natural.h, dpr) : null;
    return size ? fittedImageSize(size.width, size.height, stage.w, stage.h, 1) : null;
  }, [dpr, natural, stage.h, stage.w]);
  const fitScale = css && frame ? frame.width / css.width : 1;
  const visualScale = fitScale * view.zoom;

  const readNatural = () => {
    const img = imageRef.current;
    if (!img || img.naturalWidth <= 0 || img.naturalHeight <= 0) return;
    setNatural({ w: img.naturalWidth, h: img.naturalHeight });
  };

  // A new image starts fitted and centred. Cached images already have
  // naturalWidth, so read it in the same layout pass instead of clearing
  // then waiting for onLoad.
  useLayoutEffect(() => {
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
      const next = stageContentSize(stageEl);
      setStage((current) =>
        current.w === next.width && current.h === next.height
          ? current
          : { w: next.width, h: next.height },
      );
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(stageEl);
    return () => observer.disconnect();
  }, []);

  // Drop a pending hold when the preview closes before the timer fires.
  useEffect(
    () => () => {
      if (pressRef.current) window.clearTimeout(pressRef.current.timer);
    },
    [],
  );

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

  // Lock the page behind the lightbox while it is open.
  useEffect(() => {
    const previous = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    return () => {
      document.body.style.overflow = previous;
    };
  }, []);

  // A native listener is required to preventDefault the wheel so the page does
  // not scroll behind the lightbox.
  useEffect(() => {
    const stage = stageRef.current;
    if (!stage) return;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      const current = viewRef.current;
      const next = zoomFromWheelDelta(current.zoom, event.deltaY, event.deltaMode);
      if (next === current.zoom) return;
      // Keep the point under the cursor still while the scale changes.
      const rect = stage.getBoundingClientRect();
      const offsetX = event.clientX - (rect.left + rect.width / 2);
      const offsetY = event.clientY - (rect.top + rect.height / 2);
      const ratio = next / current.zoom;
      const x = current.x + (1 - ratio) * (offsetX - current.x);
      const y = current.y + (1 - ratio) * (offsetY - current.y);
      setView({ zoom: next, x, y });
    };
    stage.addEventListener("wheel", onWheel, { passive: false });
    return () => stage.removeEventListener("wheel", onWheel);
  }, []);

  const endPress = (event: ReactPointerEvent<HTMLDivElement>) => {
    const press = pressRef.current;
    if (press) window.clearTimeout(press.timer);
    pressRef.current = null;
    panRef.current = null;
    setPanning(false);
    const stage = stageRef.current;
    if (stage?.hasPointerCapture(event.pointerId)) {
      stage.releasePointerCapture(event.pointerId);
    }
  };

  const startPress = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 || !stageRef.current) return;
    event.preventDefault();
    const pointerId = event.pointerId;
    try {
      // Capture on the stage so fast drags keep panning even off the image.
      stageRef.current.setPointerCapture(pointerId);
    } catch {
      // Pointer capture is best effort; the handlers still see local moves.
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
    const press = pressRef.current;
    if (!press || press.pointerId !== event.pointerId) return;
    press.lastX = event.clientX;
    press.lastY = event.clientY;
    if (!press.active) {
      // Dragging should always pan: enter pan mode as soon as the pointer moves.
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
    setView((current) => ({
      ...current,
      x: pan.baseX + (event.clientX - pan.startX),
      y: pan.baseY + (event.clientY - pan.startY),
    }));
  };

  const handleStagePointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.target === event.currentTarget) {
      onClose();
      return;
    }
    if (event.target !== imageRef.current) return;
    startPress(event);
  };

  return createPortal(
    <div
      className={`image-lightbox${panning ? " is-panning" : ""}`}
      role="dialog"
      aria-modal="true"
      aria-label={alt || t("image.preview")}
    >
      <div
        ref={stageRef}
        className="image-lightbox-stage"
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
            onDragStart={(event) => event.preventDefault()}
          />
        </div>
      </div>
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

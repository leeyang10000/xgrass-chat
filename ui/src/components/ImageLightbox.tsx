import {
  useEffect,
  useRef,
  useState,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
  type SyntheticEvent,
} from "react";
import { X, ZoomIn, ZoomOut } from "lucide-react";
import { useLocale } from "../lib/locale";

const MIN_ZOOM = 0.5;
const MAX_ZOOM = 4;
const ZOOM_STEP = 0.25;
/** Each wheel notch multiplies the zoom by this factor, as in ai-mate. */
const WHEEL_FACTOR = 1.15;
/** Breathing room around the image so the controls never cover it. */
const VIEWPORT_PADDING = 40;

function clampZoom(value: number): number {
  return Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, Math.round(value * 100) / 100));
}

/**
 * Full-screen image lightbox: a dim backdrop with the image centred and
 * contained. Wheel or the top-right buttons zoom; a zoomed image can be panned
 * by dragging. Esc, the backdrop, and the close button all dismiss it.
 */
export function ImageLightbox({
  src,
  alt = "",
  caption,
  onClose,
}: {
  src: string;
  alt?: string;
  caption?: string;
  onClose: () => void;
}) {
  const { t } = useLocale();
  const [zoom, setZoom] = useState(1);
  const [natural, setNatural] = useState<{ width: number; height: number } | null>(null);
  const [viewport, setViewport] = useState(() => ({
    width: typeof window === "undefined" ? 1 : window.innerWidth,
    height: typeof window === "undefined" ? 1 : window.innerHeight,
  }));
  const [panning, setPanning] = useState(false);
  const paneRef = useRef<HTMLDivElement>(null);
  const panRef = useRef<{ x: number; y: number; left: number; top: number } | null>(null);
  /** The browser also fires a click after a drag; don't let it close the view. */
  const movedRef = useRef(false);

  // A new image resets the zoom, measured size, and scroll position.
  useEffect(() => {
    setZoom(1);
    setNatural(null);
    const pane = paneRef.current;
    if (pane) {
      pane.scrollTop = 0;
      pane.scrollLeft = 0;
    }
  }, [src]);

  useEffect(() => {
    const measure = () =>
      setViewport({ width: window.innerWidth, height: window.innerHeight });
    measure();
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  }, []);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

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
    const pane = paneRef.current;
    if (!pane) return;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      const factor = event.deltaY < 0 ? WHEEL_FACTOR : 1 / WHEEL_FACTOR;
      setZoom((current) => clampZoom(current * factor));
    };
    pane.addEventListener("wheel", onWheel, { passive: false });
    return () => pane.removeEventListener("wheel", onWheel);
  }, []);

  // Zooming back out cannot overflow, so recentre the pane.
  useEffect(() => {
    if (zoom > 1) return;
    const pane = paneRef.current;
    if (!pane) return;
    pane.scrollTop = 0;
    pane.scrollLeft = 0;
  }, [zoom]);

  const availableWidth = Math.max(1, viewport.width - VIEWPORT_PADDING * 2);
  const availableHeight = Math.max(1, viewport.height - VIEWPORT_PADDING * 2);
  const fitted = natural
    ? Math.min(1, availableWidth / natural.width, availableHeight / natural.height)
    : 1;
  const displayWidth = natural
    ? Math.max(1, Math.round(natural.width * fitted * zoom))
    : null;
  const displayHeight = natural
    ? Math.max(1, Math.round(natural.height * fitted * zoom))
    : null;
  const canPan = zoom > 1 && natural !== null;

  const startPan = (event: ReactPointerEvent<HTMLDivElement>) => {
    const pane = paneRef.current;
    movedRef.current = false;
    if (!pane || !canPan || event.button !== 0) return;
    if (pane.scrollWidth <= pane.clientWidth && pane.scrollHeight <= pane.clientHeight) {
      return;
    }
    panRef.current = {
      x: event.clientX,
      y: event.clientY,
      left: pane.scrollLeft,
      top: pane.scrollTop,
    };
    pane.setPointerCapture(event.pointerId);
    setPanning(true);
  };

  const movePan = (event: ReactPointerEvent<HTMLDivElement>) => {
    const pane = paneRef.current;
    const start = panRef.current;
    if (!pane || !start) return;
    const dx = event.clientX - start.x;
    const dy = event.clientY - start.y;
    if (Math.abs(dx) > 3 || Math.abs(dy) > 3) movedRef.current = true;
    pane.scrollLeft = start.left - dx;
    pane.scrollTop = start.top - dy;
  };

  const endPan = (event: ReactPointerEvent<HTMLDivElement>) => {
    const pane = paneRef.current;
    if (!panRef.current) return;
    panRef.current = null;
    setPanning(false);
    if (pane?.hasPointerCapture(event.pointerId)) {
      pane.releasePointerCapture(event.pointerId);
    }
  };

  const closeOnBackdrop = (event: ReactMouseEvent<HTMLDivElement>) => {
    if (movedRef.current) {
      movedRef.current = false;
      return;
    }
    if (event.target instanceof Element && event.target.closest("img")) return;
    onClose();
  };

  const handleLoad = (event: SyntheticEvent<HTMLImageElement>) => {
    const image = event.currentTarget;
    if (image.naturalWidth > 1 && image.naturalHeight > 1) {
      setNatural({ width: image.naturalWidth, height: image.naturalHeight });
    }
  };

  return (
    <div
      className="image-lightbox"
      role="dialog"
      aria-modal="true"
      aria-label={alt || t("image.preview")}
    >
      <div
        ref={paneRef}
        className={`image-lightbox-pane${canPan ? (panning ? " is-panning" : " is-pannable") : ""}`}
        onClick={closeOnBackdrop}
        onPointerDown={startPan}
        onPointerMove={movePan}
        onPointerUp={endPan}
        onPointerCancel={endPan}
      >
        <div className="image-lightbox-stage">
          <img
            className="image-lightbox-image"
            src={src}
            alt={alt}
            draggable={false}
            onLoad={handleLoad}
            style={
              displayWidth !== null && displayHeight !== null
                ? { width: `${displayWidth}px`, height: `${displayHeight}px` }
                : undefined
            }
          />
        </div>
      </div>

      <div className="image-lightbox-controls">
        <button
          type="button"
          title={t("image.zoomOut")}
          aria-label={t("image.zoomOut")}
          disabled={zoom <= MIN_ZOOM}
          onClick={() => setZoom((current) => clampZoom(current - ZOOM_STEP))}
        >
          <ZoomOut size={14} strokeWidth={1.9} aria-hidden="true" />
        </button>
        <button
          type="button"
          className="image-lightbox-zoom"
          title={t("image.zoomActual")}
          aria-label={t("image.zoomActual")}
          onClick={() => setZoom(1)}
        >
          {Math.round(zoom * 100)}%
        </button>
        <button
          type="button"
          title={t("image.zoomIn")}
          aria-label={t("image.zoomIn")}
          disabled={zoom >= MAX_ZOOM}
          onClick={() => setZoom((current) => clampZoom(current + ZOOM_STEP))}
        >
          <ZoomIn size={14} strokeWidth={1.9} aria-hidden="true" />
        </button>
        <span className="image-lightbox-rule" aria-hidden="true" />
        <button
          type="button"
          title={t("common.close")}
          aria-label={t("common.close")}
          onClick={onClose}
        >
          <X size={15} strokeWidth={1.9} aria-hidden="true" />
        </button>
      </div>

      {caption ? (
        <div className="image-lightbox-caption" title={caption}>
          {caption}
        </div>
      ) : null}
    </div>
  );
}

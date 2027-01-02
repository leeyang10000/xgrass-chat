import { memo, useCallback, useEffect, useRef, useState } from "react";
import type { RefObject } from "react";
import type { PDFDocumentProxy, PDFPageProxy } from "pdfjs-dist";
import { useLocale } from "../../lib/locale";
import { LinesSkeleton, PreviewSkeleton } from "../../lib/skeleton";

/** Render at most this many pages; a giant PDF stays responsive. */
const MAX_PAGES = 300;
/** CSS pixels per PDF point before the device-pixel-ratio multiplier. */
const BASE_SCALE = 1.35;
/** Thumbnail rail previews are rasterized at this fraction of page points. */
const THUMB_SCALE = 0.18;
/** Keep mirrored canvases below this backing-store size to bound memory. */
const MAX_CANVAS_PIXELS = 16_000_000;
const MAX_THUMB_PIXELS = 2_000_000;
/** The narrow center band whose page counts as "current" while scrolling. */
const ACTIVE_ROOT_MARGIN = "-45% 0px -45% 0px";

type OutlineItem = Awaited<ReturnType<PDFDocumentProxy["getOutline"]>>[number];
type OutlineDest = OutlineItem["dest"];
type OutlineRef = { num: number; gen: number };

/** Viewport at `scale`, multiplied for the device pixel ratio and capped so
 * that the backing canvas cannot grow without bound. */
function deviceViewport(page: PDFPageProxy, scale: number, ratio: number, maxPixels: number) {
  const base = page.getViewport({ scale });
  const cap = Math.min(
    1,
    Math.sqrt(maxPixels / Math.max(1, base.width * base.height * ratio * ratio)),
  );
  return page.getViewport({ scale: scale * ratio * cap });
}

/** Resolve an outline destination to a 1-based page number, if it points at one. */
async function destinationPage(doc: PDFDocumentProxy, dest: OutlineDest): Promise<number | null> {
  if (!dest) return null;
  const explicit = Array.isArray(dest) ? dest : await doc.getDestination(dest);
  if (!explicit || explicit.length === 0) return null;
  const first: unknown = explicit[0];
  if (typeof first === "number" && Number.isFinite(first)) return first + 1;
  if (first && typeof first === "object" && typeof (first as OutlineRef).num === "number") {
    const index = await doc.getPageIndex(first as OutlineRef);
    return index + 1;
  }
  return null;
}

function PdfPageView({
  doc,
  pageNumber,
  rootRef,
  onActive,
}: {
  doc: PDFDocumentProxy;
  pageNumber: number;
  rootRef: RefObject<HTMLDivElement | null>;
  onActive: (pageNumber: number) => void;
}) {
  const { t } = useLocale();
  const hostRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const naturalSize = useRef<{ width: number; height: number } | null>(null);
  const [visible, setVisible] = useState(pageNumber <= 2);
  const [error, setError] = useState("");

  useEffect(() => {
    const host = hostRef.current;
    if (!host || typeof IntersectionObserver === "undefined") {
      setVisible(true);
      return;
    }
    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting) {
            setVisible(true);
            observer.disconnect();
          }
        }
      },
      { rootMargin: "600px 0px" },
    );
    observer.observe(host);
    return () => observer.disconnect();
  }, []);

  // The canvas is rasterized at the device ratio, then sized down in CSS so
  // that it always fits the page column without distorting its aspect ratio.
  const fitCanvas = useCallback(() => {
    const host = hostRef.current;
    const canvas = canvasRef.current;
    const size = naturalSize.current;
    if (!host || !canvas || !size) return;
    if (!(host.clientWidth > 0)) return;
    const width = Math.min(size.width, host.clientWidth);
    canvas.style.width = `${width}px`;
    canvas.style.height = `${width * (size.height / size.width)}px`;
  }, []);

  useEffect(() => {
    const host = hostRef.current;
    if (!host || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => fitCanvas());
    observer.observe(host);
    return () => observer.disconnect();
  }, [fitCanvas]);

  useEffect(() => {
    if (!visible) return;
    const canvas = canvasRef.current;
    if (!canvas) return;
    let cancelled = false;
    let renderTask: { cancel: () => void; promise: Promise<unknown> } | null = null;
    setError("");
    void doc
      .getPage(pageNumber)
      .then((page) => {
        if (cancelled) return;
        const ratio = Math.min(window.devicePixelRatio || 1, 2);
        const viewport = deviceViewport(page, BASE_SCALE, ratio, MAX_CANVAS_PIXELS);
        canvas.width = Math.max(1, Math.floor(viewport.width));
        canvas.height = Math.max(1, Math.floor(viewport.height));
        naturalSize.current = {
          width: viewport.width / ratio,
          height: viewport.height / ratio,
        };
        fitCanvas();
        renderTask = page.render({ canvas, viewport });
        return renderTask.promise;
      })
      .catch((reason: unknown) => {
        if (cancelled) return;
        const name = (reason as { name?: string })?.name;
        if (name === "RenderingCancelledException") return;
        setError((reason as Error)?.message || String(reason));
      });
    return () => {
      cancelled = true;
      renderTask?.cancel();
    };
  }, [doc, pageNumber, visible, fitCanvas]);

  useEffect(() => {
    const host = hostRef.current;
    if (!host || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting) onActive(pageNumber);
        }
      },
      { root: rootRef.current, rootMargin: ACTIVE_ROOT_MARGIN },
    );
    observer.observe(host);
    return () => observer.disconnect();
  }, [onActive, pageNumber, rootRef]);

  return (
    <div ref={hostRef} className="attachment-preview-pdf-page" data-page={pageNumber}>
      <canvas ref={canvasRef} aria-label={t("attachment.page", { page: pageNumber })} />
      <span className="attachment-preview-page-number">
        {t("attachment.page", { page: pageNumber })}
      </span>
      {error ? <span className="attachment-preview-page-error">{error}</span> : null}
    </div>
  );
}

const PdfPage = memo(PdfPageView);

function PdfThumbView({
  doc,
  pageNumber,
  active,
  onSelect,
}: {
  doc: PDFDocumentProxy;
  pageNumber: number;
  active: boolean;
  onSelect: (pageNumber: number) => void;
}) {
  const { t } = useLocale();
  const hostRef = useRef<HTMLButtonElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [visible, setVisible] = useState(pageNumber <= 4);

  useEffect(() => {
    const host = hostRef.current;
    if (!host || typeof IntersectionObserver === "undefined") {
      setVisible(true);
      return;
    }
    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting) {
            setVisible(true);
            observer.disconnect();
          }
        }
      },
      { rootMargin: "300px 0px" },
    );
    observer.observe(host);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (!visible) return;
    const canvas = canvasRef.current;
    if (!canvas) return;
    let cancelled = false;
    let renderTask: { cancel: () => void; promise: Promise<unknown> } | null = null;
    void doc
      .getPage(pageNumber)
      .then((page) => {
        if (cancelled) return;
        const ratio = Math.min(window.devicePixelRatio || 1, 2);
        const viewport = deviceViewport(page, THUMB_SCALE, ratio, MAX_THUMB_PIXELS);
        canvas.width = Math.max(1, Math.floor(viewport.width));
        canvas.height = Math.max(1, Math.floor(viewport.height));
        canvas.style.width = `${viewport.width / ratio}px`;
        renderTask = page.render({ canvas, viewport });
        return renderTask.promise;
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      renderTask?.cancel();
    };
  }, [doc, pageNumber, visible]);

  // Keep the current page visible in the rail as the main pane scrolls.
  useEffect(() => {
    if (active) hostRef.current?.scrollIntoView({ block: "nearest" });
  }, [active]);

  return (
    <button
      ref={hostRef}
      type="button"
      className="attachment-preview-pdf-thumb"
      data-active={active}
      aria-current={active ? "page" : undefined}
      aria-label={t("attachment.page", { page: pageNumber })}
      onClick={() => onSelect(pageNumber)}
    >
      <canvas ref={canvasRef} aria-hidden="true" />
      <span className="attachment-preview-page-number">
        {t("attachment.page", { page: pageNumber })}
      </span>
    </button>
  );
}

const PdfThumb = memo(PdfThumbView);

function OutlineList({
  items,
  depth,
  onSelect,
}: {
  items: OutlineItem[];
  depth: number;
  onSelect: (dest: OutlineDest) => void;
}) {
  return (
    <ul className="attachment-preview-pdf-outline">
      {items.map((item, index) => (
        <li key={index}>
          {item.dest ? (
            <button
              type="button"
              className="attachment-preview-pdf-outline-item"
              style={{ paddingLeft: `${6 + depth * 12}px` }}
              title={item.title}
              onClick={() => onSelect(item.dest)}
            >
              {item.title}
            </button>
          ) : (
            <span
              className="attachment-preview-pdf-outline-item"
              style={{ paddingLeft: `${6 + depth * 12}px` }}
            >
              {item.title}
            </span>
          )}
          {item.items?.length ? (
            <OutlineList
              items={item.items as OutlineItem[]}
              depth={depth + 1}
              onSelect={onSelect}
            />
          ) : null}
        </li>
      ))}
    </ul>
  );
}

/**
 * PDF.js viewer: a thumbnail/outline rail beside a scrollable page column.
 * Pages and thumbnails below the fold render when they approach the viewport,
 * so opening a large document does not rasterize it all at once.
 */
export function PdfPreview({ bytes }: { bytes: ArrayBuffer }) {
  const { t } = useLocale();
  const [doc, setDoc] = useState<PDFDocumentProxy | null>(null);
  const [error, setError] = useState("");
  const [mode, setMode] = useState<"thumbs" | "outline">("thumbs");
  const [outline, setOutline] = useState<OutlineItem[] | null>(null);
  const [activePage, setActivePage] = useState(1);
  const pagesRef = useRef<HTMLDivElement>(null);
  const visiblePages = doc ? Math.min(doc.numPages, MAX_PAGES) : 0;

  useEffect(() => {
    let cancelled = false;
    let loading: { destroy: () => Promise<void> } | null = null;
    // pdf.js transfers `data` to the worker (detaching it). Copy first so
    // Strict Mode remounts, or a later parser, still see an intact buffer.
    const data = bytes.slice(0);
    setDoc(null);
    setError("");
    void (async () => {
      try {
        const pdfjs = await import("pdfjs-dist");
        const worker = await import("pdfjs-dist/build/pdf.worker.min.mjs?url");
        pdfjs.GlobalWorkerOptions.workerSrc = worker.default;
        const task = pdfjs.getDocument({ data });
        loading = task;
        if (cancelled) {
          void task.destroy();
          return;
        }
        const next = await task.promise;
        if (cancelled) return;
        setDoc(next);
      } catch (reason) {
        if (!cancelled) setError((reason as Error)?.message || String(reason));
      }
    })();
    return () => {
      cancelled = true;
      void loading?.destroy();
    };
  }, [bytes]);

  useEffect(() => {
    setActivePage(1);
  }, [doc]);

  useEffect(() => {
    setOutline(null);
    if (!doc) return;
    let cancelled = false;
    // Only trust the document's own bookmarks; never guess an outline.
    void doc
      .getOutline()
      .then((next) => {
        if (!cancelled) setOutline(next ?? []);
      })
      .catch(() => {
        if (!cancelled) setOutline([]);
      });
    return () => {
      cancelled = true;
    };
  }, [doc]);

  const scrollToPage = useCallback((pageNumber: number) => {
    pagesRef.current
      ?.querySelector<HTMLElement>(`[data-page="${pageNumber}"]`)
      ?.scrollIntoView({ block: "start", behavior: "smooth" });
  }, []);

  const handleActive = useCallback((pageNumber: number) => setActivePage(pageNumber), []);

  const handleOutline = useCallback(
    (dest: OutlineDest) => {
      if (!doc) return;
      void destinationPage(doc, dest)
        .then((page) => {
          if (!page) return;
          scrollToPage(Math.min(page, visiblePages || page));
        })
        .catch(() => {});
    },
    [doc, visiblePages, scrollToPage],
  );

  if (error) {
    return <div className="attachment-preview-note">{error}</div>;
  }
  if (!doc) {
    return <PreviewSkeleton label={t("attachment.loading")} />;
  }
  return (
    <div className="attachment-preview-pdf">
      <aside className="attachment-preview-pdf-rail">
        <div className="attachment-preview-pdf-tabs">
          <button
            type="button"
            className="attachment-preview-pdf-tab"
            aria-pressed={mode === "thumbs"}
            onClick={() => setMode("thumbs")}
          >
            {t("attachment.pdfThumbs")}
          </button>
          <button
            type="button"
            className="attachment-preview-pdf-tab"
            aria-pressed={mode === "outline"}
            onClick={() => setMode("outline")}
          >
            {t("attachment.pdfOutline")}
          </button>
        </div>
        <div className="attachment-preview-pdf-rail-scroll">
          {mode === "thumbs" ? (
            <div className="attachment-preview-pdf-thumbs">
              {Array.from({ length: visiblePages }, (_, index) => (
                <PdfThumb
                  key={index + 1}
                  doc={doc}
                  pageNumber={index + 1}
                  active={activePage === index + 1}
                  onSelect={scrollToPage}
                />
              ))}
            </div>
          ) : outline === null ? (
            <LinesSkeleton label={t("attachment.loading")} lines={5} />
          ) : outline.length > 0 ? (
            <OutlineList items={outline} depth={0} onSelect={handleOutline} />
          ) : (
            <div className="attachment-preview-pdf-empty">{t("attachment.pdfNoOutline")}</div>
          )}
        </div>
      </aside>
      <div className="attachment-preview-pdf-pages" ref={pagesRef}>
        {Array.from({ length: visiblePages }, (_, index) => (
          <PdfPage
            key={index + 1}
            doc={doc}
            pageNumber={index + 1}
            rootRef={pagesRef}
            onActive={handleActive}
          />
        ))}
        {doc.numPages > MAX_PAGES ? (
          <div className="attachment-preview-note">
            {t("attachment.pdfCapped", { shown: MAX_PAGES, total: doc.numPages })}
          </div>
        ) : null}
      </div>
    </div>
  );
}

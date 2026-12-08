import { useEffect, useRef, useState } from "react";
import type { PDFDocumentProxy } from "pdfjs-dist";
import { useLocale } from "../../lib/locale";

/** Render at most this many pages; a giant PDF stays responsive. */
const MAX_PAGES = 300;
/** CSS pixels per PDF point before the device-pixel-ratio multiplier. */
const BASE_SCALE = 1.35;
/** Keep mirrored canvases below this backing-store size to bound memory. */
const MAX_CANVAS_PIXELS = 16_000_000;

function PdfPage({ doc, pageNumber }: { doc: PDFDocumentProxy; pageNumber: number }) {
  const { t } = useLocale();
  const hostRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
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
        const base = page.getViewport({ scale: BASE_SCALE });
        const cap = Math.min(
          1,
          Math.sqrt(MAX_CANVAS_PIXELS / Math.max(1, base.width * base.height * ratio * ratio)),
        );
        const viewport = page.getViewport({ scale: BASE_SCALE * ratio * cap });
        canvas.width = Math.max(1, Math.floor(viewport.width));
        canvas.height = Math.max(1, Math.floor(viewport.height));
        canvas.style.width = `${viewport.width / ratio}px`;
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
  }, [doc, pageNumber, visible]);

  return (
    <div ref={hostRef} className="attachment-preview-pdf-page">
      <canvas ref={canvasRef} aria-label={t("attachment.page", { page: pageNumber })} />
      <span className="attachment-preview-page-number">
        {t("attachment.page", { page: pageNumber })}
      </span>
      {error ? <span className="attachment-preview-page-error">{error}</span> : null}
    </div>
  );
}

/**
 * PDF.js viewer: every page is a canvas inside the scrollable overlay body.
 * Pages below the fold render when they approach the viewport, so opening a
 * large document does not rasterize it all at once.
 */
export function PdfPreview({ bytes }: { bytes: ArrayBuffer }) {
  const { t } = useLocale();
  const [doc, setDoc] = useState<PDFDocumentProxy | null>(null);
  const [error, setError] = useState("");
  const visiblePages = doc ? Math.min(doc.numPages, MAX_PAGES) : 0;

  useEffect(() => {
    let cancelled = false;
    let loading: { destroy: () => Promise<void> } | null = null;
    setDoc(null);
    setError("");
    void (async () => {
      try {
        const pdfjs = await import("pdfjs-dist");
        const worker = await import("pdfjs-dist/build/pdf.worker.min.mjs?url");
        pdfjs.GlobalWorkerOptions.workerSrc = worker.default;
        const task = pdfjs.getDocument({ data: new Uint8Array(bytes) });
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

  if (error) {
    return <div className="attachment-preview-note">{error}</div>;
  }
  if (!doc) {
    return <div className="attachment-preview-note">{t("attachment.loading")}</div>;
  }
  return (
    <div className="attachment-preview-pdf">
      {Array.from({ length: visiblePages }, (_, index) => (
        <PdfPage key={index + 1} doc={doc} pageNumber={index + 1} />
      ))}
      {doc.numPages > MAX_PAGES ? (
        <div className="attachment-preview-note">
          {t("attachment.pdfCapped", { shown: MAX_PAGES, total: doc.numPages })}
        </div>
      ) : null}
    </div>
  );
}

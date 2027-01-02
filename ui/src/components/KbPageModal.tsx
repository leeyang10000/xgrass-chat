import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { FileText, X } from "lucide-react";
import { useLocale } from "../lib/locale";
import { LinesSkeleton } from "../lib/skeleton";
import {
  dialogPortalTarget,
  useDialogChrome,
  useEscapeLayer,
} from "../lib/useDialogChrome";
import { snippetRange } from "../citations";
import { transport } from "../transport";
import type { KbPage } from "../types";
import css from "./KbPageModal.module.css";

/** Read-only text peek at one cited knowledge-base page. */
export function KbPageModal({
  docId,
  pageNo,
  snippet,
  onClose,
}: {
  docId: string;
  pageNo: number;
  snippet?: string;
  onClose: () => void;
}) {
  const { t } = useLocale();
  useDialogChrome(true);
  const [data, setData] = useState<KbPage | null>(null);
  const [error, setError] = useState("");
  const closeRef = useRef<HTMLButtonElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  const markRef = useRef<HTMLElement>(null);
  const restoreRef = useRef<HTMLElement | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  useEscapeLayer(true, () => onCloseRef.current());

  useEffect(() => {
    let disposed = false;
    setData(null);
    setError("");
    transport
      .kbPage({ docId, page: pageNo })
      .then((value) => {
        if (!disposed) setData(value);
      })
      .catch((reason: unknown) => {
        if (disposed) return;
        setError(reason instanceof Error ? reason.message : String(reason));
      });
    return () => {
      disposed = true;
    };
  }, [docId, pageNo]);

  useEffect(() => {
    restoreRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    closeRef.current?.focus();
    const onKeyDown = (event: KeyboardEvent) => {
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

  const range = useMemo(
    () => (data ? snippetRange(data.text, snippet) : null),
    [data, snippet],
  );

  useEffect(() => {
    if (!data) return;
    if (markRef.current) markRef.current.scrollIntoView({ block: "center" });
    else if (bodyRef.current) bodyRef.current.scrollTop = 0;
  }, [data, range]);

  const title = data?.filename || docId;
  const section = data?.titlePath?.length ? data.titlePath.join(" / ") : "";

  return createPortal(
    <div
      className={css.backdrop}
      role="dialog"
      aria-modal="true"
      aria-label={t("citation.reader")}
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div className={css.modal}>
        <header className={css.header}>
          <FileText className={css.headerIcon} size={16} strokeWidth={1.75} aria-hidden="true" />
          <div className={css.heading}>
            <div className={css.title} title={title}>
              {title}
            </div>
            <div className={css.meta}>
              <span className={css.pageTag}>{t("citation.page", { n: pageNo })}</span>
              {section ? <span className={css.section}>{section}</span> : null}
            </div>
          </div>
          <button
            ref={closeRef}
            type="button"
            className={css.close}
            title={t("common.close")}
            aria-label={t("common.close")}
            onClick={onClose}
          >
            <X size={16} strokeWidth={1.9} aria-hidden="true" />
          </button>
        </header>
        <div ref={bodyRef} className={css.body}>
          {error ? (
            <p className={css.error}>{error || t("citation.loadFailed")}</p>
          ) : !data ? (
            <LinesSkeleton label={t("citation.loading")} lines={8} />
          ) : (
            <p className={css.text}>
              {range ? (
                <>
                  {data.text.slice(0, range.start)}
                  <mark ref={markRef} className={css.hit}>
                    {data.text.slice(range.start, range.end)}
                  </mark>
                  {data.text.slice(range.end)}
                </>
              ) : (
                data.text
              )}
            </p>
          )}
        </div>
      </div>
    </div>,
    dialogPortalTarget(),
  );
}

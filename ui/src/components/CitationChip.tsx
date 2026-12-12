import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  BookOpen,
  Copy,
  ExternalLink,
  FileText,
  Globe,
  MoreVertical,
} from "lucide-react";
import {
  citationHost,
  citationLabel,
  citationTitle,
  groupCitationsByHost,
} from "../citations";
import { copyText } from "../clipboard";
import { useLocale } from "../lib/locale";
import { transport } from "../transport";
import type { Citation } from "../types";
import { KbPageModal } from "./KbPageModal";
import css from "./CitationChip.module.css";

const PANEL_GAP = 6;
const VIEWPORT_PAD = 8;

/** Host that shares a stacking context with the composer, so z-index: 2
 *  actually sits under the input. `document.body` would paint above it. */
function panelHost(): HTMLElement {
  return document.querySelector(".app") ?? document.body;
}

function Favicon({ citation, className }: { citation: Citation; className: string }) {
  const domain = citationHost(citation);
  const [failed, setFailed] = useState(false);
  if (citation.kind === "kb") {
    return (
      <span className={`${className} ${css.faviconFallback}`} aria-hidden="true">
        <FileText size={12} strokeWidth={1.75} />
      </span>
    );
  }
  if (!domain || failed) {
    // Keep the logo slot: a missing or blocked favicon gets a globe instead of
    // collapsing the chip.
    return (
      <span className={`${className} ${css.faviconFallback}`} aria-hidden="true">
        <Globe size={12} strokeWidth={1.75} />
      </span>
    );
  }
  return (
    <img
      src={`https://www.google.com/s2/favicons?sz=32&domain=${encodeURIComponent(domain)}`}
      alt=""
      className={className}
      loading="lazy"
      referrerPolicy="no-referrer"
      onError={() => setFailed(true)}
    />
  );
}

/** 56px page image, or a document-cover tile for knowledge-base pages. */
function Thumbnail({ citation }: { citation: Citation }) {
  const image = (citation.image || "").trim();
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    setFailed(false);
  }, [image]);
  if (citation.kind === "kb") {
    return (
      <span className={`${css.thumb} ${css.thumbPlaceholder}`} aria-hidden="true">
        <FileText size={22} strokeWidth={1.5} />
      </span>
    );
  }
  if (!image || failed) return null;
  return (
    <img
      src={image}
      alt=""
      className={css.thumb}
      loading="lazy"
      referrerPolicy="no-referrer"
      onError={() => setFailed(true)}
    />
  );
}

function CitationCard({
  citation,
  onPicked,
  onOpenKb,
}: {
  citation: Citation;
  onPicked: () => void;
  onOpenKb: (citation: Citation) => void;
}) {
  const { t } = useLocale();
  const isKb = citation.kind === "kb";
  const site = isKb
    ? (citation.filename || citation.title || "").trim()
    : (citation.siteName || "").trim() || citationHost(citation);
  const title = citationTitle(citation);
  const rawTitle = (citation.title || "").trim();
  const showTitle = Boolean(title) && title !== site && (isKb || Boolean(rawTitle));
  const snippet = (citation.snippet || "").trim();
  const [menuOpen, setMenuOpen] = useState(false);
  const cardRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!menuOpen) return;
    const onPointer = (event: MouseEvent) => {
      if (!cardRef.current?.contains(event.target as Node)) setMenuOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setMenuOpen(false);
    };
    document.addEventListener("mousedown", onPointer);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onPointer);
      document.removeEventListener("keydown", onKey);
    };
  }, [menuOpen]);

  const open = () => {
    onPicked();
    if (isKb) {
      if (citation.docId && citation.pageNo) onOpenKb(citation);
      return;
    }
    if (citation.url) void transport.openUrl(citation.url).catch(() => {});
  };

  const openReader = () => {
    setMenuOpen(false);
    onPicked();
    onOpenKb(citation);
  };

  const openBrowser = () => {
    setMenuOpen(false);
    onPicked();
    if (citation.url) void transport.openUrl(citation.url).catch(() => {});
  };

  const copy = (value: string) => {
    setMenuOpen(false);
    if (value) void copyText(value);
  };

  const canOpenReader = Boolean(citation.docId && citation.pageNo);

  return (
    <div ref={cardRef} className={css.card}>
      <button
        type="button"
        className={css.cardMain}
        onClick={(event) => {
          event.preventDefault();
          event.stopPropagation();
          open();
        }}
      >
        <span className={css.cardHeader}>
          <Favicon citation={citation} className={css.cardFavicon} />
          <span className={css.cardSite}>{site || citationLabel(citation)}</span>
        </span>
        <span className={css.cardBody}>
          <span className={css.cardText}>
            {showTitle ? <span className={css.rowTitle}>{title}</span> : null}
            {snippet ? <span className={css.rowSnippet}>{snippet}</span> : null}
          </span>
          <Thumbnail citation={citation} />
        </span>
      </button>
      <button
        type="button"
        className={css.kebab}
        aria-label={t("citation.more")}
        aria-haspopup="menu"
        aria-expanded={menuOpen}
        onClick={(event) => {
          event.preventDefault();
          event.stopPropagation();
          setMenuOpen((value) => !value);
        }}
      >
        <MoreVertical size={15} strokeWidth={1.9} aria-hidden="true" />
      </button>
      {menuOpen ? (
        <span className={css.menu} role="menu">
          {isKb ? (
            <>
              <button
                type="button"
                role="menuitem"
                className={css.menuItem}
                disabled={!canOpenReader}
                onClick={openReader}
              >
                <BookOpen size={13} strokeWidth={1.75} aria-hidden="true" />
                <span>{t("citation.openReader")}</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className={css.menuItem}
                disabled={!snippet}
                onClick={() => copy(snippet)}
              >
                <Copy size={13} strokeWidth={1.75} aria-hidden="true" />
                <span>{t("citation.copySnippet")}</span>
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                role="menuitem"
                className={css.menuItem}
                disabled={!citation.url}
                onClick={openBrowser}
              >
                <ExternalLink size={13} strokeWidth={1.75} aria-hidden="true" />
                <span>{t("citation.openBrowser")}</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className={css.menuItem}
                disabled={!citation.url}
                onClick={() => copy(citation.url || "")}
              >
                <Copy size={13} strokeWidth={1.75} aria-hidden="true" />
                <span>{t("citation.copyUrl")}</span>
              </button>
            </>
          )}
        </span>
      ) : null}
    </div>
  );
}

/** Place the measured panel below the chip when it fits, otherwise above. */
function placePanel(chip: HTMLElement, size: { width: number; height: number }) {
  const box = chip.getBoundingClientRect();
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  const width = size.width > 0 ? size.width : Math.min(360, Math.max(280, vw - 24));
  const height = size.height;
  const left = Math.min(
    Math.max(VIEWPORT_PAD, box.left),
    Math.max(VIEWPORT_PAD, vw - width - VIEWPORT_PAD),
  );
  const below = box.bottom + PANEL_GAP;
  const above = box.top - PANEL_GAP - height;
  const fitsBelow = below + height <= vh - VIEWPORT_PAD;
  const fitsAbove = above >= VIEWPORT_PAD;
  const top = fitsBelow || !fitsAbove ? below : above;
  return {
    top: Math.max(
      VIEWPORT_PAD,
      Math.min(top, Math.max(VIEWPORT_PAD, vh - height - VIEWPORT_PAD)),
    ),
    left,
  };
}

/** A chip that scrolled fully out of view (or collapsed to zero) needs no panel. */
function chipInViewport(chip: HTMLElement) {
  const box = chip.getBoundingClientRect();
  if (box.width === 0 && box.height === 0) return false;
  return (
    box.bottom > 0 &&
    box.top < window.innerHeight &&
    box.right > 0 &&
    box.left < window.innerWidth
  );
}

function CitationChipEntries({ entries }: { entries: Citation[] }) {
  const [open, setOpen] = useState(false);
  const [reader, setReader] = useState<Citation | null>(null);
  const hideTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const chipRef = useRef<HTMLSpanElement>(null);
  const panelRef = useRef<HTMLSpanElement>(null);
  const [panel, setPanel] = useState<{ top: number; left: number } | null>(null);

  const reposition = useCallback(() => {
    const chip = chipRef.current;
    if (!chip) return;
    if (!chipInViewport(chip)) {
      setOpen(false);
      return;
    }
    const rect = panelRef.current?.getBoundingClientRect();
    const next = placePanel(chip, {
      width: rect?.width ?? 0,
      height: rect?.height ?? 0,
    });
    setPanel((previous) =>
      previous &&
      Math.abs(previous.top - next.top) < 0.5 &&
      Math.abs(previous.left - next.left) < 0.5
        ? previous
        : next,
    );
  }, []);

  const show = useCallback(() => {
    if (hideTimer.current) window.clearTimeout(hideTimer.current);
    reposition();
    setOpen(true);
  }, [reposition]);

  const hide = () => {
    if (hideTimer.current) window.clearTimeout(hideTimer.current);
    hideTimer.current = setTimeout(() => {
      // Keep the panel while a kebab menu is open so choosing an action
      // is not a race with the hover delay.
      if (panelRef.current?.querySelector('[aria-expanded="true"]')) return;
      setOpen(false);
    }, 160);
  };

  // While open, follow scrolling, resizing and size changes.
  useEffect(() => {
    if (!open) return;
    reposition();
    const observer =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(() => {
            reposition();
          });
    if (observer) {
      if (chipRef.current) observer.observe(chipRef.current);
      if (panelRef.current) observer.observe(panelRef.current);
    }
    const onScroll = () => {
      reposition();
    };
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onScroll);
    return () => {
      observer?.disconnect();
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onScroll);
    };
  }, [open, reposition]);

  useEffect(
    () => () => {
      if (hideTimer.current) window.clearTimeout(hideTimer.current);
    },
    [],
  );

  // A click outside the chip and its panel, or Escape, closes it.
  useEffect(() => {
    if (!open) return;
    const onPointer = (event: MouseEvent) => {
      const target = event.target as Node | null;
      if (
        (target && chipRef.current?.contains(target)) ||
        (target && panelRef.current?.contains(target))
      ) {
        return;
      }
      setOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    document.addEventListener("mousedown", onPointer);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onPointer);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  if (entries.length === 0) return null;
  const groups = groupCitationsByHost(entries);
  const first = groups[0]?.[0];
  if (!first) return null;
  const label = citationLabel(first);
  const extra = groups.length - 1;

  return (
    <>
      <span
        ref={chipRef}
        className={css.chipWrap}
        onMouseEnter={show}
        onMouseLeave={hide}
      >
        <button
          type="button"
          className={css.chip}
          aria-label={groups.map((group) => citationLabel(group[0])).join(", ")}
          onClick={(event) => {
            event.preventDefault();
            event.stopPropagation();
            show();
          }}
        >
          <Favicon citation={first} className={css.favicon} />
          <span className={css.label}>{label}</span>
          {extra > 0 ? <span className={css.extra}>+{extra}</span> : null}
        </button>
      </span>
      {open && panel
        ? createPortal(
            <span
              ref={panelRef}
              className={css.panel}
              style={{ top: panel.top, left: panel.left }}
              onMouseEnter={show}
              onMouseLeave={hide}
            >
              <span className={css.list}>
                {entries.map((citation) => (
                  <CitationCard
                    key={`${citation.kind}-${citation.index}`}
                    citation={citation}
                    onPicked={() => setOpen(false)}
                    onOpenKb={setReader}
                  />
                ))}
              </span>
            </span>,
            panelHost(),
          )
        : null}
      {reader?.docId && reader.pageNo ? (
        <KbPageModal
          docId={reader.docId}
          page={reader.pageNo}
          snippet={reader.snippet}
          onClose={() => setReader(null)}
        />
      ) : null}
    </>
  );
}

/**
 * Sentence-end source chip: the first site plus `+N`; hover or click lists
 * every source as a source card with title, snippet and thumbnail.
 */
export function CitationChip({
  indices,
  citations,
}: {
  indices: number[];
  citations: readonly Citation[];
}) {
  const entries = indices
    .map((index) => citations.find((citation) => citation.index === index))
    .filter((citation): citation is Citation => Boolean(citation))
    .sort((left, right) => left.index - right.index);
  return <CitationChipEntries entries={entries} />;
}

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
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
  citationFaviconSrcs,
  citationHost,
  citationLabel,
  citationTitle,
} from "../citations";
import { copyText } from "../clipboard";
import { useLocale } from "../lib/locale";
import {
  citationFloatingTarget,
  useEscapeLayer,
} from "../lib/useDialogChrome";
import { transport } from "../transport";
import type { Citation } from "../types";
import { KbPageModal } from "./KbPageModal";
import css from "./CitationChip.module.css";

const PANEL_GAP = 6;
const VIEWPORT_PAD = 8;
const PANEL_WIDTH = 340;

/** Place the preview above and centered on its badge, flipping below when needed. */
export function placePanel(
  chip: HTMLElement,
  size: { width: number; height: number },
) {
  const box = chip.getBoundingClientRect();
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  const maxWidth = Math.max(240, vw - VIEWPORT_PAD * 2);
  const width =
    size.width > 0 ? Math.min(size.width, maxWidth) : Math.min(PANEL_WIDTH, maxWidth);
  const height = size.height > 0 ? size.height : 180;
  const topbar = document.querySelector<HTMLElement>(".topbar");
  const topbarBox = topbar?.getBoundingClientRect();
  const topPad =
    topbarBox && topbarBox.height > 0 && topbarBox.bottom < vh / 2
      ? topbarBox.bottom + 4
      : VIEWPORT_PAD;
  const left = Math.min(
    Math.max(VIEWPORT_PAD, box.left + box.width / 2 - width / 2),
    Math.max(VIEWPORT_PAD, vw - width - VIEWPORT_PAD),
  );
  const above = box.top - PANEL_GAP - height;
  const below = box.bottom + PANEL_GAP;
  const composer = document.querySelector<HTMLElement>(".composer-wrap");
  const composerTop = composer?.getBoundingClientRect().top;
  const bottomLimit =
    composerTop !== undefined && composerTop > 0 && composerTop < vh
      ? Math.min(vh - VIEWPORT_PAD, composerTop - PANEL_GAP)
      : vh - VIEWPORT_PAD;
  const fitsAbove = above >= topPad;
  const fitsBelow = below + height <= bottomLimit;
  let top: number;
  if (fitsAbove) top = above;
  else if (fitsBelow) top = below;
  else {
    const spaceAbove = box.top - PANEL_GAP - topPad;
    const spaceBelow = bottomLimit - box.bottom - PANEL_GAP;
    top = spaceAbove >= spaceBelow ? above : below;
  }
  top = Math.max(topPad, Math.min(top, Math.max(topPad, vh - height - VIEWPORT_PAD)));
  return { top, left, width };
}

/** A badge that scrolled fully out of view (or collapsed to zero) needs no preview. */
function anchorInViewport(anchor: HTMLElement) {
  const box = anchor.getBoundingClientRect();
  if (box.width === 0 && box.height === 0) return false;
  return (
    box.bottom > 0 &&
    box.top < window.innerHeight &&
    box.right > 0 &&
    box.left < window.innerWidth
  );
}

/** Site favicon for web sources; document glyph for knowledge-base pages. */
export function CitationSourceIcon({
  citation,
  size = 13,
}: {
  citation: Citation;
  size?: number;
}) {
  const sources = useMemo(
    () =>
      citationFaviconSrcs({
        index: citation.index,
        kind: citation.kind,
        url: citation.url,
        host: citation.host,
      }),
    [citation.index, citation.kind, citation.url, citation.host],
  );
  const [sourceIndex, setSourceIndex] = useState(0);
  useEffect(() => {
    setSourceIndex(0);
  }, [sources]);
  if (citation.kind === "kb") {
    return <FileText size={size} strokeWidth={1.75} aria-hidden="true" />;
  }
  const src = sources[sourceIndex];
  if (!src) {
    return <Globe size={size} strokeWidth={1.75} aria-hidden="true" />;
  }
  return (
    <img
      src={src}
      alt=""
      width={size}
      height={size}
      decoding="async"
      loading="lazy"
      draggable={false}
      referrerPolicy="no-referrer"
      onError={() => setSourceIndex((index) => index + 1)}
    />
  );
}

/** One source card used by the badge preview and the full results panel. */
export function CitationCard({
  citation,
  number,
  onPicked,
  onOpenKb,
}: {
  citation: Citation;
  number?: number;
  onPicked?: () => void;
  onOpenKb: (citation: Citation) => void;
}) {
  const { t } = useLocale();
  const isKb = citation.kind === "kb";
  const site = isKb
    ? (citation.filename || citation.title || "").trim()
    : (citation.siteName || "").trim() || citationHost(citation);
  const title = citationTitle(citation);
  const rawTitle = (citation.title || "").trim();
  const showTitle =
    Boolean(title) &&
    title !== site &&
    (isKb ? Boolean(citation.titlePath?.length) || Boolean(rawTitle) : Boolean(rawTitle));
  const snippet = (citation.snippet || "").trim();
  const published = (citation.published || "").trim();
  const section = (citation.titlePath ?? []).join(" / ").trim();
  const pageNo = citation.pageNo;
  const siteLabel = site || citationLabel(citation);
  const [menuOpen, setMenuOpen] = useState(false);
  const cardRef = useRef<HTMLDivElement>(null);
  const kebabRef = useRef<HTMLButtonElement>(null);
  const closeMenu = useCallback((restoreFocus = false) => {
    setMenuOpen(false);
    if (restoreFocus) {
      window.requestAnimationFrame(() => kebabRef.current?.focus());
    }
  }, []);

  useEscapeLayer(menuOpen, () => closeMenu(true));

  useEffect(() => {
    if (!menuOpen) return;
    const onPointer = (event: MouseEvent) => {
      if (!cardRef.current?.contains(event.target as Node)) setMenuOpen(false);
    };
    document.addEventListener("mousedown", onPointer);
    return () => document.removeEventListener("mousedown", onPointer);
  }, [menuOpen]);

  const open = () => {
    onPicked?.();
    if (isKb) {
      if (citation.docId && pageNo) onOpenKb(citation);
      return;
    }
    if (citation.url) void transport.openUrl(citation.url).catch(() => {});
  };

  const openReader = () => {
    closeMenu();
    onPicked?.();
    onOpenKb(citation);
  };

  const openBrowser = () => {
    closeMenu();
    onPicked?.();
    if (citation.url) void transport.openUrl(citation.url).catch(() => {});
  };

  const copy = (value: string) => {
    closeMenu();
    if (value) void copyText(value);
  };

  const canOpenReader = Boolean(citation.docId && pageNo);

  return (
    <div ref={cardRef} className={css.card} data-citation-card="">
      <button
        type="button"
        className={css.cardMain}
        onClick={(event) => {
          event.preventDefault();
          event.stopPropagation();
          open();
        }}
      >
        {number !== undefined ? <span className={css.cardNumber}>{number}</span> : null}
        <span className={css.cardContent}>
          <span className={css.cardHeader}>
            <span className={css.cardIcon} aria-hidden="true">
              <CitationSourceIcon citation={citation} />
            </span>
            {siteLabel ? <span className={css.cardSite}>{siteLabel}</span> : null}
            {!isKb && published ? (
              <>
                {siteLabel ? (
                  <span className={css.metaDot} aria-hidden="true">
                    ·
                  </span>
                ) : null}
                <span className={css.cardDate}>{published}</span>
              </>
            ) : null}
          </span>
          {isKb ? (
            pageNo || section ? (
              <span className={css.kbMeta}>
                {pageNo ? (
                  <span className={css.pageTag}>{t("citation.page", { n: pageNo })}</span>
                ) : null}
                {section ? <span className={css.cardSection}>{section}</span> : null}
              </span>
            ) : null
          ) : showTitle ? (
            <span className={css.rowTitle}>{title}</span>
          ) : null}
          {snippet ? <span className={css.rowSnippet}>{snippet}</span> : null}
        </span>
      </button>
      <button
        ref={kebabRef}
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

/** One badge group: every number is its own native button and preview. */
export function CitationChip({
  indices,
  citations,
}: {
  indices: number[];
  citations: readonly Citation[];
}) {
  const { t } = useLocale();
  const entries = [...new Set(indices)]
    .map((index) => citations.find((citation) => citation.index === index))
    .filter((citation): citation is Citation => Boolean(citation))
    .sort((left, right) => left.index - right.index);
  const [active, setActive] = useState<{ number: number; pinned: boolean } | null>(
    null,
  );
  const [panel, setPanel] = useState<{ top: number; left: number; width: number } | null>(
    null,
  );
  const [reader, setReader] = useState<Citation | null>(null);
  const chipRef = useRef<HTMLSpanElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const buttonRefs = useRef(new Map<number, HTMLButtonElement>());
  const hideTimer = useRef<number | undefined>(undefined);
  const suppressFocus = useRef(false);
  const activeRef = useRef(active);
  activeRef.current = active;

  const anchorFor = useCallback((number: number) => {
    return buttonRefs.current.get(number) ?? null;
  }, []);

  const reposition = useCallback(() => {
    const current = activeRef.current;
    if (!current) return;
    const anchor = anchorFor(current.number);
    if (!anchor) {
      setActive(null);
      return;
    }
    if (!anchorInViewport(anchor)) {
      setActive(null);
      setPanel(null);
      return;
    }
    const rect = panelRef.current?.getBoundingClientRect();
    const next = placePanel(anchor, {
      width: rect?.width ?? 0,
      height: rect?.height ?? 0,
    });
    setPanel((previous) =>
      previous &&
      Math.abs(previous.top - next.top) < 0.5 &&
      Math.abs(previous.left - next.left) < 0.5 &&
      Math.abs(previous.width - next.width) < 0.5
        ? previous
        : next,
    );
  }, [anchorFor]);

  const clearHideTimer = () => {
    if (hideTimer.current !== undefined) {
      window.clearTimeout(hideTimer.current);
      hideTimer.current = undefined;
    }
  };

  const restoreFocus = useCallback((number: number) => {
    suppressFocus.current = true;
    anchorFor(number)?.focus({ preventScroll: true });
    window.requestAnimationFrame(() => {
      suppressFocus.current = false;
    });
  }, [anchorFor]);

  const closePreview = useCallback((restore = false) => {
    clearHideTimer();
    const current = activeRef.current;
    const focused =
      document.activeElement instanceof Node &&
      (Boolean(chipRef.current?.contains(document.activeElement)) ||
        Boolean(panelRef.current?.contains(document.activeElement)));
    setActive(null);
    setPanel(null);
    if (restore && current && focused) restoreFocus(current.number);
  }, [restoreFocus]);

  const showHover = (number: number) => {
    if (activeRef.current?.pinned) return;
    clearHideTimer();
    setActive((previous) =>
      previous?.number === number && !previous.pinned
        ? previous
        : { number, pinned: false },
    );
  };

  const focusBadge = (number: number) => {
    if (suppressFocus.current) return;
    if (activeRef.current?.pinned) return;
    clearHideTimer();
    setActive((previous) =>
      previous?.number === number && !previous.pinned
        ? previous
        : { number, pinned: false },
    );
  };

  const togglePinned = (number: number) => {
    clearHideTimer();
    if (activeRef.current?.number === number && activeRef.current.pinned) {
      closePreview(true);
      return;
    }
    setActive({ number, pinned: true });
  };

  const hideSoon = () => {
    if (activeRef.current?.pinned) return;
    clearHideTimer();
    hideTimer.current = window.setTimeout(() => {
      if (!activeRef.current?.pinned) {
        setActive(null);
        setPanel(null);
      }
    }, 160);
  };

  // While open, follow scrolling, resizing, and panel size changes.
  const panelReady = panel !== null;
  useEffect(() => {
    if (!active) return;
    const number = active.number;
    reposition();
    const observer =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(() => reposition());
    if (observer) {
      const anchor = anchorFor(number);
      if (anchor) observer.observe(anchor);
      if (panelRef.current) observer.observe(panelRef.current);
    }
    const onScroll = () => reposition();
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onScroll);
    return () => {
      observer?.disconnect();
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onScroll);
    };
  }, [active, anchorFor, reposition, panelReady]);

  useEffect(() => {
    if (active && !entries.some((entry) => entry.index === active.number)) {
      setActive(null);
      setPanel(null);
    }
  }, [active, entries]);

  useEffect(
    () => () => {
      clearHideTimer();
    },
    [],
  );

  useEscapeLayer(Boolean(active), () => closePreview(true));

  // Clicking outside the badge group and its preview closes it.
  useEffect(() => {
    if (!active) return;
    const onPointer = (event: MouseEvent) => {
      const target = event.target as Node | null;
      if (!target) return;
      if (chipRef.current?.contains(target)) return;
      if (panelRef.current?.contains(target)) return;
      closePreview(false);
    };
    document.addEventListener("mousedown", onPointer);
    return () => document.removeEventListener("mousedown", onPointer);
  }, [active, closePreview]);

  if (entries.length === 0) return null;
  const activeCitation = active
    ? entries.find((entry) => entry.index === active.number) ?? null
    : null;

  const onPanelKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "Tab" || !panelRef.current || !active) return;
    const items = Array.from(
      panelRef.current.querySelectorAll<HTMLElement>(
        'button, input, select, textarea, a[href], [tabindex], [contenteditable="true"]',
      ),
    ).filter((el) => el.tabIndex >= 0 && !el.matches(":disabled") && el.getClientRects().length);
    if (items.length === 0) return;
    const first = items[0];
    const last = items[items.length - 1];
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      anchorFor(active.number)?.focus({ preventScroll: true });
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first.focus();
    }
  };

  const focusFirstInPanel = (number: number) => {
    window.requestAnimationFrame(() => {
      const first = panelRef.current?.querySelector<HTMLElement>(
        'button:not(:disabled), a[href], [tabindex]:not([tabindex="-1"])',
      );
      first?.focus({ preventScroll: true });
    });
  };

  return (
    <>
      <span
        ref={chipRef}
        className={css.chipGroup}
        data-citation-badge=""
        onMouseEnter={() => {
          // Keep the preview open while moving into the panel.
        }}
      >
        {entries.map((citation) => {
          const number = citation.index;
          const title = citationTitle(citation) || citationLabel(citation);
          const isActive = active?.number === number;
          return (
            <button
              key={number}
              ref={(node) => {
                if (node) buttonRefs.current.set(number, node);
                else buttonRefs.current.delete(number);
              }}
              type="button"
              className={css.badge}
              data-active={isActive || undefined}
              data-citation-number={number}
              aria-label={t("citation.badgeLabel", {
                n: number,
                title: title || t("citation.untitled"),
              })}
              aria-haspopup="dialog"
              aria-expanded={isActive}
              aria-controls={isActive ? `citation-preview-${number}` : undefined}
              onPointerEnter={(event) => {
                if (event.pointerType === "mouse") showHover(number);
              }}
              onPointerLeave={(event) => {
                if (event.pointerType === "mouse") hideSoon();
              }}
              onFocus={() => focusBadge(number)}
              onBlur={(event) => {
                const next = event.relatedTarget as Node | null;
                if (next && (chipRef.current?.contains(next) || panelRef.current?.contains(next))) {
                  return;
                }
                if (!activeRef.current?.pinned) hideSoon();
              }}
              onClick={(event) => {
                event.preventDefault();
                event.stopPropagation();
                togglePinned(number);
              }}
              onKeyDown={(event) => {
                if (event.key === "Tab" && !event.shiftKey && active && active.number === number) {
                  if (panelRef.current) {
                    event.preventDefault();
                    focusFirstInPanel(number);
                  }
                }
              }}
            >
              {number}
            </button>
          );
        })}
      </span>
      {active && panel && activeCitation
        ? createPortal(
            <div
              ref={panelRef}
              id={`citation-preview-${active.number}`}
              className={css.panel}
              role="dialog"
              aria-label={t("citation.previewTitle", {
                n: active.number,
                title: citationTitle(activeCitation) || citationLabel(activeCitation),
              })}
              data-pinned={active.pinned || undefined}
              style={{ top: panel.top, left: panel.left, width: panel.width }}
              onMouseEnter={clearHideTimer}
              onMouseLeave={hideSoon}
              onFocus={clearHideTimer}
              onKeyDown={onPanelKeyDown}
            >
              <CitationCard
                citation={activeCitation}
                number={active.number}
                onPicked={() => closePreview(false)}
                onOpenKb={setReader}
              />
            </div>,
            citationFloatingTarget(),
          )
        : null}
      {reader?.docId && reader.pageNo ? (
        <KbPageModal
          docId={reader.docId}
          pageNo={reader.pageNo}
          snippet={reader.snippet}
          onClose={() => {
            const number = reader.index;
            setReader(null);
            window.requestAnimationFrame(() => restoreFocus(number));
          }}
        />
      ) : null}
    </>
  );
}

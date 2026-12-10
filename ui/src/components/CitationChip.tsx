import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  citationHost,
  citationLabel,
  citationTitle,
} from "../citations";
import type { Citation } from "../types";
import css from "./CitationChip.module.css";

const PANEL_GAP = 6;
const VIEWPORT_PAD = 8;

function Favicon({ citation, className }: { citation: Citation; className: string }) {
  const domain = citationHost(citation);
  if (!domain) return null;
  return (
    <img
      src={`https://www.google.com/s2/favicons?sz=32&domain=${encodeURIComponent(domain)}`}
      alt=""
      className={className}
      loading="lazy"
      referrerPolicy="no-referrer"
      onError={(event) => {
        event.currentTarget.style.display = "none";
      }}
    />
  );
}

function CitationRow({
  citation,
  onPicked,
}: {
  citation: Citation;
  onPicked: () => void;
}) {
  const title = citationTitle(citation);
  const meta = [citationHost(citation), citation.published?.trim()]
    .filter(Boolean)
    .join(" · ");
  const open = () => {
    onPicked();
    if (citation.url) window.open(citation.url, "_blank", "noopener,noreferrer");
  };
  return (
    <button
      type="button"
      className={css.row}
      title={title || citation.url || ""}
      onClick={(event) => {
        event.preventDefault();
        event.stopPropagation();
        open();
      }}
    >
      <Favicon citation={citation} className={css.rowFavicon} />
      <span className={css.rowBody}>
        <span className={css.rowTitle}>{title || citationLabel(citation)}</span>
        {meta ? <span className={css.rowMeta}>{meta}</span> : null}
        {citation.snippet?.trim() ? (
          <span className={css.rowSnippet}>{citation.snippet.trim()}</span>
        ) : null}
      </span>
    </button>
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
    hideTimer.current = setTimeout(() => setOpen(false), 160);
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
  const first = entries[0];
  const label = citationLabel(first);
  const extra = entries.length - 1;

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
          title={entries
            .map((citation) => citationTitle(citation))
            .join("\n")}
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
                  <CitationRow
                    key={`${citation.kind}-${citation.index}`}
                    citation={citation}
                    onPicked={() => setOpen(false)}
                  />
                ))}
              </span>
            </span>,
            document.body,
          )
        : null}
    </>
  );
}

/**
 * Sentence-end source chip: the first site plus `+N`; hover or click lists
 * every source with its title, host, date and snippet.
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

/** Group the footer chips by site so one site with several pages is one chip. */
function groupCitations(citations: readonly Citation[]) {
  const groups = new Map<string, Citation[]>();
  for (const citation of citations) {
    const key = `web:${citationHost(citation) || citation.index}`;
    const entries = groups.get(key);
    if (entries) entries.push(citation);
    else groups.set(key, [citation]);
  }
  return Array.from(groups, ([key, entries]) => ({
    key,
    entries: entries.slice().sort((left, right) => left.index - right.index),
  }));
}

/** Fallback list under a reply that marked none of its claims. */
export function CitationFooter({ citations }: { citations: readonly Citation[] }) {
  if (citations.length === 0) return null;
  return (
    <span className={css.footer}>
      {groupCitations(citations).map((group) => (
        <CitationChipEntries key={group.key} entries={group.entries} />
      ))}
    </span>
  );
}

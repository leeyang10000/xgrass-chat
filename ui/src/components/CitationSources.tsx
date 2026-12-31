import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { FileText, Globe, X } from "lucide-react";
import { citationIconStack, type CitationAnswerScope } from "../citations";
import { useLocale } from "../lib/locale";
import { useDialogChrome, useEscapeLayer } from "../lib/useDialogChrome";
import type { Citation } from "../types";
import { CitationCard, CitationSourceIcon } from "./CitationChip";
import { KbPageModal } from "./KbPageModal";
import css from "./CitationSources.module.css";

export type CitationSourceType = "web" | "kb";

interface CitationPanelRequest {
  answerId: string;
  type: CitationSourceType;
  scope: CitationAnswerScope;
  trigger: HTMLElement | null;
}

type CitationPanelState = CitationPanelRequest;

interface CitationPanelContextValue {
  active: CitationPanelState | null;
  toggle(request: CitationPanelRequest): void;
  close(restoreFocus?: boolean): void;
  scrollKey(answerId: string, type: CitationSourceType): string;
  readScroll(key: string): number;
  writeScroll(key: string, top: number): void;
}

const CitationPanelContext = createContext<CitationPanelContextValue | null>(null);
const DOCK_THRESHOLD = 820;

export function CitationSourcesProvider({
  sessionKey,
  children,
}: {
  sessionKey: string;
  children: ReactNode;
}) {
  const [active, setActive] = useState<CitationPanelState | null>(null);
  const activeRef = useRef(active);
  activeRef.current = active;
  const scrollPositions = useRef(new Map<string, number>());
  const scrollKey = useCallback(
    (answerId: string, type: CitationSourceType) => `${answerId}:${type}`,
    [],
  );
  const readScroll = useCallback(
    (key: string) => scrollPositions.current.get(key) ?? 0,
    [],
  );
  const writeScroll = useCallback((key: string, top: number) => {
    scrollPositions.current.set(key, top);
  }, []);

  useEffect(() => {
    setActive(null);
    scrollPositions.current.clear();
  }, [sessionKey]);

  const restoreFocus = useCallback((request: CitationPanelState | null) => {
    if (!request?.trigger || !request.trigger.isConnected) return;
    window.requestAnimationFrame(() => {
      request.trigger?.focus({ preventScroll: true });
    });
  }, []);

  const close = useCallback(
    (shouldRestore = true) => {
      const current = activeRef.current;
      setActive(null);
      if (shouldRestore) restoreFocus(current);
    },
    [restoreFocus],
  );

  const toggle = useCallback((request: CitationPanelRequest) => {
    setActive((current) => {
      if (
        current &&
        current.answerId === request.answerId &&
        current.type === request.type
      ) {
        return null;
      }
      return request;
    });
  }, []);

  const value = useMemo<CitationPanelContextValue>(
    () => ({ active, toggle, close, scrollKey, readScroll, writeScroll }),
    [active, toggle, close, scrollKey, readScroll, writeScroll],
  );
  return (
    <CitationPanelContext.Provider value={value}>
      {children}
    </CitationPanelContext.Provider>
  );
}

export function useCitationPanel() {
  return useContext(CitationPanelContext);
}

/** Two independent source-entry buttons shown above `MessageActions`. */
export function CitationSources({
  answerId,
  scope,
  visibleNumbers,
}: {
  answerId: string;
  scope: CitationAnswerScope;
  visibleNumbers: readonly number[];
}) {
  const { t } = useLocale();
  const panel = useCitationPanel();
  if (!panel) return null;
  const visibleKinds = new Set<string>();
  for (const number of visibleNumbers) {
    const citation = scope.byNumber.get(number);
    if (citation) visibleKinds.add(citation.kind === "kb" ? "kb" : "web");
  }
  const showWeb = visibleKinds.has("web") && scope.web.length > 0;
  const showKb = visibleKinds.has("kb") && scope.kb.length > 0;
  if (!showWeb && !showKb) return null;

  const renderEntry = (type: CitationSourceType) => {
    const list = type === "web" ? scope.web : scope.kb;
    if (list.length === 0) return null;
    const isActive =
      panel.active?.answerId === answerId && panel.active.type === type;
    const icons = citationIconStack(list);
    const label =
      type === "web"
        ? t("citation.webCount", { count: list.length })
        : t("citation.kbCount", { count: list.length });
    return (
      <button
        key={type}
        type="button"
        className={css.entry}
        data-source-type={type}
        aria-haspopup="dialog"
        aria-expanded={isActive}
        aria-controls={isActive ? `citation-panel-${answerId}` : undefined}
        onClick={(event) => {
          event.preventDefault();
          event.stopPropagation();
          panel.toggle({
            answerId,
            type,
            scope,
            trigger: event.currentTarget,
          });
        }}
      >
        <span className={css.entryIcons} aria-hidden="true">
          {icons.map((citation, index) => (
            <span
              key={`${citation.kind}-${citation.index}`}
              className={css.entryIcon}
              style={{ zIndex: index + 1 }}
            >
              <CitationSourceIcon citation={citation} size={12} />
            </span>
          ))}
        </span>
        <span className={css.entryLabel}>{label}</span>
      </button>
    );
  };

  return (
    <div className={css.entries} data-citation-sources={answerId}>
      {showWeb ? renderEntry("web") : null}
      {showKb ? renderEntry("kb") : null}
    </div>
  );
}

function CitationPanelBody({ request }: { request: CitationPanelRequest }) {
  const { t } = useLocale();
  const panel = useCitationPanel();
  const [reader, setReader] = useState<Citation | null>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const scrollKey = panel?.scrollKey(request.answerId, request.type) ?? "";
  const list = request.type === "web" ? request.scope.web : request.scope.kb;
  const title =
    request.type === "web" ? t("citation.panelWeb") : t("citation.panelKb");
  const countLabel =
    request.type === "web"
      ? t("citation.webCount", { count: list.length })
      : t("citation.kbCount", { count: list.length });
  const sorted = useMemo(
    () => [...list].sort((left, right) => left.index - right.index),
    [list],
  );

  useLayoutEffect(() => {
    const node = listRef.current;
    if (!node) return;
    node.scrollTop = panel?.readScroll(scrollKey) ?? 0;
  }, [scrollKey, panel]);

  return (
    <div
      className={css.panel}
      data-source-type={request.type}
      role="dialog"
      aria-label={title}
    >
      <header className={css.header}>
        <span className={css.headerIcon} aria-hidden="true">
          {request.type === "web" ? (
            <Globe size={15} strokeWidth={1.75} />
          ) : (
            <FileText size={15} strokeWidth={1.75} />
          )}
        </span>
        <div className={css.heading}>
          <div className={css.title}>{title}</div>
          <div className={css.count}>{countLabel}</div>
        </div>
        <button
          type="button"
          className={css.close}
          data-citation-panel-close=""
          aria-label={t("common.close")}
          title={t("common.close")}
          onClick={() => panel?.close(true)}
        >
          <X size={15} strokeWidth={1.9} aria-hidden="true" />
        </button>
      </header>
      <div
        ref={listRef}
        className={css.list}
        data-citation-panel-list=""
        onScroll={(event) => {
          panel?.writeScroll(scrollKey, event.currentTarget.scrollTop);
        }}
      >
        {sorted.map((citation) => (
          <CitationCard
            key={`${citation.kind}-${citation.index}`}
            citation={citation}
            number={citation.index}
            onOpenKb={setReader}
          />
        ))}
      </div>
      {reader?.docId && reader.pageNo ? (
        <KbPageModal
          docId={reader.docId}
          pageNo={reader.pageNo}
          snippet={reader.snippet}
          onClose={() => setReader(null)}
        />
      ) : null}
    </div>
  );
}

export function CitationPanelHost() {
  const { t } = useLocale();
  const panel = useCitationPanel();
  const hostRef = useRef<HTMLDivElement>(null);
  const [compact, setCompact] = useState(false);
  const active = panel?.active ?? null;
  const open = Boolean(active);

  useLayoutEffect(() => {
    const host = hostRef.current;
    const parent = host?.parentElement;
    if (!open || !host || !parent) return;
    const measure = () => {
      const width = parent.getBoundingClientRect().width;
      setCompact(width > 0 && width < DOCK_THRESHOLD);
    };
    measure();
    const observer =
      typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    observer?.observe(parent);
    return () => observer?.disconnect();
  }, [open]);

  useDialogChrome(open && compact);
  useEscapeLayer(open, () => panel?.close(true));

  useEffect(() => {
    if (!open || !compact) return;
    hostRef.current
      ?.querySelector<HTMLElement>("[data-citation-panel-close]")
      ?.focus({ preventScroll: true });
  }, [open, compact]);

  if (!open || !active || !panel) {
    return <div ref={hostRef} className={css.host} data-citation-panel-host="" hidden />;
  }

  return (
    <div
      ref={hostRef}
      className={css.host}
      data-citation-panel-host=""
      data-mode={compact ? "drawer" : "docked"}
      id={`citation-panel-${active.answerId}`}
    >
      {compact ? (
        <button
          type="button"
          className={css.scrim}
          aria-label={t("common.close")}
          tabIndex={-1}
          onClick={() => panel.close(true)}
        />
      ) : null}
      <CitationPanelBody request={active} />
    </div>
  );
}

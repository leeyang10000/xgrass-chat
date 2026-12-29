import {
  Fragment,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type MouseEvent,
} from "react";
import { createPortal } from "react-dom";
import { Icon } from "../icons";
import { useLocale } from "../lib/locale";
import {
  formatCacheHitPercent,
  formatCompactTokens,
  formatExactTokens,
  formatMetricsDuration,
  formatTokensPerSecond,
} from "../metrics";
import {
  EMPTY_LIVE_STREAM,
  hasActivityStats,
  hasUsageStats,
  liveOutputTokens,
  statsBilledInput,
  statsContextRows,
  statsContextSegments,
  statsFirstTokenMs,
  statsLiveTokensPerSecond,
  statsLiveTotalTokens,
  statsOccupancyPercent,
  type ContextBarKey,
  type ContextSegmentKey,
  type LiveStreamState,
} from "../session-stats";
import type { SessionStats } from "../types";
import css from "./ComposerStats.module.css";

type PanelKind = "activity" | "usage" | "context";

interface AnchorRect {
  top: number;
  left: number;
  bottom: number;
  right: number;
}

/** Ring geometry mirrors DSH: a 14px SVG with a 2px stroke. */
const RADIUS = 5.5;
const CIRCUMFERENCE = 2 * Math.PI * RADIUS;

function reading(first: string, second: string | null) {
  if (second === null) return { label: first, text: first };
  return {
    label: (
      <>
        {first}
        <span className={css.sep} aria-hidden="true">
          ·
        </span>
        {second}
      </>
    ),
    text: `${first} · ${second}`,
  };
}

/** Split `上下文已用 2%` / `2% of context used` around the percent reading. */
function splitContextUsed(occupancy: number, used: string) {
  const reading = `${occupancy}%`;
  const index = used.indexOf(reading);
  if (index < 0) return { before: used, reading, after: "" };
  return {
    before: used.slice(0, index),
    reading,
    after: used.slice(index + reading.length),
  };
}

const SEGMENT_CLASS: Record<ContextBarKey, string> = {
  system: css.segSystem,
  tools: css.segTools,
  skills: css.segSkills,
  mcp: css.segMcp,
  subagent: css.segSubagent,
  messages: css.segMessages,
  fill: css.segFill,
};

const SEGMENT_LABEL: Record<ContextSegmentKey, string> = {
  system: "context.system",
  tools: "context.tools",
  skills: "context.skills",
  mcp: "context.mcp",
  subagent: "context.subagents",
  messages: "context.messages",
};

/**
 * The centered stats dock under the composer card. Each reading is its own
 * button with a portaled drill-down panel; the whole row reserves its height
 * even while an empty session has nothing to show.
 */
export function ComposerStats({
  stats,
  live = EMPTY_LIVE_STREAM,
}: {
  stats: SessionStats;
  live?: LiveStreamState;
}) {
  const { t } = useLocale();
  const [open, setOpen] = useState<PanelKind | null>(null);
  const [anchor, setAnchor] = useState<AnchorRect | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const triggerRef = useRef<HTMLElement | null>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const streaming = live.meter.startedAt > 0;

  useEffect(() => {
    if (!streaming) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 250);
    return () => window.clearInterval(timer);
  }, [streaming, live.meter.startedAt]);

  const measure = useCallback(() => {
    const node = triggerRef.current;
    if (!node) return;
    const rect = node.getBoundingClientRect();
    setAnchor({
      top: rect.top,
      left: rect.left,
      bottom: rect.bottom,
      right: rect.right,
    });
  }, []);

  useEffect(() => {
    if (!open) return;
    measure();
    const onScroll = () => measure();
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onScroll);
    return () => {
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onScroll);
    };
  }, [open, measure]);

  // The panel is portaled, so outside detection must test both nodes.
  useEffect(() => {
    if (!open) return;
    const onPointer = (event: PointerEvent) => {
      const target = event.target as Node;
      if (triggerRef.current?.contains(target) || panelRef.current?.contains(target)) return;
      setOpen(null);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(null);
    };
    document.addEventListener("pointerdown", onPointer);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("pointerdown", onPointer);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  // Prefer the space above the trigger; fall back below, then clamp in-view.
  useLayoutEffect(() => {
    if (!open || !anchor || !panelRef.current) return;
    const panel = panelRef.current;
    const width = panel.offsetWidth;
    const height = panel.offsetHeight;
    const margin = 12;
    const gap = 8;
    const preferred = open === "context" ? anchor.right - width : anchor.left;
    const left = Math.max(
      margin,
      Math.min(preferred, window.innerWidth - width - margin),
    );
    let top = anchor.top - height - gap;
    if (top < margin) {
      top = Math.min(anchor.bottom + gap, window.innerHeight - height - margin);
    }
    top = Math.max(margin, top);
    panel.style.left = `${left}px`;
    panel.style.top = `${top}px`;
  }, [open, anchor, stats]);

  const speed = statsLiveTokensPerSecond(stats, live, now);
  const speedText =
    speed === null
      ? null
      : t("stats.tokPerSecond", { tps: formatTokensPerSecond(speed) });
  const billedInput = statsBilledInput(stats);
  const liveOutput = liveOutputTokens(live);
  const total = statsLiveTotalTokens(stats, live);
  const outputTokens = stats.outputTokens + liveOutput;
  const cacheHit = formatCacheHitPercent(stats.cacheReadTokens, billedInput);
  const cacheHitText =
    cacheHit === null ? null : t("stats.cacheHit", { percent: cacheHit });
  const occupancy = statsOccupancyPercent(stats);
  const firstToken = statsFirstTokenMs(stats);

  const counts = t("stats.counts", { turns: stats.turns, steps: stats.steps });
  const activity = hasActivityStats(stats) ? reading(counts, speedText) : null;
  const usage =
    hasUsageStats(stats) || liveOutput > 0
      ? reading(t("stats.tokenCount", { tokens: formatCompactTokens(total) }), cacheHitText)
      : null;
  const contextReading = occupancy === null ? null : `${occupancy}%`;

  const toggle = (kind: PanelKind, event: MouseEvent<HTMLButtonElement>) => {
    if (open === kind) {
      setOpen(null);
      return;
    }
    triggerRef.current = event.currentTarget;
    measure();
    setOpen(kind);
  };

  if (!activity && !usage && contextReading === null) return null;

  const usedLabel =
    occupancy === null ? t("context.title") : t("context.used", { percent: occupancy });
  const usedParts = splitContextUsed(occupancy ?? 0, usedLabel);
  const panelTitle =
    open === "activity"
      ? t("stats.activityTitle")
      : open === "usage"
        ? t("stats.usageTitle")
        : usedLabel;
  const contextRows = statsContextRows(stats);
  const breakdown = contextRows.length > 0;
  const segments = occupancy === null ? [] : statsContextSegments(stats, occupancy);

  return (
    <div className={css.root}>
      {activity ? (
        <button
          type="button"
          className={css.pill}
          aria-label={activity.text}
          aria-haspopup="dialog"
          aria-expanded={open === "activity"}
          onClick={(event) => toggle("activity", event)}
        >
          <Icon name="gauge" size={14} />
          <span className={css.label}>{activity.label}</span>
        </button>
      ) : null}

      {usage ? (
        <button
          type="button"
          className={css.pill}
          aria-label={usage.text}
          aria-haspopup="dialog"
          aria-expanded={open === "usage"}
          onClick={(event) => toggle("usage", event)}
        >
          <Icon name="database" size={14} />
          <span className={css.label}>{usage.label}</span>
        </button>
      ) : null}

      {contextReading !== null && occupancy !== null ? (
        <button
          type="button"
          className={css.pill}
          aria-label={t("context.used", { percent: occupancy })}
          title={t("context.used", { percent: occupancy })}
          aria-haspopup="dialog"
          aria-expanded={open === "context"}
          onClick={(event) => toggle("context", event)}
        >
          <svg
            className={css.ring}
            viewBox="0 0 14 14"
            width="14"
            height="14"
            aria-hidden="true"
          >
            <circle className={css.ringTrack} cx="7" cy="7" r={RADIUS} />
            <circle
              className={css.ringFill}
              cx="7"
              cy="7"
              r={RADIUS}
              strokeDasharray={`${(CIRCUMFERENCE * occupancy) / 100} ${CIRCUMFERENCE}`}
              transform="rotate(-90 7 7)"
            />
          </svg>
          <span className={css.label}>{contextReading}</span>
        </button>
      ) : null}

      {open && anchor
        ? createPortal(
            <div
              ref={panelRef}
              className={open === "context" ? `${css.panel} ${css.panelContext}` : css.panel}
              role="dialog"
              aria-label={panelTitle}
              style={{ top: anchor.top, left: anchor.left }}
            >
              {open !== "context" ? (
                <>
                  <div className={css.title}>
                    <span className={css.titleLabel}>
                      {open === "activity" ? <Icon name="gauge" size={14} /> : null}
                      {open === "usage" ? <Icon name="database" size={14} /> : null}
                      {panelTitle}
                    </span>
                    <span className={css.titleValue}>
                      {open === "activity"
                        ? counts
                        : `${formatExactTokens(total)} tok`}
                    </span>
                  </div>
                  <div className={css.rule} aria-hidden="true" />
                </>
              ) : (
                <>
                  <div className={css.contextHeader}>
                    <span className={css.contextLead}>
                      <span className={css.contextHeadline}>{usedParts.before}</span>
                      <span className={css.contextPercent}>{usedParts.reading}</span>
                      {usedParts.after ? (
                        <span className={css.contextHeadline}>{usedParts.after}</span>
                      ) : null}
                    </span>
                    <span className={css.contextFigures}>
                      {`~${formatCompactTokens(stats.pressureTokens ?? 0)} / ${formatCompactTokens(stats.contextWindow ?? 0)}`}
                    </span>
                  </div>
                  <div className={css.contextBar} aria-hidden="true">
                    {segments.map((segment) => (
                      <span
                        key={segment.key}
                        className={`${css.contextSeg} ${SEGMENT_CLASS[segment.key]}`}
                        style={{ width: `${segment.width}%` }}
                      />
                    ))}
                  </div>
                  {breakdown ? (
                    <dl className={css.contextRows}>
                      {contextRows.map((row) => (
                        <Fragment key={row.key}>
                          <dt>
                            <span
                              className={`${css.contextSwatch} ${SEGMENT_CLASS[row.key]}`}
                            />
                            {t(SEGMENT_LABEL[row.key])}
                          </dt>
                          <dd>~{formatCompactTokens(row.tokens)}</dd>
                        </Fragment>
                      ))}
                    </dl>
                  ) : null}
                </>
              )}

              {open === "activity" ? (
                <dl className={css.details}>
                  {stats.llmMs > 0 ? (
                    <>
                      <dt>{t("stats.llmTime")}</dt>
                      <dd>{formatMetricsDuration(stats.llmMs)}</dd>
                    </>
                  ) : null}
                  {firstToken !== null ? (
                    <>
                      <dt>{t("stats.firstToken")}</dt>
                      <dd>{formatMetricsDuration(firstToken)}</dd>
                    </>
                  ) : null}
                  {speedText !== null ? (
                    <>
                      <dt>{t("stats.speed")}</dt>
                      <dd>{speedText}</dd>
                    </>
                  ) : null}
                </dl>
              ) : null}

              {open === "usage" ? (
                <dl className={css.details}>
                  {cacheHit !== null ? (
                    <>
                      <dt>{t("usage.cacheHit")}</dt>
                      <dd>{cacheHit}%</dd>
                    </>
                  ) : null}
                  <dt>{t("usage.uncachedInput")}</dt>
                  <dd>{formatExactTokens(stats.inputTokens)}</dd>
                  <dt>{t("usage.cacheRead")}</dt>
                  <dd>{formatExactTokens(stats.cacheReadTokens)}</dd>
                  {stats.cacheWriteTokens > 0 ? (
                    <>
                      <dt>{t("usage.cacheWrite")}</dt>
                      <dd>{formatExactTokens(stats.cacheWriteTokens)}</dd>
                    </>
                  ) : null}
                  <dt>{t("usage.output")}</dt>
                  <dd>{formatExactTokens(outputTokens)}</dd>
                </dl>
              ) : null}

            </div>,
            document.body,
          )
        : null}
    </div>
  );
}

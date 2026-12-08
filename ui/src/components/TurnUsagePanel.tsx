import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Icon } from "../icons";
import { useLocale } from "../lib/locale";
import {
  billedInputTokens,
  formatCacheHitPercent,
  formatCompactTokens,
  formatExactTokens,
  formatMetricsDuration,
  formatTokensPerSecond,
  metricsTotalTokens,
} from "../metrics";
import type { AssistantMetrics } from "../types";
import css from "./TurnUsagePanel.module.css";

interface AnchorRect {
  top: number;
  left: number;
  bottom: number;
}

/**
 * The per-turn usage chip and its accounting popover. The chip shows the
 * compact billed total; the panel breaks it into the same disjoint buckets the
 * harness uses (uncached / cache read / cache write / output) plus the live
 * TTFT, decode window and generation rate.
 */
export function TurnUsagePanel({ metrics }: { metrics: AssistantMetrics }) {
  const { t } = useLocale();
  const [open, setOpen] = useState(false);
  const [anchor, setAnchor] = useState<AnchorRect | null>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);

  const measure = useCallback(() => {
    const node = triggerRef.current;
    if (!node) return;
    const rect = node.getBoundingClientRect();
    setAnchor({ top: rect.top, left: rect.left, bottom: rect.bottom });
  }, []);

  // Track the trigger while the transcript scrolls or the window resizes.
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
      setOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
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
    const left = Math.max(margin, Math.min(anchor.left, window.innerWidth - width - margin));
    let top = anchor.top - height - gap;
    if (top < margin) {
      top = Math.min(anchor.bottom + gap, window.innerHeight - height - margin);
    }
    top = Math.max(margin, top);
    panel.style.left = `${left}px`;
    panel.style.top = `${top}px`;
  }, [open, anchor, metrics]);

  const total = metricsTotalTokens(metrics);
  const billedInput = billedInputTokens(metrics);
  const cacheRead = metrics.cacheReadTokens;
  const cacheWrite = metrics.cacheWriteTokens;
  const output = Math.max(0, Math.round(metrics.outputTokens));
  const cacheHit =
    cacheRead === undefined ? null : formatCacheHitPercent(cacheRead, billedInput);
  const route = [metrics.provider, metrics.model]
    .filter((value): value is string => Boolean(value && value.trim()))
    .join(" / ");
  const decodeMs = metrics.decodeMs;
  const tokensPerSecond =
    typeof decodeMs === "number" && decodeMs > 0 && output > 0
      ? output / (decodeMs / 1000)
      : null;

  return (
    <span className={css.root}>
      <button
        ref={triggerRef}
        type="button"
        className={css.trigger}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={t("usage.chip", { total: formatExactTokens(total) })}
        onClick={() => setOpen((value) => !value)}
      >
        <Icon name="database" size={14} />
        <span className={css.label}>
          {t("usage.chip", { total: formatCompactTokens(total) })}
        </span>
      </button>

      {open && anchor
        ? createPortal(
            <div
              ref={panelRef}
              className={css.panel}
              role="dialog"
              aria-label={t("usage.title")}
              style={{ top: anchor.top, left: anchor.left }}
            >
              <div className={css.title}>
                <span className={css.titleLabel}>
                  <Icon name="database" size={14} />
                  {t("usage.title")}
                </span>
                <span className={css.titleValue}>{formatExactTokens(total)} tok</span>
              </div>
              <div className={css.rule} aria-hidden="true" />
              <dl className={css.details}>
                {route ? (
                  <>
                    <dt>{t("usage.providerModel")}</dt>
                    <dd className={css.route}>{route}</dd>
                  </>
                ) : null}
                {cacheHit !== null ? (
                  <>
                    <dt>{t("usage.cacheHit")}</dt>
                    <dd>{cacheHit}%</dd>
                  </>
                ) : null}
                <dt>{t("usage.uncachedInput")}</dt>
                <dd>{formatExactTokens(metrics.inputTokens)}</dd>
                {(cacheRead ?? 0) > 0 ? (
                  <>
                    <dt>{t("usage.cacheRead")}</dt>
                    <dd>{formatExactTokens(cacheRead ?? 0)}</dd>
                  </>
                ) : null}
                {(cacheWrite ?? 0) > 0 ? (
                  <>
                    <dt>{t("usage.cacheWrite")}</dt>
                    <dd>{formatExactTokens(cacheWrite ?? 0)}</dd>
                  </>
                ) : null}
                <dt>{t("usage.output")}</dt>
                <dd>{formatExactTokens(output)}</dd>
                <dt>{t("usage.input")}</dt>
                <dd>{formatExactTokens(billedInput)}</dd>
                <dt>{t("usage.total")}</dt>
                <dd>{formatExactTokens(total)}</dd>
                {typeof metrics.firstTokenMs === "number" ? (
                  <>
                    <dt>{t("usage.firstToken")}</dt>
                    <dd>{formatMetricsDuration(metrics.firstTokenMs)}</dd>
                  </>
                ) : null}
                {typeof decodeMs === "number" && decodeMs > 0 ? (
                  <>
                    <dt>{t("usage.decode")}</dt>
                    <dd>{formatMetricsDuration(decodeMs)}</dd>
                  </>
                ) : null}
                {tokensPerSecond !== null ? (
                  <>
                    <dt>{t("usage.rate")}</dt>
                    <dd>{formatTokensPerSecond(tokensPerSecond)} t/s</dd>
                  </>
                ) : null}
              </dl>
            </div>,
            document.body,
          )
        : null}
    </span>
  );
}

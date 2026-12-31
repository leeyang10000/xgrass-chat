import { useEffect, useRef, useState } from "react";
import { danmakuColorCss, type DanmakuItem, type DanmakuMode } from "../lib/mediaDanmaku";

type Flying = {
  key: string;
  text: string;
  color: string;
  mode: DanmakuMode;
  lane: number;
  durationMs: number;
};

const LANES = 8;
const SCROLL_MS = 8000;
const HOLD_MS = 4000;
const MAX_FLYING = 48;

export function DanmakuLayer({
  items,
  time,
  paused,
  enabled,
}: {
  items: readonly DanmakuItem[];
  time: number;
  paused: boolean;
  enabled: boolean;
}) {
  const [flying, setFlying] = useState<Flying[]>([]);
  const lastTimeRef = useRef(0);
  const cursorRef = useRef(0);
  const seqRef = useRef(0);
  const laneUntilRef = useRef<number[]>(Array.from({ length: LANES }, () => 0));
  const reduceMotion =
    typeof window !== "undefined" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  useEffect(() => {
    if (!enabled) {
      setFlying([]);
      lastTimeRef.current = time;
      cursorRef.current = 0;
      return;
    }
    if (time + 0.35 < lastTimeRef.current) {
      setFlying([]);
      cursorRef.current = 0;
      laneUntilRef.current = Array.from({ length: LANES }, () => 0);
    }
    const from = lastTimeRef.current;
    const to = time;
    lastTimeRef.current = time;
    if (to < from) return;
    const windowStart = Math.max(from, to - 0.45);
    while (cursorRef.current < items.length && items[cursorRef.current]!.time < windowStart) {
      cursorRef.current += 1;
    }
    const spawned: Flying[] = [];
    const now = performance.now();
    while (cursorRef.current < items.length && items[cursorRef.current]!.time <= to) {
      const item = items[cursorRef.current]!;
      cursorRef.current += 1;
      if (reduceMotion && item.mode === "scroll") continue;
      let lane = 0;
      if (item.mode === "scroll") {
        let best = 0;
        let bestAt = Number.POSITIVE_INFINITY;
        for (let index = 0; index < LANES; index += 1) {
          const until = laneUntilRef.current[index] ?? 0;
          if (until <= now) {
            best = index;
            bestAt = until;
            break;
          }
          if (until < bestAt) {
            best = index;
            bestAt = until;
          }
        }
        lane = best;
        laneUntilRef.current[lane] = now + 900;
      }
      seqRef.current += 1;
      spawned.push({
        key: `${seqRef.current}-${item.time}`,
        text: item.text,
        color: danmakuColorCss(item.color),
        mode: item.mode,
        lane,
        durationMs: item.mode === "scroll" ? SCROLL_MS : HOLD_MS,
      });
      if (spawned.length >= 16) break;
    }
    if (spawned.length === 0) return;
    setFlying((current) => [...current, ...spawned].slice(-MAX_FLYING));
  }, [enabled, items, reduceMotion, time]);

  if (!enabled) return null;

  return (
    <div className={`media-player-danmaku${paused ? " is-paused" : ""}`} aria-hidden="true">
      {flying.map((item) => (
        <span
          key={item.key}
          className={`media-player-danmaku-item is-${item.mode}`}
          style={{
            color: item.color,
            animationDuration: `${item.durationMs}ms`,
            ["--danmaku-lane" as string]: String(item.lane),
          }}
          onAnimationEnd={() => {
            setFlying((current) => current.filter((row) => row.key !== item.key));
          }}
        >
          {item.text}
        </span>
      ))}
    </div>
  );
}

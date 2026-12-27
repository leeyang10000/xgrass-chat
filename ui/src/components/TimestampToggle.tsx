import { useState } from "react";
import { formatExactDateTime, formatRelativeTime } from "../format";
import { useLocale } from "../lib/locale";

/** Toggles relative wall time ↔ 年月日 时分秒 on click. */
export function TimestampToggle({
  value,
  now,
  className = "action-time",
}: {
  value?: number | string | null;
  now?: number;
  className?: string;
}) {
  const { locale } = useLocale();
  const [exact, setExact] = useState(false);
  if (value === undefined || value === null || value === "") return null;
  const millis = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(millis) || millis <= 0) return null;
  const relative = formatRelativeTime(value, now ?? Date.now(), locale);
  const absolute = formatExactDateTime(value, locale);
  return (
    <button
      type="button"
      className={className}
      onClick={() => setExact((current) => !current)}
      title={exact ? relative : absolute}
      aria-label={exact ? absolute : relative}
    >
      {exact ? absolute : relative}
    </button>
  );
}

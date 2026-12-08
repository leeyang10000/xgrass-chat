import type { PlanModeState } from "../../types";

/**
 * Cursor-style composer mode chip: Agent / Plan. A change is queued by the
 * backend and applied at the next step boundary.
 */
export function PlanModeChip({
  mode,
  busy,
  onChange,
}: {
  mode: PlanModeState;
  busy?: boolean;
  onChange: (active: boolean) => void;
}) {
  const next = !mode.active;
  const label = mode.pending
    ? mode.active
      ? "Leaving Plan…"
      : "Entering Plan…"
    : mode.active
      ? "Plan"
      : "Agent";
  return (
    <button
      type="button"
      className="mode-chip"
      data-active={mode.active || undefined}
      disabled={busy}
      title={mode.active ? "Switch to Agent mode" : "Switch to Plan mode"}
      onClick={() => onChange(next)}
    >
      <span className="mode-chip-dot" aria-hidden="true" />
      {label}
    </button>
  );
}

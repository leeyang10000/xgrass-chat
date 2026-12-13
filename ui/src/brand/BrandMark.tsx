import {
  BRAND_GREEN,
  MARK_SPROUT_PATHS,
  MARK_SQUIRCLE_D,
} from "./markPath";

/**
 * Xgrass (小草) brand mark: flat grass-green squircle + white sprout (a stem
 * growing into two leaves at the top, one on each side). Geometry comes from
 * ui/scripts/gen-brand.py (same source as the tray / app icons). Decorative
 * only, so it never intercepts pointer events — that keeps the window drag
 * region on the parent span working.
 */
export function BrandMark({
  size = 24,
  className,
}: {
  size?: number;
  className?: string;
}) {
  return (
    <svg
      className={className}
      width={size}
      height={size}
      viewBox="0 0 32 32"
      aria-hidden="true"
      focusable="false"
      style={{ display: "block", pointerEvents: "none" }}
    >
      <path fill={BRAND_GREEN} d={MARK_SQUIRCLE_D} />
      {MARK_SPROUT_PATHS.map((d) => (
        <path key={d} fill="#fff" d={d} />
      ))}
    </svg>
  );
}

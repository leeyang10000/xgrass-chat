/**
 * Work-details presentation derived from the General settings.
 *
 * The capability table mirrors DSH's `presentation-policy.ts`; the transcript
 * only needs the fields below to decide folding, grouping and row previews.
 */

export const TRANSCRIPT_VIEW_MODES = [
  "compact",
  "standard",
  "detailed",
  "verbose",
] as const;

export type TranscriptViewMode = (typeof TRANSCRIPT_VIEW_MODES)[number];

export const COLLAPSE_TIMINGS = ["completion", "next-input"] as const;

export type CollapseTiming = (typeof COLLAPSE_TIMINGS)[number];

export const FOLDED_REPLIES = ["all", "final"] as const;

export type FoldedReplies = (typeof FOLDED_REPLIES)[number];

export const DEFAULT_TRANSCRIPT_VIEW_MODE: TranscriptViewMode = "compact";
export const DEFAULT_COLLAPSE_TIMING: CollapseTiming = "completion";
export const DEFAULT_FOLDED_REPLIES: FoldedReplies = "final";

/** Unknown or missing persisted values read as the product defaults. */
export function normalizeTranscriptView(value: unknown): TranscriptViewMode {
  if (
    value === "compact" ||
    value === "standard" ||
    value === "detailed" ||
    value === "verbose"
  ) {
    return value;
  }
  // Legacy two-mode values from DSH read as detailed without being offered.
  if (value === "normal" || value === "expanded") return "detailed";
  return DEFAULT_TRANSCRIPT_VIEW_MODE;
}

export function normalizeCollapseTiming(value: unknown): CollapseTiming {
  return value === "next-input" ? "next-input" : DEFAULT_COLLAPSE_TIMING;
}

export function normalizeFoldedReplies(value: unknown): FoldedReplies {
  return value === "all" || value === "final" ? value : DEFAULT_FOLDED_REPLIES;
}

/** Only an explicit `false` expands code blocks; absent and other values collapse. */
export function normalizeCodeBlockCollapsed(value: unknown): boolean {
  return value !== false;
}

/** Presentation capabilities that one work-details mode enables. */
export interface PresentationPolicy {
  /** Preference identity for layout resets and diagnostics. */
  readonly mode: TranscriptViewMode;
  /** Saved collapse timing; completion folds immediately after the answer. */
  readonly collapseTiming: CollapseTiming;
  /** Replies that stay visible while a completed turn folds. */
  readonly foldedReplies: FoldedReplies;
  /** Whether a normally completed turn folds its process rows behind the row. */
  readonly foldCompletedTurns: boolean;
  /** Collapsible group headers for all turns, historical turns only, or none. */
  readonly stepGrouping: "collapsed" | "history" | "none";
  /** Show the running command, path, query, or reasoning detail in group titles. */
  readonly liveProcessDetail: boolean;
  /** Whether a settled reasoning row previews its first line beside the title. */
  readonly settledReasoningPreview: boolean;
  /** Whether tool rows open by default, without a collapse action. */
  readonly programCallsOpen: boolean;
}

const POLICIES: Readonly<
  Record<
    TranscriptViewMode,
    Omit<PresentationPolicy, "collapseTiming" | "foldedReplies">
  >
> = {
  compact: {
    mode: "compact",
    foldCompletedTurns: true,
    stepGrouping: "collapsed",
    liveProcessDetail: false,
    settledReasoningPreview: false,
    programCallsOpen: false,
  },
  standard: {
    mode: "standard",
    foldCompletedTurns: true,
    stepGrouping: "collapsed",
    liveProcessDetail: true,
    settledReasoningPreview: true,
    programCallsOpen: false,
  },
  detailed: {
    mode: "detailed",
    foldCompletedTurns: true,
    stepGrouping: "history",
    liveProcessDetail: true,
    settledReasoningPreview: true,
    programCallsOpen: false,
  },
  verbose: {
    mode: "verbose",
    foldCompletedTurns: false,
    stepGrouping: "none",
    liveProcessDetail: false,
    settledReasoningPreview: true,
    programCallsOpen: true,
  },
};

const CACHE = new Map<string, PresentationPolicy>();

/** Resolve a stable policy for one detail mode, collapse timing and reply choice. */
export function presentationPolicyFor(
  mode: TranscriptViewMode,
  collapseTiming: CollapseTiming = DEFAULT_COLLAPSE_TIMING,
  foldedReplies: FoldedReplies = DEFAULT_FOLDED_REPLIES,
): PresentationPolicy {
  const key = `${mode}:${collapseTiming}:${foldedReplies}`;
  const cached = CACHE.get(key);
  if (cached) return cached;
  const policy: PresentationPolicy = {
    ...POLICIES[mode],
    collapseTiming,
    foldedReplies,
  };
  CACHE.set(key, policy);
  return policy;
}

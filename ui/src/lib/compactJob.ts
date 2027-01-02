import type { CompactEntry, CompactionJobView, Entry } from "../types";
import type { Translator } from "../locale/translate";

const CODE_HEAD = /^[A-Z][A-Z0-9_]*$/;

/** Machine code at the start of a job error (`CODE` or `CODE: detail`). */
export function compactFailureCode(raw: string | null | undefined): string {
  const head = (raw ?? "").trim().split(":")[0]?.trim() ?? "";
  return CODE_HEAD.test(head) ? head : "";
}

/** User-facing copy for a failed compaction; never the raw harness code. */
export function compactFailureMessage(
  t: Translator,
  raw: string | null | undefined,
): string {
  switch (compactFailureCode(raw)) {
    case "COMPACTION_NOT_SMALLER":
      return t("composer.compactFailed.notSmaller");
    case "COMPACTION_EMPTY_RANGE":
      return t("composer.compactFailed.emptyRange");
    case "COMPACTION_UNBALANCED":
      return t("composer.compactFailed.unbalanced");
    case "COMPACTION_MAX_TOKENS":
      return t("composer.compactFailed.maxTokens");
    case "COMPACTION_EMPTY_SUMMARY":
      return t("composer.compactFailed.emptySummary");
    case "COMPACTION_SERIALIZE":
    case "COMPACTION_SESSION_IO":
      return t("composer.compactFailed.writeFailed");
    case "COMPACTION_STALE":
      return t("composer.compactSuperseded");
    default:
      return t("composer.compactFailed");
  }
}

/** Transcript error for one job status, if that status should show a row. */
export function compactJobErrorMessage(
  t: Translator,
  job: Pick<CompactionJobView, "status" | "error">,
): string | undefined {
  switch (job.status) {
    case "no-history":
      return t("composer.compactNoHistory");
    case "cancelled":
      return t("composer.compactCancelled");
    case "superseded":
      return t("composer.compactSuperseded");
    case "failed":
      return compactFailureMessage(t, job.error);
    default:
      return undefined;
  }
}

/** `/compact` transport rejection, including harness codes in the message. */
export function compactCommandError(t: Translator, raw: string): string {
  const text = raw.trim();
  if (text === "no-history") return t("composer.compactNoHistory");
  if (text === "cancelled") return t("composer.compactCancelled");
  return compactFailureMessage(t, text);
}

function jobSummary(job: CompactionJobView): string {
  return typeof job.summary === "string" ? job.summary.trim() : "";
}

function compactSignature(entry: CompactEntry): string {
  return `${entry.count}\0${(entry.summary ?? "").trim()}`;
}

function sameCompactFold(
  entry: CompactEntry,
  count: number,
  summary: string,
): boolean {
  if (entry.error) return false;
  if (entry.count !== count) return false;
  const existing = (entry.summary ?? "").trim();
  if (summary && existing && existing !== summary) return false;
  return true;
}

/** Drop adjacent compact rows that show the same fold. */
export function dedupeAdjacentCompacts(entries: Entry[]): Entry[] {
  const next: Entry[] = [];
  for (const entry of entries) {
    const previous = next[next.length - 1];
    if (
      entry.kind === "compact" &&
      !entry.error &&
      previous?.kind === "compact" &&
      !previous.error &&
      compactSignature(entry) === compactSignature(previous)
    ) {
      if (entry.jobId && !previous.jobId) {
        next[next.length - 1] = { ...previous, jobId: entry.jobId };
      }
      continue;
    }
    next.push(entry);
  }
  return next.length === entries.length ? entries : next;
}

/**
 * Compact rows that landed after an assistant belong with the folded
 * history above that reply, matching the live fold (spliced in front of the
 * running assistant). History JSONL often stores the checkpoint after the
 * round, so reopen would otherwise drop the fold under the usage row.
 */
export function placeCompactsBeforeLive(entries: Entry[]): Entry[] {
  const next: Entry[] = [];
  let changed = false;
  for (const entry of entries) {
    if (entry.kind !== "compact") {
      next.push(entry);
      continue;
    }
    let insertAt = next.length;
    for (let i = next.length - 1; i >= 0; i--) {
      const item = next[i];
      if (item.kind === "compact") continue;
      if (item.kind === "assistant") insertAt = i;
      break;
    }
    if (insertAt !== next.length) changed = true;
    next.splice(insertAt, 0, entry);
  }
  return changed ? next : entries;
}

/** Dedupe identical compact rows and keep them in front of the live reply. */
export function normalizeCompactRows(entries: Entry[]): Entry[] {
  return placeCompactsBeforeLive(dedupeAdjacentCompacts(entries));
}

/**
 * Upsert one background compaction job row by job id (dedupe on reconnect).
 *
 * Automatic passes only appear once they fold history (or already have a
 * row). Manual jobs show every state. The fold body is the checkpoint
 * summary, never a placeholder ellipsis. An applied job that matches a
 * history checkpoint (no jobId) merges into that row instead of stacking.
 */
export function applyCompactJob(
  previous: Entry[],
  job: CompactionJobView,
  error?: string,
  insertBeforeIndex = -1,
): Entry[] {
  const isManual = job.source === "manual" || job.trigger === "manual";
  const shadowed = job.shadowed ?? 0;
  const summary = jobSummary(job);
  const existingIndex = previous.findIndex(
    (entry) => entry.kind === "compact" && entry.jobId === job.id,
  );
  const appliedFold =
    job.status === "applied" && (shadowed > 0 || summary.length > 0);
  if (existingIndex === -1 && !isManual && !appliedFold) {
    return previous;
  }
  const live =
    job.status === "queued" || job.status === "running" || job.status === "ready";
  const count = job.status === "applied" ? shadowed : 0;
  if (existingIndex !== -1) {
    const next = [...previous];
    const current = next[existingIndex] as CompactEntry;
    next[existingIndex] = {
      ...current,
      count,
      live,
      error,
      summary: summary || current.summary,
    };
    return normalizeCompactRows(next);
  }
  const historyIndex =
    appliedFold && !error
      ? previous.findIndex(
          (entry) =>
            entry.kind === "compact" &&
            !entry.jobId &&
            sameCompactFold(entry, count, summary),
        )
      : -1;
  if (historyIndex !== -1) {
    const next = [...previous];
    const current = next[historyIndex] as CompactEntry;
    next[historyIndex] = {
      ...current,
      jobId: job.id,
      count,
      live,
      error,
      summary: summary || current.summary,
    };
    return normalizeCompactRows(next);
  }
  const entry: CompactEntry = {
    kind: "compact",
    id: `compact-job-${job.id}`,
    jobId: job.id,
    timestamp: job.updatedAt ?? job.createdAt ?? Date.now(),
    count,
    summary,
    live,
    error,
  };
  const next = [...previous];
  if (insertBeforeIndex === -1) next.push(entry);
  else next.splice(insertBeforeIndex, 0, entry);
  return normalizeCompactRows(next);
}

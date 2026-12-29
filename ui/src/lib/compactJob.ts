import type { CompactEntry, CompactionJobView, Entry } from "../types";

function jobSummary(job: CompactionJobView): string {
  return typeof job.summary === "string" ? job.summary.trim() : "";
}

/**
 * Upsert one background compaction job row by job id (dedupe on reconnect).
 *
 * Automatic passes only appear once they fold history (or already have a
 * row). Manual jobs show every state. The fold body is the checkpoint
 * summary, never a placeholder ellipsis.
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
    return next;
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
  if (insertBeforeIndex === -1) return [...previous, entry];
  const next = [...previous];
  next.splice(insertBeforeIndex, 0, entry);
  return next;
}

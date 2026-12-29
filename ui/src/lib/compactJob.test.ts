import test from "node:test";
import assert from "node:assert/strict";
import { applyCompactJob } from "./compactJob.ts";
import type { CompactEntry, CompactionJobView, Entry } from "../types.ts";

function job(partial: Partial<CompactionJobView> = {}): CompactionJobView {
  return {
    id: "job-1",
    source: "auto",
    status: "applied",
    shadowed: 31,
    summary: "Earlier work on the weather report.",
    ...partial,
  };
}

function compactAt(entries: Entry[], index = 0): CompactEntry {
  const entry = entries[index];
  assert.equal(entry?.kind, "compact");
  if (entry?.kind !== "compact") throw new Error("not compact");
  return entry;
}

test("an applied job paints the checkpoint summary in the fold", () => {
  const entries = applyCompactJob([], job());
  const compact = compactAt(entries);
  assert.equal(compact.count, 31);
  assert.equal(compact.summary, "Earlier work on the weather report.");
  assert.equal(compact.live, false);
});

test("later job events keep an earlier summary when the payload omits it", () => {
  const first = applyCompactJob([], job());
  const next = applyCompactJob(first, job({ summary: undefined, pruned: 2 }));
  assert.equal(compactAt(next).summary, "Earlier work on the weather report.");
  assert.equal(compactAt(next).count, 31);
});

test("auto prune-only jobs do not add an empty fold", () => {
  const entries = applyCompactJob(
    [],
    job({ shadowed: 0, pruned: 12, summary: "" }),
  );
  assert.deepEqual(entries, []);
});

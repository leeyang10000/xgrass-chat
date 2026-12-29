import test from "node:test";
import assert from "node:assert/strict";
import {
  applyCompactJob,
  compactCommandError,
  compactFailureMessage,
  compactJobErrorMessage,
} from "./compactJob.ts";
import { translate } from "../locale/translate.ts";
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

const t = (key: string, vars?: Record<string, string | number>) =>
  translate("zh", key, vars);

test("COMPACTION_NOT_SMALLER becomes a plain-language skip reason", () => {
  assert.equal(
    compactFailureMessage(t, "COMPACTION_NOT_SMALLER"),
    "这次压缩没能腾出空间：生成的摘要并不比原文更短。",
  );
  assert.equal(
    compactFailureMessage(
      t,
      "COMPACTION_NOT_SMALLER: summary is not smaller than the shadowed content",
    ),
    "这次压缩没能腾出空间：生成的摘要并不比原文更短。",
  );
  assert.equal(
    compactJobErrorMessage(t, {
      status: "failed",
      error: "COMPACTION_NOT_SMALLER",
    }),
    "这次压缩没能腾出空间：生成的摘要并不比原文更短。",
  );
});

test("unknown compaction failures stay generic and hide the raw code", () => {
  assert.equal(
    compactFailureMessage(t, "HTTP 400: model missing"),
    "压缩未能完成，请稍后重试。",
  );
  assert.equal(compactCommandError(t, "no-history"), "暂无可压缩的历史记录。");
});

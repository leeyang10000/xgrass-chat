import test from "node:test";
import assert from "node:assert/strict";
import {
  applyCompactJob,
  compactCommandError,
  compactFailureMessage,
  compactJobErrorMessage,
  normalizeCompactRows,
} from "./compactJob.ts";
import { translate } from "../locale/translate.ts";
import type {
  AssistantEntry,
  CompactEntry,
  CompactionJobView,
  Entry,
} from "../types.ts";
import { newAssistant } from "../turns.ts";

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

function historyCompact(partial: Partial<CompactEntry> = {}): CompactEntry {
  return {
    kind: "compact",
    id: "history-compact-0",
    timestamp: 1,
    count: 5,
    summary: "Earlier work on the weather report.",
    ...partial,
  };
}

function liveAssistant(): AssistantEntry {
  return { ...newAssistant(2), live: true, finalized: false };
}

test("an applied job merges into a matching history compact row", () => {
  const entries = applyCompactJob([historyCompact()], job({ shadowed: 5 }));
  assert.equal(entries.length, 1);
  const compact = compactAt(entries);
  assert.equal(compact.id, "history-compact-0");
  assert.equal(compact.jobId, "job-1");
  assert.equal(compact.count, 5);
  assert.equal(compact.summary, "Earlier work on the weather report.");
});

test("adjacent identical compact rows collapse to one", () => {
  const entries = normalizeCompactRows([
    historyCompact(),
    historyCompact({ id: "history-compact-1" }),
  ]);
  assert.equal(entries.length, 1);
  assert.equal(compactAt(entries).id, "history-compact-0");
});

test("compact rows after the live assistant move in front of it", () => {
  const assistant = liveAssistant();
  const entries = normalizeCompactRows([assistant, historyCompact()]);
  assert.equal(entries.length, 2);
  assert.equal(entries[0]?.kind, "compact");
  assert.equal(entries[1]?.kind, "assistant");
  if (entries[1]?.kind === "assistant") {
    assert.equal(entries[1].id, assistant.id);
    assert.equal(entries[1].live, true);
  }
});

test("compact rows after a historical assistant move in front of it", () => {
  const assistant = { ...newAssistant(2), live: false, finalized: true };
  const user = {
    kind: "user" as const,
    id: "user-1",
    timestamp: 1,
    text: "你好",
  };
  const entries = normalizeCompactRows([user, assistant, historyCompact()]);
  assert.deepEqual(
    entries.map((entry) => entry.kind),
    ["user", "compact", "assistant"],
  );
});

test("a checkpoint between two rounds stays with the preceding reply", () => {
  const first = { ...newAssistant(2), live: false, finalized: true };
  const second = { ...newAssistant(4), live: false, finalized: true };
  const prompt = (id: string, text: string) => ({
    kind: "user" as const,
    id,
    timestamp: 1,
    text,
  });
  const entries = normalizeCompactRows([
    prompt("user-1", "first"),
    first,
    historyCompact(),
    prompt("user-2", "after"),
    second,
  ]);
  assert.deepEqual(
    entries.map((entry) =>
      entry.kind === "user" ? entry.text : entry.kind,
    ),
    ["first", "compact", "assistant", "after", "assistant"],
  );
});

test("a job inserted after a live assistant still lands in front of it", () => {
  const assistant = liveAssistant();
  const entries = applyCompactJob([assistant], job({ shadowed: 5 }), undefined, -1);
  assert.equal(entries.length, 2);
  assert.equal(entries[0]?.kind, "compact");
  assert.equal(entries[1]?.kind, "assistant");
});

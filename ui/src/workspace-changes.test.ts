import test from "node:test";
import assert from "node:assert/strict";
import { historyToEntries } from "./history.ts";
import { translate } from "./locale/translate.ts";
import {
  CHANGE_NO_EXTENSION,
  changeExtensionCounts,
  changeFileExtension,
  changeTree,
  changedFileCount,
  changedLineTotals,
  expandedChangeFolders,
  filterChangeTree,
  formatChangeCount,
  hunkRows,
  resolveWorkspacePath,
  splitRows,
  visibleChangedFiles,
} from "./workspace-changes.ts";
import type { WorkspaceChangesSummary } from "./types.ts";

const summary: WorkspaceChangesSummary = {
  turn: 1,
  cwd: "/work/tasks/1",
  files: [
    { path: "tank.html", display: "tank.html", added: 503, deleted: 0 },
  ],
  total: 1,
  added: 503,
  deleted: 0,
};

test("changed-files title and aggregate counts match the card copy", () => {
  assert.equal(
    translate("zh", "changes.title", { count: formatChangeCount(changedFileCount(summary)) }),
    "改动了 1 个文件",
  );
  assert.equal(
    translate("en", "changes.title", { count: formatChangeCount(changedFileCount(summary)) }),
    "Changed 1 files",
  );
  assert.equal(changedFileCount(summary), 1);
  const totals = changedLineTotals(summary);
  assert.equal(translate("zh", "changes.added", { count: formatChangeCount(totals.added) }), "+503");
  assert.equal(translate("zh", "changes.deleted", { count: formatChangeCount(totals.deleted) }), "-0");
});

test("a single file still yields one rendered row and paths resolve against cwd", () => {
  const rows = visibleChangedFiles(summary.files, false);
  assert.equal(rows.length, 1);
  assert.equal(rows[0].display, "tank.html");
  assert.equal(resolveWorkspacePath(summary.cwd, "tank.html"), "/work/tasks/1/tank.html");
  assert.equal(resolveWorkspacePath(summary.cwd, "C:\\out\\a.txt"), "C:\\out\\a.txt");
});

test("the list folds past four rows and expands on demand", () => {
  const files = Array.from({ length: 6 }, (_, index) => ({
    path: `f${index}.txt`,
    display: `f${index}.txt`,
    added: 1,
    deleted: 0,
  }));
  assert.equal(visibleChangedFiles(files, false).length, 4);
  assert.equal(visibleChangedFiles(files, true).length, 6);
});

test("unified hunks number both sides", () => {
  const rows = hunkRows({
    oldStart: 2,
    oldLines: 3,
    newStart: 2,
    newLines: 3,
    lines: [" keep", "-old", "+new", " tail"],
  });
  assert.deepEqual(
    rows.map((row) => [row.kind, row.oldNo, row.newNo, row.text]),
    [
      ["context", 2, 2, "keep"],
      ["del", 3, undefined, "old"],
      ["add", undefined, 3, "new"],
      ["context", 4, 4, "tail"],
    ],
  );
});

test("split rows pair deletions and additions and leave extra additions blank", () => {
  const rows = splitRows({
    oldStart: 1,
    oldLines: 4,
    newStart: 1,
    newLines: 4,
    lines: [" a", "-b", "+B", "+c", " d"],
  });
  assert.deepEqual(
    rows.map((row) => ({
      left: row.left ? [row.left.no, row.left.kind, row.left.text] : null,
      right: row.right ? [row.right.no, row.right.kind, row.right.text] : null,
    })),
    [
      { left: [1, "context", "a"], right: [1, "context", "a"] },
      { left: [2, "del", "b"], right: [2, "add", "B"] },
      { left: null, right: [3, "add", "c"] },
      { left: [3, "context", "d"], right: [4, "context", "d"] },
    ],
  );
});

test("history rebuilds the changed-files card on an assistant row", () => {
  const { entries } = historyToEntries({
    messages: [
      {
        role: "assistant",
        text: "",
        thinking: "",
        timestamp: 1,
        tools: [],
        stopReason: "stop",
        taskReport: {
          taskId: 7,
          subAgentId: 1,
          subAgentName: "agent",
          task: "build tank",
          summary: "done",
          status: "completed",
        },
        workspaceChanges: summary,
      },
    ],
    schedules: [],
  });
  const entry = entries[0];
  assert.equal(entry.kind, "assistant");
  if (entry.kind !== "assistant") return;
  assert.equal(entry.workspaceChanges?.length, 1);
  assert.equal(entry.workspaceChanges?.[0].files[0].path, "tank.html");
  assert.equal(entry.workspaceChanges?.[0].added, 503);
});

test("changed files nest into folders and sort folders before files", () => {
  const tree = changeTree([
    { path: "pkg/api/openai/strata.go", display: "pkg/api/openai/strata.go", added: 2, deleted: 0 },
    { path: "docs/guide.md", display: "docs/guide.md", added: 1, deleted: 0 },
    { path: "README.md", display: "README.md", added: 0, deleted: 1 },
    { path: "docs/dev/linux.md", display: "docs/dev/linux.md", added: 3, deleted: 0 },
  ]);
  assert.deepEqual(
    tree.map((node) => node.name),
    ["docs", "pkg", "README.md"],
  );
  const docs = tree[0];
  assert.equal(docs.kind, "folder");
  if (docs.kind !== "folder") return;
  assert.deepEqual(
    docs.children.map((node) => node.name),
    ["dev", "guide.md"],
  );
});

test("the compare tree filter keeps ancestor folders of matching files", () => {
  const tree = changeTree([
    { path: "pkg/api/openai/strata.go", display: "pkg/api/openai/strata.go", added: 1, deleted: 0 },
    { path: "pkg/api/openai/chat.go", display: "pkg/api/openai/chat.go", added: 1, deleted: 0 },
    { path: "docs/guide.md", display: "docs/guide.md", added: 1, deleted: 0 },
  ]);
  const filtered = filterChangeTree(tree, "STRATA");
  assert.equal(filtered.length, 1);
  assert.equal(filtered[0].kind, "folder");
  if (filtered[0].kind !== "folder") return;
  assert.equal(filtered[0].name, "pkg");
  const files = filterChangeTree(tree, "nope");
  assert.equal(files.length, 0);
  assert.deepEqual(expandedChangeFolders(filtered), [
    "pkg",
    "pkg/api",
    "pkg/api/openai",
  ]);
});

test("extension counts sort by frequency and the filter keeps checked types", () => {
  const files = [
    { path: "a.go", display: "a.go", added: 1, deleted: 0 },
    { path: "b.go", display: "pkg/b.go", added: 1, deleted: 0 },
    { path: "c.json", display: "c.json", added: 1, deleted: 0 },
    { path: "Makefile", display: "Makefile", added: 1, deleted: 0 },
  ];
  assert.equal(changeFileExtension("pkg/b.go"), ".go");
  assert.equal(changeFileExtension("Makefile"), CHANGE_NO_EXTENSION);
  assert.deepEqual(changeExtensionCounts(files), [
    { ext: ".go", count: 2 },
    { ext: ".json", count: 1 },
    { ext: CHANGE_NO_EXTENSION, count: 1 },
  ]);
  const tree = changeTree(files);
  const onlyGo = filterChangeTree(tree, { extensions: new Set([".go"]) });
  assert.deepEqual(
    onlyGo.map((node) => node.name),
    ["pkg", "a.go"],
  );
});

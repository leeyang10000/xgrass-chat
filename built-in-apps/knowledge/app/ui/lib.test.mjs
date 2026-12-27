import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const Lib = require("./lib.js");

test("knowledge access hash, query and host paths follow the built-in capability convention", () => {
  assert.equal(Lib.parseAccessHash("#knowledgeAccess=abc123", "knowledgeAccess"), "abc123");
  assert.equal(Lib.parseAccessHash("#libraryAccess=nope", "knowledgeAccess"), "");
  assert.equal(Lib.buildQuery({ collectionId: "col-1", offset: 0 }), "?collectionId=col-1&offset=0");
  const nested = "/apps/release/knowledge/ui/ui/index.html";
  assert.equal(Lib.hostCapabilityBase(nested, "knowledge"), "/apps/release/knowledge/knowledge");
  assert.equal(Lib.hostFocusPath(nested), "/apps/release/knowledge/focus");
});

test("supported upload types are limited to PDF DOCX PPTX Markdown and TXT", () => {
  for (const name of ["a.pdf", "b.docx", "c.pptx", "d.md", "e.markdown", "f.txt", "F.TXT"]) {
    assert.equal(Lib.isSupportedFile(name), true, name);
  }
  for (const name of ["a.exe", "b.html", "c.svg", "noext", "", ".md", "dir/readme.md"]) {
    if (name === "dir/readme.md") {
      assert.equal(Lib.isSupportedFile(name), true);
      continue;
    }
    assert.equal(Lib.isSupportedFile(name), false, name);
  }
  assert.equal(Lib.fileTypeLabel("report.markdown"), "MD");
  assert.equal(Lib.fileTypeLabel("slides.pptx"), "PPTX");
});

test("chunk planning and small helpers avoid zero/NaN pagination", () => {
  assert.deepEqual(Lib.planChunks(0), { chunks: 0, chunkSize: 0 });
  assert.deepEqual(Lib.planChunks(512 * 1024), { chunks: 1, chunkSize: 512 * 1024 });
  assert.deepEqual(Lib.planChunks(512 * 1024 + 1, 512 * 1024), {
    chunks: 2,
    chunkSize: 512 * 1024,
  });
  assert.equal(Lib.pdfPageSpec(0), "1");
  assert.equal(Lib.pdfPageSpec(3), "1-3");
  assert.equal(Lib.pdfPageSpec(25), "1-8");
  assert.equal(Lib.formatBytes(2048), "2.0 KB");
  assert.equal(Lib.validateDocumentId("kb-abc_1.2"), true);
  assert.equal(Lib.validateDocumentId("../x"), false);
});

test("knowledge static UI never injects HTML and uses the access header with chunked uploads", () => {
  const app = readFileSync(new URL("./app.js", import.meta.url), "utf8");
  assert.ok(!app.includes("innerHTML"));
  assert.ok(!app.includes("eval("));
  assert.ok(!app.includes("document.write"));
  assert.ok(!app.includes("EventSource"));
  assert.ok(app.includes("x-knowledge-access"));
  assert.ok(app.includes("knowledgeAccess"));
  assert.ok(app.includes('hostCapabilityBase(window.location.pathname, "knowledge")'));
  assert.ok(app.includes("uploads"));
  assert.ok(app.includes("chunks"));
  assert.ok(app.includes("from-artifact"));
});

/* ----------------------------- redesign logic ----------------------------- */

test("layoutMode degrades to a stacked single column below 720px", () => {
  assert.equal(Lib.layoutMode(375), "stack");
  assert.equal(Lib.layoutMode(719), "stack");
  assert.equal(Lib.layoutMode(720), "two");
  assert.equal(Lib.layoutMode(1024), "two");
  assert.equal(Lib.layoutMode(1100), "full");
  assert.equal(Lib.layoutMode(1440), "full");
  assert.equal(Lib.layoutMode(0), "full");
});

test("selection state machine: click, ctrl-toggle, shift-range, select-all and prune", () => {
  const order = ["a", "b", "c", "d", "e"];
  let sel = Lib.selectionEmpty();
  assert.equal(Lib.selectionState(sel, order), "none");

  sel = Lib.selectionClick(sel, order, "b", {});
  assert.deepEqual(sel.ids, ["b"]);
  sel = Lib.selectionClick(sel, order, "d", { ctrl: true });
  assert.deepEqual(sel.ids, ["b", "d"]);
  assert.equal(Lib.selectionState(sel, order), "some");
  sel = Lib.selectionClick(sel, order, "d", { meta: true });
  assert.deepEqual(sel.ids, ["b"]);

  sel = Lib.selectionClick(Lib.selectionSet(sel, "b"), order, "e", { shift: true });
  assert.deepEqual(sel.ids, ["b", "c", "d", "e"]);
  assert.equal(sel.anchor, "b");
  sel = Lib.selectionClick(sel, order, "a", { shift: true });
  assert.deepEqual(sel.ids, ["a", "b"]);

  sel = Lib.selectionToggleAll(sel, order);
  assert.equal(Lib.selectionState(sel, order), "all");
  sel = Lib.selectionToggleAll(sel, order);
  assert.deepEqual(sel.ids, []);

  const kept = Lib.selectionPrune({ ids: ["a", "x", "c"], anchor: "x" }, order);
  assert.deepEqual(kept.ids, ["a", "c"]);
  assert.equal(kept.anchor, null);
  assert.equal(Lib.selectionRange(Lib.selectionEmpty(), order, "zzz").ids.length, 0);
});

test("summarizeBatch counts successes and keeps failed ids for retry", () => {
  const result = Lib.summarizeBatch([
    { id: "a", ok: true },
    { id: "b", ok: false },
    { id: "c", ok: true },
  ]);
  assert.deepEqual(result, { ok: 2, failed: 1, failedIds: ["b"], total: 3 });
});

test("upload queue: legal transitions, progress capped before indexing, retry and cancel", () => {
  let item = Lib.createUploadItem(1, { name: "a.pdf", size: 2048, collectionId: "default" });
  assert.equal(item.state, "queued");

  assert.equal(Lib.uploadStep(item, { type: "chunk", index: 0 }), item, "chunk before start is ignored");
  item = Lib.uploadStep(item, { type: "start" });
  item = Lib.uploadStep(item, { type: "created", uploadId: "up-1", chunks: 4 });
  assert.equal(item.state, "uploading");
  assert.equal(item.uploadId, "up-1");
  item = Lib.uploadStep(item, { type: "chunk", index: 1 });
  assert.equal(item.chunksDone, 2);
  assert.ok(Math.abs(item.progress - 0.475) < 1e-9);
  item = Lib.uploadStep(item, { type: "chunk", index: 3 });
  assert.ok(item.progress <= 0.95);
  item = Lib.uploadStep(item, { type: "indexing" });
  assert.equal(item.state, "indexing");
  item = Lib.uploadStep(item, { type: "done" });
  assert.equal(item.state, "done");
  assert.equal(item.progress, 1);
  assert.equal(Lib.uploadStep(item, { type: "cancel" }), item, "a finished upload cannot be cancelled");

  let failed = Lib.uploadStep(Lib.uploadStep(Lib.createUploadItem(2, { name: "b.pdf", size: 10 }), { type: "start" }), {
    type: "fail",
    code: "payload_too_large",
    message: "too big",
  });
  assert.equal(failed.state, "error");
  assert.equal(failed.errorCode, "payload_too_large");
  failed = Lib.uploadStep(failed, { type: "retry" });
  assert.equal(failed.state, "queued");
  assert.equal(failed.attempts, 1);
  assert.equal(failed.uploadId, null);
  assert.equal(failed.error, "");

  const cancelled = Lib.uploadStep(Lib.createUploadItem(3, { name: "c.md", size: 5 }), { type: "cancel" });
  assert.equal(cancelled.state, "cancelled");
  assert.equal(Lib.uploadStep(cancelled, { type: "retry" }).state, "queued");
});

test("upload scheduling honours the concurrency limit and the summary aggregates progress", () => {
  const make = (id, state, progress = 0) => ({ ...Lib.createUploadItem(id, { name: id + ".md", size: 1 }), state, progress });
  const items = [make(1, "uploading", 0.5), make(2, "queued"), make(3, "queued"), make(4, "done", 1), make(5, "error"), make(6, "cancelled")];
  assert.deepEqual(Lib.nextToStart(items, 2), [2]);
  assert.deepEqual(Lib.nextToStart(items, 3), [2, 3]);
  assert.deepEqual(Lib.nextToStart(items, 0), [], "a bad limit falls back to one slot");

  const summary = Lib.uploadQueueSummary(items);
  assert.equal(summary.total, 6);
  assert.equal(summary.active, 1);
  assert.equal(summary.queued, 2);
  assert.equal(summary.done, 1);
  assert.equal(summary.failed, 1);
  assert.equal(summary.cancelled, 1);
  assert.equal(summary.busy, true);
  assert.ok(Math.abs(summary.progress - 1.5 / 5) < 1e-9, "cancelled items do not count");
  assert.equal(Lib.uploadQueueSummary([]).busy, false);
});

test("classifyError maps backend codes and HTTP statuses to human message keys", () => {
  assert.equal(Lib.classifyError({ code: "payload_too_large" }), "tooLarge");
  assert.equal(Lib.classifyError({ code: "EXTRACT_FAILED" }), "extract");
  assert.equal(Lib.classifyError({ code: "not_found" }), "expired");
  assert.equal(Lib.classifyError({ code: "UNAUTHORIZED" }), "auth");
  assert.equal(Lib.classifyError({ code: "HTTP_413", status: 413 }), "tooLarge");
  assert.equal(Lib.classifyError({ code: "HTTP_503", status: 503 }), "service");
  assert.equal(Lib.classifyError({ message: "Failed to fetch" }), "network");
  assert.equal(Lib.classifyError({ code: "weird" }), "unknown");
  assert.equal(Lib.classifyError(null), "unknown");
});

test("search results group by document, dedupe pages and keep docId + pageNo for deep links", () => {
  const data = {
    total: 2,
    documents: [
      {
        id: "doc-1",
        name: "Guide.pdf",
        collectionId: "col-a",
        matches: [
          { page: 3, pageNo: 3, title: "Setup", snippet: "install the tool" },
          { page: 3, pageNo: 3, title: "Setup", snippet: "duplicate" },
          { pageNo: 7, snippet: "later" },
        ],
      },
      { id: "../bad", name: "x", matches: [{ page: 1 }] },
      { id: "doc-2", name: "Notes.md", collectionId: "col-b", matches: [] },
    ],
  };
  const grouped = Lib.groupSearchResults(data, (id) => ({ "col-a": "Work", "col-b": "Home" })[id]);
  assert.equal(grouped.groups.length, 2, "unsafe document ids are dropped");
  assert.equal(grouped.groups[0].collectionName, "Work");
  assert.deepEqual(grouped.groups[0].matches.map((m) => m.page), [3, 7]);
  assert.deepEqual(grouped.hits, [
    { docId: "doc-1", page: 3, groupIndex: 0, matchIndex: 0 },
    { docId: "doc-1", page: 7, groupIndex: 0, matchIndex: 1 },
  ]);
  assert.equal(grouped.hitCount, 2);
  assert.equal(grouped.total, 2);
  assert.deepEqual(Lib.groupSearchResults(null).groups, []);
});

test("highlight ranges are case-insensitive, merged and safe for CJK and empty input", () => {
  assert.deepEqual(Lib.highlightRanges("Install the tool, then install again", "install"), [[0, 7], [23, 30]]);
  assert.deepEqual(Lib.highlightRanges("abcdef", "bc cd"), [[1, 4]], "overlapping tokens merge");
  assert.deepEqual(Lib.highlightRanges("知识库支持检索", "知识库"), [[0, 3]]);
  assert.deepEqual(Lib.highlightRanges("anything", "   "), []);
  assert.deepEqual(Lib.highlightRanges("", "x"), []);
  assert.deepEqual(Lib.highlightRanges("no match", "zzz"), []);

  const parts = Lib.splitByRanges("a-bb-c", [[2, 4]]);
  assert.deepEqual(parts, [
    { text: "a-", hit: false },
    { text: "bb", hit: true },
    { text: "-c", hit: false },
  ]);
  assert.deepEqual(Lib.splitByRanges("plain", []), [{ text: "plain", hit: false }]);
});

test("roving index handles arrows, Home/End, paging and empty lists", () => {
  assert.equal(Lib.rovingIndex(0, 5, "ArrowDown"), 1);
  assert.equal(Lib.rovingIndex(4, 5, "ArrowDown"), 4);
  assert.equal(Lib.rovingIndex(0, 5, "ArrowUp"), 0);
  assert.equal(Lib.rovingIndex(2, 5, "Home"), 0);
  assert.equal(Lib.rovingIndex(2, 5, "End"), 4);
  assert.equal(Lib.rovingIndex(2, 50, "PageDown"), 12);
  assert.equal(Lib.rovingIndex(5, 50, "PageUp"), 0);
  assert.equal(Lib.rovingIndex(0, 0, "ArrowDown"), -1);
  assert.equal(Lib.rovingIndex(0, 5, "x"), -1);
});

test("tree keyboard navigation: arrows, Home/End, expand/collapse and parent jump", () => {
  const rows = [
    { id: "all", parentId: null },
    { id: "recent", parentId: null },
    { id: "group", parentId: null },
    { id: "col-a", parentId: "group" },
    { id: "col-b", parentId: "group" },
  ];
  assert.deepEqual(Lib.treeVisibleRows(rows, []).map((r) => r.id), ["all", "recent", "group"]);
  assert.deepEqual(Lib.treeVisibleRows(rows, ["group"]).map((r) => r.id), ["all", "recent", "group", "col-a", "col-b"]);

  assert.equal(Lib.treeKey(rows, [], "all", "ArrowDown").focusId, "recent");
  assert.equal(Lib.treeKey(rows, [], "group", "ArrowDown").focusId, "group", "collapsed children are skipped");
  assert.equal(Lib.treeKey(rows, ["group"], "group", "ArrowDown").focusId, "col-a");
  assert.equal(Lib.treeKey(rows, ["group"], "all", "End").focusId, "col-b");
  assert.equal(Lib.treeKey(rows, ["group"], "col-b", "Home").focusId, "all");
  assert.equal(Lib.treeKey(rows, [], "all", "ArrowUp").focusId, "all");

  const opened = Lib.treeKey(rows, [], "group", "ArrowRight");
  assert.deepEqual(opened.expanded, ["group"]);
  assert.equal(opened.focusId, "group");
  assert.equal(Lib.treeKey(rows, ["group"], "group", "ArrowRight").focusId, "col-a", "right on an open node enters it");

  const closed = Lib.treeKey(rows, ["group"], "group", "ArrowLeft");
  assert.deepEqual(closed.expanded, []);
  assert.equal(Lib.treeKey(rows, ["group"], "col-b", "ArrowLeft").focusId, "group", "left on a leaf goes to the parent");
  assert.equal(Lib.treeKey(rows, [], "all", "ArrowRight").focusId, "all", "leaf right is a no-op");
  assert.equal(Lib.treeKey([], [], "x", "ArrowDown").focusId, null);
});

test("command palette ranking prefers prefix and substring hits over loose subsequences", () => {
  const commands = [
    { id: "import", label: "Import files", keywords: "upload add" },
    { id: "search", label: "Search all documents" },
    { id: "refresh", label: "Refresh" },
  ];
  assert.deepEqual(Lib.rankCommands(commands, "").map((c) => c.id), ["import", "search", "refresh"]);
  assert.equal(Lib.rankCommands(commands, "imp")[0].id, "import");
  assert.equal(Lib.rankCommands(commands, "upload")[0].id, "import", "keywords match");
  assert.equal(Lib.rankCommands(commands, "srch")[0].id, "search", "subsequence match");
  assert.deepEqual(Lib.rankCommands(commands, "qqq"), []);
  assert.ok(Lib.fuzzyScore("re", "Refresh") > Lib.fuzzyScore("re", "Search all documents"));
});

test("outline flattening and page windows", () => {
  const outline = Lib.flattenOutline({
    title: "Doc",
    node_id: "0",
    start_index: 1,
    end_index: 9,
    nodes: [
      { title: "One", node_id: "1", start_index: 1, end_index: 4, nodes: [{ title: "One.a", node_id: "2", start_index: 2, end_index: 3 }] },
      { title: "Two", node_id: "3", start_index: 5, end_index: 9 },
    ],
  });
  assert.deepEqual(outline.map((n) => [n.title, n.level, n.start, n.end]), [
    ["Doc", 0, 1, 9],
    ["One", 1, 1, 4],
    ["One.a", 2, 2, 3],
    ["Two", 1, 5, 9],
  ]);
  assert.equal(Lib.flattenOutline([{ title: "A", start_index: 1, end_index: 2 }]).length, 1, "split parts arrive as arrays");
  assert.deepEqual(Lib.flattenOutline(null), []);

  assert.equal(Lib.clampPage(0, 5), 1);
  assert.equal(Lib.clampPage(99, 5), 5);
  assert.equal(Lib.clampPage("x", 5), 1);
  assert.deepEqual(Lib.pageNumbers(3), [1, 2, 3]);
  assert.deepEqual(Lib.pageNumbers(0), []);
  assert.equal(Lib.pageNumbers(5000).length, 2000);
  assert.deepEqual(Lib.pageWindow(4, 5, 3), { start: 4, end: 5, spec: "4-5" });
  assert.deepEqual(Lib.pageWindow(2, 5, 1), { start: 2, end: 2, spec: "2" });
  assert.deepEqual(Lib.pageWindow(1, 0, 2), { start: 1, end: 2, spec: "1-2" });
});

test("document status is derived from UI context because the store only records completed", () => {
  assert.equal(Lib.documentStatus({ id: "a", status: "completed", page_count: 3 }), "ready");
  assert.equal(Lib.documentStatus({ id: "a", status: "completed", page_count: 3 }, { indexingIds: ["a"] }), "indexing");
  assert.equal(Lib.documentStatus({ id: "a", status: "completed", page_count: 3 }, { failedIds: ["a"], indexingIds: ["a"] }), "failed");
  assert.equal(Lib.documentStatus({ id: "a", status: "processing" }), "indexing");
  assert.equal(Lib.documentStatus({ id: "a", status: "error" }), "failed");
  assert.equal(Lib.documentStatus({ id: "a", status: "completed", page_count: 0 }), "failed");
});

test("sortDocuments is stable and supports name, pages, type and time", () => {
  const docs = [
    { id: "1", name: "b.pdf", page_count: 2, created_at: "2026-01-02" },
    { id: "2", name: "a.md", page_count: 9, created_at: "2026-01-03" },
    { id: "3", name: "c.pdf", page_count: 2, created_at: "2026-01-01" },
  ];
  assert.deepEqual(Lib.sortDocuments(docs, "name", "asc").map((d) => d.id), ["2", "1", "3"]);
  assert.deepEqual(Lib.sortDocuments(docs, "pages", "desc").map((d) => d.id), ["2", "1", "3"]);
  assert.deepEqual(Lib.sortDocuments(docs, "type", "asc").map((d) => d.id), ["2", "1", "3"]);
  assert.deepEqual(Lib.sortDocuments(docs, "time", "desc").map((d) => d.id), ["2", "1", "3"]);
  assert.equal(docs[0].id, "1", "input is not mutated");
});

test("relative time, drag payloads and artifact ids are validated", () => {
  const now = Date.parse("2026-12-27T12:00:00Z");
  assert.equal(Lib.formatRelative("2026-12-27T11:59:50Z", "en", now), "just now");
  assert.equal(Lib.formatRelative("2026-12-27T11:30:00Z", "en", now), "30 min ago");
  assert.equal(Lib.formatRelative("2026-12-27T09:00:00Z", "zh", now), "3 小时前");
  assert.equal(Lib.formatRelative("2026-12-25T12:00:00Z", "en", now), "2d ago");
  assert.equal(Lib.formatRelative("2026-11-01T12:00:00Z", "en", now), "2026-11-01");
  assert.equal(Lib.formatRelative("nope", "en", now), "");

  assert.equal(Lib.isFileDrag(["text/plain", "Files"]), true);
  assert.equal(Lib.isFileDrag([Lib.DOC_DRAG_TYPE]), false);
  assert.equal(Lib.isFileDrag(null), false);
  assert.deepEqual(Lib.decodeDragDocs(Lib.encodeDragDocs(["a", "../b", "c"])), ["a", "c"]);
  assert.deepEqual(Lib.decodeDragDocs("{not json"), []);
  assert.deepEqual(Lib.decodeDragDocs('{"a":1}'), []);

  assert.equal(Lib.validateArtifactId("art-1f:2.x"), true);
  assert.equal(Lib.validateArtifactId("bad/id"), false);
  assert.equal(Lib.validateArtifactId(""), false);
});

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const Lib = require("./lib.js");

test("library access token is read from the fragment and other fragments are ignored", () => {
  assert.equal(Lib.parseAccessHash("#libraryAccess=abc123", "libraryAccess"), "abc123");
  assert.equal(Lib.parseAccessHash("#x=1&libraryAccess=a%2Fb&y=2", "libraryAccess"), "a/b");
  assert.equal(Lib.parseAccessHash("", "libraryAccess"), "");
  assert.equal(Lib.parseAccessHash("#browserAccess=nope", "libraryAccess"), "");
});

test("host API paths resolve beside /ui/, not beside the nested entry HTML", () => {
  const nested = "/apps/release/library/ui/ui/index.html";
  const shallow = "/apps/release/library/ui/index.html";
  assert.equal(Lib.appRootFromPath(nested), "/apps/release/library");
  assert.equal(Lib.hostCapabilityBase(nested, "library"), "/apps/release/library/library");
  assert.equal(Lib.hostFocusPath(nested), "/apps/release/library/focus");
  assert.equal(Lib.hostCapabilityBase(shallow, "library"), "/apps/release/library/library");
  assert.equal(Lib.hostFocusPath(shallow), "/apps/release/library/focus");
  assert.equal(Lib.hostCapabilityBase("/apps/dev/7/library/ui/ui/index.html", "library"), "/apps/dev/7/library/library");
});

test("query builder, filters and preview helpers", () => {
  assert.equal(Lib.buildQuery({ offset: 0, limit: 10, taskId: "" }), "?offset=0&limit=10");
  assert.equal(Lib.buildQuery({ pages: "1-3,7", q: "a b" }), "?pages=1-3%2C7&q=a%20b");
  assert.equal(Lib.buildQuery({}), "");
  assert.equal(Lib.isAllowedImageMime("image/png"), true);
  assert.equal(Lib.isAllowedImageMime("image/jpeg"), true);
  assert.equal(Lib.isAllowedImageMime("image/webp"), true);
  assert.equal(Lib.isAllowedImageMime("image/gif"), true);
  assert.equal(Lib.isAllowedImageMime("image/bmp"), true);
  assert.equal(Lib.isAllowedImageMime("image/svg+xml"), true);
  assert.equal(Lib.isAllowedImageMime("image/avif"), true);
  assert.equal(Lib.isAllowedImageMime("image/x-icon"), true);
  assert.equal(Lib.isAllowedImageMime("text/html"), false);
  assert.equal(Lib.isPdfMagic(Uint8Array.from([0x25, 0x50, 0x44, 0x46, 0x2d, 0x31])), true);
  assert.equal(Lib.isPdfMagic(Uint8Array.from([0x25, 0x50, 0x44, 0x46])), false, "needs the version hyphen");
  assert.equal(Lib.isPdfMagic(new TextEncoder().encode("<!doctype html>")), false);
  assert.deepEqual(Lib.filterParams({ offset: 0, limit: 30, taskId: "7", search: "a", kind: "text", since: "7d" }), {
    offset: 0, limit: 30, taskId: "7", search: "a", kind: "text", since: "7d",
  });
  assert.equal(Lib.previewStatusTextKey("missing"), "missing");
  assert.equal(Lib.previewStatusTextKey("too_large"), "tooLarge");
  assert.equal(Lib.previewStatusTextKey("unsupported"), "unsupported");
  assert.equal(Lib.formatBytes(1536), "1.5 KB");
});

const uiDir = new URL("./", import.meta.url);
const uiScripts = () => readdirSync(uiDir).filter((name) => name.endsWith(".js") && name !== "theme.js");

test("library static UI never injects untrusted HTML and keeps the transport contract", () => {
  const app = readFileSync(new URL("./app.js", import.meta.url), "utf8");
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8");
  for (const name of uiScripts()) {
    const source = readFileSync(new URL(name, uiDir), "utf8");
    for (const banned of ["innerHTML", "outerHTML", "insertAdjacentHTML", "eval(", "document.write"]) {
      assert.ok(!source.includes(banned), `${name} must not use ${banned}`);
    }
  }
  assert.ok(app.includes("x-library-access"));
  assert.ok(app.includes("libraryAccess"));
  assert.ok(app.includes('hostCapabilityBase(window.location.pathname, "library")'));
  assert.ok(app.includes("hostFocusPath"));
  assert.ok(!app.includes("../library"));
  assert.ok(!app.includes("../focus"));
  assert.ok(!html.includes("tab-kb"));
  assert.ok(!html.includes("kb-import"));
  assert.ok(!app.includes("isWorkspaceRelativePath"));
  assert.ok(app.includes("xgrass.openTaskPreview"));
  assert.ok(app.includes("xgrass.openKnowledgeImport"));
  assert.ok(app.includes("xgrass.tasksReady"));
  assert.ok(app.includes("xgrass.openLibraryTask"));
  assert.ok(app.includes("xgrass.libraryActive"));
  assert.ok(app.includes("focusSeq"));
  assert.ok(app.includes("/download"));
  assert.ok(app.includes("/preview"));
  assert.ok(app.includes("frame.srcdoc ="));
  assert.ok(app.includes('sandbox: "allow-scripts"'));
  assert.ok(app.includes('sandbox: ""'));
  assert.ok(app.includes("Lib.withStorageShim"));
  assert.ok(app.includes("withStorageShim"));
  assert.ok(app.includes("about:blank"));
  assert.ok(app.includes('removeAttribute("srcdoc")'));
  assert.ok(app.includes("createBlobUrls"));
  assert.ok(app.includes("Lib.isPdfMagic"));
});

test("library preview helpers: inline kinds, HTML storage shim and blob lifecycle", () => {
  for (const kind of ["text", "image", "html", "audio", "video", "pdf", "docx", "xlsx", "pptx", "archive"]) {
    assert.equal(Lib.isInlinePreviewKind(kind), true, kind);
  }
  assert.equal(Lib.isInlinePreviewKind("metadata"), false);
  assert.equal(Lib.isInlinePreviewKind(""), false);
  assert.equal(Lib.isInlinePreviewKind(null), false);

  const withHead = Lib.withStorageShim("<!doctype html><html><head><title>x</title></head><body></body></html>");
  const titleAt = withHead.indexOf("<title>");
  const shimAt = withHead.indexOf("localStorage");
  assert.ok(shimAt > withHead.indexOf("<head>"));
  assert.ok(shimAt < titleAt, "shim runs before the document's own head content");
  assert.ok(withHead.includes("sessionStorage"));
  assert.ok(withHead.includes("Object.defineProperty(window,n"));

  const withoutHead = Lib.withStorageShim("<p>hi</p>");
  assert.ok(withoutHead.startsWith(Lib.STORAGE_SHIM));
  assert.ok(withoutHead.endsWith("<p>hi</p>"));

  let seq = 0;
  const revoked = [];
  const tracker = Lib.createBlobUrls({
    createObjectURL: () => `blob:test-${++seq}`,
    revokeObjectURL: (url) => revoked.push(url),
  });
  const first = tracker.create(new Uint8Array([1, 2, 3]), "audio/mpeg");
  const second = tracker.create(new Uint8Array([4]), "video/mp4");
  assert.equal(first, "blob:test-1");
  assert.equal(second, "blob:test-2");
  assert.equal(tracker.size(), 2);
  tracker.revoke(first);
  assert.deepEqual(revoked, [first]);
  tracker.revoke("blob:unknown");
  assert.deepEqual(revoked, [first], "unknown URLs are not double-revoked");
  tracker.revokeAll();
  assert.deepEqual(revoked, [first, second]);
  assert.equal(tracker.size(), 0);
});

test("index.html loads theme.css before style.css, theme.js in <head>, and every script it needs", () => {
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8");
  const head = html.slice(0, html.indexOf("<body"));
  assert.ok(head.indexOf('href="theme.css"') !== -1 && head.indexOf('href="theme.css"') < head.indexOf('href="style.css"'));
  assert.ok(head.includes('<script src="theme.js"></script>'));
  const body = html.slice(html.indexOf("<body"));
  const order = ["lib.js", "i18n.js", "icons.js", "app.js"].map((name) => body.indexOf(`src="${name}"`));
  assert.ok(order.every((at) => at !== -1), "all scripts are referenced");
  assert.deepEqual([...order].sort((a, b) => a - b), order, "scripts load in dependency order");
  assert.ok(!/https?:\/\//.test(html), "no remote resources");
});

test("library mobile single-column view state switches panes and preserves selection/scroll", () => {
  assert.equal(Lib.isMobileViewport(320), true);
  assert.equal(Lib.isMobileViewport(640), true);
  assert.equal(Lib.isMobileViewport(641), false);
  assert.equal(Lib.isMobileViewport(1280), false);

  let view = Lib.createLibraryViewState();
  view = Lib.updateLibraryLayout(view, 1280);
  assert.equal(view.mobile, false);
  assert.equal(view.pane, "split");
  assert.equal(Lib.libraryPaneVisible(view, "list"), true);
  assert.equal(Lib.libraryPaneVisible(view, "detail"), true);

  view = Lib.updateLibraryLayout(view, 390);
  assert.equal(view.mobile, true);
  assert.equal(view.pane, "list");

  view = Lib.selectLibraryItem(view, "art-1");
  assert.equal(view.selectedId, "art-1");
  assert.equal(view.pane, "detail");
  view = Lib.libraryWithScroll(view, 120, 45);
  assert.equal(view.listScroll, 120);
  assert.equal(view.detailScroll, 45);

  view = Lib.libraryBack(view);
  assert.equal(view.pane, "list");
  assert.equal(view.selectedId, "art-1");
  assert.equal(view.listScroll, 120);
  assert.equal(view.detailScroll, 45);

  view = Lib.updateLibraryLayout(view, 1024);
  assert.equal(view.pane, "split");
  assert.equal(view.selectedId, "art-1");
  view = Lib.updateLibraryLayout(view, 360);
  assert.equal(view.pane, "detail");
  assert.equal(view.detailScroll, 45);

  view = Lib.libraryAfterDelete(view, "art-1");
  assert.equal(view.selectedId, null);
  assert.equal(view.pane, "list");
  assert.equal(view.detailScroll, 0);
  assert.equal(view.listScroll, 120);
  const keep = Lib.libraryAfterDelete(Lib.selectLibraryItem(view, "art-2"), "other");
  assert.equal(keep.selectedId, "art-2");
  assert.equal(keep.pane, "detail");
});

/* ------------------------- v2 gallery logic ------------------------- */

// Sunday 27 Dec 2026, local time (the week starts on Monday: 21 Dec).
const NOW = new Date(2026, 11, 27, 15, 0, 0).getTime();
const at = (month, day, hour = 10) => new Date(2026, month, day, hour, 0, 0).getTime();

test("timeBucket / groupByTime split today, yesterday, this week and earlier", () => {
  assert.equal(Lib.timeBucket(at(11, 27, 0), NOW), "today");
  assert.equal(Lib.timeBucket(at(11, 26, 23), NOW), "yesterday");
  assert.equal(Lib.timeBucket(at(11, 21, 8), NOW), "week");
  assert.equal(Lib.timeBucket(at(11, 20, 23), NOW), "earlier");
  assert.equal(Lib.timeBucket(NOW + 3600 * 1000, NOW), "today", "clock skew counts as today");
  assert.equal(Lib.timeBucket("not a date", NOW), "earlier");
  assert.equal(Lib.timeBucket(String(at(11, 27, 9)), NOW), "today", "numeric strings are accepted");

  const items = [
    { id: "a", deliveredAt: at(11, 27, 12) },
    { id: "b", deliveredAt: at(11, 27, 9) },
    { id: "c", deliveredAt: at(11, 26, 22) },
    { id: "d", deliveredAt: at(11, 22, 10) },
    { id: "e", deliveredAt: at(10, 1, 10) },
  ];
  const groups = Lib.groupByTime(items, NOW);
  assert.deepEqual(groups.map((group) => group.key), ["today", "yesterday", "week", "earlier"]);
  assert.deepEqual(groups[0].items.map((item) => item.id), ["a", "b"]);
  assert.deepEqual(Lib.groupByTime([items[0], items[4]], NOW).map((group) => group.key), ["today", "earlier"], "empty buckets are omitted");
  assert.deepEqual(Lib.groupByTime([], NOW), []);
  // Monday: yesterday is Sunday, so nothing falls in "this week" before today.
  const monday = new Date(2026, 11, 28, 9, 0, 0).getTime();
  assert.equal(Lib.timeBucket(at(11, 27, 12), monday), "yesterday");
  assert.equal(Lib.timeBucket(at(11, 26, 12), monday), "earlier");
});

test("formatWhen shows a clock time today and a date otherwise", () => {
  const today = Lib.formatWhen(at(11, 27, 9), NOW, "en");
  const older = Lib.formatWhen(at(10, 3, 9), NOW, "en");
  assert.ok(today.length > 0 && older.length > 0);
  assert.notEqual(today, older);
  assert.equal(Lib.formatWhen("", NOW, "en"), "");
});

test("facets: counts, totals, active chip and requests", () => {
  const counts = { text: 3, image: 2, pdf: 0, document: 1, sheet: 0, slide: 4, other: 5 };
  const facets = Lib.buildFacets(counts, "image");
  assert.deepEqual(facets.map((facet) => facet.kind), ["", "text", "image", "pdf", "document", "sheet", "slide", "other"]);
  assert.equal(facets[0].count, 15);
  assert.equal(facets[0].active, false);
  assert.equal(facets[2].active, true);
  assert.equal(facets[3].count, 0);
  assert.equal(Lib.buildFacets(counts, "bogus")[0].active, true, "unknown kinds fall back to All");

  const partial = Lib.buildFacets({ text: 3 }, "");
  assert.equal(partial[0].count, null, "All is unknown until every kind is known");
  assert.equal(partial[1].count, 3);
  assert.equal(partial[2].count, null);
  assert.equal(Lib.buildFacets(null, "")[0].active, true);

  const requests = Lib.facetRequests({ search: "q", kind: "text", since: "7d", taskId: "9" });
  assert.equal(requests.kinds.length, 7);
  assert.deepEqual(requests.kinds[1].query, { offset: 0, limit: 1, search: "q", since: "7d", taskId: "9", kind: "image" });
  assert.equal(requests.sources.taskId, undefined, "sources ignore the task filter so the picker stays complete");
  assert.equal(requests.sources.kind, undefined);
  assert.equal(requests.sources.limit, 1);

  assert.equal(Lib.hasActiveFilters({ search: "", kind: "", since: "", taskId: "" }), false);
  assert.equal(Lib.hasActiveFilters({ search: "", kind: "pdf", since: "", taskId: "" }), true);
  assert.equal(Lib.moreFilterCount({ since: "24h", taskId: "4", kind: "pdf" }), 2);
  assert.equal(Lib.moreFilterCount(null), 0);
  assert.equal(Lib.normalizeKind("PDF"), "pdf");
  assert.equal(Lib.normalizeKind("zip"), "");
});

test("mergeSources keeps newest first, de-duplicates and retains the active task", () => {
  const merged = Lib.mergeSources([{ taskId: 2, title: "b" }, { taskId: 5, title: "e" }, { taskId: 2, title: "dup" }, null], "9");
  assert.deepEqual(merged.map((entry) => entry.taskId), [9, 5, 2]);
  assert.equal(merged[2].title, "b");
  assert.deepEqual(Lib.mergeSources([{ taskId: 2 }], "2").map((entry) => entry.taskId), [2]);
  assert.deepEqual(Lib.mergeSources(null, ""), []);
});

test("mergePage appends incrementally, drops duplicates, ignores stale pages", () => {
  const page = (offset, ids, extra = {}) => ({ offset, items: ids.map((id) => ({ id })), total: 7, hasMore: true, ...extra });
  let state = { items: [], consumed: 0 };
  state = Lib.mergePage(state, page(0, ["a", "b", "c"]));
  assert.deepEqual(state.items.map((item) => item.id), ["a", "b", "c"]);
  assert.equal(state.consumed, 3);
  assert.equal(state.total, 7);
  assert.equal(state.hasMore, true);
  assert.deepEqual(state.added.map((item) => item.id), ["a", "b", "c"]);

  // A new delivery shifted the list: "c" reappears on the next page.
  const next = Lib.mergePage(state, page(3, ["c", "d", "e"]));
  assert.deepEqual(next.items.map((item) => item.id), ["a", "b", "c", "d", "e"]);
  assert.equal(next.consumed, 6, "duplicates still advance the server offset");
  assert.equal(next.duplicates, 1);
  assert.deepEqual(next.added.map((item) => item.id), ["d", "e"]);

  const stale = Lib.mergePage(next, page(0, ["z"]));
  assert.equal(stale.stale, true);
  assert.deepEqual(stale.items.map((item) => item.id), ["a", "b", "c", "d", "e"]);
  assert.equal(stale.consumed, 6);

  const last = Lib.mergePage(next, page(6, ["f"], { hasMore: false }));
  assert.equal(last.hasMore, false);
  const empty = Lib.mergePage(next, page(6, [], { hasMore: true }));
  assert.equal(empty.hasMore, false, "an empty page ends the scroll");
  assert.equal(Lib.mergePage(null, { items: [{ id: 1 }], total: 1, hasMore: false }).items.length, 1);
  // Items without an id are never rendered.
  assert.equal(Lib.mergePage({ items: [], consumed: 0 }, { offset: 0, items: [{}, { id: "x" }] }).items.length, 1);

  assert.equal(Lib.refreshLimit(0, 0), Lib.PAGE_SIZE);
  assert.equal(Lib.refreshLimit(120, 0), 100);
  assert.equal(Lib.refreshLimit(120, 100), 20);
  assert.equal(Lib.refreshLimit(10, 40), 1);
});

function box(left, top) {
  return { left, top, width: 100, height: 80 };
}
// Two time groups of a 3-column grid: 5 items, then 3 items further down.
const GRID = [box(0, 0), box(100, 0), box(200, 0), box(0, 100), box(100, 100), box(0, 260), box(100, 260), box(200, 260)];

test("navigate moves in two dimensions across rows and group boundaries", () => {
  assert.equal(Lib.navigate(GRID, 0, "ArrowRight"), 1);
  assert.equal(Lib.navigate(GRID, 2, "ArrowRight"), 3, "wraps to the next row in reading order");
  assert.equal(Lib.navigate(GRID, 7, "ArrowRight"), 7, "stops at the last item");
  assert.equal(Lib.navigate(GRID, 0, "ArrowLeft"), 0);
  assert.equal(Lib.navigate(GRID, 3, "ArrowLeft"), 2);
  assert.equal(Lib.navigate(GRID, 0, "ArrowDown"), 3);
  assert.equal(Lib.navigate(GRID, 2, "ArrowDown"), 4, "short last row: nearest column");
  assert.equal(Lib.navigate(GRID, 4, "ArrowDown"), 6, "crosses into the next group, same column");
  assert.equal(Lib.navigate(GRID, 6, "ArrowUp"), 4);
  assert.equal(Lib.navigate(GRID, 1, "ArrowUp"), 1, "top row stays put");
  assert.equal(Lib.navigate(GRID, 7, "ArrowDown"), 7, "bottom row stays put");
  assert.equal(Lib.navigate(GRID, 4, "Home"), 0);
  assert.equal(Lib.navigate(GRID, 4, "End"), 7);
  assert.equal(Lib.navigate(GRID, 0, "PageDown", { pageRows: 2 }), 5);
  assert.equal(Lib.navigate(GRID, 0, "PageDown", { pageRows: 1 }), 3);
  assert.equal(Lib.navigate(GRID, 7, "PageUp", { pageRows: 5 }), 1, "7 -> 4 -> 1: each step picks the nearest column in the row above");
  assert.equal(Lib.navigate(GRID, 3, "Enter"), null, "non-navigation keys are not handled");
  assert.equal(Lib.navigate([], 0, "ArrowDown"), -1);
  assert.equal(Lib.navigate(GRID, NaN, "ArrowRight"), 1, "a bad index starts from the first item");
  assert.equal(Lib.navigate(GRID, 99, "ArrowLeft"), 6, "an out-of-range index is clamped");
});

test("navigate treats the compact table as a single column", () => {
  const rows = [0, 1, 2, 3].map((i) => ({ left: 0, top: i * 30, width: 400, height: 30 }));
  assert.equal(Lib.navigate(rows, 0, "ArrowDown"), 1);
  assert.equal(Lib.navigate(rows, 3, "ArrowDown"), 3);
  assert.equal(Lib.navigate(rows, 2, "ArrowUp"), 1);
  assert.equal(Lib.navigate(rows, 1, "PageDown", { pageRows: 10 }), 3);
  assert.equal(Lib.stepIndex(2, 1, 4), 3);
  assert.equal(Lib.stepIndex(3, 1, 4), 3, "Quick Look clamps at the last file");
  assert.equal(Lib.stepIndex(0, -1, 4), 0);
  assert.equal(Lib.stepIndex(0, 1, 0), -1);
  assert.equal(Lib.cycleIndex(0, -1, 3), 2);
  assert.equal(Lib.cycleIndex(2, 1, 3), 0);
  assert.equal(Lib.cycleIndex(0, 1, 0), -1);
});

test("command palette ranking is fuzzy, prefers prefixes and searches keywords", () => {
  const commands = [
    { id: "grid", title: "Switch to grid view", keywords: "layout thumbnails" },
    { id: "refresh", title: "Refresh" },
    { id: "keys", title: "Show shortcuts", keywords: "keyboard help" },
    { id: "file", title: "report-final.md" },
  ];
  assert.deepEqual(Lib.rankCommands(commands, "").map((c) => c.id), ["grid", "refresh", "keys", "file"]);
  assert.deepEqual(Lib.rankCommands(commands, "ref").map((c) => c.id)[0], "refresh");
  assert.ok(Lib.rankCommands(commands, "grd").map((c) => c.id).includes("grid"), "subsequence match");
  assert.deepEqual(Lib.rankCommands(commands, "keyboard").map((c) => c.id), ["keys"]);
  assert.deepEqual(Lib.rankCommands(commands, "zzz"), []);
  assert.equal(Lib.fuzzyScore("", "anything"), 0);
  assert.equal(Lib.fuzzyScore("x", "abc"), -1);
  assert.ok(Lib.fuzzyScore("rep", "report") > Lib.fuzzyScore("rep", "a-big-prefix-zrepz"));
});

test("inspector layout is side by side when wide and stacked below 720px", () => {
  assert.equal(Lib.STACK_BREAKPOINT, 720);
  assert.equal(Lib.isStackedViewport(719), true);
  assert.equal(Lib.isStackedViewport(720), false);
  assert.equal(Lib.isStackedViewport(0), false);
  assert.deepEqual(Lib.inspectorLayout(1280, true), { stacked: false, showList: true, showInspector: true });
  assert.deepEqual(Lib.inspectorLayout(1280, false), { stacked: false, showList: true, showInspector: false });
  assert.deepEqual(Lib.inspectorLayout(375, true), { stacked: true, showList: false, showInspector: true });
  assert.deepEqual(Lib.inspectorLayout(375, false), { stacked: true, showList: true, showInspector: false });
});

test("orderByGroup is a stable sort into display order so palette selection matches what is shown", () => {
  const items = [
    { id: "f1", group: "files" },
    { id: "a1", group: "actions" },
    { id: "k1", group: "filters" },
    { id: "a2", group: "actions" },
    { id: "x1", group: "other" },
    { id: "f2", group: "files" },
  ];
  const ordered = Lib.orderByGroup(items, ["actions", "filters", "files"]);
  assert.deepEqual(ordered.map((item) => item.id), ["a1", "a2", "k1", "f1", "f2", "x1"]);
  assert.deepEqual(items.map((item) => item.id), ["f1", "a1", "k1", "a2", "x1", "f2"], "the input is not mutated");
  assert.deepEqual(Lib.orderByGroup(null, ["a"]), []);
  assert.deepEqual(Lib.orderByGroup([{ id: 1 }], null).map((item) => item.id), [1]);
});

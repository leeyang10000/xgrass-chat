import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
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
  assert.equal(Lib.isAllowedImageMime("image/svg+xml"), false);
  assert.equal(Lib.isAllowedImageMime("text/html"), false);
  assert.deepEqual(Lib.filterParams({ offset: 0, limit: 30, taskId: "7", search: "a", kind: "text", since: "7d" }), {
    offset: 0, limit: 30, taskId: "7", search: "a", kind: "text", since: "7d",
  });
  assert.equal(Lib.previewStatusTextKey("missing"), "missing");
  assert.equal(Lib.previewStatusTextKey("too_large"), "tooLarge");
  assert.equal(Lib.previewStatusTextKey("unsupported"), "unsupported");
  assert.equal(Lib.formatBytes(1536), "1.5 KB");
});

test("library static UI never injects untrusted HTML and removes KB tabs/manual task paths", () => {
  const app = readFileSync(new URL("./app.js", import.meta.url), "utf8");
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8");
  assert.ok(!app.includes("innerHTML"));
  assert.ok(!app.includes("eval("));
  assert.ok(!app.includes("document.write"));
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
  assert.ok(app.includes("/download"));
  assert.ok(app.includes("/preview"));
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

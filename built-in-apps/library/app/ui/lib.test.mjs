import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const Lib = require("./lib.js");

test("library access token is read from the fragment and other fragments are ignored", () => {
  assert.equal(Lib.parseAccessHash("#libraryAccess=abc123", "libraryAccess"), "abc123");
  assert.equal(
    Lib.parseAccessHash("#x=1&libraryAccess=a%2Fb&y=2", "libraryAccess"),
    "a/b",
  );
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
  assert.equal(
    Lib.hostCapabilityBase("/apps/dev/7/library/ui/ui/index.html", "library"),
    "/apps/dev/7/library/library",
  );
});

test("query builder omits empty values and encodes parameters", () => {
  assert.equal(Lib.buildQuery({ offset: 0, limit: 10, taskId: "" }), "?offset=0&limit=10");
  assert.equal(
    Lib.buildQuery({ pages: "1-3,7", q: "a b" }),
    "?pages=1-3%2C7&q=a%20b",
  );
  assert.equal(Lib.buildQuery({}), "");
});

test("image preview mime whitelist rejects svg and html", () => {
  assert.equal(Lib.isAllowedImageMime("image/png"), true);
  assert.equal(Lib.isAllowedImageMime("image/jpeg"), true);
  assert.equal(Lib.isAllowedImageMime("image/webp"), true);
  assert.equal(Lib.isAllowedImageMime("image/svg+xml"), false);
  assert.equal(Lib.isAllowedImageMime("text/html"), false);
});

test("library static UI never injects untrusted HTML", () => {
  const app = readFileSync(new URL("./app.js", import.meta.url), "utf8");
  assert.ok(!app.includes("innerHTML"), "app.js must use textContent/DOM nodes only");
  assert.ok(!app.includes("eval("), "app.js must not evaluate strings");
  assert.ok(!app.includes("document.write"), "app.js must not use document.write");
  assert.ok(app.includes("x-library-access"), "HTTP calls use the dedicated access header");
  assert.ok(app.includes("libraryAccess"), "access token comes from the URL fragment");
  assert.ok(app.includes("confirm_required"), "schema pruning requires confirmation");
  assert.ok(
    app.includes('hostCapabilityBase(window.location.pathname, "library")'),
    "host API base is resolved from the nested UI path",
  );
  assert.ok(app.includes("hostFocusPath"), "focus poll uses the host path helper");
  assert.ok(!app.includes("../library"), "must not use a relative host API path");
  assert.ok(!app.includes("../focus"), "must not use a relative focus path");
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

  view = Lib.selectLibraryItem(view, "doc-1");
  assert.equal(view.selectedId, "doc-1");
  assert.equal(view.pane, "detail");
  view = Lib.libraryWithScroll(view, 120, 45);
  assert.equal(view.listScroll, 120);
  assert.equal(view.detailScroll, 45);

  // Back shows the list but keeps the selected item and both scroll positions.
  view = Lib.libraryBack(view);
  assert.equal(view.pane, "list");
  assert.equal(view.selectedId, "doc-1");
  assert.equal(view.listScroll, 120);
  assert.equal(view.detailScroll, 45);

  // Rotate to desktop split and back to mobile: selection + scroll survive.
  view = Lib.updateLibraryLayout(view, 1024);
  assert.equal(view.pane, "split");
  assert.equal(view.selectedId, "doc-1");
  assert.equal(view.listScroll, 120);
  view = Lib.updateLibraryLayout(view, 360);
  assert.equal(view.pane, "detail");
  assert.equal(view.selectedId, "doc-1");
  assert.equal(view.detailScroll, 45);

  // Deleting the current item clears selection and returns mobile to the list.
  view = Lib.libraryAfterDelete(view, "doc-1");
  assert.equal(view.selectedId, null);
  assert.equal(view.pane, "list");
  assert.equal(view.detailScroll, 0);
  assert.equal(view.listScroll, 120);
  // Deleting another item keeps the current selection.
  const keep = Lib.libraryAfterDelete(Lib.selectLibraryItem(view, "doc-2"), "other");
  assert.equal(keep.selectedId, "doc-2");
  assert.equal(keep.pane, "detail");
});

test("library import/reindex only accepts workspace-relative paths", () => {
  for (const good of ["docs/guide.md", "report.pdf", "a/b/c.txt"]) {
    assert.equal(Lib.isWorkspaceRelativePath(good), true, good);
  }
  for (const bad of [
    "",
    "   ",
    "/etc/passwd",
    "\\server\\share",
    "C:/Windows/win.ini",
    "c:\\temp\\a.md",
    "../secret.md",
    "docs/../secret.md",
    "./docs/a.md",
    "docs//a.md",
    "docs\\a.md",
    "https://example.com/a.md",
    "file:///tmp/a.md",
    "docs/a\u0000.md",
  ]) {
    assert.equal(Lib.isWorkspaceRelativePath(bad), false, bad);
  }
});

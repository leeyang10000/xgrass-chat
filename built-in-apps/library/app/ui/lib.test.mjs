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

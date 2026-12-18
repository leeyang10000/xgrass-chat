import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const Lib = require("./lib.js");

test("browser access token comes from the URL fragment", () => {
  assert.equal(Lib.parseAccessHash("#browserAccess=xyz789", "browserAccess"), "xyz789");
  assert.equal(Lib.parseAccessHash("#libraryAccess=no", "browserAccess"), "");
  assert.equal(Lib.parseAccessHash("", "browserAccess"), "");
});

test("websocket URL follows the page scheme and relative host route", () => {
  assert.equal(
    Lib.buildWsUrl("http://127.0.0.1:4000/apps/release/browser/ui/index.html#browserAccess=t", "../browser/stream"),
    "ws://127.0.0.1:4000/apps/release/browser/browser/stream",
  );
  assert.equal(
    Lib.buildWsUrl("https://example.test/apps/release/browser/ui/index.html", "../browser/stream"),
    "wss://example.test/apps/release/browser/browser/stream",
  );
});

test("address normalization only produces http(s) or passes schemes through for server rejection", () => {
  assert.equal(Lib.normalizeAddress("example.com/path"), "https://example.com/path");
  assert.equal(Lib.normalizeAddress("localhost:8080/x"), "http://localhost:8080/x");
  assert.equal(Lib.normalizeAddress("127.0.0.1:3000"), "http://127.0.0.1:3000");
  assert.equal(Lib.normalizeAddress("file:///etc/passwd"), "file:///etc/passwd");
  assert.equal(Lib.normalizeAddress("  "), "");
});

test("canvas mapping accounts for letterboxing and viewport CSS pixels", () => {
  const rect = { left: 100, top: 50, width: 400, height: 300 };
  const meta = { viewportWidth: 800, viewportHeight: 600, pageScaleFactor: 1 };
  assert.deepEqual(Lib.mapCanvasPoint(100, 50, rect, meta), { x: 0, y: 0 });
  assert.deepEqual(Lib.mapCanvasPoint(300, 200, rect, meta), { x: 400, y: 300 });
  assert.deepEqual(Lib.mapCanvasPoint(500, 350, rect, meta), { x: 800, y: 600 });
  // Points outside the canvas clamp to the viewport.
  assert.deepEqual(Lib.mapCanvasPoint(0, 0, rect, meta), { x: 0, y: 0 });
  assert.deepEqual(Lib.mapCanvasPoint(900, 900, rect, meta), { x: 800, y: 600 });
});

test("canvas fit keeps aspect ratio and viewport clamping enforces bounds", () => {
  const box = Lib.fitCanvasBox(500, 400, 800, 600);
  assert.equal(box.width, 500);
  assert.equal(box.height, 375);
  assert.deepEqual(Lib.clampViewport(50, 9999, 9), { width: 160, height: 2160, dpr: 4 });
  assert.deepEqual(Lib.clampViewport(1000.4, 700.6, 2), { width: 1000, height: 701, dpr: 2 });
});

test("modifier bitmask matches CDP alt/ctrl/meta/shift bits", () => {
  assert.equal(Lib.modifiersBitmask({}), 0);
  assert.equal(
    Lib.modifiersBitmask({ altKey: true, ctrlKey: true, metaKey: true, shiftKey: true }),
    15,
  );
  assert.equal(Lib.modifiersBitmask({ ctrlKey: true, shiftKey: true }), 10);
});

test("browser static UI uses safe DOM APIs and dedicated auth", () => {
  const app = readFileSync(new URL("./app.js", import.meta.url), "utf8");
  assert.ok(!app.includes("innerHTML"), "app.js must not use innerHTML");
  assert.ok(!app.includes("eval("), "app.js must not evaluate strings");
  assert.ok(app.includes("browserAccess"), "access token from fragment");
  assert.ok(app.includes("WebSocket"), "stream over websocket");
  assert.ok(app.includes('type: "auth"'), "first websocket packet authenticates");
  assert.ok(app.includes("compositionend"), "IME composition commits text");
  assert.ok(app.includes("releaseInputs"), "blur releases pressed keys and pointer");
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8");
  assert.ok(html.includes("lib.js") && html.includes("app.js"));
  assert.ok(!/https?:\/\//.test(html), "static UI must not embed external URLs");
});

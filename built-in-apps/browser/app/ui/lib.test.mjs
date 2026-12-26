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

test("host API paths resolve beside /ui/, not beside the nested entry HTML", () => {
  const nested = "/apps/release/browser/ui/ui/index.html";
  const shallow = "/apps/release/browser/ui/index.html";
  assert.equal(Lib.appRootFromPath(nested), "/apps/release/browser");
  assert.equal(Lib.hostCapabilityBase(nested, "browser"), "/apps/release/browser/browser");
  assert.equal(Lib.hostFocusPath(nested), "/apps/release/browser/focus");
  assert.equal(Lib.hostCapabilityBase(shallow, "browser"), "/apps/release/browser/browser");
  assert.equal(Lib.hostFocusPath(shallow), "/apps/release/browser/focus");
  assert.equal(
    Lib.hostCapabilityBase("/apps/dev/7/browser/ui/ui/index.html", "browser"),
    "/apps/dev/7/browser/browser",
  );
});

test("websocket URL follows the page scheme and relative host route", () => {
  const nested = "http://127.0.0.1:4000/apps/release/browser/ui/ui/index.html#browserAccess=t";
  const base = Lib.hostCapabilityBase("/apps/release/browser/ui/ui/index.html", "browser");
  assert.equal(
    Lib.buildWsUrl(nested, base + "/stream"),
    "ws://127.0.0.1:4000/apps/release/browser/browser/stream",
  );
  assert.equal(
    Lib.buildWsUrl(
      "https://example.test/apps/release/browser/ui/ui/index.html",
      Lib.hostCapabilityBase("/apps/release/browser/ui/ui/index.html", "browser") + "/stream",
    ),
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

test("quality presets map to jpeg quality and frame stride", () => {
  assert.deepEqual(Lib.qualityPreset("smooth"), { name: "smooth", jpeg: 50, everyNthFrame: 2 });
  assert.deepEqual(Lib.qualityPreset("balanced"), { name: "balanced", jpeg: 80, everyNthFrame: 1 });
  assert.deepEqual(Lib.qualityPreset("sharp"), { name: "sharp", jpeg: 92, everyNthFrame: 1 });
  assert.equal(Lib.normalizeQuality("sharp"), "sharp");
  assert.equal(Lib.normalizeQuality("bogus"), "balanced");
  assert.equal(Lib.normalizeQuality(null), "balanced");
  assert.deepEqual(Lib.qualityPreset(undefined), { name: "balanced", jpeg: 80, everyNthFrame: 1 });
});

test("pointer move throttle and double-click detection", () => {
  assert.equal(Lib.pointerMoveAllowed(1000, 0, false), true);
  assert.equal(Lib.pointerMoveAllowed(1050, 1000, false), false);
  assert.equal(Lib.pointerMoveAllowed(1080, 1000, false), true);
  assert.equal(Lib.pointerMoveAllowed(1020, 1000, true), false);
  assert.equal(Lib.pointerMoveAllowed(1032, 1000, true), true);
  const base = { button: "left", at: 1000, point: { x: 10, y: 10 } };
  const near = { button: "left", at: 1300, point: { x: 14, y: 13 } };
  assert.equal(Lib.clickCountFor(base, near), 2);
  assert.equal(Lib.clickCountFor(base, { button: "left", at: 1401, point: { x: 10, y: 10 } }), 1);
  assert.equal(Lib.clickCountFor(base, { button: "left", at: 1200, point: { x: 17, y: 10 } }), 1);
  assert.equal(Lib.clickCountFor(base, { button: "right", at: 1200, point: { x: 10, y: 10 } }), 1);
  assert.equal(Lib.clickCountFor(null, near), 1);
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
  assert.ok(
    app.includes('hostCapabilityBase(window.location.pathname, "browser")'),
    "host API base is resolved from the nested UI path",
  );
  assert.ok(app.includes("apiBase + \"/stream\""), "websocket uses the host capability base");
  assert.ok(app.includes("void createTab(normalized)"), "address bar creates a tab when none is open");
  assert.ok(app.includes("clickCount"), "double-click sends clickCount");
  assert.ok(app.includes('msg.code === "BUSY"'), "BUSY overflow errors are ignored");
  assert.ok(app.includes("takeControl"), "agent tabs expose take-control");
  assert.ok(app.includes("tabBusy"), "create/close are guarded against re-entry");
  assert.ok(app.includes("xgrass.browser.quality"), "quality persists in localStorage");
  assert.ok(app.includes("createTouchGesture"), "canvas uses touch gesture classifier");
  assert.ok(app.includes("createWheelCoalescer"), "wheel deltas are coalesced");
  assert.ok(app.includes("mapCanvasDelta"), "touch scroll reuses canvas coordinate conversion");
  assert.ok(app.includes("pointerType"), "touch and mouse pointers are distinguished");
  assert.ok(!app.includes("../browser"), "must not use a relative host API path");
  assert.ok(!app.includes("../focus"), "must not use a relative focus path");
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8");
  assert.ok(html.includes("lib.js") && html.includes("app.js"));
  assert.ok(html.includes('id="quality"'), "toolbar has a quality selector");
  assert.ok(html.includes('id="control-overlay"'), "canvas has a control overlay");
  assert.ok(!/https?:\/\//.test(html), "static UI must not embed external URLs");
});

test("canvas delta conversion maps CSS pixels to viewport pixels and clamps invalid rects", () => {
  const rect = { left: 100, top: 50, width: 400, height: 300 };
  const meta = { viewportWidth: 800, viewportHeight: 600, pageScaleFactor: 1 };
  assert.deepEqual(Lib.mapCanvasDelta(40, 30, rect, meta), { dx: 80, dy: 60 });
  assert.deepEqual(Lib.mapCanvasDelta(40, 30, { width: 0, height: 0 }, meta), { dx: 0, dy: 0 });
  assert.deepEqual(Lib.mapCanvasDelta(10, -10, rect, { viewportWidth: 400, viewportHeight: 300, pageScaleFactor: 2 }), { dx: 20, dy: -20 });
});

test("touch gesture distinguishes tap vs single-finger scroll and never emits mouse before tap end", () => {
  const gesture = Lib.createTouchGesture({ threshold: 8 });
  assert.equal(gesture.begin(1, 100, 100) !== null, true);
  // Second finger is ignored while one gesture is active.
  assert.equal(gesture.begin(2, 120, 120), null);
  let move = gesture.move(1, 103, 104);
  assert.equal(move.scrolling, false);
  assert.equal(move.exceeded, false);
  // Crossing the threshold turns into scrolling.
  move = gesture.move(1, 104, 112);
  assert.equal(move.scrolling, true);
  assert.equal(move.exceeded, true);
  assert.equal(gesture.move(2, 200, 200), null);
  const scrollEnd = gesture.end(1);
  assert.equal(scrollEnd.tap, false);
  assert.equal(scrollEnd.scrolling, true);
  assert.equal(gesture.state(), null);

  // Small movement stays a tap and ends with tap=true.
  gesture.begin(3, 50, 50);
  gesture.move(3, 53, 52);
  const tapEnd = gesture.end(3);
  assert.equal(tapEnd.tap, true);
  assert.equal(tapEnd.scrolling, false);

  // Pointer cancel resets without producing a tap.
  gesture.begin(4, 10, 10);
  gesture.move(4, 10, 40);
  const cancelled = gesture.cancel(4);
  assert.deepEqual(cancelled, { pointerId: 4, wasScrolling: true });
  assert.equal(gesture.end(4), null);
});

test("browser UI negotiates binary frames, acks draws and pauses hidden panels", () => {
  const app = readFileSync(new URL("./app.js", import.meta.url), "utf8");
  assert.ok(app.includes("binary-jpeg-v1"), "auth advertises binary capability");
  assert.ok(app.includes("webrtc-v1"), "auth advertises webrtc capability");
  assert.ok(app.includes("hasWebRtcCapability"), "client gates RTC on advertised webrtc-v1");
  assert.ok(app.includes("RTCPeerConnection"), "WebRTC peer connection is used when advertised");
  assert.ok(app.includes("requestVideoFrameCallback"), "first video frame uses rVFC when available");
  assert.ok(app.includes('type: "rtcOffer"'), "client sends rtcOffer");
  assert.ok(app.includes('type: "rtcPresented"'), "first decoded frame acknowledges rtcPresented");
  assert.ok(app.includes("setVisible\", visible: visible"), "hide and show both send setVisible");
  assert.ok(app.includes("decodeBinaryFrame"), "binary envelope decoder is used");
  assert.ok(app.includes("createFrameScheduler"), "frames use bounded decode scheduler");
  assert.ok(app.includes("createImageBitmap"), "binary JPEG prefers createImageBitmap");
  assert.ok(app.includes('type: "frameAck"'), "drawn frames are acknowledged");
  assert.ok(app.includes("frameId"), "frames are ordered by independent frameId");
  assert.ok(app.includes('type: "setVisible"'), "hidden panels pause transmission");
  assert.ok(app.includes("xgrass.app.visibility"), "parent visibility messages are handled");
  assert.ok(app.includes("busy"), "BUSY input overflow is surfaced to the user");
  assert.ok(!app.includes("state.frameSeq"), "subscription seq is not reused as frame sequence");
});

test("WebRTC capability helper is opt-in and ignores unknown values", () => {
  assert.equal(Lib.hasWebRtcCapability(["binary-jpeg-v1", "webrtc-v1"]), true);
  assert.equal(Lib.hasWebRtcCapability(["binary-jpeg-v1"]), false);
  assert.equal(Lib.hasWebRtcCapability(null), false);
});

test("binary JPEG frame envelope validates version, bounds and JPEG bytes", () => {
  const header = {
    tabId: "tab-1",
    seq: 7,
    frameId: 12,
    viewportWidth: 800,
    viewportHeight: 600,
    dpr: 2,
    metadata: { deviceWidth: 1600, deviceHeight: 1200, pageScaleFactor: 1 },
  };
  const headerBytes = new TextEncoder().encode(JSON.stringify(header));
  const jpeg = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 1, 2, 3, 4]);
  const envelope = new Uint8Array(5 + headerBytes.length + jpeg.length);
  envelope[0] = 1;
  new DataView(envelope.buffer).setUint32(1, headerBytes.length, false);
  envelope.set(headerBytes, 5);
  envelope.set(jpeg, 5 + headerBytes.length);
  const decoded = Lib.decodeBinaryFrame(envelope);
  assert.ok(decoded);
  assert.equal(decoded.tabId, "tab-1");
  assert.equal(decoded.seq, 7);
  assert.equal(decoded.frameId, 12);
  assert.equal(decoded.metadata.viewportWidth, 800);
  assert.equal(decoded.metadata.viewportHeight, 600);
  assert.equal(decoded.metadata.dpr, 2);
  assert.deepEqual(Array.from(decoded.jpeg), Array.from(jpeg));

  // Wrong version, truncated payload, oversized header, bad JPEG magic and bad JSON all reject.
  const wrongVersion = envelope.slice();
  wrongVersion[0] = 2;
  assert.equal(Lib.decodeBinaryFrame(wrongVersion), null);
  assert.equal(Lib.decodeBinaryFrame(envelope.slice(0, 5 + headerBytes.length + 1)), null);
  const hugeHeader = new Uint8Array(10);
  hugeHeader[0] = 1;
  new DataView(hugeHeader.buffer).setUint32(1, 4097, false);
  assert.equal(Lib.decodeBinaryFrame(hugeHeader), null);
  const badJpeg = envelope.slice();
  badJpeg[5 + headerBytes.length] = 0x00;
  assert.equal(Lib.decodeBinaryFrame(badJpeg), null);
  const badJsonHeader = new TextEncoder().encode("{not json");
  const badEnvelope = new Uint8Array(5 + badJsonHeader.length + jpeg.length);
  badEnvelope[0] = 1;
  new DataView(badEnvelope.buffer).setUint32(1, badJsonHeader.length, false);
  badEnvelope.set(badJsonHeader, 5);
  badEnvelope.set(jpeg, 5 + badJsonHeader.length);
  assert.equal(Lib.decodeBinaryFrame(badEnvelope), null);
  // A non-binary JSON frame still decodes through the base64 fallback helper.
  assert.deepEqual(Array.from(Lib.base64ToBytes("/9j/")), [0xff, 0xd8, 0xff]);
});

test("frame scheduler keeps one in-flight decode and replaces stale latest candidates", async () => {
  const pending = [];
  let generationStarts = 0;
  const delivered = [];
  const scheduler = Lib.createFrameScheduler({
    decode: (frame) => {
      generationStarts += 1;
      return new Promise((resolve) => pending.push({ frame, resolve }));
    },
    deliver: (result) => delivered.push(result),
  });
  scheduler.enqueue({ id: 1 });
  scheduler.enqueue({ id: 2 });
  scheduler.enqueue({ id: 3 });
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(scheduler.isInflight(), true);
  assert.equal(generationStarts, 1, "only one decode starts at a time");
  assert.equal(scheduler.hasPending(), true, "latest candidate is kept");
  // Finish decode 1: it is delivered, then only latest (3) starts.
  pending.shift().resolve({ id: 1 });
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.deepEqual(delivered, [{ id: 1 }]);
  assert.equal(generationStarts, 2);
  assert.equal(pending[0].frame.id, 3);
  // Reset invalidates both the in-flight decode and any candidate.
  scheduler.reset();
  pending.shift().resolve({ id: 3 });
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.deepEqual(delivered, [{ id: 1 }], "late result after reset is ignored");
  scheduler.enqueue({ id: 4 });
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(generationStarts, 3);
  pending.shift().resolve({ id: 4 });
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.deepEqual(delivered, [{ id: 1 }, { id: 4 }]);
});

test("wheel coalescer merges high-frequency deltas within the interval and flushes latest point", () => {
  const sent = [];
  let now = 1000;
  let scheduled = null;
  let timerId = 0;
  const coalescer = Lib.createWheelCoalescer({
    intervalMs: 32,
    now: () => now,
    setTimeout: (fn, ms) => {
      scheduled = { fn, ms };
      timerId += 1;
      return timerId;
    },
    clearTimeout: () => {
      scheduled = null;
    },
    flush: (value) => sent.push(value),
  });
  coalescer.push({ x: 10, y: 20 }, 5, 10);
  assert.equal(sent.length, 1, "first event flushes immediately");
  assert.deepEqual(sent[0], { deltaX: 5, deltaY: 10, x: 10, y: 20 });
  now = 1010;
  coalescer.push({ x: 12, y: 22 }, 1, 2);
  coalescer.push({ x: 14, y: 24 }, 3, 4);
  assert.equal(sent.length, 1, "events within interval are merged");
  assert.equal(coalescer.hasPending(), true);
  assert.equal(scheduled.ms, 22);
  now = 1032;
  scheduled.fn();
  assert.equal(sent.length, 2);
  assert.deepEqual(sent[1], { deltaX: 4, deltaY: 6, x: 14, y: 24 });
  // Zero deltas and cancellation do not emit stale scrolls.
  coalescer.push({ x: 1, y: 1 }, 0, 0);
  assert.equal(coalescer.hasPending(), false);
  now = 1100;
  coalescer.push({ x: 1, y: 1 }, 7, 7);
  assert.equal(sent.length, 3);
  now = 1110;
  coalescer.push({ x: 2, y: 2 }, 1, 1);
  coalescer.cancel();
  assert.equal(coalescer.hasPending(), false);
  assert.equal(sent.length, 3);
});

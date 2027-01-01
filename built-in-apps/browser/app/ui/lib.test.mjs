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

test("stage box is unread until both axes are laid out", () => {
  assert.equal(Lib.readElementBox(null), null);
  assert.equal(Lib.readElementBox({ clientWidth: 0, clientHeight: 600 }), null);
  assert.equal(Lib.readElementBox({ clientWidth: 900, clientHeight: 0 }), null);
  assert.deepEqual(Lib.readElementBox({ clientWidth: 900, clientHeight: 640 }), {
    width: 900,
    height: 640,
  });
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
  assert.deepEqual(Lib.qualityPreset("balanced"), { name: "balanced", jpeg: 88, everyNthFrame: 1 });
  assert.deepEqual(Lib.qualityPreset("sharp"), { name: "sharp", jpeg: 96, everyNthFrame: 1 });
  assert.equal(Lib.normalizeQuality("sharp"), "sharp");
  assert.equal(Lib.normalizeQuality("bogus"), "balanced");
  assert.equal(Lib.normalizeQuality(null), "balanced");
  assert.deepEqual(Lib.qualityPreset(undefined), { name: "balanced", jpeg: 88, everyNthFrame: 1 });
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
  assert.ok(app.includes("createWebviewTab(normalized)"), "address bar opens a webview tab when none is open");
  assert.ok(app.includes("openInBackground"), "the Local pill has an Open in background action");
  assert.ok(app.includes("clickCount"), "double-click sends clickCount");
  assert.ok(app.includes('msg.code === "BUSY"'), "BUSY overflow errors are ignored");
  assert.ok(app.includes("takeControl"), "agent tabs expose take-control");
  assert.ok(!app.includes("tabBusy"), "global tabBusy lock is replaced by pending/close records");
  assert.ok(app.includes("pendingCreates"), "new-tab placeholders are tracked per request");
  assert.ok(app.includes("closingTabs"), "closing tabs are deduplicated per tab");
  assert.ok(app.includes("browser.quality"), "quality persists in the host app state");
  assert.ok(!app.includes("localStorage"), "no persistent preference may use localStorage");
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
  assert.ok(html.includes('id="background-open"'), "omnibar has Open in background");
  assert.ok(html.includes('id="page-frame-wrap"'), "stage hosts an in-app webview");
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

test("effective WebRTC content rect excludes add-borders and object-fit bars", () => {
  // 4:3 viewport encoded into a fixed 16:9 frame then object-fit contained in
  // a 4:3 element: only the central 4:3 content area receives input.
  const rect = { left: 0, top: 0, width: 800, height: 600 };
  const mapped = Lib.effectiveVideoRect(rect, 1280, 720, 800, 600);
  assert.equal(Math.round(mapped.width), 600);
  assert.equal(Math.round(mapped.height), 450);
  assert.equal(Math.round(mapped.left), 100);
  assert.equal(Math.round(mapped.top), 75);
  // Matching 16:9 viewport fills the rendered video width.
  const wide = Lib.effectiveVideoRect({ left: 10, top: 20, width: 800, height: 450 }, 1280, 720, 1600, 900);
  assert.equal(Math.round(wide.width), 800);
  assert.equal(Math.round(wide.height), 450);
  assert.equal(Math.round(wide.left), 10);
  assert.equal(Math.round(wide.top), 20);
  // Canvas-style direct 4:3 rect is unchanged.
  assert.equal(Lib.subscriptionKey("tab-a", { width: 800, height: 600, dpr: 1 }, "sharp"), "tab-a|800x600@1|sharp");
});

function createBrowserUiHarness(initialTabs, options = {}) {
  let now = 1000;
  const baseNow = 5000;
  let timerId = 0;
  const timers = new Map();
  function setTimeoutFake(fn, ms) {
    const id = ++timerId;
    timers.set(id, { at: now + Math.max(0, Number(ms) || 0), fn });
    return id;
  }
  function clearTimeoutFake(id) {
    timers.delete(id);
  }
  function advance(ms) {
    const target = now + ms;
    for (;;) {
      let nextId = null;
      let nextAt = Infinity;
      for (const [id, entry] of timers.entries()) {
        if (entry.at <= target && entry.at < nextAt) {
          nextAt = entry.at;
          nextId = id;
        }
      }
      if (nextId === null) break;
      const entry = timers.get(nextId);
      timers.delete(nextId);
      now = entry.at;
      entry.fn();
    }
    now = target;
  }

  let elementSeq = 0;
  class FakeElement {
    constructor(tag, id) {
      this.tagName = String(tag || "div").toUpperCase();
      this.id = id || "";
      this.children = [];
      this.listeners = {};
      this.attrs = {};
      this.style = {};
      this._text = "";
      this.value = "";
      this.title = "";
      this.placeholder = "";
      this.hidden = false;
      this.disabled = false;
      this.checked = false;
      this.clientWidth = 800;
      this.clientHeight = 600;
      this.width = 300;
      this.height = 150;
      this._rect = null;
      this._nodeId = ++elementSeq;
    }
    set textContent(value) {
      this._text = value == null ? "" : String(value);
      if (this._text === "") this.children = [];
    }
    get textContent() {
      return this._text;
    }
    setAttribute(name, value) {
      this.attrs[name] = String(value);
      if (name === "hidden") this.hidden = true;
    }
    getAttribute(name) {
      return this.attrs[name];
    }
    addEventListener(type, fn) {
      (this.listeners[type] = this.listeners[type] || []).push(fn);
    }
    removeEventListener(type, fn) {
      const list = this.listeners[type];
      if (!list) return;
      const index = list.indexOf(fn);
      if (index !== -1) list.splice(index, 1);
    }
    appendChild(child) {
      this.children.push(child);
      child.parentNode = this;
      return child;
    }
    removeChild(child) {
      const index = this.children.indexOf(child);
      if (index !== -1) this.children.splice(index, 1);
      if (child) child.parentNode = null;
      return child;
    }
    querySelector(selector) {
      if (selector === 'option[value="smooth"]') return this._options && this._options.smooth;
      if (selector === 'option[value="balanced"]') return this._options && this._options.balanced;
      if (selector === 'option[value="sharp"]') return this._options && this._options.sharp;
      return null;
    }
    closest(selector) {
      if (selector === "#control-overlay") return null;
      return null;
    }
    focus() {
      documentObj.activeElement = this;
    }
    blur() {
      if (documentObj.activeElement === this) documentObj.activeElement = null;
    }
    getBoundingClientRect() {
      return this._rect || { left: 0, top: 0, width: this.clientWidth, height: this.clientHeight };
    }
    setPointerCapture() {}
    releasePointerCapture() {}
    hasPointerCapture() { return false; }
    getContext() {
      if (!this._ctx) {
        this._ctx = {
          clearRect() { this.clearCount = (this.clearCount || 0) + 1; },
          drawImage() { this.drawCount = (this.drawCount || 0) + 1; },
          imageSmoothingEnabled: true,
        };
      }
      return this._ctx;
    }
    play() { return Promise.resolve(); }
    dispatch(type, init) {
      const event = Object.assign({
        type,
        target: this,
        currentTarget: this,
        preventDefault() {},
        stopPropagation() {},
      }, init || {});
      (this.listeners[type] || []).slice().forEach((fn) => fn(event));
      return event;
    }
  }

  const directed = [
    "error-bar", "connection-status", "tab-list", "new-tab", "back-btn", "forward-btn",
    "reload-btn", "address-form", "address", "quality", "stage", "empty", "empty-text",
    "empty-new", "canvas-wrap", "page-frame-wrap", "background-open", "background-open-label",
    "preview-video", "canvas", "ime", "control-overlay",
    "control-overlay-text", "control-overlay-btn", "tab-hint", "sync-indicator", "toast",
  ];
  const elements = {};
  for (const id of directed) {
    const tag = id === "canvas" ? "canvas" : id === "preview-video" ? "video" : id === "ime" ? "textarea" : id === "address" ? "input" : id === "quality" ? "select" : "div";
    elements[id] = new FakeElement(tag, id);
  }
  elements.quality._options = {
    smooth: new FakeElement("option"),
    balanced: new FakeElement("option"),
    sharp: new FakeElement("option"),
  };
  elements["preview-video"].hidden = true;
  elements["canvas-wrap"].hidden = true;
  elements["page-frame-wrap"].hidden = true;
  elements.empty.hidden = true;
  elements.stage.clientWidth = 800;
  elements.stage.clientHeight = 600;
  elements["canvas-wrap"].clientWidth = 800;
  elements["canvas-wrap"].clientHeight = 600;
  elements.canvas.clientWidth = 800;
  elements.canvas.clientHeight = 600;
  elements["canvas-wrap"]._rect = { left: 0, top: 0, width: 800, height: 600 };
  elements.canvas._rect = { left: 0, top: 0, width: 800, height: 600 };

  const documentListeners = {};
  const documentObj = {
    readyState: "complete",
    hidden: false,
    title: "",
    activeElement: null,
    getElementById(id) {
      if (!elements[id]) elements[id] = new FakeElement("div", id);
      return elements[id];
    },
    createElement(tag) {
      return new FakeElement(tag);
    },
    createTextNode(text) {
      return { textContent: String(text) };
    },
    addEventListener(type, fn) {
      (documentListeners[type] = documentListeners[type] || []).push(fn);
    },
    dispatch(type) {
      (documentListeners[type] || []).slice().forEach((fn) => fn({ type }));
    },
  };

  const windowListeners = {};
  const storage = {};
  const sockets = [];
  class FakeWebSocket {
    constructor(url) {
      this.url = url;
      this.readyState = 0;
      this.binaryType = "blob";
      this.sent = [];
      this.onopen = null;
      this.onmessage = null;
      this.onerror = null;
      this.onclose = null;
      sockets.push(this);
    }
    send(data) {
      this.sent.push(JSON.parse(String(data)));
    }
    close() {
      this.readyState = 3;
      if (this.onclose) this.onclose({});
    }
  }
  FakeWebSocket.CONNECTING = 0;
  FakeWebSocket.OPEN = 1;
  FakeWebSocket.CLOSING = 2;
  FakeWebSocket.CLOSED = 3;

  class FakeRTCPeerConnection {
    constructor() {
      this.connectionState = "new";
      this.onicecandidate = null;
      this.ontrack = null;
      this.onconnectionstatechange = null;
      this.localDescription = null;
      this.remoteDescription = null;
      this.closed = false;
      this.id = FakeRTCPeerConnection.instances.length + 1;
      FakeRTCPeerConnection.instances.push(this);
    }
    addTransceiver() {}
    createOffer() {
      return Promise.resolve({
        type: "offer",
        sdp: "v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=recvonly\r\n",
      });
    }
    setLocalDescription(desc) {
      this.localDescription = desc;
      return Promise.resolve();
    }
    setRemoteDescription(desc) {
      this.remoteDescription = desc;
      return Promise.resolve();
    }
    addIceCandidate() {
      return Promise.resolve();
    }
    close() {
      this.closed = true;
      this.connectionState = "closed";
    }
  }
  FakeRTCPeerConnection.instances = [];
  class FakeMediaStream {
    constructor() {
      this.id = "stream";
    }
  }

  const locationObj = {
    href: "http://127.0.0.1:4000/apps/release/browser/ui/ui/index.html#browserAccess=ui-token",
    origin: "http://127.0.0.1:4000",
    pathname: "/apps/release/browser/ui/ui/index.html",
    hash: "#browserAccess=ui-token",
  };
  let currentTabs = initialTabs.map((tab) => Object.assign({}, tab));
  let currentRevision = 0;
  let createdCounter = 0;
  let fetchInterceptor = null;
  const fetchCalls = [];

  function jsonResponse(value, status, statusText) {
    const code = status || 200;
    return Promise.resolve({
      ok: code >= 200 && code < 300,
      status: code,
      statusText: statusText || (code >= 200 && code < 300 ? "OK" : "Error"),
      text: () => Promise.resolve(JSON.stringify(value)),
    });
  }
  function defaultFetch(url, options, method) {
    const path = String(url);
    if (path.includes("/focus")) return new Promise(() => {});
    if (path.includes("/tabs")) {
      if (method === "GET") return jsonResponse({ tabs: currentTabs, revision: currentRevision });
      if (method === "POST") {
        const body = options && options.body ? JSON.parse(options.body) : {};
        createdCounter += 1;
        const created = {
          id: "tab-new-" + createdCounter,
          owner: "user",
          controller: "user",
          taskId: null,
          title: "",
          url: body.url || "about:blank",
          openerTabId: null,
          clientRequestId: body.clientRequestId || null,
          active: false,
        };
        currentTabs.push(created);
        currentRevision += 1;
        return jsonResponse(created);
      }
      if (method === "DELETE") {
        const id = decodeURIComponent(path.split("/tabs/")[1].split("?")[0]);
        if (!currentTabs.some((tab) => tab.id === id)) {
          return jsonResponse({ code: "TAB_NOT_FOUND", message: "browser tab not found" }, 404, "Not Found");
        }
        currentTabs = currentTabs.filter((tab) => tab.id !== id);
        currentRevision += 1;
        return jsonResponse({ closed: true, id });
      }
    }
    return jsonResponse({});
  }
  function fetchFake(url, options) {
    const method = (options && options.method) || "GET";
    const path = String(url);
    fetchCalls.push({ url: path, method });
    if (fetchInterceptor) {
      const value = fetchInterceptor({
        url: path,
        method,
        options,
        defaultFetch: () => defaultFetch(url, options, method),
      });
      if (value !== undefined) return value;
    }
    return defaultFetch(url, options, method);
  }

  class FakeResizeObserver {
    constructor(callback) {
      this.callback = callback;
      FakeResizeObserver.instances.push(this);
    }
    observe() {}
  }
  FakeResizeObserver.instances = [];

  // The app persists preferences through window.XgrassHostState (never localStorage).
  const hostStateStore = Object.assign({}, options.hostState);
  const hostStateWrites = [];
  const hostStateListeners = [];
  const hostStateStatusListeners = [];
  const hostStateMigrations = [];
  const hostStateApi = {
    start() {},
    get(key, fallback) { return Object.prototype.hasOwnProperty.call(hostStateStore, key) ? hostStateStore[key] : fallback; },
    set(key, value) { hostStateStore[key] = value; hostStateWrites.push([key, value]); return true; },
    remove(key) { delete hostStateStore[key]; hostStateWrites.push([key, null]); return true; },
    onChange(fn) { hostStateListeners.push(fn); return () => {}; },
    onStatus(fn) { hostStateStatusListeners.push(fn); return () => {}; },
    migrateLegacy(map) { hostStateMigrations.push(map); return Promise.resolve({}); },
    ready: Promise.resolve(true),
  };

  const windowObj = {
    location: locationObj,
    parent: null,
    devicePixelRatio: 1,
    XgrassHostState: hostStateApi,
    setTimeout: setTimeoutFake,
    clearTimeout: clearTimeoutFake,
    requestAnimationFrame(fn) { return setTimeoutFake(fn, 16); },
    addEventListener(type, fn) {
      (windowListeners[type] = windowListeners[type] || []).push(fn);
    },
  };
  windowObj.parent = windowObj;
  windowObj.window = windowObj;

  const sandbox = {
    window: windowObj,
    document: documentObj,
    navigator: { language: "en-US" },
    WebSocket: FakeWebSocket,
    fetch: fetchFake,
    URL,
    TextEncoder,
    TextDecoder,
    Uint8Array,
    ArrayBuffer,
    Blob,
    Promise,
    console,
    Date: { now: () => baseNow + now },
    performance: { now: () => now },
    setTimeout: setTimeoutFake,
    clearTimeout: clearTimeoutFake,
    requestAnimationFrame: windowObj.requestAnimationFrame,
    createImageBitmap: () => Promise.resolve({
      width: 800,
      height: 600,
      close() {},
    }),
    ResizeObserver: FakeResizeObserver,
    RTCPeerConnection: FakeRTCPeerConnection,
    MediaStream: FakeMediaStream,
    atob: (value) => Buffer.from(String(value), "base64").toString("binary"),
    btoa: (value) => Buffer.from(String(value), "binary").toString("base64"),
    navigatorObj: null,
  };
  sandbox.globalThis = sandbox;
  sandbox.self = sandbox;

  const libSource = readFileSync(new URL("./lib.js", import.meta.url), "utf8");
  const appSource = readFileSync(new URL("./app.js", import.meta.url), "utf8");
  const vm = require("node:vm");
  const context = vm.createContext(sandbox);
  vm.runInContext(libSource, context, { filename: "lib.js" });
  windowObj.BrowserLib = sandbox.BrowserLib;
  vm.runInContext(appSource, context, { filename: "app.js" });

  function allSent() {
    return sockets.flatMap((socket) => socket.sent);
  }
  function sentOfTypes(types) {
    return allSent().filter((msg) => types.includes(msg.type));
  }

  return {
    elements,
    sockets,
    window: windowObj,
    document: documentObj,
    advance,
    relayout(width, height) {
      elements.stage.clientWidth = width;
      elements.stage.clientHeight = height;
      elements["canvas-wrap"].clientWidth = width;
      elements["canvas-wrap"].clientHeight = height;
      elements.canvas.clientWidth = width;
      elements.canvas.clientHeight = height;
      elements["canvas-wrap"]._rect = { left: 0, top: 0, width, height };
      elements.canvas._rect = { left: 0, top: 0, width, height };
      (windowListeners.resize || []).slice().forEach((fn) => fn({ type: "resize" }));
    },
    dispatchWindow(type, event) {
      (windowListeners[type] || []).slice().forEach((fn) => fn(event || { type }));
    },
    allSent,
    sentOfTypes,
    fetchCalls,
    setFetchInterceptor(fn) { fetchInterceptor = fn; },
    setServerTabs(tabs, revision) {
      currentTabs = (tabs || []).map((tab) => Object.assign({}, tab));
      currentRevision = typeof revision === "number" ? revision : currentRevision + 1;
    },
    getServerTabs() { return currentTabs.map((tab) => Object.assign({}, tab)); },
    getServerRevision() { return currentRevision; },
    hostState: {
      store: hostStateStore,
      writes: hostStateWrites,
      listeners: hostStateListeners,
      statusListeners: hostStateStatusListeners,
      migrations: hostStateMigrations,
      api: hostStateApi,
    },
    bumpServerRevision() { currentRevision += 1; return currentRevision; },
    peerConnections: FakeRTCPeerConnection.instances,
    documentListeners,
  };
}

test("UI coordinator sends one request at a time, blocks stale input, and ignores old confirmations", async () => {
  const harness = createBrowserUiHarness([
    { id: "tab-a", owner: "user", controller: "user", title: "A", url: "https://a.test/", openerTabId: null, active: false },
    { id: "tab-b", owner: "user", controller: "user", title: "B", url: "https://b.test/", openerTabId: null, active: false },
  ]);
  const flush = async () => {
    for (let i = 0; i < 8; i += 1) await Promise.resolve();
  };
  await flush();
  const { elements, sockets } = harness;
  assert.equal(sockets.length, 1, "one stream connection");
  const socket = sockets[0];
  socket.readyState = 1;
  socket.onopen();
  const auth = socket.sent[0];
  assert.equal(auth.type, "auth");
  socket.onmessage({
    data: JSON.stringify({
      type: "auth_ok",
      capabilities: ["binary-jpeg-v1"],
      relay: false,
    }),
  });
  let requests = harness.sentOfTypes(["subscribe", "resize"]);
  assert.equal(requests.length, 1);
  assert.equal(requests[0].type, "subscribe");
  assert.equal(requests[0].tabId, "tab-a");
  assert.equal(requests[0].width, 800);
  assert.equal(requests[0].height, 600);
  assert.equal(requests[0].quality, "balanced");
  const firstRequestId = requests[0].requestId;
  assert.ok(firstRequestId);

  // Resize, quality change, pointer/key/text attempts all happen while the
  // first confirmation is still delayed: no old-seq input and no second
  // subscription request may be sent.
  elements.stage.clientWidth = 900;
  elements.stage.clientHeight = 650;
  harness.relayout(900, 650);
  harness.advance(200);
  elements.quality.value = "sharp";
  elements.quality.dispatch("change");
  const canvasWrap = elements["canvas-wrap"];
  canvasWrap.dispatch("pointerdown", { pointerType: "mouse", button: 0, pointerId: 1, clientX: 100, clientY: 100 });
  canvasWrap.dispatch("pointermove", { pointerType: "mouse", pointerId: 1, clientX: 120, clientY: 120 });
  canvasWrap.dispatch("pointerup", { pointerType: "mouse", pointerId: 1, clientX: 120, clientY: 120 });
  elements.ime.value = "你好";
  elements.ime.dispatch("input");
  elements.ime.dispatch("keydown", { key: "Enter", code: "Enter", modifiers: 0, preventDefault() {} });
  assert.equal(harness.sentOfTypes(["subscribe", "resize"]).length, 1, "only one in-flight request");
  assert.equal(harness.sentOfTypes(["pointer", "key", "text", "wheel"]).length, 0, "no stale input while waiting");
  assert.equal(elements.toast.hidden, false, "rejected critical input gets one explicit notice");

  // Switch to B while A's request is still pending: cancel A's wait immediately
  // and subscribe B without the 5s timer or A's confirmation.
  assert.equal(elements["tab-list"].children.length, 2);
  elements["tab-list"].children[1].dispatch("click");
  assert.equal(elements["tab-list"].children[1].getAttribute("aria-selected"), "true");
  requests = harness.sentOfTypes(["subscribe", "resize"]);
  assert.equal(requests.length, 2, "tab switch sends B without waiting for A's ack");
  assert.equal(requests[1].type, "subscribe");
  assert.equal(requests[1].tabId, "tab-b");
  assert.equal(requests[1].width, 900);
  assert.equal(requests[1].height, 650);
  assert.equal(requests[1].quality, "sharp");
  const bRequestId = requests[1].requestId;
  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed",
      tabId: "tab-a",
      seq: 1,
      width: 800,
      height: 600,
      dpr: 1,
      quality: "balanced",
      binary: true,
      requestId: firstRequestId,
    }),
  });
  assert.equal(harness.sentOfTypes(["subscribe", "resize"]).length, 2, "stale A confirmation is ignored");
  assert.equal(harness.sentOfTypes(["pointer", "key", "text"]).length, 0);

  // Rapid A/B/A cancels each in-flight request and sends the latest target.
  elements["tab-list"].children[0].dispatch("click");
  elements["tab-list"].children[1].dispatch("click");
  elements["tab-list"].children[0].dispatch("click");
  requests = harness.sentOfTypes(["subscribe", "resize"]);
  assert.equal(requests.length, 5, "each tab change sends the latest subscribe immediately");
  assert.equal(requests[4].type, "subscribe");
  assert.equal(requests[4].tabId, "tab-a");
  assert.equal(requests[4].width, 900);
  assert.equal(requests[4].height, 650);
  assert.equal(requests[4].quality, "sharp");
  assert.equal(elements["tab-list"].children[0].getAttribute("aria-selected"), "true");
  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed",
      tabId: "tab-b",
      seq: 2,
      width: 900,
      height: 650,
      dpr: 1,
      quality: "sharp",
      binary: true,
      requestId: bRequestId,
    }),
  });
  assert.equal(harness.sentOfTypes(["subscribe", "resize"]).length, 5, "stale B confirmation is ignored");

  // Confirm the final A subscription. Duplicate confirmation must not clear
  // or rebuild the canvas, and input now uses the confirmed seq/tabId once.
  const aRequestId = requests[4].requestId;
  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed",
      tabId: "tab-a",
      seq: 5,
      width: 900,
      height: 650,
      dpr: 1,
      quality: "sharp",
      binary: true,
      requestId: aRequestId,
    }),
  });
  const canvas = elements.canvas;
  const clearBefore = canvas.getContext("2d").clearCount || 0;
  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed",
      tabId: "tab-a",
      seq: 5,
      width: 900,
      height: 650,
      dpr: 1,
      quality: "sharp",
      binary: true,
    }),
  });
  assert.equal(canvas.getContext("2d").clearCount || 0, clearBefore, "duplicate ack does not clear canvas");
  assert.equal(harness.sentOfTypes(["subscribe", "resize"]).length, 5, "duplicate ack sends no new request");
  assert.equal(elements["canvas-wrap"].hidden, false);

  // Deliver one frame to establish current display metadata, then send input.
  const jpegBase64 = Buffer.from([0xff, 0xd8, 0xff, 0xe0, 1, 2, 3, 4]).toString("base64");
  socket.onmessage({
    data: JSON.stringify({
      type: "frame",
      tabId: "tab-a",
      seq: 5,
      frameId: 1,
      data: jpegBase64,
      metadata: {
        viewportWidth: 900,
        viewportHeight: 650,
        dpr: 1,
        deviceWidth: 900,
        deviceHeight: 650,
        pageScaleFactor: 1,
      },
    }),
  });
  await flush();
  harness.advance(20);
  const canvasWrap2 = elements["canvas-wrap"];
  canvasWrap2.dispatch("pointerdown", { pointerType: "mouse", button: 0, pointerId: 2, clientX: 100, clientY: 100 });
  canvasWrap2.dispatch("pointerup", { pointerType: "mouse", pointerId: 2, clientX: 100, clientY: 100 });
  elements.ime.value = "测试";
  elements.ime.dispatch("input");
  const inputs = harness.sentOfTypes(["pointer", "key", "text"]);
  assert.equal(inputs.length, 3, "press, release and text each sent once");
  for (const msg of inputs) {
    assert.equal(msg.seq, 5);
    assert.equal(msg.tabId, "tab-a");
  }
  assert.equal(inputs.filter((msg) => msg.type === "pointer" && msg.event === "mousePressed").length, 1);
  assert.equal(inputs.filter((msg) => msg.type === "pointer" && msg.event === "mouseReleased").length, 1);
  assert.equal(inputs.filter((msg) => msg.type === "text").length, 1);
});

test("popup notifications only auto-select user foreground children and closing returns to the opener", async () => {
  const harness = createBrowserUiHarness([
    { id: "tab-a", owner: "user", controller: "user", title: "A", url: "https://a.test/", openerTabId: null, active: false },
    { id: "tab-b", owner: "user", controller: "user", title: "B", url: "https://b.test/", openerTabId: null, active: false },
  ]);
  const flush = async () => {
    for (let i = 0; i < 8; i += 1) await Promise.resolve();
  };
  await flush();
  const { elements, sockets } = harness;
  const socket = sockets[0];
  socket.readyState = 1;
  socket.onopen();
  socket.onmessage({
    data: JSON.stringify({ type: "auth_ok", capabilities: ["binary-jpeg-v1"], relay: false }),
  });
  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed", tabId: "tab-a", seq: 1, width: 800, height: 600, dpr: 1, quality: "balanced", binary: true,
    }),
  });
  const selectedId = () => {
    const nodes = elements["tab-list"].children;
    const index = nodes.findIndex((node) => node.getAttribute("aria-selected") === "true");
    return ["tab-a", "tab-b", "child-bg", "child-fg", "child-other"][index];
  };
  const requestCount = () => harness.sentOfTypes(["subscribe", "resize"]).length;

  // Background popup and agent-style new page appear without stealing focus.
  const tabsWithBg = [
    ...(elements["tab-list"].children.length ? [
      { id: "tab-a", owner: "user", controller: "user", title: "A", url: "https://a.test/", openerTabId: null, active: false },
      { id: "tab-b", owner: "user", controller: "user", title: "B", url: "https://b.test/", openerTabId: null, active: false },
    ] : []),
    { id: "child-bg", owner: "worker", controller: "agent", taskId: 9, title: "BG", url: "https://bg.test/", openerTabId: "tab-a", active: false },
  ];
  socket.onmessage({ data: JSON.stringify({ type: "tabs", tabs: tabsWithBg }) });
  socket.onmessage({
    data: JSON.stringify({ type: "tabOpened", tabId: "child-bg", openerTabId: "tab-a", userGesture: false }),
  });
  assert.equal(selectedId(), "tab-a");
  assert.equal(requestCount(), 1);

  // A true user foreground popup from the current opener selects once.
  const tabsWithFg = tabsWithBg.concat([
    { id: "child-fg", owner: "user", controller: "user", title: "FG", url: "https://fg.test/", openerTabId: "tab-a", active: false },
  ]);
  socket.onmessage({ data: JSON.stringify({ type: "tabs", tabs: tabsWithFg }) });
  socket.onmessage({
    data: JSON.stringify({ type: "tabOpened", tabId: "child-fg", openerTabId: "tab-a", userGesture: true }),
  });
  assert.equal(selectedId(), "child-fg");
  assert.equal(requestCount(), 2, "selecting the popup uses the unified subscribe path");
  // Duplicate notification or push with the same child does not select again.
  socket.onmessage({
    data: JSON.stringify({ type: "tabOpened", tabId: "child-fg", openerTabId: "tab-a", userGesture: true }),
  });
  assert.equal(requestCount(), 2);

  // Closing the active child returns to its still existing opener.
  socket.onmessage({ data: JSON.stringify({ type: "closed", tabId: "child-fg" }) });
  assert.equal(selectedId(), "tab-a", "close child returns to opener tab-a");
  assert.equal(requestCount(), 3);

  // A foreground notification whose opener is not the current page does not steal focus.
  const tabsWithOther = tabsWithBg.concat([
    { id: "child-other", owner: "user", controller: "user", title: "Other", url: "https://other.test/", openerTabId: "tab-b", active: false },
  ]);
  socket.onmessage({ data: JSON.stringify({ type: "tabs", tabs: tabsWithOther }) });
  socket.onmessage({
    data: JSON.stringify({ type: "tabOpened", tabId: "child-other", openerTabId: "tab-b", userGesture: true }),
  });
  assert.equal(selectedId(), "tab-a");
  assert.equal(requestCount(), 3);
});

test("stale errors are routed before showError and merge into one current-tab resync", async () => {
  const harness = createBrowserUiHarness([
    { id: "tab-a", owner: "user", controller: "user", title: "A", url: "https://a.test/", openerTabId: null, active: false },
  ]);
  const flush = async () => {
    for (let i = 0; i < 8; i += 1) await Promise.resolve();
  };
  await flush();
  const { elements, sockets } = harness;
  const socket = sockets[0];
  socket.readyState = 1;
  socket.onopen();
  socket.onmessage({
    data: JSON.stringify({ type: "auth_ok", capabilities: ["binary-jpeg-v1"], relay: false }),
  });
  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed", tabId: "tab-a", seq: 1, width: 800, height: 600, dpr: 1, quality: "balanced", binary: true,
    }),
  });
  assert.equal(harness.sentOfTypes(["subscribe"]).length, 1);
  assert.equal(elements["error-bar"].hidden, true);

  // Known old-generation move only counts plus requests one resync of the current tab.
  socket.onmessage({
    data: JSON.stringify({
      type: "error",
      code: "STALE_SUBSCRIPTION",
      message: "input belongs to an older subscription",
      operation: "pointer",
      event: "mouseMoved",
      kind: "input",
      receivedSeq: 1,
      activeSeq: 2,
      tabId: "tab-a",
    }),
  });
  assert.equal(elements["error-bar"].hidden, true, "stale error does not use the layout-shifting red bar");
  let requests = harness.sentOfTypes(["subscribe", "resize"]);
  assert.equal(requests.length, 2);
  assert.equal(requests[1].type, "subscribe");
  assert.equal(requests[1].tabId, "tab-a");
  assert.equal(requests[1].requestId && requests[1].requestId.length > 0, true);
  const resyncId = requests[1].requestId;
  // A second stale report while the resync is in flight is merged (no new request).
  socket.onmessage({
    data: JSON.stringify({
      type: "error",
      code: "STALE_SUBSCRIPTION",
      operation: "wheel",
      kind: "input",
      receivedSeq: 1,
      activeSeq: 2,
      tabId: "tab-a",
    }),
  });
  assert.equal(harness.sentOfTypes(["subscribe", "resize"]).length, 2);
  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed", tabId: "tab-a", seq: 2, width: 800, height: 600, dpr: 1, quality: "balanced", binary: true, requestId: resyncId,
    }),
  });
  assert.equal(harness.sentOfTypes(["subscribe", "resize"]).length, 2);

  // A genuine stale critical input is rejected with one clear notice and no replay.
  const beforeInputs = harness.sentOfTypes(["text", "key", "pointer"]).length;
  socket.onmessage({
    data: JSON.stringify({
      type: "error",
      code: "STALE_SUBSCRIPTION",
      operation: "text",
      kind: "input",
      receivedSeq: 1,
      activeSeq: 2,
      tabId: "tab-a",
    }),
  });
  assert.equal(elements.toast.hidden, false);
  assert.equal(harness.sentOfTypes(["text", "key", "pointer"]).length, beforeInputs, "rejected input is never replayed");
  assert.equal(elements["error-bar"].hidden, true);
  assert.equal(harness.sentOfTypes(["subscribe", "resize"]).length, 2, "already in sync: no extra resync");

  // Confirmation timeout exits waiting; one recovery is allowed, then manual reconnect is shown.
  harness.relayout(900, 650);
  harness.advance(120);
  assert.equal(harness.sentOfTypes(["resize"]).length, 1);
  harness.advance(5000);
  assert.equal(harness.sentOfTypes(["resize"]).length, 2, "one automatic recovery retry");
  harness.advance(5000);
  assert.equal(harness.sentOfTypes(["resize"]).length, 2, "no automatic loop after recovery fails");
  assert.equal(elements["sync-indicator"].hidden, false);
  assert.equal(elements["sync-indicator"].getAttribute("data-state"), "error");
  harness.advance(20000);
  assert.equal(harness.sentOfTypes(["resize"]).length, 2);
});

function jpegFrame(tabId, seq, frameId, width, height) {
  return {
    type: "frame",
    tabId,
    seq,
    frameId,
    data: Buffer.from([0xff, 0xd8, 0xff, 0xe0, 1, 2, 3, 4]).toString("base64"),
    metadata: {
      viewportWidth: width,
      viewportHeight: height,
      dpr: 1,
      deviceWidth: width,
      deviceHeight: height,
      pageScaleFactor: 1,
    },
  };
}

test("JPEG interaction stress keeps one request in flight and never shifts the error bar", async () => {
  const harness = createBrowserUiHarness([
    { id: "tab-a", owner: "user", controller: "user", title: "A", url: "https://a.test/", openerTabId: null, active: false },
    { id: "tab-b", owner: "user", controller: "user", title: "B", url: "https://b.test/", openerTabId: null, active: false },
  ]);
  const flush = async () => {
    for (let i = 0; i < 8; i += 1) await Promise.resolve();
  };
  await flush();
  const { elements, sockets } = harness;
  const socket = sockets[0];
  socket.readyState = 1;
  socket.onopen();
  socket.onmessage({
    data: JSON.stringify({ type: "auth_ok", capabilities: ["binary-jpeg-v1"], relay: false }),
  });
  let seq = 0;
  const confirmedIds = new Set();
  const confirmUntilIdle = async () => {
    for (let step = 0; step < 8; step += 1) {
      await flush();
      const requests = harness.sentOfTypes(["subscribe", "resize"]);
      const last = requests[requests.length - 1];
      if (!last || confirmedIds.has(last.requestId)) return last;
      seq += 1;
      confirmedIds.add(last.requestId);
      socket.onmessage({
        data: JSON.stringify({
          type: "subscribed",
          tabId: last.tabId,
          seq,
          width: last.width,
          height: last.height,
          dpr: last.dpr || 1,
          quality: last.quality,
          binary: true,
          requestId: last.requestId,
        }),
      });
      socket.onmessage({
        data: JSON.stringify(jpegFrame(last.tabId, seq, seq, last.width, last.height)),
      });
    }
    return harness.sentOfTypes(["subscribe", "resize"]).slice(-1)[0];
  };
  await confirmUntilIdle();
  const qualities = ["smooth", "balanced", "sharp"];
  for (let round = 0; round < 50; round += 1) {
    const width = 700 + (round % 5) * 40;
    const height = 500 + (round % 3) * 30;
    harness.relayout(width, height);
    harness.advance(200);
    elements.quality.value = qualities[round % qualities.length];
    elements.quality.dispatch("change");
    const pendingBefore = harness.sentOfTypes(["subscribe", "resize"]).length;
    const targetIndex = round % 2;
    const wasSelected = elements["tab-list"].children[targetIndex].getAttribute("aria-selected") === "true";
    elements["tab-list"].children[targetIndex].dispatch("click");
    harness.advance(50);
    const pendingAfter = harness.sentOfTypes(["subscribe", "resize"]).length;
    if (wasSelected) {
      assert.equal(pendingAfter, pendingBefore, `round ${round}: same-tab click keeps the in-flight request`);
    } else {
      assert.equal(pendingAfter, pendingBefore + 1, `round ${round}: tab switch replaces the waiting request immediately`);
    }
    const confirmed = await confirmUntilIdle();
    harness.document.hidden = true;
    harness.document.dispatch("visibilitychange");
    harness.advance(20);
    harness.document.hidden = false;
    harness.document.dispatch("visibilitychange");
    harness.advance(20);
    const afterVisible = await confirmUntilIdle();
    const shown = afterVisible || confirmed;
    socket.onmessage({
      data: JSON.stringify(jpegFrame(shown.tabId, seq, 10000 + round, shown.width, shown.height)),
    });
    await flush();
    harness.advance(20);
    const wrap = elements["canvas-wrap"];
    wrap.dispatch("pointerdown", { pointerType: "mouse", button: 0, pointerId: round + 10, clientX: 80, clientY: 80 });
    wrap.dispatch("pointerup", { pointerType: "mouse", pointerId: round + 10, clientX: 80, clientY: 80 });
    assert.equal(elements["error-bar"].hidden, true, `round ${round}: error bar stays collapsed`);
  }
  const inputs = harness.sentOfTypes(["pointer"]);
  assert.equal(inputs.filter((msg) => msg.event === "mousePressed").length, 50);
  assert.equal(inputs.filter((msg) => msg.event === "mouseReleased").length, 50);
  for (const msg of inputs) {
    assert.ok(msg.seq > 0);
    assert.ok(msg.tabId === "tab-a" || msg.tabId === "tab-b");
  }
  assert.equal(elements["error-bar"].hidden, true);
  assert.ok(harness.sentOfTypes(["subscribe", "resize"]).length <= 160);
});

test("WebRTC callbacks are isolated across tab switches and do not overlay the new page", async () => {
  const harness = createBrowserUiHarness([
    { id: "tab-a", owner: "user", controller: "user", title: "A", url: "https://a.test/", openerTabId: null, active: false },
    { id: "tab-b", owner: "user", controller: "user", title: "B", url: "https://b.test/", openerTabId: null, active: false },
  ]);
  const flush = async () => {
    for (let i = 0; i < 12; i += 1) await Promise.resolve();
  };
  await flush();
  const { elements, sockets } = harness;
  const socket = sockets[0];
  socket.readyState = 1;
  socket.onopen();
  socket.onmessage({
    data: JSON.stringify({ type: "auth_ok", capabilities: ["binary-jpeg-v1", "webrtc-v1"], relay: false }),
  });
  const first = harness.sentOfTypes(["subscribe"])[0];
  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed", tabId: "tab-a", seq: 1, width: 800, height: 600, dpr: 1, quality: "balanced", binary: true, requestId: first.requestId,
    }),
  });
  await flush();
  assert.equal(harness.peerConnections.length, 1);
  const firstPc = harness.peerConnections[0];
  assert.equal(harness.sentOfTypes(["rtcOffer"]).length, 1);
  elements["tab-list"].children[1].dispatch("click");
  harness.advance(200);
  const secondReq = harness.sentOfTypes(["subscribe"]).slice(-1)[0];
  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed", tabId: "tab-b", seq: 2, width: 800, height: 600, dpr: 1, quality: "balanced", binary: true, requestId: secondReq.requestId,
    }),
  });
  await flush();
  assert.equal(firstPc.closed, true, "old peer is closed on tab change");
  assert.equal(harness.peerConnections.length, 2);
  const secondPc = harness.peerConnections[1];
  assert.equal(secondPc.closed, false);
  socket.onmessage({
    data: JSON.stringify({
      type: "rtcAnswer",
      tabId: "tab-a",
      seq: 1,
      rtcId: "rtc-old",
      sdp: "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=sendonly\r\n",
    }),
  });
  await flush();
  assert.equal(secondPc.remoteDescription, null, "old answer does not attach to the new peer");
  if (typeof firstPc.ontrack === "function") {
    firstPc.ontrack({ streams: [{ id: "old" }], track: {} });
  }
  assert.equal(elements["preview-video"].srcObject == null || elements["preview-video"].srcObject.id !== "old", true);
  socket.onmessage({
    data: JSON.stringify({
      type: "rtcAnswer",
      tabId: "tab-b",
      seq: 2,
      rtcId: "rtc-new",
      sdp: "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=sendonly\r\n",
    }),
  });
  await flush();
  assert.equal(secondPc.remoteDescription && secondPc.remoteDescription.type, "answer");
});

async function flushAsync(rounds = 16) {
  for (let i = 0; i < rounds; i += 1) await Promise.resolve();
}

async function openAuthedSocket(harness) {
  await flushAsync();
  const socket = harness.sockets[harness.sockets.length - 1];
  assert.ok(socket, "stream socket exists");
  socket.readyState = 1;
  socket.onopen();
  const auth = socket.sent.find((msg) => msg.type === "auth");
  assert.ok(auth, "first client frame authenticates");
  socket.onmessage({
    data: JSON.stringify({ type: "auth_ok", capabilities: ["binary-jpeg-v1"], relay: false }),
  });
  return socket;
}

function tabCloseButton(harness, index) {
  const node = harness.elements["tab-list"].children[index];
  assert.ok(node, `tab node ${index} exists`);
  return node.children[node.children.length - 1];
}

function selectedTabIndex(harness) {
  return harness.elements["tab-list"].children.findIndex(
    (node) => node.getAttribute("aria-selected") === "true",
  );
}

test("rapid creates show placeholders immediately and late results never steal focus or duplicate tabs", async () => {
  const harness = createBrowserUiHarness([
    { id: "tab-a", owner: "user", controller: "user", title: "A", url: "https://a.test/", openerTabId: null, active: false },
  ]);
  const socket = await openAuthedSocket(harness);
  const initialSubscribe = harness.sentOfTypes(["subscribe"])[0];
  assert.equal(initialSubscribe.tabId, "tab-a");
  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed", tabId: "tab-a", seq: 1, width: 800, height: 600, dpr: 1,
      quality: "balanced", binary: true, requestId: initialSubscribe.requestId,
    }),
  });
  const pendingPosts = [];
  harness.setFetchInterceptor(({ method, options, defaultFetch }) => {
    if (method !== "POST") return undefined;
    const body = JSON.parse(options.body);
    const response = defaultFetch();
    return new Promise((resolve, reject) => {
      pendingPosts.push({ body, resolve: () => resolve(response), reject });
    });
  });

  // Three clicks in one tick are all accepted; the tab bar repaints
  // synchronously with selectable, cancellable placeholders.
  harness.elements["background-open"].dispatch("click");
  harness.elements["background-open"].dispatch("click");
  harness.elements["background-open"].dispatch("click");
  assert.equal(pendingPosts.length, 3, "three POST requests started concurrently");
  assert.equal(new Set(pendingPosts.map((post) => post.body.clientRequestId)).size, 3);
  let nodes = harness.elements["tab-list"].children;
  assert.equal(nodes.length, 4, "tab-a plus three placeholders");
  assert.equal(nodes[3].getAttribute("aria-selected"), "true", "latest placeholder selected immediately");
  assert.equal(harness.elements["new-tab"].disabled, false, "new-tab is not globally locked");
  assert.equal(harness.elements["background-open"].disabled, false, "background-open stays enabled under the cap");
  // A slow 2 second response does not block the UI or the placeholder.
  harness.advance(2000);
  assert.equal(harness.elements["tab-list"].children.length, 4);

  // User moves back to tab-a while all creates are still pending.
  nodes[0].dispatch("click");
  assert.equal(selectedTabIndex(harness), 0);
  // A tabs push arrives before any POST response and binds the created tabs.
  socket.onmessage({
    data: JSON.stringify({
      type: "tabs",
      tabs: harness.getServerTabs(),
      revision: harness.getServerRevision(),
    }),
  });
  await flushAsync();
  nodes = harness.elements["tab-list"].children;
  assert.equal(nodes.length, 4, "placeholders replaced in place, no duplicates");
  assert.equal(selectedTabIndex(harness), 0, "background resolution does not steal focus");

  for (const post of pendingPosts) post.resolve();
  await flushAsync();
  nodes = harness.elements["tab-list"].children;
  assert.equal(nodes.length, 4, "POST responses dedupe against the pushed tabs");
  assert.equal(selectedTabIndex(harness), 0, "late POST responses keep the user's selection");
  const subscribedTabs = harness.sentOfTypes(["subscribe", "resize"]).map((msg) => msg.tabId);
  assert.ok(
    subscribedTabs.every((tabId) => tabId === "tab-a"),
    `background creates never subscribe or steal the stream: ${subscribedTabs}`,
  );
});

test("cancelling a placeholder returns to the previous tab and closes a late real tab exactly once", async () => {
  const harness = createBrowserUiHarness([
    { id: "tab-a", owner: "user", controller: "user", title: "A", url: "https://a.test/", openerTabId: null, active: false },
  ]);
  const socket = await openAuthedSocket(harness);
  const firstReq = harness.sentOfTypes(["subscribe"])[0];
  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed", tabId: "tab-a", seq: 1, width: 800, height: 600, dpr: 1,
      quality: "balanced", binary: true, requestId: firstReq.requestId,
    }),
  });
  let resolvePost = null;
  harness.setFetchInterceptor(({ method, options, defaultFetch }) => {
    if (method !== "POST") return undefined;
    const response = defaultFetch();
    return new Promise((resolve) => {
      resolvePost = { body: JSON.parse(options.body), resolve: () => resolve(response) };
    });
  });
  harness.elements["background-open"].dispatch("click");
  let nodes = harness.elements["tab-list"].children;
  assert.equal(nodes.length, 2);
  assert.equal(nodes[1].getAttribute("aria-selected"), "true");
  // Cancel via the placeholder's own close button.
  nodes[1].children[nodes[1].children.length - 1].dispatch("click");
  nodes = harness.elements["tab-list"].children;
  assert.equal(nodes.length, 1, "placeholder disappears immediately");
  assert.equal(selectedTabIndex(harness), 0, "previous tab regains focus");
  const lateTabId = harness.getServerTabs().find((tab) => tab.id !== "tab-a").id;

  resolvePost.resolve();
  await flushAsync();
  const deletes = harness.fetchCalls.filter((call) => call.method === "DELETE");
  assert.equal(deletes.length, 1, "late success is closed exactly once");
  assert.ok(deletes[0].url.includes(lateTabId));
  // Duplicate closed push and a stale tabs snapshot must not resurrect it.
  socket.onmessage({ data: JSON.stringify({ type: "closed", tabId: lateTabId }) });
  await flushAsync();
  assert.equal(harness.fetchCalls.filter((call) => call.method === "DELETE").length, 1);
  const resurrected = harness.getServerTabs().concat([{
    id: lateTabId, owner: "user", controller: "user", title: "", url: "about:blank",
    openerTabId: null, active: false,
  }]);
  socket.onmessage({ data: JSON.stringify({ type: "tabs", tabs: resurrected, revision: 999 }) });
  await flushAsync();
  assert.equal(harness.elements["tab-list"].children.length, 1, "closed tab never reappears");
});

test("closing the active tab cancels an unconfirmed subscription and switches without the 5 second wait", async () => {
  const harness = createBrowserUiHarness([
    { id: "tab-a", owner: "user", controller: "user", title: "A", url: "https://a.test/", openerTabId: null, active: false },
    { id: "tab-b", owner: "user", controller: "user", title: "B", url: "https://b.test/", openerTabId: null, active: false },
  ]);
  const socket = await openAuthedSocket(harness);
  const pendingA = harness.sentOfTypes(["subscribe"])[0];
  assert.equal(pendingA.tabId, "tab-a");
  assert.equal(harness.sentOfTypes(["subscribe", "resize"]).length, 1);

  tabCloseButton(harness, 0).dispatch("click");
  let nodes = harness.elements["tab-list"].children;
  assert.equal(nodes.length, 1, "closing tab leaves the list immediately");
  assert.equal(selectedTabIndex(harness), 0, "adjacent/source tab selected immediately");
  let requests = harness.sentOfTypes(["subscribe", "resize"]);
  assert.equal(requests.length, 2, "new tab subscribes without waiting for the old 5s timer");
  assert.equal(requests[1].tabId, "tab-b");
  assert.notEqual(requests[1].requestId, pendingA.requestId);
  const pendingB = requests[1];

  // Late confirmation / error / frame belonging to the closed tab are dropped.
  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed", tabId: "tab-a", seq: 1, width: 800, height: 600, dpr: 1,
      quality: "balanced", binary: true, requestId: pendingA.requestId,
    }),
  });
  socket.onmessage({
    data: JSON.stringify({
      type: "error", code: "TAB_NOT_FOUND", message: "old tab missing",
      requestId: pendingA.requestId,
    }),
  });
  socket.onmessage({ data: JSON.stringify(jpegFrame("tab-a", 1, 1, 800, 600)) });
  await flushAsync();
  harness.advance(20);
  assert.equal(harness.sentOfTypes(["subscribe", "resize"]).length, 2, "stale ack sends no extra request");
  assert.equal(harness.elements["error-bar"].hidden, true, "stale request error is dropped");
  assert.equal(harness.elements.canvas.getContext("2d").drawCount || 0, 0, "old-tab frame never paints");

  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed", tabId: "tab-b", seq: 2, width: 800, height: 600, dpr: 1,
      quality: "balanced", binary: true, requestId: pendingB.requestId,
    }),
  });
  socket.onmessage({ data: JSON.stringify(jpegFrame("tab-b", 2, 2, 800, 600)) });
  await flushAsync();
  harness.advance(20);
  assert.equal(harness.elements.canvas.getContext("2d").drawCount || 0, 1, "new tab frame paints");
  // Sequence regression or wrong-tab frames cannot overwrite the new page.
  socket.onmessage({ data: JSON.stringify(jpegFrame("tab-b", 1, 3, 800, 600)) });
  await flushAsync();
  harness.advance(20);
  assert.equal(harness.elements.canvas.getContext("2d").drawCount || 0, 1);
});

test("closing a background tab leaves the canvas, subscription and input untouched", async () => {
  const harness = createBrowserUiHarness([
    { id: "tab-a", owner: "user", controller: "user", title: "A", url: "https://a.test/", openerTabId: null, active: false },
    { id: "tab-b", owner: "user", controller: "user", title: "B", url: "https://b.test/", openerTabId: null, active: false },
  ]);
  const socket = await openAuthedSocket(harness);
  const req = harness.sentOfTypes(["subscribe"])[0];
  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed", tabId: "tab-a", seq: 1, width: 800, height: 600, dpr: 1,
      quality: "balanced", binary: true, requestId: req.requestId,
    }),
  });
  socket.onmessage({ data: JSON.stringify(jpegFrame("tab-a", 1, 1, 800, 600)) });
  await flushAsync();
  harness.advance(20);
  const ctx = harness.elements.canvas.getContext("2d");
  const clearsBefore = ctx.clearCount || 0;
  const drawsBefore = ctx.drawCount || 0;
  const requestsBefore = harness.sentOfTypes(["subscribe", "resize"]).length;

  tabCloseButton(harness, 1).dispatch("click");
  await flushAsync();
  assert.equal(harness.elements["tab-list"].children.length, 1);
  assert.equal(selectedTabIndex(harness), 0);
  assert.equal(harness.sentOfTypes(["subscribe", "resize"]).length, requestsBefore, "background close never resubscribes");
  assert.equal(ctx.clearCount || 0, clearsBefore, "background close does not clear the canvas");
  assert.equal(ctx.drawCount || 0, drawsBefore, "background close does not repaint");
  const wrap = harness.elements["canvas-wrap"];
  wrap.dispatch("pointerdown", { pointerType: "mouse", button: 0, pointerId: 91, clientX: 100, clientY: 100 });
  wrap.dispatch("pointerup", { pointerType: "mouse", pointerId: 91, clientX: 100, clientY: 100 });
  const inputs = harness.sentOfTypes(["pointer"]);
  assert.equal(inputs.length, 2, "active input continues uninterrupted");
  assert.ok(inputs.every((msg) => msg.tabId === "tab-a" && msg.seq === 1));
});

test("delete failure restores the tab without overriding a later user selection", async () => {
  const harness = createBrowserUiHarness([
    { id: "tab-a", owner: "user", controller: "user", title: "A", url: "https://a.test/", openerTabId: null, active: false },
    { id: "tab-b", owner: "user", controller: "user", title: "B", url: "https://b.test/", openerTabId: null, active: false },
    { id: "tab-c", owner: "user", controller: "user", title: "C", url: "https://c.test/", openerTabId: null, active: false },
  ]);
  const socket = await openAuthedSocket(harness);
  const req = harness.sentOfTypes(["subscribe"])[0];
  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed", tabId: "tab-a", seq: 1, width: 800, height: 600, dpr: 1,
      quality: "balanced", binary: true, requestId: req.requestId,
    }),
  });
  let rejectDelete = null;
  harness.setFetchInterceptor(({ method }) => {
    if (method !== "DELETE") return undefined;
    return new Promise((resolve, reject) => { rejectDelete = reject; });
  });
  tabCloseButton(harness, 0).dispatch("click");
  let nodes = harness.elements["tab-list"].children;
  assert.equal(nodes.length, 2);
  assert.equal(selectedTabIndex(harness), 0, "fallback tab active before delete settles");
  // User deliberately picks another tab while DELETE is in flight.
  nodes[1].dispatch("click");
  assert.equal(selectedTabIndex(harness), 1);
  rejectDelete({ status: 500, code: "SERVICE_FAILED", message: "close failed" });
  await flushAsync();
  nodes = harness.elements["tab-list"].children;
  assert.equal(nodes.length, 3, "restored tab comes back");
  assert.equal(selectedTabIndex(harness), 2, "later user selection is preserved");
  assert.equal(harness.elements["error-bar"].hidden, false);
  assert.ok(harness.elements["error-bar"].textContent.includes("close failed"));
});

test("delete failure restores focus when the user has not selected anything else", async () => {
  const harness = createBrowserUiHarness([
    { id: "tab-a", owner: "user", controller: "user", title: "A", url: "https://a.test/", openerTabId: null, active: false },
    { id: "tab-b", owner: "user", controller: "user", title: "B", url: "https://b.test/", openerTabId: null, active: false },
  ]);
  const socket = await openAuthedSocket(harness);
  const req = harness.sentOfTypes(["subscribe"])[0];
  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed", tabId: "tab-a", seq: 1, width: 800, height: 600, dpr: 1,
      quality: "balanced", binary: true, requestId: req.requestId,
    }),
  });
  let rejectDelete = null;
  harness.setFetchInterceptor(({ method }) => {
    if (method !== "DELETE") return undefined;
    return new Promise((resolve, reject) => { rejectDelete = reject; });
  });
  tabCloseButton(harness, 0).dispatch("click");
  assert.equal(selectedTabIndex(harness), 0, "fallback tab-b selected optimistically");
  rejectDelete({ status: 503, code: "SERVICE_FAILED", message: "close failed" });
  await flushAsync();
  assert.equal(harness.elements["tab-list"].children.length, 2);
  assert.equal(selectedTabIndex(harness), 0, "restored tab-a regains focus");
  assert.equal(harness.elements["tab-list"].children[0].children[1].textContent, "A");
});

test("stale tabs snapshots are ignored by revision and reconnect re-subscribes the active tab", async () => {
  const harness = createBrowserUiHarness([
    { id: "tab-a", owner: "user", controller: "user", title: "A", url: "https://a.test/", openerTabId: null, active: false },
    { id: "tab-b", owner: "user", controller: "user", title: "B", url: "https://b.test/", openerTabId: null, active: false },
  ]);
  const firstSocket = await openAuthedSocket(harness);
  const firstReq = harness.sentOfTypes(["subscribe"])[0];
  firstSocket.onmessage({
    data: JSON.stringify({
      type: "subscribed", tabId: "tab-a", seq: 1, width: 800, height: 600, dpr: 1,
      quality: "balanced", binary: true, requestId: firstReq.requestId,
    }),
  });
  // Newer list without tab-b, then an older snapshot that tries to bring it back.
  firstSocket.onmessage({
    data: JSON.stringify({
      type: "tabs",
      tabs: harness.getServerTabs().filter((tab) => tab.id !== "tab-b"),
      revision: 5,
    }),
  });
  firstSocket.onmessage({
    data: JSON.stringify({ type: "tabs", tabs: harness.getServerTabs(), revision: 4 }),
  });
  await flushAsync();
  assert.equal(harness.elements["tab-list"].children.length, 1, "older revision snapshot dropped");
  assert.equal(selectedTabIndex(harness), 0);

  // Close the stream; reconnect refreshes tabs and subscribes the active tab on
  // the new connection with a fresh connection-local request.
  firstSocket.close();
  await flushAsync();
  harness.advance(500);
  await flushAsync();
  assert.equal(harness.sockets.length, 2, "new stream socket opened");
  const secondSocket = harness.sockets[1];
  secondSocket.readyState = 1;
  secondSocket.onopen();
  secondSocket.onmessage({
    data: JSON.stringify({ type: "auth_ok", capabilities: ["binary-jpeg-v1"], relay: false }),
  });
  const resubscribe = secondSocket.sent.filter((msg) => msg.type === "subscribe");
  assert.equal(resubscribe.length, 1);
  assert.equal(resubscribe[0].tabId, "tab-a");
  secondSocket.onmessage({
    data: JSON.stringify({
      type: "subscribed", tabId: "tab-a", seq: 1, width: 800, height: 600, dpr: 1,
      quality: "balanced", binary: true, requestId: resubscribe[0].requestId,
    }),
  });
  secondSocket.onmessage({ data: JSON.stringify(jpegFrame("tab-a", 1, 1, 800, 600)) });
  await flushAsync();
  harness.advance(20);
  assert.equal(harness.elements.canvas.getContext("2d").drawCount || 0, 1);
  // Frames arriving on the closed socket are ignored.
  firstSocket.onmessage({ data: JSON.stringify(jpegFrame("tab-a", 1, 9, 800, 600)) });
  await flushAsync();
  harness.advance(20);
  assert.equal(harness.elements.canvas.getContext("2d").drawCount || 0, 1);
});

test("pending create cap keeps the UI responsive without queuing extra POST requests", async () => {
  const harness = createBrowserUiHarness([]);
  await openAuthedSocket(harness);
  harness.elements.address.value = "https://example.com";
  const pendingPosts = [];
  harness.setFetchInterceptor(({ method, options, defaultFetch }) => {
    if (method !== "POST") return undefined;
    const response = defaultFetch();
    return new Promise((resolve) => {
      pendingPosts.push({ body: JSON.parse(options.body), resolve: () => resolve(response) });
    });
  });
  for (let i = 0; i < 10; i += 1) harness.elements["background-open"].dispatch("click");
  assert.equal(pendingPosts.length, 8, "at most eight in-flight creates");
  assert.equal(harness.elements["tab-list"].children.length, 8);
  assert.equal(harness.elements["new-tab"].disabled, false, "webview new-tab stays available");
  assert.equal(harness.elements["background-open"].disabled, true);
  pendingPosts.forEach((post) => post.resolve());
  await flushAsync();
  assert.equal(harness.elements["tab-list"].children.length, 8);
  assert.equal(harness.elements["background-open"].disabled, false);
});

// ---------------------------------------------------------------------------
// Redesigned shell: pure helpers
// ---------------------------------------------------------------------------

test("omnibox validation accepts only http(s) targets the URL parser accepts", () => {
  assert.deepEqual(Lib.validateAddress("  example.com/a  "), { ok: true, reason: "", url: "https://example.com/a" });
  assert.equal(Lib.validateAddress("localhost:3000").url, "http://localhost:3000");
  assert.equal(Lib.validateAddress("").reason, "empty");
  assert.equal(Lib.validateAddress("javascript:alert(1)").ok, false);
  assert.equal(Lib.validateAddress("javascript:alert(1)").reason, "scheme");
  assert.equal(Lib.validateAddress("file:///etc/passwd").reason, "scheme");
  assert.equal(Lib.validateAddress("data:text/html,hi").reason, "scheme");
  assert.equal(Lib.validateAddress("hello world").ok, false);
  assert.equal(Lib.validateAddress("hello world").reason, "invalid");
  assert.equal(Lib.validateAddress("https://").ok, false);
});

test("webview tab ids and titles stay local to the shell", () => {
  assert.equal(Lib.isWebviewTabId("webview:1"), true);
  assert.equal(Lib.isWebviewTabId("tab-a"), false);
  assert.equal(Lib.isWebviewTab({ surface: "webview", id: "webview:1" }), true);
  assert.equal(Lib.isWebviewTab({ owner: "user", id: "tab-a" }), false);
  assert.equal(Lib.webviewTitleFromUrl("https://example.com/path"), "example.com");
  assert.equal(Lib.webviewTitleFromUrl("about:blank"), "");
});

test("tab grouping keeps the person's tabs first and each Agent task together without mutating input", () => {
  const entries = [
    { id: "a1", tab: { owner: "worker", taskId: 7 } },
    { id: "u1", tab: { owner: "user" } },
    { id: "p1", pending: true },
    { id: "b1", tab: { owner: "worker", taskId: 9 } },
    { id: "a2", tab: { owner: "worker", taskId: 7 } },
    { id: "u2", tab: { owner: "user" } },
  ];
  assert.deepEqual(Lib.orderTabEntries(entries).map((entry) => entry.id), ["u1", "p1", "u2", "a1", "a2", "b1"]);
  assert.deepEqual(entries.map((entry) => entry.id), ["a1", "u1", "p1", "b1", "a2", "u2"]);
  assert.deepEqual(Lib.orderTabEntries(null), []);
  assert.equal(Lib.tabGroup({ owner: "worker" }), "agent");
  assert.equal(Lib.tabGroup({ owner: "user" }), "user");
  assert.equal(Lib.tabGroup(null), "user");
});

test("tab cycling wraps and roving index handles arrows, Home and End", () => {
  assert.equal(Lib.cycleTabId(["a", "b", "c"], "c", 1), "a");
  assert.equal(Lib.cycleTabId(["a", "b", "c"], "a", -1), "c");
  assert.equal(Lib.cycleTabId(["a", "b", "c"], "b", 1), "c");
  assert.equal(Lib.cycleTabId(["a", "b", "c"], "zzz", 1), "a");
  assert.equal(Lib.cycleTabId(["a", "b", "c"], "", -1), "c");
  assert.equal(Lib.cycleTabId([], "a", 1), "");
  assert.equal(Lib.rovingIndex(3, 0, "ArrowLeft"), 2);
  assert.equal(Lib.rovingIndex(3, 2, "ArrowRight"), 0);
  assert.equal(Lib.rovingIndex(3, 1, "Home"), 0);
  assert.equal(Lib.rovingIndex(3, 1, "End"), 2);
  assert.equal(Lib.rovingIndex(3, -1, "ArrowRight"), 1);
  assert.equal(Lib.rovingIndex(3, 1, "x"), -1);
  assert.equal(Lib.rovingIndex(0, 0, "ArrowRight"), -1);
});

test("shell shortcuts map Ctrl/Cmd combinations and leave everything else to the page", () => {
  assert.equal(Lib.shortcutAction({ ctrlKey: true, key: "t" }), "newTab");
  assert.equal(Lib.shortcutAction({ metaKey: true, key: "W" }), "closeTab");
  assert.equal(Lib.shortcutAction({ ctrlKey: true, key: "l" }), "focusAddress");
  assert.equal(Lib.shortcutAction({ ctrlKey: true, key: "Tab" }), "nextTab");
  assert.equal(Lib.shortcutAction({ ctrlKey: true, shiftKey: true, key: "Tab" }), "prevTab");
  assert.equal(Lib.shortcutAction({ ctrlKey: true, shiftKey: true, key: "T" }), "");
  assert.equal(Lib.shortcutAction({ ctrlKey: true, altKey: true, key: "t" }), "");
  assert.equal(Lib.shortcutAction({ key: "t" }), "");
  assert.equal(Lib.shortcutAction({ ctrlKey: true, key: "c" }), "");
  assert.equal(Lib.shortcutAction(null), "");
});

test("shell markup and styles follow the redesign contract", () => {
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8");
  const css = readFileSync(new URL("./style.css", import.meta.url), "utf8");
  const app = readFileSync(new URL("./app.js", import.meta.url), "utf8");
  assert.ok(html.includes('role="tablist"'), "tab strip is a tablist");
  assert.ok(
    html.indexOf('class="tab-cluster"') < html.indexOf('id="tab-list"') &&
      html.indexOf('id="tab-list"') < html.indexOf('id="new-tab"') &&
      html.indexOf('id="new-tab"') < html.indexOf('id="tab-select"'),
    "new-tab sits with the tabs, before the overflow select",
  );
  assert.ok(css.includes(".tab-cluster") && css.includes("flex: 0 1 auto"), "plus stays beside the last tab");
  assert.ok(app.includes("onAuxclick") && app.includes("button === 1"), "middle-click closes a tab");
  assert.ok(html.includes('role="radiogroup"'), "quality is a radio group");
  assert.ok(html.includes('id="connection-pop"') && html.includes('aria-haspopup="dialog"'), "connection popover");
  assert.ok(html.includes('id="control-shield"'), "input shield for Agent-held tabs");
  assert.ok(/aria-live="polite"/.test(html), "status rail is a polite live region");
  assert.ok(html.indexOf('href="theme.css"') < html.indexOf('href="style.css"'), "theme before style");
  assert.ok(css.includes(":focus-visible") && css.includes("var(--focus-ring)"), "visible focus ring");
  assert.ok(css.includes("prefers-reduced-motion"), "reduced motion is honoured");
  assert.ok(css.includes("(pointer: coarse)") && css.includes("--ctl: 44px"), "coarse pointers get 44px controls");
  assert.ok(css.includes("(max-width: 719px)"), "tabs collapse below 720px");
  assert.ok(css.includes("0.5px solid"), "hairline borders");
  assert.ok(!/[×⟳←→]/.test(app), "no glyph characters used as icons in app.js");
  assert.ok(app.includes("在 Agent 标签里输入的内容可能被该任务读取"), "zh privacy note");
  assert.ok(app.includes("What you type in an Agent tab may be read by that task"), "en privacy note");
});

// ---------------------------------------------------------------------------
// Redesigned shell: behaviour through the fake DOM
// ---------------------------------------------------------------------------

async function bootShellHarness(tabs, options) {
  const harness = createBrowserUiHarness(tabs, options);
  for (let i = 0; i < 8; i += 1) await Promise.resolve();
  return harness;
}

function authenticateShell(harness) {
  const socket = harness.sockets[0];
  socket.readyState = 1;
  socket.onopen();
  socket.onmessage({ data: JSON.stringify({ type: "auth_ok", capabilities: ["binary-jpeg-v1"], relay: false }) });
  return socket;
}

function confirmShellSubscription(socket, tabId) {
  socket.onmessage({
    data: JSON.stringify({
      type: "subscribed", tabId, seq: 1, width: 800, height: 600, dpr: 1, quality: "balanced", binary: true,
    }),
  });
}

function pressShellKey(harness, init) {
  const event = Object.assign({
    type: "keydown",
    target: harness.elements.ime,
    prevented: false,
    stopped: false,
    preventDefault() { this.prevented = true; },
    stopPropagation() { this.stopped = true; },
  }, init);
  (harness.documentListeners.keydown || []).slice().forEach((fn) => fn(event));
  return event;
}

const SHELL_TABS = [
  { id: "tab-a", owner: "user", controller: "user", title: "A", url: "https://a.test/", openerTabId: null, active: false },
  { id: "agent-1", owner: "worker", controller: "agent", taskId: 7, title: "Research", url: "https://r.test/", openerTabId: null, active: false },
  { id: "tab-b", owner: "user", controller: "user", title: "B", url: "https://b.test/", openerTabId: null, active: false },
];

test("tab strip groups visually, keeps the host DOM order, and uses a roving tabindex", async () => {
  const harness = await bootShellHarness(SHELL_TABS);
  const { elements } = harness;
  const nodes = () => elements["tab-list"].children;
  assert.deepEqual(nodes().map((node) => node.getAttribute("data-tab-id")), ["tab-a", "agent-1", "tab-b"], "DOM order is the host order");
  assert.deepEqual(nodes().map((node) => node.style.order), ["0", "2", "1"], "visual order: yours, yours, Agent");
  assert.deepEqual(nodes().map((node) => node.getAttribute("data-group-start")), ["true", "true", "false"]);
  assert.ok(nodes().every((node) => node.getAttribute("role") === "tab"));
  assert.deepEqual(nodes().map((node) => node.getAttribute("tabindex")), ["0", "-1", "-1"], "only the selected tab is a Tab stop");
  const select = elements["tab-select"];
  assert.deepEqual(select.children.map((group) => group.getAttribute("label")), ["Your tabs", "Agent · task 7"]);
  assert.deepEqual(select.children.map((group) => group.children.length), [2, 1]);
  assert.equal(select.value, "tab-a");

  // ArrowRight moves along the visual order (A -> B), not the DOM order.
  nodes()[0].dispatch("keydown", { key: "ArrowRight" });
  assert.equal(harness.document.activeElement.getAttribute("data-tab-id"), "tab-b");
  assert.deepEqual(nodes().map((node) => node.getAttribute("tabindex")), ["-1", "-1", "0"]);
  // Enter selects the focused tab and focus survives the re-render.
  harness.document.activeElement.dispatch("keydown", { key: "Enter" });
  assert.equal(nodes()[2].getAttribute("aria-selected"), "true");
  assert.equal(harness.document.activeElement.getAttribute("data-tab-id"), "tab-b");
  // End jumps to the last visual tab (the Agent group).
  harness.document.activeElement.dispatch("keydown", { key: "End" });
  assert.equal(harness.document.activeElement.getAttribute("data-tab-id"), "agent-1");
});

test("middle-click closes a tab without selecting it", async () => {
  const harness = await bootShellHarness([SHELL_TABS[0], SHELL_TABS[2]]);
  const { elements } = harness;
  const first = elements["tab-list"].children[0];
  assert.equal(first.getAttribute("data-tab-id"), "tab-a");
  first.dispatch("mousedown", { button: 1 });
  first.dispatch("auxclick", { button: 1 });
  await flushAsync();
  assert.equal(elements["tab-list"].children.length, 1);
  assert.equal(elements["tab-list"].children[0].getAttribute("data-tab-id"), "tab-b");
  assert.equal(elements["tab-list"].children[0].getAttribute("aria-selected"), "true");
});

test("Agent tabs get a driver bar with take/return control and a shield that blocks page input", async () => {
  const harness = await bootShellHarness([SHELL_TABS[0], SHELL_TABS[1]]);
  const { elements } = harness;
  const socket = authenticateShell(harness);
  assert.equal(elements["control-overlay"].hidden, true, "no driver bar on your own tab");
  assert.equal(elements["control-shield"].hidden, true);

  elements["tab-list"].children[1].dispatch("click");
  assert.equal(elements["control-overlay"].hidden, false);
  assert.equal(elements["control-overlay"].getAttribute("data-state"), "agent");
  assert.equal(elements["control-overlay-text"].textContent, "The Agent is operating this tab");
  assert.equal(elements["control-overlay-label"].textContent, "Take control");
  assert.equal(elements["control-shield"].hidden, false, "page input is blocked while the Agent holds the tab");
  assert.equal(elements.stage.getAttribute("data-locked"), "true");
  assert.ok(elements["tab-hint"].textContent.includes("What you type in an Agent tab may be read by that task"));
  assert.equal(elements.address.disabled, true, "address bar is locked while the Agent holds the tab");

  elements["control-shield"].dispatch("pointerdown");
  assert.equal(elements.toast.hidden, false);
  assert.ok(elements.toast.textContent.includes("Take control"));

  elements["control-overlay-btn"].dispatch("click");
  const takes = harness.sentOfTypes(["takeControl"]);
  assert.equal(takes.length, 1);
  assert.equal(takes[0].tabId, "agent-1");

  socket.onmessage({ data: JSON.stringify({ type: "control", tabId: "agent-1", controller: "user" }) });
  assert.equal(elements["control-overlay"].getAttribute("data-state"), "user");
  assert.equal(elements["control-overlay-text"].textContent, "You are controlling this tab");
  assert.equal(elements["control-overlay-label"].textContent, "Return control");
  assert.equal(elements["control-shield"].hidden, true);
  assert.equal(elements.stage.getAttribute("data-locked"), "false");
  assert.ok(elements["tab-hint"].textContent.includes("may be read by that task"), "the privacy note stays while you drive");

  elements["control-overlay-btn"].dispatch("click");
  const releases = harness.sentOfTypes(["releaseControl"]);
  assert.equal(releases.length, 1);
  assert.equal(releases[0].tabId, "agent-1");
});

test("invalid omnibox input is explained beside the field and never raises the page error bar", async () => {
  const harness = await bootShellHarness([SHELL_TABS[0]]);
  const { elements } = harness;
  const socket = authenticateShell(harness);
  confirmShellSubscription(socket, "tab-a");

  elements.address.value = "javascript:alert(1)";
  elements["address-form"].dispatch("submit");
  assert.equal(elements["address-hint"].hidden, false);
  assert.ok(elements["address-hint-text"].textContent.includes("http(s)"));
  assert.equal(elements.address.getAttribute("aria-invalid"), "true");
  assert.equal(elements["address-form"].getAttribute("data-invalid"), "true");
  assert.equal(elements["error-bar"].hidden, true, "no layout-level error for a typo");
  assert.equal(harness.sentOfTypes(["navigate"]).length, 0);

  elements.address.dispatch("input");
  assert.equal(elements["address-hint"].hidden, true, "typing clears the hint");
  assert.equal(elements.address.getAttribute("aria-invalid"), "false");

  elements.address.value = "example.com";
  elements["address-form"].dispatch("submit");
  const navigations = harness.sentOfTypes(["navigate"]);
  assert.equal(navigations.length, 1);
  assert.equal(navigations[0].url, "https://example.com");
  assert.equal(elements["address-hint"].hidden, true);
});

test("connection popover opens from the address bar, closes with Esc and restores focus, and quality persists", async () => {
  const harness = await bootShellHarness([SHELL_TABS[0]]);
  const { elements } = harness;
  authenticateShell(harness);
  const button = elements["connection-btn"];
  const pop = elements["connection-pop"];
  assert.equal(button.getAttribute("aria-label"), "Connection: Local");
  assert.equal(elements["connection-status"].getAttribute("data-state"), "connected");

  button.dispatch("click");
  assert.equal(pop.hidden, false);
  assert.equal(button.getAttribute("aria-expanded"), "true");
  assert.equal(elements["conn-state-text"].textContent, "Connected");
  assert.equal(elements["conn-route-text"].textContent, "Local");
  assert.equal(harness.document.activeElement, elements["quality-balanced"], "focus moves into the popover");

  const esc = pressShellKey(harness, { key: "Escape" });
  assert.equal(esc.prevented, true);
  assert.equal(pop.hidden, true);
  assert.equal(button.getAttribute("aria-expanded"), "false");
  assert.equal(harness.document.activeElement, button, "focus returns to the opener");

  button.dispatch("click");
  elements.quality.value = "sharp";
  elements.quality.dispatch("change");
  assert.deepEqual(harness.hostState.writes[harness.hostState.writes.length - 1], ["browser.quality", "sharp"]);
  assert.equal(harness.window.localStorage, undefined, "the page has no localStorage to fall back on");
  assert.equal(elements["quality-sharp"].checked, true);
  assert.equal(elements["quality-balanced"].checked, false);

  // Reconnect from the popover reuses the existing socket-close path.
  const before = harness.sockets.length;
  elements["reconnect-btn"].dispatch("click");
  assert.equal(harness.sockets[0].readyState, 3, "the live socket is closed so the existing reconnect loop takes over");
  assert.ok(harness.sockets.length >= before);
});

test("Ctrl+L, Ctrl+Tab, Ctrl+W and Ctrl+T drive the shell and are not forwarded to the page", async () => {
  const harness = await bootShellHarness([SHELL_TABS[0], SHELL_TABS[2]]);
  const { elements } = harness;
  const socket = authenticateShell(harness);
  confirmShellSubscription(socket, "tab-a");
  const selectedOrder = () => elements["tab-list"].children.map((node) => node.getAttribute("aria-selected"));

  const focus = pressShellKey(harness, { key: "l", ctrlKey: true });
  assert.equal(focus.prevented && focus.stopped, true, "not forwarded to the hidden text layer");
  assert.equal(harness.document.activeElement, elements.address);

  const next = pressShellKey(harness, { key: "Tab", ctrlKey: true });
  assert.equal(next.prevented, true);
  assert.deepEqual(selectedOrder(), ["false", "true"]);
  const prev = pressShellKey(harness, { key: "Tab", ctrlKey: true, shiftKey: true });
  assert.equal(prev.prevented, true);
  assert.deepEqual(selectedOrder(), ["true", "false"]);

  const copy = pressShellKey(harness, { key: "c", ctrlKey: true });
  assert.equal(copy.prevented, false, "other combinations still reach the page");

  const created = pressShellKey(harness, { key: "t", ctrlKey: true });
  assert.equal(created.prevented, true);
  assert.equal(harness.fetchCalls.filter((call) => call.method === "POST" && call.url.includes("/tabs")).length, 0);
  assert.equal(elements["tab-list"].children.length, 3, "a webview tab appears immediately");
  assert.ok(String(elements["tab-list"].children[0].getAttribute("data-tab-id") || "").startsWith("webview:"));
  for (let i = 0; i < 8; i += 1) await Promise.resolve();

  const closed = pressShellKey(harness, { key: "w", ctrlKey: true });
  assert.equal(closed.prevented, true);
  assert.equal(elements["tab-list"].children.length, 2, "the selected tab closes immediately");
});

test("Open in background starts an engine tab; plus and typed URLs stay webview", async () => {
  const harness = await bootShellHarness([]);
  const { elements } = harness;
  elements.address.value = "example.com";
  elements["background-open"].dispatch("click");
  await flushAsync();
  const enginePosts = () => harness.fetchCalls.filter((call) => call.method === "POST" && call.url.includes("/tabs"));
  assert.equal(enginePosts().length, 1, "background-open POSTs /tabs");
  assert.equal(elements["page-frame-wrap"].hidden, true, "engine pending does not use the webview");

  elements["new-tab"].dispatch("click");
  assert.equal(enginePosts().length, 1, "plus does not POST /tabs");
  const ids = elements["tab-list"].children.map((node) => node.getAttribute("data-tab-id") || "");
  assert.ok(ids.some((id) => id.startsWith("webview:")), "plus adds a webview tab");

  const webviewId = ids.find((id) => id.startsWith("webview:"));
  elements["tab-list"].children.find((node) => node.getAttribute("data-tab-id") === webviewId).dispatch("click");
  elements.address.value = "https://example.org/docs";
  elements["address-form"].dispatch("submit");
  assert.equal(enginePosts().length, 1, "address submit on a webview does not POST /tabs");
  assert.equal(elements["page-frame-wrap"].hidden, false);
  assert.equal(elements["canvas-wrap"].hidden, true);
});

test("empty state explains itself, keeps the address bar usable, and a typed URL opens a tab", async () => {
  const harness = await bootShellHarness([]);
  const { elements } = harness;
  assert.equal(elements["tab-list"].children.length, 0);
  assert.equal(elements.empty.hidden, false);
  assert.equal(elements["canvas-wrap"].hidden, true);
  assert.equal(elements["empty-title"].textContent, "No tabs open");
  assert.ok(elements["empty-text"].textContent.includes("webview"));
  assert.equal(elements["empty-new"].hidden, false);
  assert.equal(elements.address.disabled, false, "you can type an address with no tab open");
  assert.equal(elements["control-overlay"].hidden, true);

  elements.address.value = "example.com";
  elements["address-form"].dispatch("submit");
  assert.equal(harness.fetchCalls.filter((call) => call.method === "POST" && call.url.includes("/tabs")).length, 0);
  assert.equal(elements.empty.hidden, true);
  assert.equal(elements["page-frame-wrap"].hidden, false);
  assert.equal(elements["canvas-wrap"].hidden, true);
  assert.equal(elements["tab-list"].children.length, 1);
});

test("a quality stored on the host is applied once the host state is ready (no reload)", async () => {
  const harness = await bootShellHarness([SHELL_TABS[0]], { hostState: { "browser.quality": "sharp" } });
  assert.equal(harness.elements["quality-sharp"].checked, true);
  assert.equal(harness.elements["quality-balanced"].checked, false);
  assert.equal(harness.hostState.writes.length, 0, "applying the stored value must not write it back");
});

test("a quality changed by another client updates the radios live", async () => {
  const harness = await bootShellHarness([SHELL_TABS[0]]);
  assert.equal(harness.elements["quality-balanced"].checked, true);
  harness.hostState.store["browser.quality"] = "smooth";
  harness.hostState.listeners.forEach((fn) => fn(["browser.quality"]));
  assert.equal(harness.elements["quality-smooth"].checked, true);
  assert.equal(harness.elements["quality-balanced"].checked, false);
  harness.hostState.store["browser.quality"] = "bogus";
  harness.hostState.listeners.forEach((fn) => fn(["browser.quality"]));
  assert.equal(harness.elements["quality-balanced"].checked, true, "an invalid host value falls back to balanced");
});

test("the legacy localStorage quality is handed to the one-time host migration", async () => {
  const harness = await bootShellHarness([SHELL_TABS[0]]);
  assert.equal(harness.hostState.migrations.length, 1);
  const spec = harness.hostState.migrations[0]["xgrass.browser.quality"];
  assert.equal(spec.key, "browser.quality");
  assert.equal(spec.transform("sharp"), "sharp");
  assert.equal(spec.transform("smooth"), "smooth");
  assert.equal(spec.transform("junk"), undefined);
});

test("a failed preference save shows one quiet toast in the status rail", async () => {
  const harness = await bootShellHarness([SHELL_TABS[0]]);
  harness.hostState.statusListeners.forEach((fn) => fn("error"));
  assert.equal(harness.elements.toast.textContent, "Couldn't save preferences to the host; retrying.");
  harness.hostState.statusListeners.forEach((fn) => fn("idle"));
});

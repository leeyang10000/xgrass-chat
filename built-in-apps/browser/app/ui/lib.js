(function (root, factory) {
  var api = factory();
  if (typeof module === "object" && module.exports) {
    module.exports = api;
  }
  root.BrowserLib = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  function parseAccessHash(hash, key) {
    var raw = String(hash || "").replace(/^#/, "");
    if (!raw) return "";
    var parts = raw.split("&");
    for (var i = 0; i < parts.length; i += 1) {
      var part = parts[i];
      var eq = part.indexOf("=");
      var name = eq === -1 ? part : part.slice(0, eq);
      var value = eq === -1 ? "" : part.slice(eq + 1);
      try {
        name = decodeURIComponent(name);
        value = decodeURIComponent(value);
      } catch (error) {
        /* keep raw */
      }
      if (name === key) return value;
    }
    return "";
  }

  function buildQuery(params) {
    var pairs = [];
    Object.keys(params || {}).forEach(function (key) {
      var value = params[key];
      if (value === undefined || value === null || value === "") return;
      pairs.push(encodeURIComponent(key) + "=" + encodeURIComponent(String(value)));
    });
    return pairs.length ? "?" + pairs.join("&") : "";
  }

  function buildWsUrl(locationHref, relativePath) {
    var url;
    try {
      url = new URL(relativePath, locationHref);
    } catch (error) {
      return "";
    }
    url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
    return url.toString();
  }

  function normalizeAddress(raw) {
    var value = String(raw || "").trim();
    if (!value) return "";
    if (/^(localhost|127\.0\.0\.1|\[::1\])(?::\d+)?(\/|$)/i.test(value)) {
      return "http://" + value;
    }
    if (/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(value)) return value;
    return "https://" + value;
  }

  function modifiersBitmask(event) {
    var mask = 0;
    if (event.altKey) mask |= 1;
    if (event.ctrlKey) mask |= 2;
    if (event.metaKey) mask |= 4;
    if (event.shiftKey) mask |= 8;
    return mask;
  }

  function mapCanvasPoint(clientX, clientY, rect, metadata) {
    var meta = metadata || {};
    var viewportWidth = Number(meta.viewportWidth) || 800;
    var viewportHeight = Number(meta.viewportHeight) || 600;
    var scale = Number(meta.pageScaleFactor) || 1;
    if (!rect || rect.width <= 0 || rect.height <= 0) return { x: 0, y: 0 };
    var x = ((clientX - rect.left) / rect.width) * (viewportWidth * scale);
    var y = ((clientY - rect.top) / rect.height) * (viewportHeight * scale);
    x = Math.max(0, Math.min(viewportWidth, x));
    y = Math.max(0, Math.min(viewportHeight, y));
    return { x: x, y: y };
  }

  // Stream quality presets shared with the host's `parse_quality`.
  var QUALITY_PRESETS = {
    smooth: { jpeg: 50, everyNthFrame: 2 },
    balanced: { jpeg: 88, everyNthFrame: 1 },
    sharp: { jpeg: 96, everyNthFrame: 1 },
  };

  function normalizeQuality(value) {
    var name = String(value || "");
    return Object.prototype.hasOwnProperty.call(QUALITY_PRESETS, name) ? name : "balanced";
  }

  function qualityPreset(value) {
    var name = normalizeQuality(value);
    var preset = QUALITY_PRESETS[name];
    return { name: name, jpeg: preset.jpeg, everyNthFrame: preset.everyNthFrame };
  }

  function pointerMoveAllowed(now, lastSent, dragging) {
    var interval = dragging ? 32 : 80;
    if (!lastSent) return true;
    return Number(now) - Number(lastSent) >= interval;
  }

  function clickCountFor(prev, next) {
    if (!prev || !next) return 1;
    if (prev.button !== next.button) return 1;
    var elapsed = Number(next.at) - Number(prev.at);
    if (!(elapsed >= 0 && elapsed <= 400)) return 1;
    if (!prev.point || !next.point) return 1;
    var dx = Number(next.point.x) - Number(prev.point.x);
    var dy = Number(next.point.y) - Number(prev.point.y);
    if (!Number.isFinite(dx) || !Number.isFinite(dy)) return 1;
    return dx * dx + dy * dy <= 36 ? 2 : 1;
  }

  function mapCanvasDelta(dx, dy, rect, metadata) {
    var meta = metadata || {};
    var viewportWidth = Number(meta.viewportWidth) || 800;
    var viewportHeight = Number(meta.viewportHeight) || 600;
    var scale = Number(meta.pageScaleFactor) || 1;
    if (!rect || rect.width <= 0 || rect.height <= 0) return { dx: 0, dy: 0 };
    return {
      dx: (Number(dx) || 0) * (viewportWidth * scale) / rect.width,
      dy: (Number(dy) || 0) * (viewportHeight * scale) / rect.height,
    };
  }

  /**
   * Single-finger touch gesture classifier: stays a tap until movement crosses
   * the threshold, then becomes a scroll. Touch never emits a mousePressed
   * until a tap ends, so drag-select and duplicate clicks cannot happen.
   */
  function createTouchGesture(options) {
    var opts = options || {};
    var threshold = Number(opts.threshold) > 0 ? Number(opts.threshold) : 8;
    var active = null;
    function begin(pointerId, x, y) {
      if (active) return null;
      active = {
        pointerId: pointerId,
        startX: Number(x) || 0,
        startY: Number(y) || 0,
        lastX: Number(x) || 0,
        lastY: Number(y) || 0,
        scrolling: false,
      };
      return active;
    }
    function move(pointerId, x, y) {
      if (!active || active.pointerId !== pointerId) return null;
      var nx = Number(x) || 0;
      var ny = Number(y) || 0;
      var dx = nx - active.lastX;
      var dy = ny - active.lastY;
      active.lastX = nx;
      active.lastY = ny;
      var totalX = nx - active.startX;
      var totalY = ny - active.startY;
      if (!active.scrolling && Math.sqrt(totalX * totalX + totalY * totalY) > threshold) {
        active.scrolling = true;
      }
      return {
        pointerId: pointerId,
        dx: dx,
        dy: dy,
        totalX: totalX,
        totalY: totalY,
        scrolling: active.scrolling,
        exceeded: active.scrolling,
      };
    }
    function end(pointerId) {
      if (!active || active.pointerId !== pointerId) return null;
      var result = {
        pointerId: pointerId,
        tap: !active.scrolling,
        scrolling: active.scrolling,
        totalX: active.lastX - active.startX,
        totalY: active.lastY - active.startY,
        endX: active.lastX,
        endY: active.lastY,
      };
      active = null;
      return result;
    }
    function cancel(pointerId) {
      if (!active) return null;
      if (pointerId !== undefined && active.pointerId !== pointerId) return null;
      var result = { pointerId: active.pointerId, wasScrolling: active.scrolling };
      active = null;
      return result;
    }
    function reset() {
      active = null;
    }
    function state() {
      return active ? Object.assign({}, active) : null;
    }
    return {
      begin: begin,
      move: move,
      end: end,
      cancel: cancel,
      reset: reset,
      state: state,
      threshold: threshold,
    };
  }

  /**
   * Merge high-frequency wheel deltas within `intervalMs`, keeping the latest
   * point and summed deltas. The flush callback receives
   * `{deltaX, deltaY, x, y}` in CDP wheel units.
   */
  function createWheelCoalescer(options) {
    var opts = options || {};
    var flush = opts.flush || function () {};
    var now = opts.now || function () { return Date.now(); };
    var setT = opts.setTimeout || function (fn, ms) { return setTimeout(fn, ms); };
    var clearT = opts.clearTimeout || function (id) { clearTimeout(id); };
    var interval = Number(opts.intervalMs) > 0 ? Number(opts.intervalMs) : 32;
    var pending = null;
    var timer = null;
    var lastFlush = -Infinity;
    function flushNow() {
      if (timer !== null) {
        clearT(timer);
        timer = null;
      }
      if (!pending) return false;
      var value = pending;
      pending = null;
      lastFlush = now();
      flush({ deltaX: value.deltaX, deltaY: value.deltaY, x: value.x, y: value.y });
      return true;
    }
    function push(point, deltaX, deltaY) {
      var dx = Number(deltaX) || 0;
      var dy = Number(deltaY) || 0;
      if (dx === 0 && dy === 0) return;
      if (!pending) pending = { x: 0, y: 0, deltaX: 0, deltaY: 0 };
      pending.x = Number(point && point.x) || 0;
      pending.y = Number(point && point.y) || 0;
      pending.deltaX += dx;
      pending.deltaY += dy;
      var elapsed = now() - lastFlush;
      if (elapsed >= interval) {
        flushNow();
      } else if (timer === null) {
        timer = setT(function () {
          timer = null;
          flushNow();
        }, interval - elapsed);
      }
    }
    function cancel() {
      if (timer !== null) {
        clearT(timer);
        timer = null;
      }
      pending = null;
    }
    function hasPending() {
      return pending !== null;
    }
    return { push: push, flush: flushNow, cancel: cancel, hasPending: hasPending };
  }

  /** CSS-pixel box, or null until both axes are laid out. Never invent 800×600. */
  function readElementBox(el) {
    if (!el) return null;
    var width = Number(el.clientWidth) || 0;
    var height = Number(el.clientHeight) || 0;
    if (!(width > 0) || !(height > 0)) return null;
    return { width: width, height: height };
  }

  function fitCanvasBox(containerWidth, containerHeight, viewportWidth, viewportHeight) {
    var cw = Math.max(1, Number(containerWidth) || 1);
    var ch = Math.max(1, Number(containerHeight) || 1);
    var vw = Math.max(1, Number(viewportWidth) || 1);
    var vh = Math.max(1, Number(viewportHeight) || 1);
    var scale = Math.min(cw / vw, ch / vh);
    return {
      width: Math.max(1, Math.round(vw * scale)),
      height: Math.max(1, Math.round(vh * scale)),
      scale: scale,
    };
  }

  function clampViewport(width, height, dpr) {
    var w = Math.round(Math.min(4096, Math.max(160, Number(width) || 800)));
    var h = Math.round(Math.min(2160, Math.max(120, Number(height) || 600)));
    var d = Math.min(4, Math.max(0.5, Number(dpr) || 1));
    return { width: w, height: h, dpr: d };
  }

  /**
   * Effective page content rectangle inside a WebRTC video element.
   * The encoder emits a fixed 16:9 frame with `add-borders` preserving the
   * browser viewport aspect, while CSS `object-fit: contain` letterboxes that
   * frame inside the element. Exclude both bands so pointer/touch/wheel map to
   * the real page content on non-16:9 viewports.
   */
  function effectiveVideoRect(elementRect, videoWidth, videoHeight, viewportWidth, viewportHeight) {
    if (!elementRect || !(elementRect.width > 0) || !(elementRect.height > 0)) {
      return { left: 0, top: 0, width: 0, height: 0 };
    }
    var vw = Number(videoWidth) > 0 ? Number(videoWidth) : 1280;
    var vh = Number(videoHeight) > 0 ? Number(videoHeight) : 720;
    var pw = Number(viewportWidth) > 0 ? Number(viewportWidth) : vw;
    var ph = Number(viewportHeight) > 0 ? Number(viewportHeight) : vh;
    var videoScale = Math.min(elementRect.width / vw, elementRect.height / vh);
    var renderedWidth = vw * videoScale;
    var renderedHeight = vh * videoScale;
    var renderedLeft = elementRect.left + (elementRect.width - renderedWidth) / 2;
    var renderedTop = elementRect.top + (elementRect.height - renderedHeight) / 2;
    var contentScale = Math.min(renderedWidth / pw, renderedHeight / ph);
    var width = pw * contentScale;
    var height = ph * contentScale;
    return {
      left: renderedLeft + (renderedWidth - width) / 2,
      top: renderedTop + (renderedHeight - height) / 2,
      width: width,
      height: height,
    };
  }

  function subscriptionKey(tabId, viewport, quality) {
    var vp = viewport || {};
    return String(tabId || "") + "|" + Math.round(Number(vp.width) || 0) + "x" +
      Math.round(Number(vp.height) || 0) + "@" + (Number(vp.dpr) || 1) + "|" +
      normalizeQuality(quality);
  }

  var BINARY_FRAME_VERSION = 1;
  var BINARY_FRAME_MAX_HEADER = 4096;
  var BINARY_FRAME_MAX_BYTES = 1024 * 1024;

  function isFiniteInteger(value) {
    return typeof value === "number" && isFinite(value) && Math.floor(value) === value && value >= 0;
  }

  /**
   * Decode the versioned binary JPEG envelope:
   * [u8 version=1][u32 BE header_len][UTF-8 JSON header][JPEG bytes].
   * All lengths and header fields are validated before returning image bytes.
   * Returns null for any malformed input (never throws).
   */
  function decodeBinaryFrame(input) {
    try {
      var bytes = input instanceof Uint8Array
        ? input
        : input instanceof ArrayBuffer
          ? new Uint8Array(input)
          : ArrayBuffer.isView(input)
            ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength)
            : null;
      if (!bytes || bytes.length < 5 + 2 + 1 || bytes.length > BINARY_FRAME_MAX_BYTES) return null;
      if (bytes[0] !== BINARY_FRAME_VERSION) return null;
      var headerLength = ((bytes[1] << 24) >>> 0) + (bytes[2] << 16) + (bytes[3] << 8) + bytes[4];
      if (!(headerLength > 0 && headerLength <= BINARY_FRAME_MAX_HEADER)) return null;
      if (bytes.length < 5 + headerLength + 2) return null;
      var headerText = new TextDecoder("utf-8", { fatal: true }).decode(bytes.subarray(5, 5 + headerLength));
      var header = JSON.parse(headerText);
      if (!header || typeof header !== "object" || Array.isArray(header)) return null;
      if (typeof header.tabId !== "string" || !header.tabId || header.tabId.length > 128) return null;
      if (!isFiniteInteger(header.seq) || !isFiniteInteger(header.frameId)) return null;
      var jpeg = bytes.subarray(5 + headerLength);
      if (jpeg.length < 4 || jpeg[0] !== 0xff || jpeg[1] !== 0xd8) return null;
      var metadata = header.metadata && typeof header.metadata === "object" && !Array.isArray(header.metadata)
        ? header.metadata
        : {};
      var viewport = {
        viewportWidth: Number(header.viewportWidth) || Number(metadata.viewportWidth) || 800,
        viewportHeight: Number(header.viewportHeight) || Number(metadata.viewportHeight) || 600,
        dpr: Number(header.dpr) || Number(metadata.dpr) || 1,
      };
      return {
        tabId: header.tabId,
        seq: header.seq,
        frameId: header.frameId,
        jpeg: jpeg,
        metadata: Object.assign({}, metadata, viewport),
      };
    } catch (error) {
      return null;
    }
  }

  function base64ToBytes(base64) {
    var binary = atob(String(base64 || ""));
    var out = new Uint8Array(binary.length);
    for (var i = 0; i < binary.length; i += 1) out[i] = binary.charCodeAt(i);
    return out;
  }

  /**
   * One in-progress decode plus one replaceable latest candidate. Results from
   * an older generation are ignored, and `reset()` never lets a late decode
   * clear or paint into a newer subscription.
   */
  function createFrameScheduler(options) {
    var opts = options || {};
    var decode = opts.decode || function (frame) { return Promise.resolve(frame); };
    var deliver = opts.deliver || function () {};
    var generation = 0;
    var inFlight = false;
    var latest = null;
    function pump() {
      if (inFlight || !latest) return;
      var frame = latest;
      latest = null;
      inFlight = true;
      var token = generation;
      Promise.resolve()
        .then(function () { return decode(frame); })
        .then(function (result) {
          if (token === generation && result !== null && result !== undefined) {
            deliver(result, frame);
          }
        })
        .catch(function () {})
        .then(function () {
          if (token === generation) {
            inFlight = false;
            pump();
          }
        });
    }
    return {
      enqueue: function (frame) {
        latest = frame;
        pump();
      },
      reset: function () {
        generation += 1;
        inFlight = false;
        latest = null;
      },
      hasPending: function () {
        return latest !== null;
      },
      isInflight: function () {
        return inFlight;
      },
      generation: function () {
        return generation;
      },
    };
  }

  function errorMessage(error) {
    if (!error) return "Unknown error";
    if (typeof error === "string") return error;
    if (error.code && error.message) return error.code + ": " + error.message;
    return error.message || String(error);
  }

  // Static UIs are served at `/apps/{channel}/{id}/ui/{entry}`. Entry is
  // `ui/index.html`, so the page lives at `.../ui/ui/index.html`. Host routes
  // (`/browser/...`, `/focus`) sit next to `/ui/`, not next to the HTML file.
  function appRootFromPath(pathname) {
    var path = String(pathname || "");
    var marker = path.indexOf("/ui/");
    if (marker !== -1) return path.slice(0, marker);
    var slash = path.lastIndexOf("/");
    return slash <= 0 ? "" : path.slice(0, slash);
  }

  function hostCapabilityBase(pathname, capability) {
    var root = appRootFromPath(pathname);
    var cap = String(capability || "").replace(/^\/+|\/+$/g, "");
    if (!cap) return root;
    return root + "/" + cap;
  }

  function hostFocusPath(pathname) {
    return appRootFromPath(pathname) + "/focus";
  }

  function hasWebRtcCapability(capabilities) {
    return Array.isArray(capabilities) && capabilities.indexOf("webrtc-v1") !== -1;
  }

  /**
   * Validate what the omnibox may open. Only http(s) targets that the URL
   * parser accepts are allowed; everything else gets a reason so the shell can
   * explain it next to the field instead of through a global error.
   */
  function validateAddress(raw) {
    var value = String(raw === undefined || raw === null ? "" : raw).trim();
    if (!value) return { ok: false, reason: "empty", url: "" };
    var normalized = normalizeAddress(value);
    if (!/^https?:\/\//i.test(normalized)) return { ok: false, reason: "scheme", url: normalized };
    var parsed;
    try {
      parsed = new URL(normalized);
    } catch (error) {
      return { ok: false, reason: "invalid", url: normalized };
    }
    if (!parsed.hostname) return { ok: false, reason: "invalid", url: normalized };
    return { ok: true, reason: "", url: normalized };
  }

  /** Which strip group a tab belongs to: the person's own, or an Agent task's. */
  function tabGroup(tab) {
    return tab && tab.owner === "worker" ? "agent" : "user";
  }

  function isWebviewTabId(id) {
    return String(id || "").indexOf("webview:") === 0;
  }

  function isWebviewTab(tab) {
    return Boolean(tab) && (tab.surface === "webview" || isWebviewTabId(tab.id));
  }

  function webviewTitleFromUrl(url) {
    var raw = String(url || "").trim();
    if (!raw || raw === "about:blank") return "";
    try {
      return new URL(raw).hostname || raw;
    } catch (error) {
      return raw;
    }
  }

  /**
   * Stable grouping for the tab strip: the person's tabs (and pending
   * placeholders) first, then each Agent task's tabs in first-seen order.
   * Relative order inside a group is preserved.
   */
  function orderTabEntries(entries) {
    var list = Array.isArray(entries) ? entries : [];
    var users = [];
    var taskOrder = [];
    var byTask = {};
    list.forEach(function (entry) {
      var tab = entry && entry.tab;
      if (tab && tab.owner === "worker") {
        var key = "t:" + String(tab.taskId === null || tab.taskId === undefined ? "" : tab.taskId);
        if (!byTask[key]) {
          byTask[key] = [];
          taskOrder.push(key);
        }
        byTask[key].push(entry);
      } else {
        users.push(entry);
      }
    });
    var out = users.slice();
    taskOrder.forEach(function (key) {
      out = out.concat(byTask[key]);
    });
    return out;
  }

  /** Next/previous id in a ring; an unknown current id starts at either end. */
  function cycleTabId(ids, currentId, step) {
    var list = Array.isArray(ids) ? ids : [];
    var count = list.length;
    if (!count) return "";
    var index = list.indexOf(currentId);
    var direction = Number(step) < 0 ? -1 : 1;
    if (index === -1) return direction > 0 ? list[0] : list[count - 1];
    return list[(index + direction + count) % count];
  }

  /** Roving-tabindex target for tablist keys; -1 when the key is not a movement. */
  function rovingIndex(count, current, key) {
    var total = Number(count) || 0;
    if (total <= 0) return -1;
    var index = Number(current);
    if (!(index >= 0 && index < total)) index = 0;
    if (key === "ArrowRight" || key === "ArrowDown") return (index + 1) % total;
    if (key === "ArrowLeft" || key === "ArrowUp") return (index - 1 + total) % total;
    if (key === "Home") return 0;
    if (key === "End") return total - 1;
    return -1;
  }

  /** Map a keydown to a shell action (Ctrl or Cmd); "" means "not ours". */
  function shortcutAction(event) {
    if (!event || event.altKey) return "";
    if (!(event.ctrlKey || event.metaKey)) return "";
    var key = String(event.key || "");
    if (key === "Tab") return event.shiftKey ? "prevTab" : "nextTab";
    if (event.shiftKey) return "";
    var lower = key.toLowerCase();
    if (lower === "t") return "newTab";
    if (lower === "w") return "closeTab";
    if (lower === "l") return "focusAddress";
    return "";
  }

  return {
    parseAccessHash: parseAccessHash,
    buildQuery: buildQuery,
    buildWsUrl: buildWsUrl,
    appRootFromPath: appRootFromPath,
    hostCapabilityBase: hostCapabilityBase,
    hostFocusPath: hostFocusPath,
    normalizeAddress: normalizeAddress,
    modifiersBitmask: modifiersBitmask,
    mapCanvasPoint: mapCanvasPoint,
    mapCanvasDelta: mapCanvasDelta,
    createTouchGesture: createTouchGesture,
    createWheelCoalescer: createWheelCoalescer,
    readElementBox: readElementBox,
    fitCanvasBox: fitCanvasBox,
    clampViewport: clampViewport,
    effectiveVideoRect: effectiveVideoRect,
    subscriptionKey: subscriptionKey,
    errorMessage: errorMessage,
    normalizeQuality: normalizeQuality,
    qualityPreset: qualityPreset,
    pointerMoveAllowed: pointerMoveAllowed,
    clickCountFor: clickCountFor,
    decodeBinaryFrame: decodeBinaryFrame,
    base64ToBytes: base64ToBytes,
    createFrameScheduler: createFrameScheduler,
    hasWebRtcCapability: hasWebRtcCapability,
    validateAddress: validateAddress,
    isWebviewTabId: isWebviewTabId,
    isWebviewTab: isWebviewTab,
    webviewTitleFromUrl: webviewTitleFromUrl,
    tabGroup: tabGroup,
    orderTabEntries: orderTabEntries,
    cycleTabId: cycleTabId,
    rovingIndex: rovingIndex,
    shortcutAction: shortcutAction,
  };
});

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
    balanced: { jpeg: 80, everyNthFrame: 1 },
    sharp: { jpeg: 92, everyNthFrame: 1 },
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
    fitCanvasBox: fitCanvasBox,
    clampViewport: clampViewport,
    errorMessage: errorMessage,
    normalizeQuality: normalizeQuality,
    qualityPreset: qualityPreset,
    pointerMoveAllowed: pointerMoveAllowed,
    clickCountFor: clickCountFor,
  };
});

/*
 * xgrass built-in app host-appearance sync.
 *
 * Reads GET {appRoot}/host/settings and subscribes to
 * {appRoot}/host/settings/events (SSE `settings` frames), then applies
 * locale / theme / colorScheme / palette / fontSize to <html> immediately,
 * with no reload. Host settings are read-only here.
 *
 * Load synchronously from <head> (before style.css paints) so the cached
 * appearance is applied before first paint.
 *
 * This file is identical in every built-in app. Edit knowledge's copy,
 * bump every built-in `app.json` version so seed upgrades $XGRASS_HOME
 * copies, then run `node scripts/sync-builtin-theme.mjs`.
 */
(function (root, factory) {
  var api = factory(root);
  if (typeof module === "object" && module.exports) {
    module.exports = api;
  }
  root.XgrassTheme = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function (root) {
  "use strict";

  var PALETTES = ["neutral", "warm", "forest", "ocean", "dusk", "graphite"];
  var FONT_SIZES = [12, 13, 14, 15, 16, 18];
  var DEFAULT_FONT_SIZE = 13;
  var CACHE_KEY = "xgrass.app.hostSettings";

  var current = null;
  var listeners = [];
  var source = null;
  var darkQuery = null;
  var started = false;
  var disposed = false;

  function appRootFromPath(pathname) {
    var path = String(pathname || "");
    var marker = path.indexOf("/ui/");
    if (marker !== -1) return path.slice(0, marker);
    var slash = path.lastIndexOf("/");
    return slash <= 0 ? "" : path.slice(0, slash);
  }

  function systemPrefersDark() {
    try {
      return Boolean(root.matchMedia && root.matchMedia("(prefers-color-scheme: dark)").matches);
    } catch (error) {
      return false;
    }
  }

  function browserLocale() {
    var raw = "";
    try {
      raw = (root.navigator && root.navigator.language) || "";
    } catch (error) {
      raw = "";
    }
    return String(raw).toLowerCase().indexOf("zh") === 0 ? "zh" : "en";
  }

  /**
   * Turn an untrusted HostSettingsView-like object into a safe view.
   * `systemDark` is injectable for tests; defaults to the live media query.
   */
  function normalize(raw, systemDark) {
    var input = raw && typeof raw === "object" ? raw : {};
    var locale = input.locale === "en" ? "en" : input.locale === "zh" ? "zh" : browserLocale();
    var theme = input.theme === "light" || input.theme === "dark" || input.theme === "system" ? input.theme : "dark";
    var palette = PALETTES.indexOf(input.palette) !== -1 ? input.palette : "neutral";
    var size = Number(input.fontSize);
    var fontSize = FONT_SIZES.indexOf(size) !== -1 ? size : DEFAULT_FONT_SIZE;
    var scheme;
    if (theme === "system") {
      var dark = typeof systemDark === "boolean" ? systemDark : root.matchMedia ? systemPrefersDark() : input.colorScheme === "dark";
      scheme = dark ? "dark" : "light";
    } else {
      scheme = theme;
    }
    return {
      locale: locale,
      theme: theme,
      palette: palette,
      fontSize: fontSize,
      colorScheme: scheme,
      workdir: typeof input.workdir === "string" ? input.workdir : "",
    };
  }

  function applyToDocument(view) {
    var doc = root.document;
    if (!doc || !doc.documentElement) return;
    var html = doc.documentElement;
    html.classList.toggle("dark", view.colorScheme === "dark");
    html.dataset.theme = view.colorScheme;
    if (view.palette === "neutral") html.removeAttribute("data-palette");
    else html.dataset.palette = view.palette;
    html.style.colorScheme = view.colorScheme;
    html.style.setProperty("--app-font-size", view.fontSize + "px");
    html.lang = view.locale === "en" ? "en" : "zh-CN";
  }

  function sameView(a, b) {
    return Boolean(a && b) &&
      a.locale === b.locale &&
      a.theme === b.theme &&
      a.palette === b.palette &&
      a.fontSize === b.fontSize &&
      a.colorScheme === b.colorScheme;
  }

  function recallFromLocation() {
    try {
      var search = root.location && root.location.search;
      if (!search) return null;
      var Params = root.URLSearchParams;
      if (typeof Params !== "function") return null;
      var params = new Params(search);
      var theme = params.get("xgTheme");
      if (theme !== "light" && theme !== "dark" && theme !== "system") return null;
      var palette = params.get("xgPalette");
      var locale = params.get("xgLocale");
      var fontSize = params.get("xgFontSize");
      return {
        theme: theme,
        palette: palette || undefined,
        locale: locale || undefined,
        fontSize: fontSize ? Number(fontSize) : undefined,
      };
    } catch (error) {
      return null;
    }
  }

  function remember(raw) {
    try {
      root.localStorage.setItem(CACHE_KEY, JSON.stringify({
        locale: raw.locale,
        theme: raw.theme,
        palette: raw.palette,
        fontSize: raw.fontSize,
      }));
    } catch (error) { /* storage unavailable */ }
  }

  function recall() {
    var fromUrl = recallFromLocation();
    if (fromUrl) return fromUrl;
    try {
      var text = root.localStorage.getItem(CACHE_KEY);
      return text ? JSON.parse(text) : null;
    } catch (error) {
      return null;
    }
  }

  function emit(view, previous) {
    for (var i = 0; i < listeners.length; i += 1) {
      try {
        listeners[i](view, previous);
      } catch (error) { /* a bad listener must not break the others */ }
    }
  }

  var lastRaw = null;

  function apply(raw, persist) {
    if (disposed) return;
    lastRaw = raw && typeof raw === "object" ? raw : lastRaw;
    var view = normalize(raw);
    var previous = current;
    current = view;
    if (!sameView(previous, view)) applyToDocument(view);
    if (persist && lastRaw) remember(view);
    if (!sameView(previous, view)) emit(view, previous);
  }

  /** Current resolved appearance (applies the cache / system default on first call). */
  function get() {
    if (!current) {
      current = normalize(recall());
      applyToDocument(current);
    }
    return current;
  }

  /** Locale to use for first render: cached host locale, else browser language. */
  function initialLocale() {
    return get().locale;
  }

  /** Subscribe to appearance changes. Returns an unsubscribe function. */
  function onChange(listener) {
    listeners.push(listener);
    return function () {
      var index = listeners.indexOf(listener);
      if (index !== -1) listeners.splice(index, 1);
    };
  }

  function onSchemeChange() {
    // Only matters while the host preference is "system".
    if (current && current.theme === "system") apply(lastRaw || current, false);
  }

  function connect(base) {
    // The initial GET may finish after a newer settings frame.
    var receivedFrame = false;
    if (root.fetch) {
      root.fetch(base + "/host/settings", { cache: "no-store" })
        .then(function (response) { return response.ok ? response.json() : null; })
        .then(function (view) { if (!receivedFrame && view) apply(view, true); })
        .catch(function () { /* the SSE stream delivers the snapshot when available */ });
    }
    if (typeof root.EventSource === "function") {
      source = new root.EventSource(base + "/host/settings/events");
      source.addEventListener("settings", function (event) {
        try {
          var view = JSON.parse(event.data);
          if (!view || typeof view !== "object" || Array.isArray(view)) return;
          receivedFrame = true;
          apply(view, true);
        } catch (error) { /* ignore a malformed frame; keep the last snapshot */ }
      });
    }
  }

  function dispose() {
    if (disposed) return;
    disposed = true;
    if (source) {
      try { source.close(); } catch (error) { /* ignore */ }
      source = null;
    }
    if (darkQuery) {
      try {
        if (darkQuery.removeEventListener) darkQuery.removeEventListener("change", onSchemeChange);
        else if (darkQuery.removeListener) darkQuery.removeListener(onSchemeChange);
      } catch (error) { /* ignore */ }
      darkQuery = null;
    }
    listeners = [];
  }

  /**
   * Start live sync. Safe to call once per page. `options.base` overrides the
   * app root derived from the page path (for hosts that already resolved it,
   * e.g. a relay node root).
   */
  function start(options) {
    if (started) return;
    started = true;
    get();
    if (root.matchMedia) {
      try {
        darkQuery = root.matchMedia("(prefers-color-scheme: dark)");
        if (darkQuery.addEventListener) darkQuery.addEventListener("change", onSchemeChange);
        else if (darkQuery.addListener) darkQuery.addListener(onSchemeChange);
      } catch (error) { /* ignore */ }
    }
    var base = options && typeof options.base === "string"
      ? options.base
      : appRootFromPath(root.location && root.location.pathname);
    connect(base);
    if (root.addEventListener) {
      root.addEventListener("beforeunload", dispose);
      root.addEventListener("pagehide", dispose);
    }
  }

  var api = {
    PALETTES: PALETTES,
    FONT_SIZES: FONT_SIZES,
    appRootFromPath: appRootFromPath,
    normalize: normalize,
    get: get,
    initialLocale: initialLocale,
    onChange: onChange,
    start: start,
    dispose: dispose,
  };

  // Paint the cached appearance before first paint when loaded from <head>.
  if (root.document && root.document.documentElement) {
    get();
  }

  return api;
});

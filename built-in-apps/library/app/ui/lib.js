(function (root, factory) {
  var api = factory();
  if (typeof module === "object" && module.exports) {
    module.exports = api;
  }
  root.LibraryLib = api;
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

  function formatTime(value) {
    var date = new Date(value);
    if (!value || Number.isNaN(date.getTime())) return String(value || "");
    try {
      return date.toLocaleString();
    } catch (error) {
      return date.toISOString();
    }
  }

  function isAllowedImageMime(mime) {
    return mime === "image/png" || mime === "image/jpeg" || mime === "image/webp";
  }

  function errorMessage(error) {
    if (!error) return "Unknown error";
    if (typeof error === "string") return error;
    if (error.code && error.message) return error.code + ": " + error.message;
    return error.message || String(error);
  }

  // Static UIs are served at `/apps/{channel}/{id}/ui/{entry}`. Entry is
  // `ui/index.html`, so the page lives at `.../ui/ui/index.html`. Host routes
  // (`/library/...`, `/focus`) sit next to `/ui/`, not next to the HTML file.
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

  // ------------------------------------------------ mobile single-column view

  var MOBILE_BREAKPOINT = 640;

  function isMobileViewport(width) {
    var value = Number(width);
    return Number.isFinite(value) && value > 0 && value <= MOBILE_BREAKPOINT;
  }

  function createLibraryViewState() {
    return {
      mobile: false,
      pane: "list",
      selectedId: null,
      listScroll: 0,
      detailScroll: 0,
    };
  }

  function updateLibraryLayout(state, width) {
    var base = state || createLibraryViewState();
    var mobile = isMobileViewport(width);
    var pane = mobile ? (base.selectedId ? "detail" : "list") : "split";
    return Object.assign({}, base, { mobile: mobile, pane: pane });
  }

  function selectLibraryItem(state, id) {
    var base = state || createLibraryViewState();
    var nextId = id || null;
    var pane = base.mobile ? (nextId ? "detail" : "list") : "split";
    return Object.assign({}, base, { selectedId: nextId, pane: pane });
  }

  function libraryBack(state) {
    var base = state || createLibraryViewState();
    if (!base.mobile) return base;
    return Object.assign({}, base, { pane: "list" });
  }

  function libraryAfterDelete(state, deletedId) {
    var base = state || createLibraryViewState();
    if (!deletedId || base.selectedId !== deletedId) return base;
    return Object.assign({}, base, {
      selectedId: null,
      pane: base.mobile ? "list" : "split",
      detailScroll: 0,
    });
  }

  function libraryWithScroll(state, listScroll, detailScroll) {
    var base = state || createLibraryViewState();
    var list = Number(listScroll);
    var detail = Number(detailScroll);
    return Object.assign({}, base, {
      listScroll: Number.isFinite(list) && list > 0 ? list : 0,
      detailScroll: Number.isFinite(detail) && detail > 0 ? detail : 0,
    });
  }

  function libraryPaneVisible(state, pane) {
    if (!state || !state.mobile) return true;
    return state.pane === pane;
  }

  /** Import/reindex only accepts workspace-relative node paths, never URLs or absolute paths. */
  function isWorkspaceRelativePath(path) {
    var raw = String(path == null ? "" : path).trim();
    if (!raw || raw.length > 2048) return false;
    if (raw.charAt(0) === "/" || raw.charAt(0) === "\\") return false;
    if (/^[a-zA-Z]:/.test(raw)) return false;
    if (/[\u0000-\u001f\u007f]/.test(raw)) return false;
    if (raw.indexOf("\\") !== -1) return false;
    var parts = raw.split("/");
    for (var i = 0; i < parts.length; i += 1) {
      var part = parts[i];
      if (!part || part === "." || part === "..") return false;
    }
    return true;
  }

  return {
    parseAccessHash: parseAccessHash,
    buildQuery: buildQuery,
    appRootFromPath: appRootFromPath,
    hostCapabilityBase: hostCapabilityBase,
    hostFocusPath: hostFocusPath,
    formatTime: formatTime,
    isAllowedImageMime: isAllowedImageMime,
    errorMessage: errorMessage,
    MOBILE_BREAKPOINT: MOBILE_BREAKPOINT,
    isMobileViewport: isMobileViewport,
    createLibraryViewState: createLibraryViewState,
    updateLibraryLayout: updateLibraryLayout,
    selectLibraryItem: selectLibraryItem,
    libraryBack: libraryBack,
    libraryAfterDelete: libraryAfterDelete,
    libraryWithScroll: libraryWithScroll,
    libraryPaneVisible: libraryPaneVisible,
    isWorkspaceRelativePath: isWorkspaceRelativePath,
  };
});

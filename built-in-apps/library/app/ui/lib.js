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

  function formatBytes(value) {
    var bytes = Number(value);
    if (!Number.isFinite(bytes) || bytes < 0) return "";
    if (bytes < 1024) return bytes + " B";
    if (bytes < 1024 * 1024) return (bytes / 1024).toFixed(1) + " KB";
    return (bytes / (1024 * 1024)).toFixed(1) + " MB";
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

  function filterParams(state) {
    var base = state || {};
    return {
      offset: base.offset,
      limit: base.limit,
      taskId: base.taskId,
      search: base.search,
      kind: base.kind,
      since: base.since,
    };
  }

  function previewStatusTextKey(status) {
    if (status === "missing") return "missing";
    if (status === "too_large") return "tooLarge";
    if (status === "unsupported") return "unsupported";
    return "";
  }

  function decodeBase64ToBytes(encoded) {
    var binary = atob(String(encoded || ""));
    var bytes = new Uint8Array(binary.length);
    for (var i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
    return bytes;
  }

  return {
    parseAccessHash: parseAccessHash,
    buildQuery: buildQuery,
    appRootFromPath: appRootFromPath,
    hostCapabilityBase: hostCapabilityBase,
    hostFocusPath: hostFocusPath,
    formatTime: formatTime,
    formatBytes: formatBytes,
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
    filterParams: filterParams,
    previewStatusTextKey: previewStatusTextKey,
    decodeBase64ToBytes: decodeBase64ToBytes,
  };
});

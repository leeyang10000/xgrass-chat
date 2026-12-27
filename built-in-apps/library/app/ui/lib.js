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

  // The only persisted preference: list view mode ("grid" by default).
  function normalizeView(value) {
    return value === "table" ? "table" : "grid";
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

  /* ------------------------------------------------------------------ *
   * Gallery logic (v2 redesign): facets, time groups, incremental paging,
   * 2-D keyboard navigation, command ranking and layout decisions.
   * Everything below is pure so it can be unit-tested in Node.
   * ------------------------------------------------------------------ */

  /** Server `kind` values, in the order the facet chips are shown. */
  var KINDS = ["text", "image", "pdf", "document", "sheet", "slide", "other"];
  var TIME_BUCKETS = ["today", "yesterday", "week", "earlier"];
  /** The server caps `limit` at 100; 40 fills a tall window without waste. */
  var PAGE_SIZE = 40;
  var MAX_PAGE_SIZE = 100;
  /** Below this width the gallery is a single stacked column. */
  var STACK_BREAKPOINT = 720;

  function normalizeKind(kind) {
    var value = String(kind || "").toLowerCase();
    return KINDS.indexOf(value) !== -1 ? value : "";
  }

  function toMillis(value) {
    if (typeof value === "number") return Number.isFinite(value) ? value : NaN;
    if (value instanceof Date) return value.getTime();
    if (typeof value === "string" && value.trim() !== "") {
      var numeric = Number(value);
      if (Number.isFinite(numeric)) return numeric;
      return Date.parse(value);
    }
    return NaN;
  }

  function startOfDay(ms) {
    var date = new Date(ms);
    date.setHours(0, 0, 0, 0);
    return date.getTime();
  }

  /** today / yesterday / week (since Monday) / earlier, in local time. */
  function timeBucket(value, now) {
    var ms = toMillis(value);
    var nowMs = toMillis(now);
    if (!Number.isFinite(nowMs)) nowMs = Date.now();
    if (!Number.isFinite(ms)) return "earlier";
    var today = startOfDay(nowMs);
    if (ms >= today) return "today";
    var yesterday = new Date(today);
    yesterday.setDate(yesterday.getDate() - 1);
    if (ms >= yesterday.getTime()) return "yesterday";
    var week = new Date(today);
    week.setDate(week.getDate() - ((week.getDay() + 6) % 7));
    if (ms >= week.getTime()) return "week";
    return "earlier";
  }

  /**
   * Group items into the fixed bucket order. Items keep their relative order
   * inside a bucket, so the flattened groups are the keyboard/Quick Look order.
   */
  function groupByTime(items, now, field) {
    var key = field || "deliveredAt";
    var buckets = {};
    TIME_BUCKETS.forEach(function (name) { buckets[name] = []; });
    (items || []).forEach(function (item) {
      buckets[timeBucket(item ? item[key] : null, now)].push(item);
    });
    return TIME_BUCKETS.filter(function (name) { return buckets[name].length > 0; })
      .map(function (name) { return { key: name, items: buckets[name] }; });
  }

  function formatWhen(value, now, locale) {
    var ms = toMillis(value);
    if (!Number.isFinite(ms)) return String(value || "");
    var nowMs = toMillis(now);
    if (!Number.isFinite(nowMs)) nowMs = Date.now();
    var date = new Date(ms);
    var loc = locale || undefined;
    try {
      if (startOfDay(ms) === startOfDay(nowMs)) {
        return date.toLocaleTimeString(loc, { hour: "2-digit", minute: "2-digit" });
      }
      var sameYear = date.getFullYear() === new Date(nowMs).getFullYear();
      return date.toLocaleString(loc, sameYear
        ? { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit" }
        : { year: "numeric", month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit" });
    } catch (error) {
      return date.toISOString();
    }
  }

  /* ---- facets and filters ---- */

  function hasActiveFilters(filters) {
    var f = filters || {};
    return Boolean(f.search || f.kind || f.since || f.taskId);
  }

  /** Filters that live in the "more filters" popover (time + source task). */
  function moreFilterCount(filters) {
    var f = filters || {};
    return (f.since ? 1 : 0) + (f.taskId ? 1 : 0);
  }

  /**
   * Facet chips: "all" first, then every kind. `counts` maps kind -> number
   * (missing = not known yet). "all" is the sum, and only known when every
   * kind is known.
   */
  function buildFacets(counts, activeKind) {
    var c = counts || {};
    var active = normalizeKind(activeKind);
    var known = 0;
    var allKnown = true;
    var facets = [];
    KINDS.forEach(function (kind) {
      if (typeof c[kind] === "number" && c[kind] >= 0) known += c[kind];
      else allKnown = false;
    });
    facets.push({ kind: "", count: allKnown ? known : null, active: !active });
    KINDS.forEach(function (kind) {
      facets.push({
        kind: kind,
        count: typeof c[kind] === "number" && c[kind] >= 0 ? c[kind] : null,
        active: active === kind,
      });
    });
    return facets;
  }

  /**
   * Requests that produce the facet counts: one `limit=1` page per kind (the
   * server returns `total` for the filtered set) plus one request without the
   * task filter whose `sources` feed the source-task picker.
   */
  function facetRequests(filters) {
    var f = filters || {};
    var kinds = KINDS.map(function (kind) {
      return {
        kind: kind,
        query: filterParams({ offset: 0, limit: 1, search: f.search, since: f.since, taskId: f.taskId, kind: kind }),
      };
    });
    return {
      kinds: kinds,
      sources: filterParams({ offset: 0, limit: 1, search: f.search, since: f.since }),
    };
  }

  /** Sources newest task first, de-duplicated, always including `taskId`. */
  function mergeSources(sources, taskId) {
    var seen = Object.create(null);
    var out = [];
    (sources || []).forEach(function (entry) {
      if (!entry || entry.taskId === undefined || entry.taskId === null) return;
      var id = String(entry.taskId);
      if (seen[id]) return;
      seen[id] = true;
      out.push({ taskId: entry.taskId, title: entry.title || "", source: entry.source || "" });
    });
    if (taskId !== undefined && taskId !== null && String(taskId) !== "" && !seen[String(taskId)]) {
      out.push({ taskId: Number(taskId) || taskId, title: "", source: "" });
    }
    out.sort(function (a, b) { return Number(b.taskId) - Number(a.taskId); });
    return out;
  }

  /* ---- incremental paging ---- */

  /**
   * Merge one server page into the loaded list. `state` is
   * `{ items, consumed }` where `consumed` is the server offset already read
   * (not `items.length`: duplicates are dropped but still consumed). A page
   * whose offset is not the next expected one is stale and ignored.
   */
  function mergePage(state, page) {
    var base = state || {};
    var items = Array.isArray(base.items) ? base.items : [];
    var consumed = Number(base.consumed) || 0;
    var incoming = page && Array.isArray(page.items) ? page.items : [];
    var offset = page && Number.isFinite(Number(page.offset)) ? Number(page.offset) : consumed;
    if (offset !== consumed) {
      return {
        items: items,
        consumed: consumed,
        added: [],
        duplicates: 0,
        stale: true,
        total: Number(base.total) || 0,
        hasMore: Boolean(base.hasMore),
      };
    }
    var seen = Object.create(null);
    items.forEach(function (item) { if (item && item.id != null) seen[item.id] = true; });
    var out = items.slice();
    var added = [];
    var duplicates = 0;
    incoming.forEach(function (item) {
      if (!item || item.id == null) return;
      if (seen[item.id]) {
        duplicates += 1;
        return;
      }
      seen[item.id] = true;
      out.push(item);
      added.push(item);
    });
    return {
      items: out,
      consumed: consumed + incoming.length,
      added: added,
      duplicates: duplicates,
      stale: false,
      total: Number(page && page.total) || 0,
      hasMore: Boolean(page && page.hasMore) && incoming.length > 0,
    };
  }

  /** Page size for a silent refresh that must cover what is already loaded. */
  function refreshLimit(consumed, loaded) {
    var remaining = Math.max(PAGE_SIZE, Number(consumed) || 0) - (Number(loaded) || 0);
    return Math.min(MAX_PAGE_SIZE, Math.max(1, remaining));
  }

  /* ---- keyboard navigation (list, table and grid) ---- */

  function clampIndex(index, count) {
    var n = Number(count) || 0;
    if (n <= 0) return -1;
    var i = Number(index);
    if (!Number.isFinite(i)) return 0;
    return Math.min(n - 1, Math.max(0, Math.trunc(i)));
  }

  function verticalNeighbor(rects, current, direction) {
    var from = rects[current];
    if (!from) return current;
    var eps = 2;
    var centerX = from.left + from.width / 2;
    var rowTop = null;
    var i;
    for (i = 0; i < rects.length; i += 1) {
      var top = rects[i].top;
      if (direction > 0 && top > from.top + eps) {
        if (rowTop === null || top < rowTop) rowTop = top;
      } else if (direction < 0 && top < from.top - eps) {
        if (rowTop === null || top > rowTop) rowTop = top;
      }
    }
    if (rowTop === null) return current;
    var best = current;
    var bestDistance = Infinity;
    for (i = 0; i < rects.length; i += 1) {
      if (Math.abs(rects[i].top - rowTop) > eps) continue;
      var distance = Math.abs(rects[i].left + rects[i].width / 2 - centerX);
      if (distance < bestDistance) {
        bestDistance = distance;
        best = i;
      }
    }
    return best;
  }

  /**
   * Next active index for a key press over laid-out items. `rects` are the
   * items' bounding boxes in DOM order, so the same function drives a one
   * column table, a multi-column grid and a grid broken into time groups
   * (vertical moves pick the nearest item in the adjacent row). Returns
   * `null` when the key is not a navigation key, `-1` when there are no items.
   */
  function navigate(rects, index, key, options) {
    var list = Array.isArray(rects) ? rects : [];
    var count = list.length;
    if (count === 0) return -1;
    var current = clampIndex(index, count);
    var pageRows = options && Number(options.pageRows) > 0 ? Math.trunc(Number(options.pageRows)) : 5;
    var next;
    var step;
    switch (key) {
      case "ArrowRight": return Math.min(count - 1, current + 1);
      case "ArrowLeft": return Math.max(0, current - 1);
      case "Home": return 0;
      case "End": return count - 1;
      case "ArrowDown": return verticalNeighbor(list, current, 1);
      case "ArrowUp": return verticalNeighbor(list, current, -1);
      case "PageDown":
      case "PageUp":
        next = current;
        for (step = 0; step < pageRows; step += 1) {
          var moved = verticalNeighbor(list, next, key === "PageDown" ? 1 : -1);
          if (moved === next) break;
          next = moved;
        }
        return next;
      default:
        return null;
    }
  }

  /** Clamp a Quick Look step to the loaded range. */
  function stepIndex(index, delta, count) {
    var n = Number(count) || 0;
    if (n <= 0) return -1;
    return Math.min(n - 1, Math.max(0, (Number(index) || 0) + (Number(delta) || 0)));
  }

  /** Wrap-around step for the command palette selection. */
  function cycleIndex(index, delta, count) {
    var n = Number(count) || 0;
    if (n <= 0) return -1;
    var next = ((Number(index) || 0) + (Number(delta) || 0)) % n;
    return next < 0 ? next + n : next;
  }

  /* ---- command palette ---- */

  /** Subsequence match score; -1 = no match, higher = better. */
  function fuzzyScore(query, text) {
    var q = String(query || "").toLowerCase().replace(/\s+/g, "");
    var target = String(text || "").toLowerCase();
    if (!q) return 0;
    var from = 0;
    var last = -2;
    var score = 0;
    for (var i = 0; i < q.length; i += 1) {
      var at = target.indexOf(q.charAt(i), from);
      if (at === -1) return -1;
      score += 1;
      if (at === last + 1) score += 3;
      if (at === 0 || /[\s\/_.\-#:]/.test(target.charAt(at - 1))) score += 2;
      last = at;
      from = at + 1;
    }
    return score - (target.length - q.length) * 0.01;
  }

  /** Filter + rank palette commands (`title` and optional `keywords`). */
  function rankCommands(commands, query) {
    var list = Array.isArray(commands) ? commands : [];
    if (!String(query || "").trim()) return list.slice();
    var scored = [];
    list.forEach(function (command, order) {
      var title = fuzzyScore(query, command.title);
      var words = fuzzyScore(query, (command.title || "") + " " + (command.keywords || ""));
      var score = Math.max(title >= 0 ? title + 2 : -1, words);
      if (score >= 0) scored.push({ command: command, score: score, order: order });
    });
    scored.sort(function (a, b) { return b.score - a.score || a.order - b.order; });
    return scored.map(function (entry) { return entry.command; });
  }

  /**
   * Stable sort of `items` into the order of `groups` (by each item's `group`).
   * The palette renders grouped, so its selection index must follow the same
   * order; unknown groups go last.
   */
  function orderByGroup(items, groups) {
    var order = Array.isArray(groups) ? groups : [];
    var list = Array.isArray(items) ? items : [];
    function rank(item) {
      var at = order.indexOf(item ? item.group : undefined);
      return at === -1 ? order.length : at;
    }
    return list
      .map(function (item, index) { return { item: item, index: index }; })
      .sort(function (a, b) { return rank(a.item) - rank(b.item) || a.index - b.index; })
      .map(function (entry) { return entry.item; });
  }

  /* ---- layout ---- */

  function isStackedViewport(width) {
    var value = Number(width);
    return Number.isFinite(value) && value > 0 && value < STACK_BREAKPOINT;
  }

  /**
   * Wide: list and inspector side by side. Stacked (< 720px): either the list
   * or the inspector fills the column, with a back affordance.
   */
  function inspectorLayout(width, inspectorOpen) {
    var stacked = isStackedViewport(width);
    var open = Boolean(inspectorOpen);
    return { stacked: stacked, showList: !(stacked && open), showInspector: open };
  }

  return {
    parseAccessHash: parseAccessHash,
    buildQuery: buildQuery,
    appRootFromPath: appRootFromPath,
    hostCapabilityBase: hostCapabilityBase,
    hostFocusPath: hostFocusPath,
    normalizeView: normalizeView,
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
    KINDS: KINDS,
    TIME_BUCKETS: TIME_BUCKETS,
    PAGE_SIZE: PAGE_SIZE,
    MAX_PAGE_SIZE: MAX_PAGE_SIZE,
    STACK_BREAKPOINT: STACK_BREAKPOINT,
    normalizeKind: normalizeKind,
    toMillis: toMillis,
    timeBucket: timeBucket,
    groupByTime: groupByTime,
    formatWhen: formatWhen,
    hasActiveFilters: hasActiveFilters,
    moreFilterCount: moreFilterCount,
    buildFacets: buildFacets,
    facetRequests: facetRequests,
    mergeSources: mergeSources,
    mergePage: mergePage,
    refreshLimit: refreshLimit,
    navigate: navigate,
    stepIndex: stepIndex,
    cycleIndex: cycleIndex,
    fuzzyScore: fuzzyScore,
    rankCommands: rankCommands,
    orderByGroup: orderByGroup,
    isStackedViewport: isStackedViewport,
    inspectorLayout: inspectorLayout,
  };
});

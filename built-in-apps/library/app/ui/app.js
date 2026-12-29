(function () {
  "use strict";

  var Lib = window.LibraryLib;
  var Icons = window.LibraryIcons;
  var I18N = window.LibraryI18n;
  var Theme = window.XgrassTheme || null;
  var lang = Theme ? Theme.initialLocale() : (String(navigator.language || "en").toLowerCase().indexOf("zh") === 0 ? "zh" : "en");

  var STALE = { stale: true };
  var HostState = window.XgrassHostState || null;
  // Durable preference lives in the host app state; the legacy browser-storage
  // key is only read once by migrateLegacy().
  var VIEW_HOST_KEY = "library.view";
  var LEGACY_PREFS = {
    "xgrass.library.view": {
      key: VIEW_HOST_KEY,
      transform: function (raw) { return raw === "table" || raw === "grid" ? raw : undefined; },
    },
  };
  var FOCUSABLE = 'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';
  var KIND_KEYS = { text: "kindText", image: "kindImage", pdf: "kindPdf", document: "kindDocument", sheet: "kindSheet", slide: "kindSlide", other: "kindOther" };
  var GROUP_KEYS = { today: "groupToday", yesterday: "groupYesterday", week: "groupWeek", earlier: "groupEarlier" };
  var SINCE_KEYS = { "": "sinceAll", "24h": "since24h", "7d": "since7d", "30d": "since30d" };
  var SINCE_VALUES = ["", "24h", "7d", "30d"];
  var BASE64_RE = /^[A-Za-z0-9+\/=\s]*$/;

  /* ------------------------------------------------------------ helpers -- */

  function t(key, params) {
    var text = (I18N[lang] && I18N[lang][key]) || I18N.en[key] || key;
    if (params) {
      Object.keys(params).forEach(function (name) {
        text = text.split("{" + name + "}").join(String(params[name]));
      });
    }
    return text;
  }

  function locale() {
    return lang === "zh" ? "zh-CN" : "en";
  }

  function byId(id) {
    return document.getElementById(id);
  }

  /** Build a node. Text always goes through textContent / text nodes. */
  function el(tag, attrs, children) {
    var node = document.createElement(tag);
    if (attrs) {
      Object.keys(attrs).forEach(function (key) {
        var value = attrs[key];
        if (value === undefined || value === null || value === false) return;
        if (key === "text") node.textContent = String(value);
        else if (key === "className") node.className = String(value);
        else if (key === "hidden") node.hidden = Boolean(value);
        else if (key === "disabled") node.disabled = Boolean(value);
        else if (key === "checked") node.checked = Boolean(value);
        else if (key === "value") node.value = String(value);
        else if (key.indexOf("on") === 0 && typeof value === "function") node.addEventListener(key.slice(2).toLowerCase(), value);
        else node.setAttribute(key, value === true ? "" : String(value));
      });
    }
    (children || []).forEach(function (child) {
      if (child === null || child === undefined || child === false) return;
      node.appendChild(typeof child === "string" ? document.createTextNode(child) : child);
    });
    return node;
  }

  function clear(node) {
    while (node && node.firstChild) node.removeChild(node.firstChild);
    return node;
  }

  function ic(name) {
    return Icons.icon(name);
  }

  function isTyping(target) {
    if (!target || !target.tagName) return false;
    var tag = target.tagName;
    return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || Boolean(target.isContentEditable);
  }

  function reducedMotion() {
    try {
      return Boolean(window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches);
    } catch (error) {
      return false;
    }
  }

  function isMac() {
    return /Mac|iPhone|iPad/i.test(String(navigator.platform || navigator.userAgent || ""));
  }

  function whenText(value) {
    return Lib.formatWhen(value, Date.now(), locale());
  }

  function kindName(kind) {
    return KIND_KEYS[kind] ? t(KIND_KEYS[kind]) : t("kindOther");
  }

  function sinceName(value) {
    return t(SINCE_KEYS[value] || "sinceAll");
  }

  /* -------------------------------------------------------------- state -- */

  var access = Lib.parseAccessHash(window.location.hash, "libraryAccess");
  var apiBase = Lib.hostCapabilityBase(window.location.pathname, "library");
  var focusUrl = Lib.hostFocusPath(window.location.pathname);

  // Before the host state is ready this is the default ("grid"); applyHostView()
  // switches once the stored value is known.
  function loadViewPref() {
    return Lib.normalizeView(HostState ? HostState.get(VIEW_HOST_KEY, "grid") : "grid");
  }

  var state = {
    items: [],
    consumed: 0,
    total: 0,
    hasMore: false,
    filters: { search: "", kind: "", since: "", taskId: "" },
    sources: [],
    counts: null,
    phase: "loading",
    errorMessage: "",
    noAccess: false,
    moreLoading: false,
    moreError: "",
    updatedAt: 0,
    view: loadViewPref(),
    stacked: false,
    layout: Lib.createLibraryViewState(),
    activeId: null,
    inspectedId: null,
    inspectorOpen: false,
    preview: null,
    previewState: "idle",
    previewError: "",
    frameFromList: false,
    conn: "live",
    focusSeq: 0,
    focusFailures: 0,
    focusStopped: false,
    parentOrigin: "",
    active: false,
    pendingTask: null,
    pendingKnowledge: null,
  };

  var optMap = new Map();
  var generation = 0;
  var facetSeq = 0;
  var previewSeq = 0;
  var refreshing = false;
  var searchTimer = 0;
  var inspectTimer = 0;
  var toastTimer = 0;
  var scrollFrame = 0;
  var overlay = null;
  var popover = null;
  var look = null;
  var lookUi = null;
  var lookSeq = 0;
  var lastStacked = null;
  var downloading = false;
  var revealing = false;
  var SOURCE_MAX_CHARS = 40000;
  var lookSession = null;
  var inspectorSession = null;
  var inspectorMode = { id: null, mode: "preview", html: null };

  /* ---------------------------------------------------------- transport -- */

  function api(method, path, query) {
    if (!access) return Promise.reject({ code: "UNAUTHORIZED", message: t("noAccess") });
    var url = apiBase + path + Lib.buildQuery(query || {});
    return fetch(url, {
      method: method,
      headers: { "x-library-access": access },
      cache: "no-store",
    }).then(function (response) {
      return response.text().then(function (text) {
        var data = null;
        try {
          data = text ? JSON.parse(text) : null;
        } catch (error) {
          data = null;
        }
        if (!response.ok) {
          throw {
            status: response.status,
            code: (data && data.code) || "HTTP_" + response.status,
            message: (data && data.message) || response.statusText || "Request failed",
          };
        }
        return data;
      });
    });
  }

  function fetchQuery(query) {
    return api("GET", "/artifacts", query);
  }

  function fetchPage(offset, limit) {
    return fetchQuery(Lib.filterParams({
      offset: offset,
      limit: limit,
      search: state.filters.search,
      kind: state.filters.kind,
      since: state.filters.since,
      taskId: state.filters.taskId,
    }));
  }

  var previewCache = new Map();
  var previewInflight = new Map();

  function cachePut(id, data) {
    previewCache.delete(id);
    previewCache.set(id, data);
    while (previewCache.size > 20) previewCache.delete(previewCache.keys().next().value);
  }

  function getPreview(id) {
    if (previewCache.has(id)) {
      var hit = previewCache.get(id);
      cachePut(id, hit);
      return Promise.resolve(hit);
    }
    if (previewInflight.has(id)) return previewInflight.get(id);
    var pending = api("GET", "/artifacts/" + encodeURIComponent(id) + "/preview").then(function (data) {
      previewInflight.delete(id);
      if (data) cachePut(id, data);
      return data;
    }, function (error) {
      previewInflight.delete(id);
      throw error;
    });
    previewInflight.set(id, pending);
    return pending;
  }

  /* ----------------------------------------------------- announcements -- */

  function announce(message) {
    var live = byId("live");
    live.textContent = "";
    window.setTimeout(function () { live.textContent = message || ""; }, 30);
  }

  function dismissToast() {
    window.clearTimeout(toastTimer);
    var host = byId("toast-host");
    var node = host.firstElementChild;
    if (!node) return;
    if (reducedMotion()) {
      clear(host);
      return;
    }
    node.setAttribute("data-leaving", "true");
    window.setTimeout(function () { if (node.parentNode === host) host.removeChild(node); }, 100);
  }

  /** Inline toast at the bottom of the gallery; `onAction` is a front-end-only undo/retry. */
  function toast(message, options) {
    var opts = options || {};
    var host = byId("toast-host");
    window.clearTimeout(toastTimer);
    clear(host);
    var node = el("div", {
      className: "toast",
      role: opts.tone === "error" ? "alert" : "status",
      "data-tone": opts.tone || "info",
    }, [
      el("span", { className: "toast-text", text: message }),
      opts.actionLabel ? el("button", {
        type: "button",
        className: "btn",
        text: opts.actionLabel,
        onClick: function () {
          dismissToast();
          if (opts.onAction) opts.onAction();
        },
      }) : null,
      el("button", { type: "button", className: "btn btn-icon", "aria-label": t("dismiss"), onClick: dismissToast }, [ic("close")]),
    ]);
    host.appendChild(node);
    if (opts.tone !== "error") announce(message);
    toastTimer = window.setTimeout(dismissToast, opts.actionLabel || opts.tone === "error" ? 8000 : 4500);
  }

  /* ----------------------------------------------------- static chrome -- */

  function setSegButton(id, iconName, label) {
    var button = byId(id);
    clear(button);
    button.appendChild(ic(iconName));
    button.setAttribute("aria-label", label);
    button.title = label;
  }

  function applyStatic() {
    document.title = t("appTitle");
    byId("view-seg").setAttribute("aria-label", t("viewLabel"));
    setSegButton("view-grid", "grid", t("viewGrid"));
    setSegButton("view-table", "rows", t("viewTable"));
    var searchIcon = byId("search-ic");
    if (!searchIcon.firstChild) searchIcon.appendChild(ic("search"));
    var input = byId("search-input");
    input.setAttribute("aria-label", t("searchLabel"));
    input.placeholder = t("searchPlaceholder");
    var filterIcon = byId("filters-ic");
    if (!filterIcon.firstChild) filterIcon.appendChild(ic("filter"));
    byId("filters-label").textContent = t("moreFilters");
    var menu = byId("menu-btn");
    clear(menu);
    menu.appendChild(ic("more"));
    menu.setAttribute("aria-label", t("menuLabel"));
    menu.title = t("menuLabel");
    byId("facets").setAttribute("aria-label", t("facetsLabel"));
    byId("filter-chips").setAttribute("aria-label", t("activeFilters"));
    byId("inspector").setAttribute("aria-label", t("inspectorLabel"));
    var listRegion = byId("content");
    listRegion.setAttribute("role", "region");
    listRegion.setAttribute("aria-label", t("listLabel"));
    syncViewButtons();
    syncFilterBadge();
  }

  function syncViewButtons() {
    byId("view-grid").setAttribute("aria-pressed", state.view === "grid" ? "true" : "false");
    byId("view-table").setAttribute("aria-pressed", state.view === "table" ? "true" : "false");
    byId("app").dataset.view = state.view;
  }

  function syncFilterBadge() {
    var count = Lib.moreFilterCount(state.filters);
    var badge = byId("filters-badge");
    badge.hidden = count === 0;
    badge.textContent = String(count);
    byId("filters-btn").setAttribute("aria-label", t("moreFilters") + (count ? " (" + count + ")" : ""));
  }

  /* ------------------------------------------------------------- facets -- */

  function renderFacets() {
    var node = byId("facets");
    var focused = node.contains(document.activeElement) ? document.activeElement.getAttribute("data-kind") : null;
    clear(node);
    Lib.buildFacets(state.counts, state.filters.kind).forEach(function (facet) {
      var name = facet.kind ? kindName(facet.kind) : t("kindAll");
      var button = el("button", {
        type: "button",
        className: "chip",
        "aria-pressed": facet.active ? "true" : "false",
        "data-kind": facet.kind,
        "data-empty": facet.count === 0 ? "true" : "false",
        "aria-label": facet.count === null ? name : t("facetCount", { name: name, count: facet.count }),
        onClick: function () { updateFilters({ kind: facet.kind }); },
        onKeydown: facetKeydown,
      }, [
        el("span", { text: name }),
        facet.count === null ? null : el("span", { className: "chip-n", text: String(facet.count) }),
      ]);
      node.appendChild(button);
      if (focused !== null && focused === facet.kind) button.focus({ preventScroll: true });
    });
    node.setAttribute("aria-busy", state.counts ? "false" : "true");
  }

  function facetKeydown(event) {
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    var chips = Array.prototype.slice.call(byId("facets").querySelectorAll(".chip"));
    var index = chips.indexOf(event.currentTarget);
    if (index < 0) return;
    event.preventDefault();
    var next = Lib.stepIndex(index, event.key === "ArrowRight" ? 1 : -1, chips.length);
    if (next >= 0) chips[next].focus();
  }

  function loadFacets() {
    if (!access) return;
    facetSeq += 1;
    var seq = facetSeq;
    var requests = Lib.facetRequests(state.filters);
    Promise.all(requests.kinds.map(function (entry) {
      return fetchQuery(entry.query).then(function (data) { return [entry.kind, Number(data && data.total) || 0]; });
    })).then(function (pairs) {
      if (seq !== facetSeq) return;
      var counts = {};
      pairs.forEach(function (pair) { counts[pair[0]] = pair[1]; });
      state.counts = counts;
      renderFacets();
    }).catch(function () { /* keep the previous counts */ });
    fetchQuery(requests.sources).then(function (data) {
      if (seq !== facetSeq) return;
      state.sources = Lib.mergeSources((data && data.sources) || [], state.filters.taskId);
      if (popover && popover.kind === "filters") refreshSourceList();
    }).catch(function () { /* keep the previous sources */ });
  }

  /* ------------------------------------------------------------ filters -- */

  function sameFilters(a, b) {
    return a.search === b.search && a.kind === b.kind && a.since === b.since && String(a.taskId) === String(b.taskId);
  }

  function syncFilterUi() {
    renderFacets();
    renderChips();
    syncFilterBadge();
    var input = byId("search-input");
    if (input.value.trim() !== state.filters.search) input.value = state.filters.search;
  }

  /** Apply a filter patch, reload from offset 0, optionally offer an undo toast. */
  function updateFilters(patch, options) {
    var previous = Object.assign({}, state.filters);
    var next = Object.assign({}, previous, patch);
    if (sameFilters(previous, next)) return false;
    state.filters = next;
    syncFilterUi();
    reload();
    if (options && options.toast) {
      toast(options.toast, {
        actionLabel: t("undo"),
        onAction: function () {
          state.filters = previous;
          syncFilterUi();
          reload();
        },
      });
    }
    return true;
  }

  function clearFilters() {
    if (!Lib.hasActiveFilters(state.filters)) return;
    window.clearTimeout(searchTimer);
    updateFilters({ search: "", kind: "", since: "", taskId: "" }, { toast: t("toastCleared") });
  }

  function renderChips() {
    var node = byId("filter-chips");
    clear(node);
    var f = state.filters;
    var any = Boolean(f.since || f.taskId);
    node.hidden = !any;
    if (!any) return;
    function chip(label, patch) {
      return el("button", {
        type: "button",
        className: "chip chip-x",
        "aria-label": t("removeFilter", { name: label }),
        onClick: function () { updateFilters(patch); },
      }, [el("span", { text: label }), ic("close")]);
    }
    if (f.since) node.appendChild(chip(t("chipSince", { value: sinceName(f.since) }), { since: "" }));
    if (f.taskId) node.appendChild(chip(t("chipTask", { id: f.taskId }), { taskId: "" }));
    node.appendChild(el("button", { type: "button", className: "chip chip-link", text: t("chipClearAll"), onClick: clearFilters }));
  }

  function focusTask(taskId) {
    var id = String(taskId);
    if (state.filters.taskId === id) return;
    updateFilters({ taskId: id }, { toast: t("toastFiltered", { id: id }) });
  }

  /* ---------------------------------------------------------- list data -- */

  function findItem(id) {
    for (var i = 0; i < state.items.length; i += 1) {
      if (state.items[i].id === id) return state.items[i];
    }
    return null;
  }

  function orderedItems() {
    var out = [];
    Lib.groupByTime(state.items, Date.now()).forEach(function (group) {
      group.items.forEach(function (item) { out.push(item); });
    });
    return out;
  }

  function reload() {
    generation += 1;
    var gen = generation;
    window.clearTimeout(inspectTimer);
    state.items = [];
    state.consumed = 0;
    state.total = 0;
    state.hasMore = false;
    state.phase = "loading";
    state.errorMessage = "";
    state.moreLoading = false;
    state.moreError = "";
    state.activeId = null;
    previewCache.clear();
    byId("scroller").scrollTop = 0;
    renderList();
    updateFooter();
    announce(t("liveLoading"));
    if (!access) {
      state.phase = "error";
      state.noAccess = true;
      state.errorMessage = t("noAccess");
      renderList();
      updateFooter();
      return;
    }
    loadFacets();
    fetchPage(0, Lib.PAGE_SIZE).then(function (page) {
      if (gen !== generation) return;
      var merged = Lib.mergePage({ items: [], consumed: 0 }, page);
      state.items = merged.items;
      state.consumed = merged.consumed;
      state.total = merged.total;
      state.hasMore = merged.hasMore;
      state.phase = "ready";
      state.updatedAt = Date.now();
      var order = orderedItems();
      state.activeId = state.inspectedId && findItem(state.inspectedId) ? state.inspectedId : (order.length ? order[0].id : null);
      renderList();
      updateFooter();
      announce(t("liveLoaded", { loaded: state.items.length, total: state.total }));
      maybeFill();
    }).catch(function (error) {
      if (gen !== generation) return;
      state.phase = "error";
      state.errorMessage = Lib.errorMessage(error);
      renderList();
      updateFooter();
      announce(t("liveFailed", { message: state.errorMessage }));
    });
  }

  function loadMore() {
    if (state.phase !== "ready" || !state.hasMore || state.moreLoading) return Promise.resolve();
    var gen = generation;
    state.moreLoading = true;
    state.moreError = "";
    renderMore();
    return fetchPage(state.consumed, Lib.PAGE_SIZE).then(function (page) {
      if (gen !== generation) return;
      state.moreLoading = false;
      var merged = Lib.mergePage({ items: state.items, consumed: state.consumed, total: state.total, hasMore: state.hasMore }, page);
      if (merged.stale) {
        renderMore();
        return;
      }
      state.items = merged.items;
      state.consumed = merged.consumed;
      state.total = merged.total;
      state.hasMore = merged.hasMore;
      state.updatedAt = Date.now();
      appendItems(merged.added);
      renderMore();
      updateFooter();
      announce(t("liveLoaded", { loaded: state.items.length, total: state.total }));
      maybeFill();
    }).catch(function (error) {
      if (gen !== generation) return;
      state.moreLoading = false;
      state.moreError = Lib.errorMessage(error);
      renderMore();
    });
  }

  /** Re-read everything already loaded, keeping scroll position and focus. */
  function refresh(manual) {
    if (!access) return;
    if (state.phase !== "ready") {
      reload();
      return;
    }
    if (refreshing) return;
    refreshing = true;
    setRefreshBusy(true);
    var gen = generation;
    var target = Math.max(Lib.PAGE_SIZE, state.consumed);
    var acc = { items: [], consumed: 0, total: 0, hasMore: false };
    function step() {
      return fetchPage(acc.consumed, Lib.refreshLimit(target, acc.consumed)).then(function (page) {
        if (gen !== generation) throw STALE;
        acc = Lib.mergePage(acc, page);
        if (acc.stale) throw STALE;
        if (acc.hasMore && acc.consumed < target) return step();
        return null;
      });
    }
    step().then(function () {
      state.items = acc.items;
      state.consumed = acc.consumed;
      state.total = acc.total;
      state.hasMore = acc.hasMore;
      state.updatedAt = Date.now();
      state.moreError = "";
      previewCache.clear();
      if (!state.activeId || !findItem(state.activeId)) {
        var order = orderedItems();
        state.activeId = order.length ? order[0].id : null;
      }
      renderList({ keepScroll: true });
      updateFooter();
      loadFacets();
      if (state.inspectorOpen && state.inspectedId) loadInspector(state.inspectedId, { quiet: true });
      if (manual) toast(t("toastRefreshed"));
      maybeFill();
    }).catch(function (error) {
      if (error === STALE) return;
      if (manual) toast(t("toastRefreshFailed", { message: Lib.errorMessage(error) }), { tone: "error" });
    }).then(function () {
      refreshing = false;
      setRefreshBusy(false);
    });
  }

  function setRefreshBusy(busy) {
    var button = byId("menu-btn");
    button.setAttribute("aria-busy", busy ? "true" : "false");
  }

  /** Infinite scroll: load the next page when the bottom is near. */
  function maybeFill() {
    window.requestAnimationFrame(function () {
      var scroller = byId("scroller");
      if (!state.hasMore || state.moreLoading || state.moreError || state.phase !== "ready") return;
      if (scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 480) void loadMore();
    });
  }

  /* ------------------------------------------------------------ rendering -- */

  function groupLabel(key) {
    return t(GROUP_KEYS[key] || "groupEarlier");
  }

  function optionLabel(item) {
    var label = t("optionLabel", {
      name: item.filename || item.path || "",
      type: item.type || "",
      task: item.taskId,
      time: Lib.formatTime(item.deliveredAt),
    });
    if (item.deliveryCount > 1) label += t("optionRepeat", { count: item.deliveryCount });
    return label;
  }

  function buildOption(item) {
    var kind = item.kind || "other";
    var name = item.filename || item.path || "";
    var count = Number(item.deliveryCount) || 1;
    var pill = count > 1 ? el("span", { className: "pill", text: "\u00d7" + count, title: t("deliveriesPill", { count: count }) }) : null;
    var node;
    if (state.view === "table") {
      node = el("div", {}, [
        el("div", { className: "row-name" }, [
          el("span", { className: "row-ic" }, [Icons.kindIcon(kind)]),
          el("span", { className: "row-file", text: name }),
          pill,
        ]),
        el("span", { className: "row-cell row-type", text: item.type || "" }),
        el("span", { className: "row-cell row-task", text: t("sourceTask", { id: item.taskId }) }),
        el("span", { className: "row-cell row-time", text: whenText(item.deliveredAt) }),
      ]);
    } else {
      var thumb = el("div", { className: "thumb" }, [
        Icons.kindIcon(kind),
        el("span", { className: "ext", text: item.type || "" }),
      ]);
      node = el("div", {}, [
        thumb,
        el("div", { className: "cell-name", text: name }),
        el("div", { className: "cell-meta" }, [el("span", { className: "t", text: whenText(item.deliveredAt) }), pill]),
      ]);
    }
    node.className = "opt";
    node.setAttribute("role", "option");
    node.setAttribute("tabindex", "-1");
    node.setAttribute("data-id", item.id);
    node.setAttribute("data-kind", kind);
    node.setAttribute("aria-selected", item.id === state.inspectedId ? "true" : "false");
    node.setAttribute("aria-label", optionLabel(item));
    optMap.set(item.id, node);
    if (state.view === "grid" && kind === "image") watchThumb(node, item.id);
    return node;
  }

  function buildGroup(group) {
    var gid = "grp-" + group.key;
    var body = el("div", { className: "grp-body", role: "listbox", "aria-labelledby": gid, "data-group": group.key });
    group.items.forEach(function (item) { body.appendChild(buildOption(item)); });
    return el("section", { className: "grp", "data-key": group.key }, [
      el("h3", { className: "grp-h", id: gid }, [
        el("span", { text: groupLabel(group.key) }),
        el("span", { className: "grp-n", text: String(group.items.length) }),
      ]),
      body,
    ]);
  }

  function renderSkeleton(container) {
    container.appendChild(el("span", { className: "sr-only", role: "status", text: t("loadingList") }));
    var body = el("div", { className: "grp-body" });
    for (var i = 0; i < 12; i += 1) body.appendChild(el("div", { className: "sk sk-cell" }));
    container.appendChild(el("div", { className: "grp", "aria-hidden": "true" }, [el("div", { className: "sk sk-title" }), body]));
  }

  function stateBlock(tone, iconName, title, hint, action) {
    return el("div", { className: "state", "data-tone": tone, role: tone === "error" ? "alert" : null }, [
      el("div", { className: "state-mark" }, [ic(iconName)]),
      el("h3", { className: "state-title", text: title }),
      el("p", { className: "state-hint", text: hint }),
      action,
    ]);
  }

  function renderTableHead() {
    var head = byId("table-head");
    clear(head);
    var show = state.view === "table" && state.phase === "ready" && state.items.length > 0;
    head.hidden = !show;
    if (!show) return;
    ["colName", "colType", "colTask", "colTime"].forEach(function (key) {
      head.appendChild(el("span", { text: t(key) }));
    });
  }

  function renderList(options) {
    var opts = options || {};
    var scroller = byId("scroller");
    var content = byId("content");
    var top = scroller.scrollTop;
    var hadFocus = content.contains(document.activeElement);
    disconnectThumbs();
    clear(content);
    optMap.clear();
    scroller.setAttribute("aria-busy", state.phase === "loading" ? "true" : "false");
    if (state.phase === "loading") {
      renderSkeleton(content);
    } else if (state.phase === "error") {
      var retry = state.noAccess ? null : el("button", { type: "button", className: "btn", text: t("retry"), onClick: function () { reload(); } });
      content.appendChild(stateBlock("error", "alert", t("emptyErrorTitle"), t("emptyErrorHint", { message: state.errorMessage }), retry));
    } else if (state.items.length === 0) {
      if (Lib.hasActiveFilters(state.filters)) {
        content.appendChild(stateBlock("empty", "searchx", t("emptyFilteredTitle"), t("emptyFilteredHint"),
          el("button", { type: "button", className: "btn", text: t("emptyClear"), onClick: clearFilters })));
      } else {
        content.appendChild(stateBlock("empty", "inbox", t("emptyNeverTitle"), t("emptyNeverHint"), null));
      }
    } else {
      Lib.groupByTime(state.items, Date.now()).forEach(function (group) { content.appendChild(buildGroup(group)); });
    }
    renderTableHead();
    renderMore();
    applyActive();
    if (opts.keepScroll) scroller.scrollTop = top;
    if (hadFocus) focusActive();
  }

  function appendItems(added) {
    if (!added || !added.length) return;
    var content = byId("content");
    var order = Lib.TIME_BUCKETS;
    var groups = Lib.groupByTime(added, Date.now());
    for (var i = 0; i < groups.length; i += 1) {
      var group = groups[i];
      var last = content.lastElementChild;
      if (last && last.getAttribute("data-key") === group.key) {
        var body = last.querySelector(".grp-body");
        group.items.forEach(function (item) { body.appendChild(buildOption(item)); });
        last.querySelector(".grp-n").textContent = String(body.children.length);
      } else if (!last || !last.getAttribute("data-key") || order.indexOf(group.key) > order.indexOf(last.getAttribute("data-key"))) {
        content.appendChild(buildGroup(group));
      } else {
        renderList({ keepScroll: true });
        return;
      }
    }
    renderTableHead();
  }

  function renderMore() {
    var more = byId("more");
    clear(more);
    more.removeAttribute("data-tone");
    if (state.phase !== "ready" || state.items.length === 0) return;
    if (state.moreLoading) {
      more.appendChild(el("span", { className: "sk" }));
      more.appendChild(el("span", { text: t("moreLoading") }));
    } else if (state.moreError) {
      more.setAttribute("data-tone", "error");
      more.appendChild(el("span", { text: t("moreFailed", { message: state.moreError }) }));
      more.appendChild(el("button", { type: "button", className: "btn", text: t("retry"), onClick: function () { state.moreError = ""; void loadMore(); } }));
    } else if (!state.hasMore && state.total > Lib.PAGE_SIZE) {
      more.appendChild(el("span", { text: t("moreEnd", { total: state.total }) }));
    }
  }

  function updateFooter() {
    byId("conn-dot").setAttribute("data-state", state.conn);
    byId("conn-text").textContent = t(state.conn === "live" ? "connLive" : state.conn === "reconnecting" ? "connReconnecting" : "connStale");
    var count = "";
    if (state.phase === "ready") {
      if (state.total === 0) count = t("countNone");
      else if (state.items.length < state.total) count = t("countLoaded", { loaded: state.items.length, total: state.total });
      else count = t("countTotal", { total: state.total });
    }
    byId("foot-count").textContent = count;
    byId("foot-updated").textContent = state.updatedAt
      ? t("updatedAt", { time: Lib.formatWhen(state.updatedAt, state.updatedAt, locale()) })
      : t("updatedNever");
    renderBanner();
  }

  function renderBanner() {
    var banner = byId("banner");
    clear(banner);
    banner.hidden = state.conn === "live";
    if (state.conn === "live") return;
    banner.setAttribute("data-tone", state.conn);
    banner.appendChild(ic("alert"));
    banner.appendChild(el("span", { className: "banner-text", text: t(state.conn === "stale" ? "bannerStale" : "bannerReconnecting") }));
    banner.appendChild(el("button", { type: "button", className: "btn", text: t("bannerRefresh"), onClick: function () { refresh(true); } }));
  }

  function setConn(value) {
    if (state.conn === value) return;
    state.conn = value;
    updateFooter();
  }

  /* --------------------------------------------------- active / selection -- */

  function optionNodes() {
    return Array.prototype.slice.call(byId("content").querySelectorAll(".opt"));
  }

  function applyActive() {
    var nodes = optionNodes();
    if (nodes.length === 0) return;
    if (!state.activeId || !optMap.has(state.activeId)) state.activeId = nodes[0].getAttribute("data-id");
    nodes.forEach(function (node) {
      node.setAttribute("tabindex", node.getAttribute("data-id") === state.activeId ? "0" : "-1");
    });
  }

  function scrollIntoNearest(node) {
    var scroller = byId("scroller");
    var box = node.getBoundingClientRect();
    var area = scroller.getBoundingClientRect();
    var headroom = 36;
    if (box.top < area.top + headroom) scroller.scrollTop -= area.top + headroom - box.top;
    else if (box.bottom > area.bottom - 8) scroller.scrollTop += box.bottom - area.bottom + 8;
  }

  function setActive(id, options) {
    var opts = options || {};
    var previous = optMap.get(state.activeId);
    if (previous) previous.setAttribute("tabindex", "-1");
    state.activeId = id;
    var node = optMap.get(id);
    if (!node) return;
    node.setAttribute("tabindex", "0");
    if (opts.focus) node.focus({ preventScroll: true });
    if (opts.scroll !== false) scrollIntoNearest(node);
  }

  function focusActive() {
    var node = optMap.get(state.activeId);
    if (node) node.focus({ preventScroll: true });
  }

  function markSelected() {
    optMap.forEach(function (node, id) {
      node.setAttribute("aria-selected", id === state.inspectedId ? "true" : "false");
    });
  }

  function scheduleInspect(id) {
    window.clearTimeout(inspectTimer);
    inspectTimer = window.setTimeout(function () { selectItem(id, { scroll: false }); }, 140);
  }

  function currentTarget() {
    var id = state.inspectedId || state.activeId;
    if (!id) return null;
    if (state.preview && state.preview.id === id) return state.preview;
    return findItem(id);
  }

  /* ------------------------------------------------------------ inspector -- */

  function selectItem(id, options) {
    var opts = options || {};
    if (!id) return;
    window.clearTimeout(inspectTimer);
    var changed = state.inspectedId !== id;
    var wasOpen = state.inspectorOpen;
    state.inspectedId = id;
    if (optMap.has(id)) setActive(id, { scroll: opts.scroll !== false });
    if (!wasOpen && state.stacked) {
      state.layout = Lib.libraryWithScroll(state.layout, byId("scroller").scrollTop, 0);
    }
    state.inspectorOpen = true;
    markSelected();
    applyLayout();
    if (changed || !wasOpen || opts.force) loadInspector(id);
    if (opts.focusInspector || (state.stacked && !wasOpen)) focusInspectorHeading();
  }

  function closeInspector(restoreFocus) {
    if (!state.inspectorOpen) return;
    window.clearTimeout(inspectTimer);
    previewSeq += 1;
    disposeInspectorPreview();
    inspectorMode = { id: null, mode: "preview", html: null };
    state.inspectorOpen = false;
    state.inspectedId = null;
    state.preview = null;
    state.previewState = "idle";
    markSelected();
    applyLayout();
    if (state.stacked) byId("scroller").scrollTop = state.layout.listScroll;
    if (restoreFocus) focusActive();
  }

  function focusInspectorHeading() {
    var heading = byId("inspector").querySelector(".insp-name");
    if (heading) heading.focus({ preventScroll: true });
  }

  function loadInspector(id, options) {
    previewSeq += 1;
    var seq = previewSeq;
    if (!(options && options.quiet)) {
      state.preview = null;
      state.previewState = "loading";
      state.previewError = "";
      renderInspectorFrame();
    }
    getPreview(id).then(function (data) {
      if (seq !== previewSeq) return;
      state.preview = data;
      state.previewState = "ready";
      if (inspectorMode.id === id) inspectorMode.html = null;
      if (state.frameFromList) renderInspectorBody();
      else renderInspectorFrame();
    }).catch(function (error) {
      if (seq !== previewSeq) return;
      state.previewState = "error";
      state.previewError = Lib.errorMessage(error);
      renderInspectorBody();
    });
  }

  function inspectorMeta() {
    var id = state.inspectedId;
    if (!id) return null;
    if (state.preview && state.preview.id === id) return state.preview;
    return findItem(id);
  }

  function actionButtons(getTarget, withHints) {
    var target = getTarget();
    function act(handler) {
      return function () {
        var current = getTarget();
        if (current) handler(current);
      };
    }
    var disabled = !target;
    return [
      el("button", { type: "button", className: "btn btn-primary", disabled: disabled, onClick: act(openSourceTask) }, [ic("task"), el("span", { text: t("actOpenTask") })]),
      el("button", { type: "button", className: "btn", disabled: disabled, onClick: act(requestSaveToKnowledge) }, [ic("book"), el("span", { text: t("actSave") })]),
      withHints ? el("button", { type: "button", className: "btn", disabled: disabled, onClick: act(function (item) { openQuickLook(item.id); }) }, [ic("eye"), el("span", { text: t("actQuickLook") })]) : null,
      el("button", { type: "button", className: "btn", disabled: disabled, onClick: act(downloadArtifact) }, [ic("download"), el("span", { text: t("actDownload") })]),
      el("button", { type: "button", className: "btn", disabled: disabled, onClick: act(revealArtifact) }, [ic("folder"), el("span", { text: t("actReveal") })]),
    ];
  }

  function renderInspectorFrame() {
    var node = byId("inspector");
    var hadFocus = node.contains(document.activeElement);
    var meta = inspectorMeta();
    state.frameFromList = Boolean(meta) && !(state.preview && state.preview.id === state.inspectedId);
    disposeInspectorPreview();
    clear(node);
    node.setAttribute("aria-label", t("inspectorLabel"));
    var kind = meta ? (meta.kind === "metadata" ? "other" : meta.kind) : "other";
    var name = meta ? (meta.filename || meta.path || "") : "";
    var sub = meta ? [meta.type, whenText(meta.deliveredAt)].filter(Boolean).join(" \u00b7 ") : "";
    var top = el("div", { className: "insp-top" }, [
      state.stacked ? el("button", { type: "button", className: "btn btn-icon", "aria-label": t("inspectorBack"), title: t("inspectorBack"), onClick: function () { closeInspector(true); } }, [ic("back")]) : null,
      el("div", { className: "insp-title" }, [
        el("span", { className: "tile" }, [Icons.kindIcon(kind)]),
        el("div", { className: "insp-text" }, [
          el("h2", { className: "insp-name", tabindex: "-1", text: name }),
          el("div", { className: "insp-sub", text: sub }),
        ]),
      ]),
      state.stacked ? null : el("button", { type: "button", className: "btn btn-icon", "aria-label": t("inspectorClose"), title: t("inspectorClose"), onClick: function () { closeInspector(true); } }, [ic("close")]),
    ]);
    node.appendChild(top);
    node.appendChild(el("div", { className: "insp-actions" }, actionButtons(inspectorMeta, true)));
    node.appendChild(el("div", { className: "insp-scroll", id: "insp-scroll" }));
    renderInspectorBody();
    if (hadFocus) focusInspectorHeading();
  }

  function kvRow(list, label, value, mono) {
    if (value === undefined || value === null || value === "") return;
    list.appendChild(el("dt", { text: label }));
    list.appendChild(el("dd", { className: mono ? "mono" : null, text: String(value) }));
  }

  /* --------------------------------------------------------- previews -- */

  function teardownFrame(frame) {
    if (!frame) return;
    try { frame.src = "about:blank"; } catch (error) { /* ignore */ }
    try { frame.removeAttribute("srcdoc"); } catch (error) { /* ignore */ }
  }

  function createPreviewSession() {
    var session = {
      cancelled: false,
      frame: null,
      urls: Lib.createBlobUrls(),
      dispose: function () {
        session.cancelled = true;
        if (session.frame) {
          var frame = session.frame;
          session.frame = null;
          teardownFrame(frame);
        }
        session.urls.revokeAll();
      },
    };
    return session;
  }

  function disposeInspectorPreview() {
    if (!inspectorSession) return;
    var session = inspectorSession;
    inspectorSession = null;
    session.dispose();
  }

  function disposeLookPreview() {
    if (!lookSession) return;
    var session = lookSession;
    lookSession = null;
    session.dispose();
  }

  function previewNote(parent, key, params) {
    parent.appendChild(el("p", { className: "note", text: t(key, params) }));
  }

  function fetchArtifactDownload(id) {
    return api("GET", "/artifacts/" + encodeURIComponent(id) + "/download").then(function (data) {
      if (!data || typeof data.base64 !== "string") throw new Error("Invalid download response");
      return {
        bytes: Lib.decodeBase64ToBytes(data.base64),
        mime: data.mime || "application/octet-stream",
        filename: data.filename || "",
      };
    });
  }

  function previewIssueText(data) {
    if (!data) return t("metadataOnly");
    if (data.kind === "archive" && data.error === "encrypted") return t("archiveEncryptedError");
    if (data.error) return t("previewUnreadable", { message: String(data.error) });
    return t(Lib.previewStatusTextKey(data.status) || "metadataOnly");
  }

  function previewGlyph(kind) {
    if (kind === "docx") return "document";
    if (kind === "xlsx") return "sheet";
    if (kind === "pptx") return "slide";
    if (kind === "image" || kind === "text" || kind === "pdf") return kind;
    return "other";
  }

  function previewModeToggle(mode, onChange) {
    function button(value, key) {
      return el("button", {
        type: "button",
        className: "pv-mode",
        "aria-pressed": mode === value ? "true" : "false",
        text: t(key),
        onClick: function () {
          if (mode !== value) onChange(value);
        },
      });
    }
    return el("div", { className: "pv-modes", role: "group", "aria-label": t("modeLabel") }, [
      button("preview", "modePreview"),
      button("source", "modeSource"),
    ]);
  }

  function mountHtmlPreview(block, data, session, opts) {
    var host = el("div", { className: "pv-asset" });
    block.appendChild(host);
    var toolbar = null;
    function paint(text) {
      clear(host);
      var mode = opts.htmlMode === "source" ? "source" : "preview";
      var bar = el("div", { className: "pv-toolbar" }, [
        previewModeToggle(mode, function (next) {
          if (opts.onHtmlMode) opts.onHtmlMode(next);
        }),
      ]);
      if (toolbar) toolbar.remove();
      toolbar = bar;
      block.insertBefore(bar, host);
      if (mode === "source") {
        var source = String(text || "");
        var cut = source.length > SOURCE_MAX_CHARS;
        if (cut) source = source.slice(0, SOURCE_MAX_CHARS);
        if (cut) previewNote(host, "truncated");
        host.appendChild(el("pre", {
          className: "pv-text pv-source",
          tabindex: "0",
          "aria-label": t("modeSource"),
          text: source,
        }));
      } else {
        var frame = el("iframe", {
          className: "pv-frame pv-html-frame",
          sandbox: "allow-scripts",
          title: data.filename || t("previewTitle"),
        });
        session.frame = frame;
        frame.srcdoc = Lib.withStorageShim(text || "");
        host.appendChild(frame);
      }
    }
    if (typeof opts.htmlText === "string") {
      paint(opts.htmlText);
      return;
    }
    host.appendChild(el("p", { className: "note", text: t("loadingAsset") }));
    fetchArtifactDownload(data.id).then(function (asset) {
      if (session.cancelled) return;
      var text = new TextDecoder("utf-8").decode(asset.bytes);
      if (opts.onHtmlLoaded) opts.onHtmlLoaded(text);
      paint(text);
    }).catch(function (error) {
      if (session.cancelled) return;
      clear(host);
      previewNote(host, "assetFailed", { message: Lib.errorMessage(error) });
    });
  }

  function mountMediaPreview(block, data, session) {
    var host = el("div", { className: "pv-asset" });
    block.appendChild(host);
    host.appendChild(el("p", { className: "note", text: t("loadingAsset") }));
    fetchArtifactDownload(data.id).then(function (asset) {
      if (session.cancelled) return;
      clear(host);
      var mime = data.mime || asset.mime || "application/octet-stream";
      var url = session.urls.create(asset.bytes, mime);
      var node;
      if (data.kind === "video") {
        node = el("video", {
          className: "pv-media pv-video",
          controls: true,
          preload: "metadata",
          playsinline: true,
          src: url,
        });
      } else {
        node = el("audio", {
          className: "pv-media pv-audio",
          controls: true,
          preload: "metadata",
          src: url,
        });
      }
      node.addEventListener("error", function () {
        if (session.cancelled) return;
        clear(host);
        previewNote(host, "mediaUnsupported");
      });
      host.appendChild(node);
    }).catch(function (error) {
      if (session.cancelled) return;
      clear(host);
      previewNote(host, "assetFailed", { message: Lib.errorMessage(error) });
    });
  }

  function mountPdfPreview(block, data, session) {
    var host = el("div", { className: "pv-asset" });
    block.appendChild(host);
    host.appendChild(el("p", { className: "note", text: t("loadingAsset") }));
    fetchArtifactDownload(data.id).then(function (asset) {
      if (session.cancelled) return;
      clear(host);
      if (!Lib.isPdfMagic(asset.bytes)) {
        previewNote(host, "unsupported");
        return;
      }
      // Chromium's PDF viewer needs an unsandboxed frame; magic-byte sniff
      // keeps a forged HTML document from loading under application/pdf.
      var url = session.urls.create(asset.bytes, "application/pdf");
      var frame = el("iframe", {
        className: "pv-frame pv-pdf-frame",
        title: data.filename || t("previewTitle"),
        src: url,
      });
      session.frame = frame;
      host.appendChild(frame);
    }).catch(function (error) {
      if (session.cancelled) return;
      clear(host);
      previewNote(host, "assetFailed", { message: Lib.errorMessage(error) });
    });
  }

  function renderSpreadsheet(block, data) {
    var sheets = Array.isArray(data.sheets) ? data.sheets : [];
    if (sheets.length === 0) {
      previewNote(block, "workbookEmpty");
      return;
    }
    var active = 0;
    var tabs = null;
    var tableHost = el("div", { className: "pv-table-host" });

    function paint() {
      var sheet = sheets[Math.min(active, sheets.length - 1)] || {};
      if (tabs) {
        Array.prototype.slice.call(tabs.querySelectorAll(".pv-tab")).forEach(function (button, index) {
          var selected = index === active;
          button.setAttribute("aria-selected", selected ? "true" : "false");
          button.setAttribute("tabindex", selected ? "0" : "-1");
        });
      }
      clear(tableHost);
      var rows = Array.isArray(sheet.rows) ? sheet.rows : [];
      if (rows.length === 0) {
        previewNote(tableHost, "sheetEmpty");
      } else {
        var tbody = el("tbody");
        rows.forEach(function (cells) {
          var tr = el("tr");
          (Array.isArray(cells) ? cells : []).forEach(function (cell) {
            var text = cell === null || cell === undefined ? "" : String(cell);
            tr.appendChild(el("td", { text: text, title: text || null }));
          });
          tbody.appendChild(tr);
        });
        var table = el("table", { className: "pv-table", "aria-label": t("previewTitle") }, [tbody]);
        tableHost.appendChild(el("div", { className: "pv-table-scroll" }, [table]));
      }
      var notes = [];
      if (sheet.rowsTruncated) notes.push(t("sheetCapped", { rows: Lib.SHEET_MAX_ROWS }));
      if (sheet.columnsTruncated) notes.push(t("sheetColsCapped", { cols: Lib.SHEET_MAX_COLUMNS }));
      if (notes.length) tableHost.appendChild(el("div", { className: "pv-meta", text: notes.join(" \u00b7 ") }));
    }

    function selectSheet(index) {
      if (index === active) return;
      active = index;
      paint();
    }

    if (sheets.length > 1) {
      tabs = el("div", { className: "pv-tabs", role: "tablist", "aria-label": t("sheetTabsLabel") });
      sheets.forEach(function (sheet, index) {
        var name = sheet && sheet.name ? String(sheet.name) : t("sheetFallbackName", { n: index + 1 });
        tabs.appendChild(el("button", {
          type: "button",
          className: "pv-tab",
          role: "tab",
          "aria-selected": index === active ? "true" : "false",
          tabindex: index === active ? "0" : "-1",
          text: name,
          onClick: function () { selectSheet(index); },
        }));
      });
      tabs.addEventListener("keydown", function (event) {
        if (event.key !== "ArrowLeft" && event.key !== "ArrowRight" && event.key !== "Home" && event.key !== "End") return;
        event.preventDefault();
        var next = active;
        if (event.key === "ArrowRight") next = Lib.cycleIndex(active, 1, sheets.length);
        else if (event.key === "ArrowLeft") next = Lib.cycleIndex(active, -1, sheets.length);
        else if (event.key === "Home") next = 0;
        else if (event.key === "End") next = sheets.length - 1;
        if (next < 0) return;
        selectSheet(next);
        var buttons = tabs.querySelectorAll(".pv-tab");
        if (buttons[next]) buttons[next].focus();
      });
      block.appendChild(tabs);
    }
    block.appendChild(tableHost);
    paint();
  }

  function renderSlides(block, data) {
    var slides = Array.isArray(data.slides) ? data.slides : [];
    if (slides.length === 0) {
      previewNote(block, "slidesEmpty");
      return;
    }
    var list = el("div", { className: "pv-slides" });
    slides.forEach(function (slide, index) {
      var number = slide && slide.index ? slide.index : index + 1;
      var section = el("section", { className: "pv-slide" });
      section.appendChild(el("header", { className: "pv-slide-head", text: t("slideLabel", { slide: number }) }));
      var lines = Array.isArray(slide && slide.lines) ? slide.lines : [];
      if (lines.length > 0) {
        var textBox = el("div", { className: "pv-slide-text" });
        lines.forEach(function (line) { textBox.appendChild(el("p", { text: String(line) })); });
        section.appendChild(textBox);
      } else {
        section.appendChild(el("div", { className: "pv-slide-empty", text: t("slideNoText") }));
      }
      var images = Array.isArray(slide && slide.images) ? slide.images : [];
      var imageBox = el("div", { className: "pv-slide-images" });
      images.forEach(function (src) {
        if (typeof src !== "string" || src.indexOf("data:image/") !== 0) return;
        imageBox.appendChild(el("img", { alt: "", loading: "lazy", src: src }));
      });
      if (imageBox.childNodes.length > 0) section.appendChild(imageBox);
      list.appendChild(section);
    });
    block.appendChild(list);
    if (data.truncated || slides.length >= Lib.SLIDES_MAX) {
      block.appendChild(el("p", { className: "pv-meta", text: t("slidesCapped", { shown: Lib.SLIDES_MAX }) }));
    }
  }

  function renderArchive(block, data) {
    var archive = data && typeof data === "object" ? data : null;
    if (!archive) {
      previewNote(block, "previewUnreadable", { message: t("unsupported") });
      return;
    }
    var entries = Array.isArray(archive.entries) ? archive.entries : [];
    if (entries.length === 0) {
      var emptyWrap = el("div", { className: "pv-archive" });
      previewNote(emptyWrap, "archiveEmpty");
      block.appendChild(emptyWrap);
      return;
    }
    var wrap = el("div", { className: "pv-archive" });
    var tbody = el("tbody");
    entries.forEach(function (entry) {
      var name = entry && entry.name !== undefined ? String(entry.name) : "";
      var directory = Boolean(entry && entry.directory);
      var symlink = Boolean(entry && entry.symlink);
      var unsafe = Boolean(entry && entry.unsafe);
      var iconName = directory ? "folder" : (symlink ? "link" : "file");
      var nameCell = el("td", { className: "pv-archive-name-cell" });
      var nameWrap = el("div", { className: "pv-archive-name-wrap" });
      var label = el("span", { className: "pv-archive-name", title: name });
      label.appendChild(el("span", { className: "pv-archive-ic", "aria-hidden": "true" }, [ic(iconName)]));
      label.appendChild(el("span", { className: "pv-archive-label", text: name }));
      nameWrap.appendChild(label);
      if (unsafe) {
        nameWrap.appendChild(el("span", {
          className: "pv-archive-warn",
          title: t("archiveUnsafe"),
          "aria-label": t("archiveUnsafe"),
          text: "!",
        }));
      }
      nameCell.appendChild(nameWrap);
      var size = directory ? "\u2014" : Lib.formatBytes(entry ? entry.size : 0);
      tbody.appendChild(el("tr", { "data-unsafe": unsafe ? "true" : null }, [
        nameCell,
        el("td", { className: "pv-archive-size", text: size }),
      ]));
    });
    var table = el("table", { className: "pv-archive-table", "aria-label": t("archiveListLabel") }, [
      el("thead", {}, [el("tr", {}, [
        el("th", { text: t("archiveName") }),
        el("th", { className: "pv-archive-size", text: t("archiveSize") }),
      ])]),
      tbody,
    ]);
    wrap.appendChild(el("div", { className: "pv-archive-scroll" }, [table]));
    var foot = el("div", { className: "pv-archive-foot" });
    foot.appendChild(el("span", { text: t("archiveCount", { count: entries.length }) }));
    if (archive.truncated) foot.appendChild(el("span", { text: t("archiveTruncated", { count: Lib.ARCHIVE_MAX_ENTRIES }) }));
    if (archive.encrypted) foot.appendChild(el("span", { text: t("archiveEncrypted") }));
    wrap.appendChild(foot);
    block.appendChild(wrap);
  }

  function previewBlock(data, session, opts) {
    opts = opts || {};
    var block = el("div", { className: "pv", "data-kind": data.kind || "metadata" });
    if (data.status === "missing" || data.status === "too_large" || data.status === "unsupported") {
      block.appendChild(el("p", { className: "note", text: previewIssueText(data) }));
      return block;
    }
    if (data.kind === "text") {
      if (data.truncated) previewNote(block, "truncated");
      block.appendChild(el("pre", { className: "pv-text", tabindex: "0", "aria-label": t("previewTitle"), text: data.text || "" }));
      return block;
    }
    if (data.kind === "image" && Lib.isAllowedImageMime(data.mime) && typeof data.base64 === "string" && BASE64_RE.test(data.base64)) {
      block.appendChild(el("img", { className: "pv-image", alt: data.filename || t("imagePreview"), src: "data:" + data.mime + ";base64," + data.base64 }));
      if (data.width && data.height) block.appendChild(el("div", { className: "pv-meta", text: data.width + " \u00d7 " + data.height }));
      return block;
    }
    if (data.kind === "docx") {
      if (typeof data.html === "string" && data.html) {
        var docFrame = el("iframe", {
          className: "pv-frame pv-docx-frame",
          sandbox: "",
          title: data.filename || t("previewTitle"),
        });
        session.frame = docFrame;
        docFrame.srcdoc = data.html;
        block.appendChild(docFrame);
      } else {
        previewNote(block, "previewUnreadable", { message: t("unsupported") });
      }
      return block;
    }
    if (data.kind === "xlsx") {
      renderSpreadsheet(block, data);
      return block;
    }
    if (data.kind === "pptx") {
      renderSlides(block, data);
      return block;
    }
    if (data.kind === "archive") {
      renderArchive(block, data.archive);
      return block;
    }
    if (data.kind === "html") {
      mountHtmlPreview(block, data, session, opts);
      return block;
    }
    if (data.kind === "audio" || data.kind === "video") {
      mountMediaPreview(block, data, session);
      return block;
    }
    if (data.kind === "pdf") {
      mountPdfPreview(block, data, session);
      return block;
    }
    previewNote(block, "metadataOnly");
    return block;
  }

  function renderInspectorBody() {
    var scroll = byId("insp-scroll");
    if (!scroll) return;
    disposeInspectorPreview();
    clear(scroll);
    if (inspectorMode.id !== state.inspectedId) {
      inspectorMode = { id: state.inspectedId, mode: "preview", html: null };
    }
    var meta = inspectorMeta();
    var data = state.preview && state.preview.id === state.inspectedId ? state.preview : null;
    if (!meta) {
      scroll.appendChild(el("div", { className: "sk sk-block" }));
      return;
    }

    var summary = meta.description || "";
    var fallback = !summary && (meta.source || meta.title) ? t("fallbackNote", { summary: meta.source || meta.title }) : "";
    if (summary || fallback) {
      scroll.appendChild(el("div", {}, [
        el("h3", { className: "sec-title", text: t("descriptionLabel") }),
        el("p", { className: "note", text: summary || fallback }),
      ]));
    }

    var list = el("dl", { className: "kv" });
    kvRow(list, t("fieldPath"), meta.path, true);
    kvRow(list, t("fieldType"), meta.type);
    kvRow(list, t("fieldSize"), data && data.size !== undefined ? Lib.formatBytes(data.size) : (data ? "\u2014" : ""));
    kvRow(list, t("fieldTask"), "#" + meta.taskId + (meta.title ? " \u00b7 " + meta.title : ""));
    kvRow(list, t("fieldBatch"), meta.deliveryId, true);
    kvRow(list, t("fieldDelivered"), Lib.formatTime(meta.deliveredAt));
    scroll.appendChild(list);

    var section = el("div", { className: "pv-section" }, [el("h3", { className: "sec-title", text: t("previewTitle") })]);
    if (state.previewState === "error") {
      section.appendChild(el("p", { className: "note", "data-tone": "error", role: "alert", text: t("previewFailed", { message: state.previewError }) }));
      section.appendChild(el("button", { type: "button", className: "btn", text: t("retry"), onClick: function () { loadInspector(state.inspectedId); } }));
    } else if (!data) {
      section.appendChild(el("div", { className: "sk sk-block", role: "status", "aria-label": t("loadingPreview") }));
    } else {
      var session = createPreviewSession();
      inspectorSession = session;
      var previewId = data.id;
      section.appendChild(previewBlock(data, session, {
        htmlText: inspectorMode.id === previewId ? inspectorMode.html : null,
        htmlMode: inspectorMode.mode,
        onHtmlLoaded: function (text) {
          if (inspectorMode.id === previewId) inspectorMode.html = text;
        },
        onHtmlMode: function (mode) {
          if (inspectorMode.id !== previewId) return;
          inspectorMode.mode = mode;
          renderInspectorBody();
        },
      }));
    }
    scroll.appendChild(section);

    var deliveries = data && Array.isArray(data.deliveries) ? data.deliveries : [];
    if (deliveries.length > 0) {
      var history = el("div", {}, [
        el("h3", { className: "sec-title", text: t("historyTitle", { count: deliveries.length }) }),
        el("p", { className: "pv-meta", text: t("historyHint") }),
      ]);
      var timeline = el("ul", { className: "tl" });
      deliveries.forEach(function (entry) {
        var current = Boolean(entry.current);
        timeline.appendChild(el("li", {}, [
          el("button", {
            type: "button",
            className: "tl-item",
            "aria-current": current ? "true" : null,
            title: t("historyOpen"),
            onClick: function () {
              if (!current && entry.id) selectItem(entry.id, { force: true, scroll: false });
            },
          }, [
            el("div", { className: "tl-top" }, [
              el("span", { text: t("sourceTask", { id: entry.taskId }) }),
              current ? el("span", { className: "pill", text: t("historyCurrent") }) : null,
            ]),
            el("div", { className: "tl-sub", text: Lib.formatTime(entry.deliveredAt) }),
            entry.title ? el("div", { className: "tl-sub", text: entry.title }) : null,
            entry.description ? el("div", { className: "tl-sub", text: entry.description }) : null,
          ]),
        ]));
      });
      history.appendChild(timeline);
      scroll.appendChild(history);
    }
  }

  function applyLayout() {
    var width = window.innerWidth || document.documentElement.clientWidth || 0;
    var layout = Lib.inspectorLayout(width, state.inspectorOpen);
    state.stacked = layout.stacked;
    var app = byId("app");
    app.dataset.stacked = layout.stacked ? "true" : "false";
    app.dataset.inspector = layout.showInspector ? "open" : "closed";
    byId("inspector").hidden = !layout.showInspector;
    if (lastStacked !== null && lastStacked !== layout.stacked && state.inspectorOpen) renderInspectorFrame();
    lastStacked = layout.stacked;
  }

  /* ------------------------------------------------------------ thumbnails -- */

  var thumbObserver = null;
  var thumbCache = new Map();
  var thumbQueue = [];
  var thumbQueued = new Set();
  var thumbActive = 0;

  function disconnectThumbs() {
    if (thumbObserver) thumbObserver.disconnect();
  }

  function attachThumb(id, url) {
    var node = optMap.get(id);
    if (!node || !url) return;
    var thumb = node.querySelector(".thumb");
    if (!thumb || thumb.querySelector("img")) return;
    var image = el("img", { alt: "", src: url, draggable: "false" });
    thumb.insertBefore(image, thumb.querySelector(".ext"));
    window.requestAnimationFrame(function () { image.setAttribute("data-ready", "true"); });
  }

  function watchThumb(node, id) {
    if (thumbCache.has(id)) {
      attachThumb(id, thumbCache.get(id));
      return;
    }
    if (typeof IntersectionObserver !== "function") return;
    if (!thumbObserver) {
      thumbObserver = new IntersectionObserver(function (entries) {
        entries.forEach(function (entry) {
          if (!entry.isIntersecting) return;
          thumbObserver.unobserve(entry.target);
          var thumbId = entry.target.getAttribute("data-id");
          if (thumbId && !thumbQueued.has(thumbId)) {
            thumbQueued.add(thumbId);
            thumbQueue.push(thumbId);
            pumpThumbs();
          }
        });
      }, { root: byId("scroller"), rootMargin: "200px" });
    }
    thumbObserver.observe(node);
  }

  function makeThumb(data) {
    return new Promise(function (resolve) {
      if (!data || data.kind !== "image" || !Lib.isAllowedImageMime(data.mime) || typeof data.base64 !== "string" || !BASE64_RE.test(data.base64)) {
        resolve("");
        return;
      }
      var image = new Image();
      image.onload = function () {
        try {
          var width = 240;
          var height = 180;
          var canvas = document.createElement("canvas");
          canvas.width = width;
          canvas.height = height;
          var scale = Math.max(width / image.naturalWidth, height / image.naturalHeight);
          var dw = image.naturalWidth * scale;
          var dh = image.naturalHeight * scale;
          canvas.getContext("2d").drawImage(image, (width - dw) / 2, (height - dh) / 2, dw, dh);
          resolve(canvas.toDataURL("image/webp", 0.8));
        } catch (error) {
          resolve("");
        }
      };
      image.onerror = function () { resolve(""); };
      image.src = "data:" + data.mime + ";base64," + data.base64;
    });
  }

  function pumpThumbs() {
    while (thumbActive < 2 && thumbQueue.length > 0) {
      var id = thumbQueue.shift();
      thumbActive += 1;
      (function (thumbId) {
        api("GET", "/artifacts/" + encodeURIComponent(thumbId) + "/preview")
          .then(makeThumb)
          .then(function (url) {
            if (url) {
              thumbCache.set(thumbId, url);
              if (thumbCache.size > 300) thumbCache.delete(thumbCache.keys().next().value);
              attachThumb(thumbId, url);
            }
          })
          .catch(function () { /* the type icon stays */ })
          .then(function () {
            thumbQueued.delete(thumbId);
            thumbActive -= 1;
            pumpThumbs();
          });
      })(id);
    }
  }

  /* --------------------------------------------------------------- actions -- */

  function postOpenTask(taskId) {
    var message = { type: "xgrass.openTaskPreview", taskId: taskId };
    if (window.parent && window.parent !== window) {
      if (!state.parentOrigin) {
        state.pendingTask = taskId;
        return;
      }
      try { window.parent.postMessage(message, state.parentOrigin); } catch (error) { /* ignore */ }
    }
    var native = window.xgrassTasksNative || window.xgrassLibraryNative;
    if (native && typeof native.postMessage === "function") {
      try { native.postMessage(JSON.stringify(message)); } catch (error) { /* ignore */ }
    }
  }

  function openSourceTask(artifact) {
    postOpenTask(artifact.taskId);
    toast(t("toastTaskRequested", { id: artifact.taskId }));
  }

  function requestSaveToKnowledge(artifact) {
    var payload = {
      type: "xgrass.openKnowledgeImport",
      artifactId: artifact.id,
      filename: artifact.filename || artifact.path || "",
      taskId: artifact.taskId,
    };
    try {
      window.localStorage.setItem("xgrass.knowledgePendingArtifact", JSON.stringify(payload));
    } catch (error) { /* storage unavailable */ }
    if (window.parent && window.parent !== window) {
      if (state.parentOrigin) {
        try { window.parent.postMessage(payload, state.parentOrigin); } catch (error) { /* ignore */ }
      } else {
        state.pendingKnowledge = payload;
      }
    }
    var native = window.xgrassTasksNative || window.xgrassLibraryNative;
    if (native && typeof native.postMessage === "function") {
      try { native.postMessage(JSON.stringify(payload)); } catch (error) { /* ignore */ }
    }
    toast(t("toastSaved", { name: payload.filename }));
  }

  function downloadArtifact(artifact) {
    if (downloading) return;
    downloading = true;
    var name = artifact.filename || artifact.path || "file";
    toast(t("toastDownloading", { name: name }));
    api("GET", "/artifacts/" + encodeURIComponent(artifact.id) + "/download")
      .then(function (data) {
        var bytes = Lib.decodeBase64ToBytes((data && data.base64) || "");
        var blob = new Blob([bytes], { type: (data && data.mime) || "application/octet-stream" });
        var url = URL.createObjectURL(blob);
        var link = el("a", { href: url, download: (data && data.filename) || name });
        document.body.appendChild(link);
        link.click();
        link.remove();
        window.setTimeout(function () { URL.revokeObjectURL(url); }, 15000);
        toast(t("toastDownloaded", { name: name }));
      })
      .catch(function (error) {
        toast(t("toastDownloadFailed", { message: Lib.errorMessage(error) }), {
          tone: "error",
          actionLabel: t("retry"),
          onAction: function () { downloadArtifact(artifact); },
        });
      })
      .then(function () { downloading = false; });
  }

  function revealArtifact(artifact) {
    if (!artifact || revealing) return;
    revealing = true;
    api("POST", "/artifacts/" + encodeURIComponent(artifact.id) + "/reveal")
      .catch(function (error) {
        toast(t("toastRevealFailed", { message: Lib.errorMessage(error) }), { tone: "error" });
      })
      .then(function () { revealing = false; });
  }

  function setView(view) {
    if (view === state.view) return;
    state.view = view;
    if (HostState) HostState.set(VIEW_HOST_KEY, view);
    syncViewButtons();
    renderList({ keepScroll: true });
    announce(view === "grid" ? t("viewGrid") : t("viewTable"));
  }

  function focusSearch() {
    var input = byId("search-input");
    input.focus();
    input.select();
  }

  /* ---------------------------------------------------------------- overlays -- */

  function openOverlay(spec) {
    if (overlay) closeOverlay({ silent: true, immediate: true });
    var opener = document.activeElement;
    var dialog = el("div", { className: "dialog", role: "dialog", "aria-modal": "true", tabindex: "-1" });
    var scrim = el("div", { className: "scrim", "data-kind": spec.kind }, [dialog]);
    scrim.addEventListener("mousedown", function (event) {
      if (event.target === scrim) closeOverlay();
    });
    overlay = { kind: spec.kind, scrim: scrim, dialog: dialog, opener: opener, spec: spec };
    spec.render(dialog);
    dialog.setAttribute("aria-label", spec.label());
    byId("overlay-root").appendChild(scrim);
    var app = byId("app");
    app.inert = true;
    app.setAttribute("aria-hidden", "true");
    if (spec.initialFocus) spec.initialFocus(dialog);
    else dialog.focus();
    return overlay;
  }

  function closeOverlay(options) {
    var opts = options || {};
    var current = overlay;
    if (!current) return;
    overlay = null;
    if (current.kind === "look") disposeLookPreview();
    var app = byId("app");
    app.inert = false;
    app.removeAttribute("aria-hidden");
    var scrim = current.scrim;
    if (opts.immediate || reducedMotion()) {
      scrim.remove();
    } else {
      scrim.setAttribute("data-leaving", "true");
      window.setTimeout(function () { scrim.remove(); }, 100);
    }
    if (current.spec.onClose) current.spec.onClose();
    if (opts.silent) return;
    if (current.spec.restoreFocus) current.spec.restoreFocus();
    else if (current.opener && current.opener !== document.body && current.opener.focus && document.contains(current.opener)) current.opener.focus();
    else focusActive();
  }

  function trapTab(event) {
    var nodes = Array.prototype.slice.call(overlay.dialog.querySelectorAll(FOCUSABLE)).filter(function (node) {
      return node.getClientRects().length > 0;
    });
    if (nodes.length === 0) {
      event.preventDefault();
      overlay.dialog.focus();
      return;
    }
    var first = nodes[0];
    var last = nodes[nodes.length - 1];
    var activeNode = document.activeElement;
    if (!overlay.dialog.contains(activeNode) || (event.shiftKey && (activeNode === first || activeNode === overlay.dialog))) {
      event.preventDefault();
      (event.shiftKey ? last : first).focus();
    } else if (!event.shiftKey && activeNode === last) {
      event.preventDefault();
      first.focus();
    }
  }

  function relocalizeOverlay() {
    if (!overlay) return;
    if (overlay.kind === "look") disposeLookPreview();
    clear(overlay.dialog);
    overlay.spec.render(overlay.dialog);
    overlay.dialog.setAttribute("aria-label", overlay.spec.label());
    if (overlay.spec.initialFocus) overlay.spec.initialFocus(overlay.dialog);
  }

  /* ------------------------------------------------------------- Quick Look -- */

  function lookTarget() {
    if (!look) return null;
    var data = look.data && look.data.id === look.id ? look.data : null;
    return data || findItem(look.id);
  }

  function openQuickLook(id) {
    var target = id || state.inspectedId || state.activeId;
    if (!target) return;
    disposeLookPreview();
    look = { id: target, data: null, state: "loading", error: "", viewMode: "preview", html: null };
    openOverlay({
      kind: "look",
      label: function () { return t("qlLabel"); },
      render: renderLookFrame,
      onKey: lookKeydown,
      onClose: function () {
        disposeLookPreview();
        look = null;
        lookUi = null;
        lookSeq += 1;
      },
      restoreFocus: function () { focusActive(); },
      initialFocus: function () { if (lookUi) lookUi.close.focus(); },
    });
    updateLook();
  }

  function renderLookFrame(dialog) {
    var name = el("h2", { className: "dlg-name" });
    var tile = el("span", { className: "tile" });
    var pos = el("span", { className: "dlg-pos" });
    var prev = el("button", { type: "button", className: "btn btn-icon", "aria-label": t("qlPrev"), title: t("qlPrev"), onClick: function () { stepLook(-1); } }, [ic("chevleft")]);
    var next = el("button", { type: "button", className: "btn btn-icon", "aria-label": t("qlNext"), title: t("qlNext"), onClick: function () { stepLook(1); } }, [ic("chevright")]);
    var close = el("button", { type: "button", className: "btn btn-icon", "aria-label": t("qlClose"), title: t("qlClose"), onClick: function () { closeOverlay(); } }, [ic("close")]);
    var body = el("div", { className: "look-body", "aria-live": "polite" });
    dialog.appendChild(el("div", { className: "dlg-head" }, [el("div", { className: "dlg-title" }, [tile, name, pos]), prev, next, close]));
    dialog.appendChild(body);
    dialog.appendChild(el("div", { className: "dlg-foot" }, [
      el("span", { text: t("qlHint") }),
      el("span", { className: "spacer" }),
    ].concat(actionButtons(lookTarget, false))));
    lookUi = { name: name, tile: tile, pos: pos, prev: prev, next: next, close: close, body: body };
    if (look) updateLook();
  }

  function updateLook() {
    if (!look || !lookUi) return;
    var order = orderedItems();
    var index = -1;
    for (var i = 0; i < order.length; i += 1) {
      if (order[i].id === look.id) index = i;
    }
    var meta = lookTarget();
    clear(lookUi.tile);
    lookUi.tile.appendChild(Icons.kindIcon(meta ? (meta.kind === "metadata" ? "other" : meta.kind) : "other"));
    lookUi.name.textContent = meta ? (meta.filename || meta.path || "") : "";
    lookUi.pos.textContent = index >= 0 ? index + 1 + " / " + state.total : "";
    if (index >= 0) lookUi.pos.setAttribute("aria-label", t("qlPosition", { n: index + 1, total: state.total }));
    lookUi.prev.disabled = index <= 0;
    lookUi.next.disabled = index < 0 || (index >= order.length - 1 && !state.hasMore);
    disposeLookPreview();
    clear(lookUi.body);
    lookUi.body.removeAttribute("data-kind");
    lookUi.body.removeAttribute("data-view");
    if (look.state === "loading") {
      lookUi.body.appendChild(el("div", { className: "sk sk-block", role: "status", "aria-label": t("loadingPreview") }));
      var seq = lookSeq + 1;
      lookSeq = seq;
      var id = look.id;
      getPreview(id).then(function (data) {
        if (seq !== lookSeq || !look || look.id !== id) return;
        look.data = data;
        look.state = "ready";
        updateLook();
      }).catch(function (error) {
        if (seq !== lookSeq || !look || look.id !== id) return;
        look.state = "error";
        look.error = Lib.errorMessage(error);
        updateLook();
      });
    } else if (look.state === "error") {
      lookUi.body.appendChild(stateBlock("error", "alert", t("emptyErrorTitle"), t("previewFailed", { message: look.error }),
        el("button", { type: "button", className: "btn", text: t("retry"), onClick: function () { look.state = "loading"; updateLook(); } })));
    } else if (look.data) {
      var data = look.data;
      var inline = Lib.isInlinePreviewKind(data.kind) && data.status === "ok";
      if (inline) {
        var session = createPreviewSession();
        lookSession = session;
        var lookId = look.id;
        lookUi.body.appendChild(previewBlock(data, session, {
          htmlText: look.html,
          htmlMode: look.viewMode,
          onHtmlLoaded: function (text) {
            if (look && look.id === lookId) look.html = text;
          },
          onHtmlMode: function (mode) {
            if (!look || look.id !== lookId) return;
            look.viewMode = mode;
            updateLook();
          },
        }));
        lookUi.body.setAttribute("data-kind", data.kind || "metadata");
        if (data.kind === "html") {
          lookUi.body.setAttribute("data-view", look.viewMode === "source" ? "source" : "preview");
        }
      } else {
        lookUi.body.setAttribute("data-kind", data.kind === "metadata" ? "other" : (data.kind || "other"));
        lookUi.body.appendChild(stateBlock(
          "empty",
          previewGlyph(data.kind),
          data.filename || data.path || "",
          previewIssueText(data),
          null
        ));
      }
    }
    announce(meta ? t("qlPosition", { n: index + 1, total: state.total }) + " " + (meta.filename || "") : "");
  }

  function setLook(id) {
    if (!look) return;
    disposeLookPreview();
    look = { id: id, data: null, state: "loading", error: "", viewMode: "preview", html: null };
    setActive(id, { scroll: true });
    if (state.inspectorOpen) selectItem(id, { scroll: false });
    updateLook();
  }

  function stepLook(delta) {
    if (!look) return;
    var order = orderedItems();
    var index = -1;
    for (var i = 0; i < order.length; i += 1) {
      if (order[i].id === look.id) index = i;
    }
    if (index < 0) return;
    var next = Lib.stepIndex(index, delta, order.length);
    if (delta > 0 && next === index && state.hasMore) {
      void loadMore().then(function () {
        var more = orderedItems();
        if (look && more.length > index + 1) setLook(more[index + 1].id);
      });
      return;
    }
    if (next !== index && next >= 0) setLook(order[next].id);
  }

  function lookKeydown(event) {
    if (event.key === "ArrowLeft") {
      event.preventDefault();
      stepLook(-1);
    } else if (event.key === "ArrowRight") {
      event.preventDefault();
      stepLook(1);
    } else if ((event.key === " " || event.key === "Spacebar") && !isTyping(event.target) && event.target.tagName !== "BUTTON") {
      event.preventDefault();
      closeOverlay();
    }
  }

  /* ------------------------------------------------------- command palette -- */

  function paletteItems(query) {
    var items = [];
    function add(group, id, title, extra) {
      items.push(Object.assign({ group: group, id: id, title: title, keywords: "", hint: "", icon: "command" }, extra || {}));
    }
    var target = currentTarget();
    add("actions", "view", state.view === "grid" ? t("cmdViewTable") : t("cmdViewGrid"), {
      icon: state.view === "grid" ? "rows" : "grid",
      keywords: "view layout grid table thumbnails 视图 网格 表格 切换",
      hint: "V",
      run: function () { setView(state.view === "grid" ? "table" : "grid"); },
    });
    add("actions", "refresh", t("cmdRefresh"), { icon: "refresh", keywords: "reload update 刷新", hint: "R", run: function () { refresh(true); } });
    add("actions", "search", t("cmdFocusSearch"), { icon: "search", keywords: "find 搜索 查找", hint: "/", run: focusSearch });
    if (Lib.hasActiveFilters(state.filters)) add("actions", "clear", t("cmdClear"), { icon: "close", keywords: "reset filters 清除 重置 筛选", run: clearFilters });
    add("actions", "keys", t("cmdShortcuts"), { icon: "keyboard", keywords: "help keyboard shortcuts 帮助 快捷键", hint: "?", run: openShortcuts });
    if (target) {
      add("actions", "look", t("cmdQuickLook"), { icon: "eye", keywords: "preview quick look 预览", hint: "Space", run: function () { openQuickLook(target.id); } });
      add("actions", "task", t("cmdOpenTask"), { icon: "task", keywords: "source task 来源 任务", hint: "O", run: function () { openSourceTask(target); } });
      add("actions", "save", t("cmdSave"), { icon: "book", keywords: "knowledge import 知识库 保存", hint: "S", run: function () { requestSaveToKnowledge(target); } });
      add("actions", "download", t("cmdDownload"), { icon: "download", keywords: "save file 下载", hint: "D", run: function () { downloadArtifact(target); } });
      add("actions", "reveal", t("cmdReveal"), { icon: "folder", keywords: "folder directory explorer 打开 目录 文件夹", run: function () { revealArtifact(target); } });
    }
    if (state.filters.kind) add("filters", "kind-all", t("cmdKindAll"), { icon: "filter", keywords: "type all 类型 全部", run: function () { updateFilters({ kind: "" }); } });
    Lib.KINDS.forEach(function (kind) {
      if (kind === state.filters.kind) return;
      add("filters", "kind-" + kind, t("cmdKind", { kind: kindName(kind) }), { icon: kind, keywords: "type filter " + kind + " 类型 筛选", run: function () { updateFilters({ kind: kind }); } });
    });
    SINCE_VALUES.forEach(function (value) {
      if (value === state.filters.since) return;
      add("filters", "since-" + value, t("cmdSince", { value: sinceName(value) }), { icon: "history", keywords: "time date since 时间 日期", run: function () { updateFilters({ since: value }); } });
    });
    state.sources.slice(0, 20).forEach(function (source) {
      if (String(source.taskId) === String(state.filters.taskId)) return;
      add("filters", "source-" + source.taskId, t("cmdSource", { id: source.taskId, title: source.title ? " \u00b7 " + source.title : "" }), {
        icon: "task",
        keywords: "source task 来源 任务 " + (source.source || ""),
        run: function () { updateFilters({ taskId: String(source.taskId) }); },
      });
    });
    var trimmed = String(query || "").trim();
    orderedItems().slice(0, trimmed ? 400 : 5).forEach(function (item) {
      add("files", "file-" + item.id, item.filename || item.path || "", {
        icon: item.kind || "other",
        keywords: (item.path || "") + " " + (item.title || ""),
        hint: t("cmdFileHint", { id: item.taskId }),
        run: function () { selectItem(item.id, { focusInspector: true }); },
      });
    });
    var ranked = Lib.rankCommands(items, trimmed).slice(0, 50);
    if (trimmed) {
      var searchItem = {
        group: "actions",
        id: "server-search",
        title: t("cmdSearch", { q: trimmed }),
        hint: "",
        icon: "search",
        run: function () { window.clearTimeout(searchTimer); updateFilters({ search: trimmed }); },
      };
      ranked.push(searchItem);
    }
    // Rendered grouped, so the selection index must follow the displayed order.
    return Lib.orderByGroup(ranked, ["actions", "filters", "files"]);
  }

  function openPalette() {
    var query = "";
    var selected = 0;
    var shown = [];
    var listNode = null;
    var inputNode = null;
    var groupTitles = { actions: "palGroupActions", filters: "palGroupFilters", files: "palGroupFiles" };

    function runItem(item) {
      if (!item) return;
      closeOverlay();
      if (item.run) item.run();
    }

    function paint() {
      shown = paletteItems(query);
      if (selected >= shown.length) selected = Math.max(0, shown.length - 1);
      clear(listNode);
      if (shown.length === 0) {
        listNode.appendChild(el("div", { className: "pal-empty", text: t("paletteEmpty") }));
        inputNode.removeAttribute("aria-activedescendant");
        return;
      }
      var order = ["actions", "filters", "files"];
      order.forEach(function (group) {
        var entries = [];
        shown.forEach(function (item, index) { if (item.group === group) entries.push([item, index]); });
        if (entries.length === 0) return;
        var box = el("div", { className: "pal-group", role: "group", "aria-label": t(groupTitles[group]) }, [
          el("div", { className: "pal-gh", "aria-hidden": "true", text: t(groupTitles[group]) }),
        ]);
        entries.forEach(function (entry) {
          var item = entry[0];
          var index = entry[1];
          box.appendChild(el("div", {
            className: "pal-opt",
            id: "pal-opt-" + index,
            role: "option",
            "aria-selected": index === selected ? "true" : "false",
            onClick: function () { runItem(item); },
          }, [
            ic(item.icon),
            el("span", { className: "pal-title", text: item.title }),
            item.hint ? el("span", { className: "pal-hint", text: item.hint }) : null,
          ]));
        });
        listNode.appendChild(box);
      });
      inputNode.setAttribute("aria-activedescendant", "pal-opt-" + selected);
      var active = listNode.querySelector('[aria-selected="true"]');
      if (active) active.scrollIntoView({ block: "nearest" });
    }

    openOverlay({
      kind: "palette",
      label: function () { return t("paletteLabel"); },
      render: function (dialog) {
        inputNode = el("input", {
          className: "pal-input",
          type: "text",
          role: "combobox",
          "aria-expanded": "true",
          "aria-controls": "pal-list",
          "aria-autocomplete": "list",
          "aria-label": t("paletteLabel"),
          placeholder: t("palettePlaceholder"),
          autocomplete: "off",
          spellcheck: "false",
          value: query,
        });
        listNode = el("div", { className: "pal-list", id: "pal-list", role: "listbox", "aria-label": t("paletteLabel") });
        inputNode.addEventListener("input", function () {
          query = inputNode.value;
          selected = 0;
          paint();
        });
        inputNode.addEventListener("keydown", function (event) {
          if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            event.preventDefault();
            selected = Lib.cycleIndex(selected, event.key === "ArrowDown" ? 1 : -1, shown.length);
            if (selected < 0) selected = 0;
            paint();
          } else if (event.key === "Enter") {
            event.preventDefault();
            runItem(shown[selected]);
          }
        });
        dialog.appendChild(inputNode);
        dialog.appendChild(listNode);
        paint();
      },
      initialFocus: function () { inputNode.focus(); },
    });
  }

  /* ------------------------------------------------------- shortcuts sheet -- */

  function openShortcuts() {
    var mod = isMac() ? "\u2318" : "Ctrl";
    var groups = [
      [t("scGroupBrowse"), [
        [["\u2191", "\u2193", "\u2190", "\u2192"], t("scMove")],
        [["Home", "End"], t("scHomeEnd")],
        [["Enter"], t("scOpen")],
        [["Space"], t("scLook")],
        [["\u2190", "\u2192"], t("scLookNav")],
        [["Esc"], t("scEsc")],
      ]],
      [t("scGroupAct"), [
        [["O"], t("scTask")],
        [["S"], t("scSave")],
        [["D"], t("scDownload")],
      ]],
      [t("scGroupGlobal"), [
        [["/"], t("scSearch")],
        [[mod, "K"], t("scPalette")],
        [["1", "\u2013", "8"], t("scFacet")],
        [["V"], t("scView")],
        [["R"], t("scRefresh")],
        [["?"], t("scHelp")],
      ]],
    ];
    var closeButton = null;
    openOverlay({
      kind: "shortcuts",
      label: function () { return t("shortcutsLabel"); },
      render: function (dialog) {
        closeButton = el("button", { type: "button", className: "btn btn-icon", "aria-label": t("qlClose"), title: t("qlClose"), onClick: function () { closeOverlay(); } }, [ic("close")]);
        dialog.appendChild(el("div", { className: "dlg-head" }, [
          el("div", { className: "dlg-title" }, [el("span", { className: "tile" }, [ic("keyboard")]), el("h2", { className: "dlg-name", text: t("shortcutsLabel") })]),
          closeButton,
        ]));
        var body = el("div", { className: "sc-body" });
        groups.forEach(function (group) {
          var box = el("div", { className: "sc-group" }, [el("h3", { text: group[0] })]);
          group[1].forEach(function (row) {
            box.appendChild(el("div", { className: "sc-row" }, [
              el("span", { text: row[1] }),
              el("span", { className: "sc-keys" }, row[0].map(function (key) { return el("kbd", { text: key }); })),
            ]));
          });
          body.appendChild(box);
        });
        dialog.appendChild(body);
      },
      initialFocus: function () { closeButton.focus(); },
    });
  }

  /* --------------------------------------------------------------- popovers -- */

  function closePopover(restore) {
    if (!popover) return;
    var current = popover;
    popover = null;
    current.node.remove();
    current.anchor.setAttribute("aria-expanded", "false");
    if (restore) current.anchor.focus();
  }

  function openPopover(kind) {
    closePopover(false);
    var anchor = byId(kind === "filters" ? "filters-btn" : "menu-btn");
    var node = kind === "filters" ? buildFiltersPopover() : buildMenuPopover();
    byId("bar").appendChild(node);
    anchor.setAttribute("aria-expanded", "true");
    popover = { kind: kind, node: node, anchor: anchor };
    var first = node.querySelector("input:checked, button:not([disabled]), input");
    if (first) first.focus();
  }

  function togglePopover(kind) {
    if (popover && popover.kind === kind) closePopover(true);
    else openPopover(kind);
  }

  function radioRow(group, value, label, checked, onChange) {
    var input = el("input", { type: "radio", name: group, value: value, checked: checked, onChange: onChange });
    return el("label", { className: "radio" }, [input, el("span", { text: label })]);
  }

  function fillSourceList(container) {
    clear(container);
    container.appendChild(radioRow("source", "", t("sourceAll"), !state.filters.taskId, function () { updateFilters({ taskId: "" }); }));
    state.sources.forEach(function (source) {
      var label = t("sourceTask", { id: source.taskId }) + (source.title ? " \u00b7 " + source.title : "");
      container.appendChild(radioRow("source", String(source.taskId), label, String(source.taskId) === String(state.filters.taskId), function () {
        updateFilters({ taskId: String(source.taskId) });
      }));
    });
  }

  function refreshSourceList() {
    var container = popover && popover.node.querySelector("#src-list");
    if (!container) return;
    var focused = container.contains(document.activeElement) ? document.activeElement.value : null;
    fillSourceList(container);
    if (focused !== null) {
      var again = container.querySelector('input[value="' + String(focused).replace(/[^0-9]/g, "") + '"]');
      if (again) again.focus();
    }
  }

  function buildFiltersPopover() {
    var timeSet = el("fieldset", {}, [el("legend", { text: t("filterTime") })]);
    SINCE_VALUES.forEach(function (value) {
      timeSet.appendChild(radioRow("since", value, sinceName(value), state.filters.since === value, function () { updateFilters({ since: value }); }));
    });
    var sourceList = el("div", { className: "radio-list", id: "src-list" });
    fillSourceList(sourceList);
    var sourceSet = el("fieldset", {}, [el("legend", { text: t("filterSource") }), sourceList]);
    var clearButton = el("button", {
      type: "button",
      className: "btn",
      text: t("filterClear"),
      onClick: function () {
        if (Lib.moreFilterCount(state.filters)) updateFilters({ since: "", taskId: "" });
        closePopover(true);
      },
    });
    return el("div", { className: "pop", role: "dialog", "aria-label": t("filtersTitle") }, [
      el("div", { className: "pop-body" }, [timeSet, sourceSet]),
      el("div", { className: "pop-foot" }, [
        clearButton,
        el("button", { type: "button", className: "btn btn-primary", text: t("filterDone"), onClick: function () { closePopover(true); } }),
      ]),
    ]);
  }

  function buildMenuPopover() {
    var mod = isMac() ? "\u2318K" : "Ctrl K";
    function item(iconName, label, hint, handler, disabled) {
      return el("button", {
        type: "button",
        className: "menu-item",
        role: "menuitem",
        disabled: disabled,
        onClick: function () {
          closePopover(false);
          handler();
        },
      }, [ic(iconName), el("span", { text: label }), hint ? el("kbd", { text: hint }) : null]);
    }
    var node = el("div", { className: "pop menu", role: "menu", "aria-label": t("menuLabel") }, [
      item("refresh", t("menuRefresh"), "R", function () { refresh(true); }),
      item("command", t("menuPalette"), mod, openPalette),
      item("keyboard", t("menuShortcuts"), "?", openShortcuts),
      item("close", t("menuClear"), "", clearFilters, !Lib.hasActiveFilters(state.filters)),
    ]);
    node.addEventListener("keydown", function (event) {
      var items = Array.prototype.slice.call(node.querySelectorAll(".menu-item:not([disabled])"));
      var index = items.indexOf(document.activeElement);
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        var next = Lib.cycleIndex(index < 0 ? 0 : index, event.key === "ArrowDown" ? 1 : -1, items.length);
        if (next >= 0) items[next].focus();
      } else if (event.key === "Home" || event.key === "End") {
        event.preventDefault();
        if (items.length) items[event.key === "Home" ? 0 : items.length - 1].focus();
      }
    });
    return node;
  }

  /* ------------------------------------------------------------- keyboard -- */

  function onContentKeydown(event) {
    var node = event.target.closest ? event.target.closest(".opt") : null;
    if (!node) return;
    var id = node.getAttribute("data-id");
    if (event.key === "Enter") {
      event.preventDefault();
      selectItem(id, { focusInspector: true });
      return;
    }
    if (event.key === " " || event.key === "Spacebar") {
      event.preventDefault();
      openQuickLook(id);
      return;
    }
    if (event.key === "Escape") {
      if (state.inspectorOpen) {
        event.preventDefault();
        closeInspector(true);
      }
      return;
    }
    if (event.altKey || event.metaKey || (event.ctrlKey && event.key !== "Home" && event.key !== "End")) return;
    var nodes = optionNodes();
    var index = nodes.indexOf(node);
    if (index < 0) return;
    var rects = nodes.map(function (item) {
      var box = item.getBoundingClientRect();
      return { left: box.left, top: box.top, width: box.width, height: box.height };
    });
    var scroller = byId("scroller");
    var rows = Math.max(1, Math.floor(scroller.clientHeight / Math.max(1, rects[index].height + 10)));
    var next = Lib.navigate(rects, index, event.key, { pageRows: rows });
    if (next === null || next < 0) return;
    event.preventDefault();
    if (next === index) {
      if (state.hasMore && (event.key === "ArrowDown" || event.key === "End" || event.key === "PageDown")) void loadMore();
      return;
    }
    var target = nodes[next];
    var targetId = target.getAttribute("data-id");
    setActive(targetId, { focus: true });
    if (state.inspectorOpen) scheduleInspect(targetId);
    if (state.hasMore && next >= nodes.length - 2) void loadMore();
  }

  function onContentClick(event) {
    var node = event.target.closest ? event.target.closest(".opt") : null;
    if (!node) return;
    var id = node.getAttribute("data-id");
    var coarse = window.matchMedia && window.matchMedia("(pointer: coarse)").matches;
    if (coarse && id) {
      // Touch: a single tap opens the preview instead of relying on Space/double-click.
      selectItem(id, {});
      openQuickLook(id);
      return;
    }
    selectItem(id, {});
  }

  function onContentDblClick(event) {
    var node = event.target.closest ? event.target.closest(".opt") : null;
    if (node) openQuickLook(node.getAttribute("data-id"));
  }

  function onSearchKeydown(event) {
    if (event.key === "Enter") {
      event.preventDefault();
      window.clearTimeout(searchTimer);
      updateFilters({ search: event.target.value.trim() });
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      if (optMap.size) focusActive();
    } else if (event.key === "Escape") {
      event.preventDefault();
      if (event.target.value) {
        event.target.value = "";
        window.clearTimeout(searchTimer);
        updateFilters({ search: "" });
      } else {
        event.target.blur();
        focusActive();
      }
    }
  }

  function onDocumentKeydown(event) {
    if (event.defaultPrevented) return;
    var mod = event.metaKey || event.ctrlKey;
    if (mod && !event.altKey && (event.key === "k" || event.key === "K")) {
      event.preventDefault();
      if (overlay && overlay.kind === "palette") closeOverlay();
      else openPalette();
      return;
    }
    if (overlay) return;
    if (event.key === "Escape") {
      if (popover) {
        event.preventDefault();
        closePopover(true);
      } else if (state.inspectorOpen) {
        event.preventDefault();
        closeInspector(true);
      }
      return;
    }
    if (mod || event.altKey || isTyping(event.target)) return;
    var target;
    switch (event.key) {
      case "/":
        event.preventDefault();
        focusSearch();
        break;
      case "?":
        event.preventDefault();
        openShortcuts();
        break;
      case "v":
      case "V":
        setView(state.view === "grid" ? "table" : "grid");
        break;
      case "r":
      case "R":
        refresh(true);
        break;
      case "o":
      case "O":
        target = currentTarget();
        if (target) openSourceTask(target);
        break;
      case "s":
      case "S":
        target = currentTarget();
        if (target) requestSaveToKnowledge(target);
        break;
      case "d":
      case "D":
        target = currentTarget();
        if (target) downloadArtifact(target);
        break;
      default:
        if (/^[1-8]$/.test(event.key)) {
          var kinds = [""].concat(Lib.KINDS);
          updateFilters({ kind: kinds[Number(event.key) - 1] });
        }
    }
  }

  /* ------------------------------------------------------------ host bridge -- */

  function handleFocusIntent(intent) {
    if (!intent || typeof intent !== "object") return;
    if (intent.kind === "task") {
      var id = Lib.buildQuery({ taskId: intent.id });
      if (id) focusTask(intent.id);
    } else if (intent.kind === "artifact" && intent.id) {
      selectItem(String(intent.id), { force: true });
    }
  }

  function onFocusOk() {
    state.focusFailures = 0;
    if (state.conn !== "live") {
      setConn("live");
      refresh(false);
    }
  }

  function onFocusFail() {
    state.focusFailures += 1;
    if (state.focusFailures >= 5) setConn("stale");
    else if (state.focusFailures >= 2) setConn("reconnecting");
  }

  function pollFocus() {
    if (!access || state.focusStopped) return;
    fetch(focusUrl + Lib.buildQuery({ after: state.focusSeq, wait: 20000 }), {
      method: "GET",
      headers: { "x-library-access": access },
      cache: "no-store",
    })
      .then(function (response) {
        if (!response.ok) throw new Error("focus poll failed");
        return response.json();
      })
      .then(function (data) {
        onFocusOk();
        var intent = data && data.intent;
        if (intent && typeof intent.seq === "number" && intent.seq > state.focusSeq) {
          state.focusSeq = intent.seq;
          try { handleFocusIntent(intent); } catch (error) { /* a bad intent must not stop the poll */ }
        }
      })
      .catch(onFocusFail)
      .finally(function () {
        if (state.focusStopped) return;
        window.setTimeout(pollFocus, Math.min(5000, 400 * Math.pow(2, Math.min(state.focusFailures, 4))));
      });
  }

  function applyActiveFlag(active) {
    var was = state.active;
    state.active = Boolean(active);
    if (state.active && !was && state.phase === "ready") refresh(false);
  }

  function onMessage(event) {
    if (!window.parent || window.parent === window || event.source !== window.parent) return;
    if (!state.parentOrigin && event.origin && event.origin !== "null") state.parentOrigin = event.origin;
    var data = event.data;
    if (!data || typeof data !== "object") return;
    if (data.type === "xgrass.tasksActive" || data.type === "xgrass.libraryActive") {
      if (state.parentOrigin && event.origin !== state.parentOrigin) return;
      applyActiveFlag(data.active);
      if (state.active && state.pendingTask) {
        var taskId = state.pendingTask;
        state.pendingTask = null;
        postOpenTask(taskId);
      }
      if (state.active && state.pendingKnowledge) {
        var payload = state.pendingKnowledge;
        state.pendingKnowledge = null;
        if (state.parentOrigin) {
          try { window.parent.postMessage(payload, state.parentOrigin); } catch (error) { /* ignore */ }
        }
      }
      return;
    }
    if (data.type === "xgrass.openLibraryTask") {
      if (state.parentOrigin && event.origin !== state.parentOrigin) return;
      var id = Number(data.taskId);
      if (Number.isSafeInteger(id) && id > 0) focusTask(id);
    }
  }

  function setupNativeBridge() {
    if (window.parent !== window) return;
    var bridge = window.xgrassTasksNative || window.xgrassLibraryNative;
    if (!bridge || typeof bridge.postMessage !== "function") return;
    try {
      bridge.onmessage = function (event) {
        var data = event && event.data;
        if (typeof data === "string") {
          try { data = JSON.parse(data); } catch (error) { return; }
        }
        if (!data || typeof data !== "object") return;
        if (data.type === "xgrass.tasksActive" || data.type === "xgrass.libraryActive") applyActiveFlag(data.active);
        if (data.type === "xgrass.openLibraryTask") {
          var nativeTaskId = Number(data.taskId);
          if (Number.isSafeInteger(nativeTaskId) && nativeTaskId > 0) focusTask(nativeTaskId);
        }
      };
      bridge.postMessage(JSON.stringify({ type: "xgrass.tasksReady" }));
    } catch (error) { /* ignore */ }
  }

  /* ----------------------------------------------------------------- theme -- */

  /** Re-render every visible string after the host locale changes (live, no reload). */
  function relocalize() {
    applyStatic();
    renderFacets();
    renderChips();
    renderList({ keepScroll: true });
    updateFooter();
    if (state.inspectorOpen) renderInspectorFrame();
    closePopover(false);
    relocalizeOverlay();
    clear(byId("toast-host"));
  }

  function startTheme() {
    if (!Theme) return;
    Theme.onChange(function (view) {
      if (view.locale === lang) return;
      lang = view.locale;
      relocalize();
    });
    Theme.start();
  }

  /* ------------------------------------------------------------------ init -- */

  function bindEvents() {
    byId("view-grid").addEventListener("click", function () { setView("grid"); });
    byId("view-table").addEventListener("click", function () { setView("table"); });
    byId("filters-btn").addEventListener("click", function () { togglePopover("filters"); });
    byId("menu-btn").addEventListener("click", function () { togglePopover("menu"); });
    var input = byId("search-input");
    input.addEventListener("input", function () {
      window.clearTimeout(searchTimer);
      searchTimer = window.setTimeout(function () { updateFilters({ search: input.value.trim() }); }, 220);
    });
    input.addEventListener("keydown", onSearchKeydown);
    var content = byId("content");
    content.addEventListener("keydown", onContentKeydown);
    content.addEventListener("click", onContentClick);
    content.addEventListener("dblclick", onContentDblClick);
    byId("scroller").addEventListener("scroll", function () {
      if (scrollFrame) return;
      scrollFrame = window.requestAnimationFrame(function () {
        scrollFrame = 0;
        if (!state.inspectorOpen || !state.stacked) state.layout = Lib.libraryWithScroll(state.layout, byId("scroller").scrollTop, 0);
        maybeFill();
      });
    }, { passive: true });
    byId("overlay-root").addEventListener("keydown", function (event) {
      if (!overlay) return;
      if (event.key === "Tab") {
        trapTab(event);
      } else if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        closeOverlay();
      } else if (overlay.spec.onKey) {
        overlay.spec.onKey(event);
      }
    });
    document.addEventListener("keydown", onDocumentKeydown);
    document.addEventListener("focusin", function (event) {
      if (overlay && !overlay.dialog.contains(event.target)) {
        overlay.dialog.focus();
        return;
      }
      if (popover && !popover.node.contains(event.target) && event.target !== popover.anchor) closePopover(false);
    });
    document.addEventListener("pointerdown", function (event) {
      if (popover && !popover.node.contains(event.target) && !popover.anchor.contains(event.target)) closePopover(false);
    });
    window.addEventListener("resize", function () {
      applyLayout();
      maybeFill();
    });
    window.addEventListener("orientationchange", applyLayout);
    window.addEventListener("message", onMessage);
    window.addEventListener("beforeunload", function () {
      state.focusStopped = true;
      disposeInspectorPreview();
      disposeLookPreview();
    });
  }

  function applyHostView() {
    var next = loadViewPref();
    if (next === state.view) return;
    state.view = next;
    syncViewButtons();
    renderList({ keepScroll: true });
  }

  function startHostState() {
    if (!HostState) return;
    HostState.start();
    HostState.onChange(function (keys) {
      if (keys.indexOf(VIEW_HOST_KEY) !== -1) applyHostView();
    });
    HostState.onStatus(function (status) {
      if (status === "error") toast(t("prefsSaveFailed"));
    });
    // Registered before the ready handler so a migrated value is already in the
    // mirror when the view is applied.
    HostState.migrateLegacy(LEGACY_PREFS);
    HostState.ready.then(applyHostView);
  }

  function init() {
    startHostState();
    startTheme();
    applyStatic();
    bindEvents();
    setupNativeBridge();
    applyLayout();
    renderFacets();
    renderChips();
    updateFooter();
    if (access) {
      try {
        var pending = window.localStorage.getItem("xgrass.libraryPendingTask");
        if (pending && /^[1-9][0-9]*$/.test(pending)) {
          window.localStorage.removeItem("xgrass.libraryPendingTask");
          state.filters.taskId = pending;
          syncFilterUi();
          announce(t("toastFiltered", { id: pending }));
        }
      } catch (error) { /* storage unavailable */ }
    }
    reload();
    pollFocus();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();

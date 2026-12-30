(function () {
  "use strict";

  var Lib = window.ScheduleLib;
  var I18n = window.ScheduleI18n;
  var Icons = window.ScheduleIcons;
  var Theme = window.XgrassTheme || null;
  var lang = Theme ? Theme.initialLocale()
    : ((navigator.language || "en").toLowerCase().indexOf("zh") === 0 ? "zh" : "en");

  function tr(key, params) { return I18n.t(lang, key, params); }

  var access = Lib.parseAccessHash(window.location.hash, "scheduleAccess");
  var apiBase = Lib.hostCapabilityBase(window.location.pathname, "schedule");
  var focusUrl = Lib.hostFocusPath(window.location.pathname);

  var state = {
    records: [],
    total: 0,
    shown: 0,
    loaded: false,
    loading: true,
    error: "",
    authInvalid: false,
    authMessage: "",
    statusFilter: "active",
    search: "",
    selectedId: null,
    manualOpen: false,
    detailTab: "rule",
    draft: null,
    draftBase: null,
    saving: false,
    pendingAction: null,
    actionError: "",
    deliveries: { id: null, loading: false, error: "", items: [], requestSeq: 0 },
    conn: "connecting",
    lastUpdated: 0,
    now: Date.now(),
    endedCount: 0,
    createMenuOpen: false,
    clearMenuOpen: false,
    rowMenuOpen: false,
    dialog: null,
    dialogBusy: false,
    dialogOpener: null,
    toastTimer: null,
    sseController: null,
    sseTimer: null,
    sseBackoff: 1000,
    sseStopped: false,
    staleTimer: null,
    focusController: null,
    focusTimer: null,
    focusStopped: false,
    focusAfter: 0,
    reloadTimer: null,
    inFlight: false,
    reloadDirty: false,
    unloaded: false,
    tickTimer: null,
    lastRowFocusId: null
  };

  function byId(id) { return document.getElementById(id); }

  function clearNode(node) {
    while (node && node.firstChild) node.removeChild(node.firstChild);
    return node;
  }

  function el(tag, attrs, children) {
    var node = document.createElement(tag);
    if (attrs) {
      Object.keys(attrs).forEach(function (key) {
        var value = attrs[key];
        if (value === undefined || value === null) return;
        if (key === "text") node.textContent = String(value);
        else if (key === "className") node.className = value;
        else if (key === "hidden") node.hidden = Boolean(value);
        else if (key === "disabled") node.disabled = Boolean(value);
        else if (key === "html") node.innerHTML = value;
        else node.setAttribute(key, String(value));
      });
    }
    (children || []).forEach(function (child) {
      if (child === null || child === undefined) return;
      node.appendChild(typeof child === "string" ? document.createTextNode(child) : child);
    });
    return node;
  }

  function iconSpan(name, extraClass) {
    var span = el("span", { className: "sc-ico" + (extraClass ? " " + extraClass : ""), "aria-hidden": "true" });
    span.innerHTML = Icons.svg(name);
    return span;
  }

  function iconButton(name, label, extraClass, id) {
    var button = el("button", {
      type: "button",
      className: "sc-btn sc-icon-btn" + (extraClass ? " " + extraClass : ""),
      "aria-label": label,
      title: label
    });
    if (id) button.id = id;
    button.appendChild(iconSpan(name));
    return button;
  }

  function systemZone() {
    try { return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC"; }
    catch (error) { return "UTC"; }
  }

  function recordById(id) {
    for (var i = 0; i < state.records.length; i += 1) {
      if (state.records[i].id === id) return state.records[i];
    }
    return null;
  }

  /* ------------------------------------------------------------- labels */

  function applyLabels() {
    document.title = tr("title");
    var title = byId("sc-title");
    if (title) title.textContent = tr("title");
    var newLabel = byId("sc-new-label");
    if (newLabel) newLabel.textContent = tr("new.action");
    var createGroup = byId("sc-create-group");
    if (createGroup) createGroup.setAttribute("aria-label", tr("host.create"));
    var newMore = byId("sc-new-more");
    if (newMore) newMore.setAttribute("aria-label", tr("host.createMethod"));
    var chatLabel = byId("sc-create-chat-label");
    if (chatLabel) chatLabel.textContent = tr("host.chatCreate");
    var manualLabel = byId("sc-create-manual-label");
    if (manualLabel) manualLabel.textContent = tr("host.manualCreate");
    var search = byId("sc-search");
    if (search) {
      search.setAttribute("aria-label", tr("search.label"));
      search.setAttribute("placeholder", tr("search.placeholder"));
    }
    var clear = byId("sc-search-clear");
    if (clear) clear.setAttribute("aria-label", tr("search.clear"));
    var moreBtn = byId("sc-more-btn");
    if (moreBtn) moreBtn.setAttribute("aria-label", tr("list.more"));
    var clearLabel = byId("sc-clear-ended-label");
    if (clearLabel) {
      clearLabel.textContent = state.pendingAction === "clear" ? tr("clear.pending") : tr("clear.action");
    }
    var chips = byId("sc-status-chips");
    if (chips) chips.setAttribute("aria-label", tr("statusFilter.label"));
    var list = byId("sc-list");
    if (list) list.setAttribute("aria-label", tr("list.label"));
    var scroll = byId("sc-page-scroll");
    if (scroll) scroll.setAttribute("aria-label", tr("title"));
  }

  function statusLabel(status) { return tr("status." + status); }

  function formatFrequency(record) {
    return Lib.formatFrequency(record, tr, lang, systemZone(), state.now);
  }

  function relativeText(ms) { return Lib.formatRelative(ms, state.now, tr); }

  /* ------------------------------------------------------------ transport */

  function readError(resp) {
    return resp.text().then(function (text) {
      var data = null;
      try { data = text ? JSON.parse(text) : null; } catch (error) { data = null; }
      return {
        status: resp.status,
        code: (data && data.code) || "HTTP_" + resp.status,
        message: (data && data.message) || resp.statusText || "Request failed"
      };
    });
  }

  function authPromptText() {
    if (state.authMessage) return state.authMessage;
    return access ? tr("auth.invalid") : tr("auth.missing");
  }

  function handleAuthInvalid() {
    state.authInvalid = true;
    state.loading = false;
    state.authMessage = access ? tr("auth.invalid") : tr("auth.missing");
    state.error = "";
    state.manualOpen = false;
    state.selectedId = null;
    state.draft = null;
    state.draftBase = null;
    state.saving = false;
    state.pendingAction = null;
    state.sseStopped = true;
    state.focusStopped = true;
    if (state.sseController) { try { state.sseController.abort(); } catch (error) { /* ignore */ } state.sseController = null; }
    if (state.focusController) { try { state.focusController.abort(); } catch (error) { /* ignore */ } state.focusController = null; }
    if (state.sseTimer !== null) { window.clearTimeout(state.sseTimer); state.sseTimer = null; }
    if (state.focusTimer !== null) { window.clearTimeout(state.focusTimer); state.focusTimer = null; }
    renderAll();
  }

  function requestReload(delay) {
    if (state.unloaded || state.authInvalid) return;
    if (state.reloadTimer !== null) window.clearTimeout(state.reloadTimer);
    state.reloadTimer = window.setTimeout(function () {
      state.reloadTimer = null;
      loadSchedules();
    }, delay == null ? 0 : delay);
  }

  function loadSchedules() {
    if (state.unloaded || state.authInvalid) return Promise.resolve();
    if (state.inFlight) { state.reloadDirty = true; return Promise.resolve(); }
    state.inFlight = true;
    var controller = new AbortController();
    return fetch(apiBase, {
      method: "GET",
      headers: { "x-schedule-access": access, "Cache-Control": "no-store" },
      cache: "no-store",
      signal: controller.signal
    })
      .then(function (resp) {
        if (resp.status === 401 || resp.status === 403) {
          var authError = new Error("auth");
          authError.authInvalid = true;
          throw authError;
        }
        if (!resp.ok) return readError(resp).then(function (error) { throw error; });
        return resp.json();
      })
      .then(function (data) {
        if (state.unloaded) return;
        state.records = Lib.normalizeRecords(data);
        state.total = typeof data.total === "number" ? data.total : state.records.length;
        state.loading = false;
        state.loaded = true;
        state.error = "";
        state.authInvalid = false;
        state.authMessage = "";
        state.lastUpdated = Date.now();
        renderDataViews(true);
      })
      .catch(function (error) {
        if (state.unloaded) return;
        if (error && error.name === "AbortError") return;
        if (error && (error.authInvalid || error.name === "AuthInvalid")) { handleAuthInvalid(); return; }
        state.loading = false;
        state.error = Lib.errorMessage(error);
        renderBanner();
        renderFooter();
      })
      .then(function () {
        state.inFlight = false;
        if (state.reloadDirty) {
          state.reloadDirty = false;
          requestReload(0);
        }
      });
  }

  function setConn(next) {
    if (state.conn === next) return;
    state.conn = next;
    renderBanner();
    renderFooter();
  }

  function markDropped() {
    if (state.conn === "live" || state.conn === "connecting") setConn("reconnecting");
    if (state.staleTimer === null) {
      state.staleTimer = window.setTimeout(function () {
        state.staleTimer = null;
        if (state.conn === "reconnecting") setConn("stale");
      }, 12000);
    }
  }

  function scheduleSseReconnect() {
    if (state.unloaded || state.sseStopped || state.authInvalid) return;
    if (state.sseTimer !== null) window.clearTimeout(state.sseTimer);
    var delay = state.sseBackoff;
    state.sseBackoff = Math.min(state.sseBackoff * 2, 30000);
    state.sseTimer = window.setTimeout(function () { state.sseTimer = null; connectSse(); }, delay);
  }

  function connectSse() {
    if (state.unloaded || state.sseStopped || state.authInvalid || !access) return;
    if (state.sseController) { try { state.sseController.abort(); } catch (error) { /* ignore */ } state.sseController = null; }
    var controller = new AbortController();
    state.sseController = controller;
    fetch(apiBase + "/events", {
      method: "GET",
      headers: { "x-schedule-access": access, "accept": "text/event-stream", "Cache-Control": "no-store" },
      cache: "no-store",
      signal: controller.signal
    })
      .then(function (resp) {
        if (resp.status === 401 || resp.status === 403) {
          var authError = new Error("auth");
          authError.authInvalid = true;
          throw authError;
        }
        if (!resp.ok) throw new Error("SSE HTTP " + resp.status);
        if (!resp.body || typeof resp.body.getReader !== "function") throw new Error("stream unavailable");
        state.sseBackoff = 1000;
        if (state.staleTimer !== null) { window.clearTimeout(state.staleTimer); state.staleTimer = null; }
        setConn("live");
        if (state.hasLoaded || state.loaded) requestReload(0);
        var reader = resp.body.getReader();
        var decoder = new TextDecoder("utf-8");
        var parser = Lib.createSseParser(function (event) {
          if (event.event === "ready" || event.event === "changed") requestReload(300);
        });
        function pump() {
          return reader.read().then(function (result) {
            if (result.done) { parser.push(decoder.decode()); parser.flush(); return; }
            parser.push(decoder.decode(result.value, { stream: true }));
            return pump();
          });
        }
        return pump();
      })
      .then(function () {
        if (state.sseController === controller) state.sseController = null;
        if (state.unloaded || state.sseStopped || state.authInvalid) return;
        markDropped();
        scheduleSseReconnect();
      })
      .catch(function (error) {
        if (state.sseController === controller) state.sseController = null;
        if (state.unloaded || state.sseStopped || state.authInvalid) return;
        if (error && error.name === "AbortError") return;
        if (error && (error.authInvalid || error.name === "AuthInvalid")) { handleAuthInvalid(); return; }
        markDropped();
        scheduleSseReconnect();
      });
  }

  function scheduleFocus(delay) {
    if (state.unloaded || state.focusStopped || state.authInvalid || !access) return;
    if (state.focusTimer !== null) window.clearTimeout(state.focusTimer);
    state.focusTimer = window.setTimeout(function () { state.focusTimer = null; pollFocus(); }, delay);
  }

  function handleFocusIntent(intent) {
    if (!intent || typeof intent !== "object") return;
    if (typeof intent.seq === "number" && intent.seq > state.focusAfter) state.focusAfter = intent.seq;
    if (intent.kind === "schedule" && typeof intent.id === "string" && intent.id) {
      revealSchedule(intent.id, 0);
    }
  }

  function revealSchedule(id, attempt) {
    if (state.unloaded) return;
    if (recordById(id)) {
      if (state.statusFilter !== "all" && Lib.statusOf(recordById(id)) !== state.statusFilter) {
        state.statusFilter = "all";
        state.search = "";
        var search = byId("sc-search");
        if (search) search.value = "";
      }
      selectRecord(id);
      return;
    }
    if (attempt >= 4) return;
    requestReload(0);
    window.setTimeout(function () { revealSchedule(id, attempt + 1); }, 700);
  }

  function pollFocus() {
    if (state.unloaded || state.focusStopped || state.authInvalid || !access) return;
    var controller = new AbortController();
    state.focusController = controller;
    var url = focusUrl + Lib.buildQuery({ after: state.focusAfter, wait: 20000 });
    fetch(url, {
      method: "GET",
      headers: { "x-schedule-access": access, "Cache-Control": "no-store" },
      cache: "no-store",
      signal: controller.signal
    })
      .then(function (resp) {
        if (resp.status === 401 || resp.status === 403) {
          var authError = new Error("auth");
          authError.authInvalid = true;
          throw authError;
        }
        if (!resp.ok) throw new Error("focus poll failed");
        return resp.json();
      })
      .then(function (data) {
        if (state.focusController === controller) state.focusController = null;
        if (state.unloaded) return;
        if (data && data.intent) handleFocusIntent(data.intent);
        scheduleFocus(0);
      })
      .catch(function (error) {
        if (state.focusController === controller) state.focusController = null;
        if (state.unloaded || state.focusStopped || state.authInvalid) return;
        if (error && error.name === "AbortError") return;
        if (error && (error.authInvalid || error.name === "AuthInvalid")) { handleAuthInvalid(); return; }
        scheduleFocus(1000);
      });
  }

  function retryLoad() {
    if (state.authInvalid) return;
    state.error = "";
    if (!state.loaded) state.loading = true;
    renderBanner();
    requestReload(0);
  }

  /* ------------------------------------------------------------------ toast */

  function showToast(message) {
    var toast = byId("sc-toast");
    if (!toast) return;
    toast.textContent = message;
    toast.hidden = false;
    if (state.toastTimer !== null) window.clearTimeout(state.toastTimer);
    state.toastTimer = window.setTimeout(function () {
      state.toastTimer = null;
      toast.hidden = true;
    }, 2800);
  }

  function announce(message) {
    var live = byId("sc-live");
    if (!live) return;
    live.textContent = "";
    window.setTimeout(function () { live.textContent = message; }, 30);
  }

  /* --------------------------------------------------------------- actions */

  function askLead(text) {
    if (!access) { handleAuthInvalid(); return; }
    fetch(apiBase + "/ask", {
      method: "POST",
      headers: { "x-schedule-access": access, "content-type": "application/json", "Cache-Control": "no-store" },
      cache: "no-store",
      body: JSON.stringify({ text: text })
    })
      .then(function (resp) {
        if (resp.status === 401 || resp.status === 403) {
          var authError = new Error("auth");
          authError.authInvalid = true;
          throw authError;
        }
        if (!resp.ok) return readError(resp).then(function (error) { throw error; });
        return resp.json();
      })
      .then(function () {
        showToast(tr("ask.sent"));
        announce(tr("ask.sent"));
      })
      .catch(function (error) {
        if (error && (error.authInvalid || error.name === "AuthInvalid")) { handleAuthInvalid(); return; }
        showToast(tr("ask.error"));
        announce(tr("ask.error"));
      });
  }

  function replaceRecord(record) {
    var found = false;
    var list = state.records.map(function (item) {
      if (item.id === record.id) { found = true; return record; }
      return item;
    });
    if (!found) list.push(record);
    state.records = list;
    state.total = list.length;
  }

  function mapActionError(code, fallbackKey) {
    if (code === "not_future") return "host.notFuture";
    if (code === "invalid_rule") return "host.invalidRule";
    return fallbackKey;
  }

  /* ------------------------------------------------------------- draft/model */

  function cloneDraft(draft) {
    return {
      title: String(draft.title || ""),
      prompt: String(draft.prompt || ""),
      frequency: draft.frequency,
      interval: String(draft.interval == null ? "1" : draft.interval),
      start: draft.start,
      timeZone: draft.timeZone,
      rrule: String(draft.rrule || ""),
      weekdays: Array.isArray(draft.weekdays) ? draft.weekdays.slice() : [],
      monthDay: Number(draft.monthDay),
      dailyTime: draft.dailyTime
    };
  }

  function newDraft() {
    var timing = Lib.defaultTiming();
    timing.title = "";
    timing.prompt = "";
    return cloneDraft(timing);
  }

  function draftFromRecord(record) {
    var timing = Lib.timingFromRecord(record);
    timing.title = record.title || "";
    timing.prompt = record.prompt || "";
    return cloneDraft(timing);
  }

  function timingComparable(draft) {
    return JSON.stringify({
      frequency: draft.frequency,
      interval: String(draft.interval),
      start: draft.start,
      timeZone: draft.timeZone,
      rrule: draft.frequency === "advanced" ? draft.rrule : "",
      weekdays: Array.isArray(draft.weekdays) ? draft.weekdays.slice().sort(function (a, b) { return a - b; }) : [],
      monthDay: Number(draft.monthDay),
      dailyTime: draft.dailyTime
    });
  }

  function isDirty() {
    if (!state.draft || !state.draftBase) return false;
    return JSON.stringify(draftComparable(state.draft)) !== JSON.stringify(draftComparable(state.draftBase));
  }

  function draftComparable(draft) {
    return {
      title: String(draft.title || ""),
      prompt: String(draft.prompt || ""),
      timing: timingComparable(draft)
    };
  }

  /* --------------------------------------------------------------- dialogs */

  function openDialog(config) {
    var dialog = byId("sc-dialog");
    if (!dialog) return;
    state.dialog = config;
    state.dialogBusy = false;
    state.dialogOpener = document.activeElement && document.activeElement.focus ? document.activeElement : null;
    clearNode(dialog);
    var title = el("h2", { id: "sc-dialog-title", className: "sc-dialog-title", text: config.title });
    var desc = el("p", { className: "sc-dialog-desc", text: config.description });
    var body = [title, desc];
    if (config.prompt) body.push(el("p", { className: "sc-dialog-prompt", text: config.prompt }));
    var cancel = el("button", {
      type: "button",
      className: "sc-btn",
      text: config.cancelLabel
    });
    cancel.addEventListener("click", function () { if (!state.dialogBusy) closeDialog(); });
    var confirm = el("button", {
      type: "button",
      className: "sc-btn " + (config.danger ? "sc-btn-danger" : "sc-btn-primary"),
      text: config.confirmLabel
    });
    confirm.id = "sc-dialog-confirm";
    confirm.addEventListener("click", function () {
      if (state.dialogBusy || !state.dialog || !state.dialog.onConfirm) return;
      state.dialogBusy = true;
      if (config.pendingLabel) confirm.textContent = config.pendingLabel;
      confirm.disabled = true;
      cancel.disabled = true;
      state.dialog.onConfirm();
    });
    var actions = el("div", { className: "sc-dialog-actions" }, [cancel, confirm]);
    dialog.appendChild(el("div", { className: "sc-dialog-body" }, body));

    function onClose() {
      var opener = state.dialogOpener;
      state.dialog = null;
      state.dialogBusy = false;
      state.dialogOpener = null;
      clearNode(dialog);
      if (opener && opener.isConnected && typeof opener.focus === "function") {
        opener.focus({ preventScroll: true });
      } else {
        var heading = byId("sc-title");
        if (heading) heading.focus({ preventScroll: true });
      }
    }
    function onCancel(event) {
      if (state.dialogBusy) event.preventDefault();
    }
    dialog.onclose = onClose;
    dialog.oncancel = onCancel;
    document.body.appendChild(dialog);
    dialog.appendChild(actions);
    if (typeof dialog.showModal === "function") dialog.showModal();
    else dialog.setAttribute("open", "");
    cancel.focus();
  }

  function setDialogBusy(done) {
    if (!done) return;
    var dialog = byId("sc-dialog");
    if (dialog && dialog.open) dialog.close();
  }

  function openDeleteDialog(record) {
    openDialog({
      kind: "delete",
      title: tr("delete.title"),
      description: tr("delete.description"),
      prompt: record.prompt,
      confirmLabel: tr("delete.confirm"),
      pendingLabel: tr("delete.pending"),
      cancelLabel: tr("delete.cancel"),
      danger: true,
      onConfirm: function () { confirmDeleteRecord(record.id); }
    });
  }

  function confirmDeleteRecord(id) {
    fetch(apiBase + "/" + encodeURIComponent(id), {
      method: "DELETE",
      headers: { "x-schedule-access": access, "Cache-Control": "no-store" },
      cache: "no-store"
    })
      .then(function (resp) {
        if (resp.status === 401 || resp.status === 403) {
          var authError = new Error("auth");
          authError.authInvalid = true;
          throw authError;
        }
        if (!resp.ok) return readError(resp).then(function (error) { throw error; });
        return resp.json();
      })
      .then(function () {
        state.records = state.records.filter(function (item) { return item.id !== id; });
        state.total = state.records.length;
        if (state.selectedId === id) closeDetail(false);
        setDialogBusy(true);
        showToast(tr("toast.deleted"));
        announce(tr("toast.deleted"));
        renderDataViews(true);
        requestReload(0);
      })
      .catch(function (error) {
        if (error && (error.authInvalid || error.name === "AuthInvalid")) { setDialogBusy(true); handleAuthInvalid(); return; }
        setDialogBusy(true);
        showToast(tr("toast.deleteFailed"));
        requestReload(0);
      });
  }

  function openClearDialog() {
    openDialog({
      kind: "clear",
      title: tr("clear.title", { count: state.endedCount }),
      description: tr("clear.description"),
      confirmLabel: tr("clear.confirm"),
      pendingLabel: tr("clear.pending"),
      cancelLabel: tr("delete.cancel"),
      danger: true,
      onConfirm: confirmClearEnded
    });
  }

  function confirmClearEnded() {
    fetch(apiBase + "/clear-ended", {
      method: "POST",
      headers: { "x-schedule-access": access, "content-type": "application/json", "Cache-Control": "no-store" },
      cache: "no-store",
      body: "{}"
    })
      .then(function (resp) {
        if (resp.status === 401 || resp.status === 403) {
          var authError = new Error("auth");
          authError.authInvalid = true;
          throw authError;
        }
        if (!resp.ok) return readError(resp).then(function (error) { throw error; });
        return resp.json();
      })
      .then(function (data) {
        var count = data && typeof data.deleted === "number" ? data.deleted : 0;
        setDialogBusy(true);
        var message = count === 0 ? tr("toast.clearedNone")
          : tr(count === 1 ? "toast.cleared.one" : "toast.cleared.other", { count: count });
        showToast(message);
        announce(message);
        requestReload(0);
      })
      .catch(function (error) {
        if (error && (error.authInvalid || error.name === "AuthInvalid")) { setDialogBusy(true); handleAuthInvalid(); return; }
        setDialogBusy(true);
        showToast(tr("toast.clearFailed"));
        requestReload(0);
      });
  }

  /* ---------------------------------------------------------------- menus */

  function closeMenus() {
    state.createMenuOpen = false;
    state.clearMenuOpen = false;
    state.rowMenuOpen = false;
    var createMenu = byId("sc-create-menu");
    if (createMenu) createMenu.hidden = true;
    var createMore = byId("sc-new-more");
    if (createMore) createMore.setAttribute("aria-expanded", "false");
    var moreMenu = byId("sc-more-menu");
    if (moreMenu) moreMenu.hidden = true;
    var moreBtn = byId("sc-more-btn");
    if (moreBtn) moreBtn.setAttribute("aria-expanded", "false");
    var detailMenu = byId("sc-detail-menu");
    if (detailMenu) detailMenu.hidden = true;
    var detailMore = byId("sc-detail-more-btn");
    if (detailMore) detailMore.setAttribute("aria-expanded", "false");
  }

  function toggleCreateMenu() {
    if (state.createMenuOpen) { closeMenus(); return; }
    closeMenus();
    state.createMenuOpen = true;
    var menu = byId("sc-create-menu");
    if (menu) menu.hidden = false;
    var btn = byId("sc-new-more");
    if (btn) btn.setAttribute("aria-expanded", "true");
    var first = menu && menu.querySelector(".sc-menu-item");
    if (first) first.focus();
  }

  function toggleClearMenu() {
    if (state.clearMenuOpen) { closeMenus(); return; }
    closeMenus();
    state.clearMenuOpen = true;
    var menu = byId("sc-more-menu");
    if (menu) menu.hidden = false;
    var btn = byId("sc-more-btn");
    if (btn) btn.setAttribute("aria-expanded", "true");
    var first = menu && menu.querySelector(".sc-menu-item");
    if (first) first.focus();
  }

  function toggleDetailMenu() {
    if (state.rowMenuOpen) { closeMenus(); return; }
    closeMenus();
    state.rowMenuOpen = true;
    var menu = byId("sc-detail-menu");
    if (menu) menu.hidden = false;
    var btn = byId("sc-detail-more-btn");
    if (btn) btn.setAttribute("aria-expanded", "true");
    var first = menu && menu.querySelector(".sc-menu-item:not(:disabled)");
    if (first) first.focus();
  }

  /* ------------------------------------------------------------- rendering */

  function renderAll() {
    applyLabels();
    renderChips();
    renderBanner();
    renderList();
    renderFooter();
    renderDetail();
  }

  function renderDataViews(forceDetailIfClean) {
    applyLabels();
    renderChips();
    renderBanner();
    renderList();
    renderFooter();
    if (state.manualOpen) return;
    if (state.selectedId) {
      var record = recordById(state.selectedId);
      if (!record) {
        closeDetail(false);
        return;
      }
      if (!isDirty() && state.draftBase) {
        var fresh = draftFromRecord(record);
        if (JSON.stringify(draftComparable(fresh)) !== JSON.stringify(draftComparable(state.draftBase))) {
          state.draftBase = cloneDraft(fresh);
          state.draft = cloneDraft(fresh);
          state.actionError = "";
          renderDetail();
          return;
        }
      }
      if (forceDetailIfClean && !isDirty()) renderDetail();
    } else {
      renderDetail();
    }
  }

  function renderChips() {
    var container = byId("sc-status-chips");
    if (!container) return;
    clearNode(container);
    container.setAttribute("aria-label", tr("statusFilter.label"));
    [
      { value: "active", label: tr("status.active") },
      { value: "paused", label: tr("status.paused") },
      { value: "ended", label: tr("status.ended") },
      { value: "all", label: tr("statusFilter.all") }
    ].forEach(function (item) {
      var button = el("button", {
        type: "button",
        className: "sc-chip" + (state.statusFilter === item.value ? " sc-chip-active" : ""),
        "aria-pressed": state.statusFilter === item.value ? "true" : "false",
        text: item.label
      });
      button.addEventListener("click", function () {
        if (state.statusFilter === item.value) return;
        state.statusFilter = item.value;
        renderChips();
        renderList();
        renderFooter();
        var activeChip = container.querySelector('[aria-pressed="true"]');
        if (activeChip) activeChip.focus();
      });
      container.appendChild(button);
    });
  }

  function renderBanner() {
    var banner = byId("sc-banner");
    if (!banner) return;
    clearNode(banner);
    if (state.authInvalid) {
      banner.hidden = false;
      banner.appendChild(el("p", { text: authPromptText() }));
      return;
    }
    if (state.error) {
      banner.hidden = false;
      banner.appendChild(el("p", { text: tr("list.error") }));
      var retry = el("button", { type: "button", className: "sc-btn sc-btn-ghost", text: tr("list.retry") });
      retry.addEventListener("click", retryLoad);
      banner.appendChild(retry);
      return;
    }
    if (state.conn === "reconnecting" || state.conn === "stale") {
      banner.hidden = false;
      banner.appendChild(el("p", { text: tr("banner.stale") }));
      return;
    }
    if (state.loading && !state.loaded) {
      banner.hidden = false;
      banner.appendChild(el("p", { text: tr("list.loading") }));
      return;
    }
    banner.hidden = true;
  }

  function emptyIllustration() {
    var wrap = el("div", { className: "sc-empty-mark", "aria-hidden": "true" });
    wrap.innerHTML = '<svg viewBox="0 0 96 96" focusable="false">' +
      '<rect class="sc-ill-bg" x="8" y="14" width="80" height="74" rx="16" />' +
      '<rect class="sc-ill-surface" x="16" y="22" width="64" height="58" rx="10" />' +
      '<rect class="sc-ill-detail" x="30" y="8" width="6" height="16" rx="3" />' +
      '<rect class="sc-ill-detail" x="60" y="8" width="6" height="16" rx="3" />' +
      '<circle class="sc-ill-ring" cx="48" cy="53" r="17" />' +
      '<path class="sc-ill-line" d="M48 42v12l8 5" />' +
      '<circle class="sc-ill-dot" cx="48" cy="53" r="2.6" />' +
      "</svg>";
    return wrap;
  }

  function emptyTitleKey() {
    if (state.search.trim() !== "") return "list.noMatches";
    if (state.statusFilter === "paused") return "list.emptyPaused";
    if (state.statusFilter === "ended") return "list.emptyInactive";
    if (state.statusFilter === "active") return "list.emptyActive";
    return "list.empty";
  }

  function emptyHintKey() {
    if (state.search.trim() !== "") return "empty.hintNoMatches";
    if (state.statusFilter === "paused") return "empty.hintPaused";
    if (state.statusFilter === "ended") return "empty.hintEnded";
    if (state.statusFilter === "active") return "empty.hintActive";
    return "empty.hintAll";
  }

  function renderList() {
    var listNode = byId("sc-list");
    var emptyNode = byId("sc-empty");
    var recsNode = byId("sc-recs");
    if (!listNode || !emptyNode || !recsNode) return;
    var previousFocusId = null;
    var active = document.activeElement;
    if (active && active.getAttribute) previousFocusId = active.getAttribute("data-row-id");

    state.endedCount = Lib.countEnded(state.records);
    var filtered = Lib.filterSchedules(state.records, state.statusFilter, state.search);
    state.shown = filtered.length;

    var searchClear = byId("sc-search-clear");
    if (searchClear) searchClear.hidden = state.search === "";
    var moreWrap = byId("sc-more-wrap");
    if (moreWrap) moreWrap.hidden = !(state.statusFilter !== "active" && state.endedCount > 0);

    clearNode(listNode);
    clearNode(emptyNode);
    clearNode(recsNode);
    emptyNode.hidden = true;
    recsNode.hidden = true;

    if (state.authInvalid) {
      listNode.setAttribute("aria-busy", "false");
      return;
    }
    if (!state.loaded) {
      listNode.setAttribute("aria-busy", state.loading ? "true" : "false");
      return;
    }
    listNode.setAttribute("aria-busy", "false");

    filtered.forEach(function (record) {
      var status = Lib.statusOf(record);
      var item = el("div", { role: "listitem" });
      var button = el("button", {
        type: "button",
        className: "sc-row" + (state.selectedId === record.id ? " sc-row-selected" : "") +
          (status !== "active" ? " sc-row-dim" : ""),
        "data-row-id": record.id,
        "aria-label": record.title,
        "aria-expanded": state.selectedId === record.id ? "true" : "false"
      });
      button.appendChild(iconSpan("clock", "sc-row-glyph"));
      var content = el("span", { className: "sc-row-content" });
      content.appendChild(el("span", { className: "sc-row-title", text: record.title }));
      var summary = el("span", { className: "sc-row-summary" });
      if (status !== "active") {
        summary.appendChild(el("span", { className: "sc-metadata", text: statusLabel(status) }));
      }
      summary.appendChild(el("span", { className: "sc-metadata", text: formatFrequency(record) }));
      if (status === "active" && record.nextAt != null) {
        var nextSpan = el("span", { className: "sc-metadata" });
        nextSpan.appendChild(document.createTextNode(tr("list.nextPrefix")));
        var time = el("time", {
          dateTime: new Date(Number(record.nextAt)).toISOString(),
          text: Lib.formatAbsolute(record.nextAt, lang)
        });
        nextSpan.appendChild(time);
        nextSpan.appendChild(document.createTextNode(" "));
        nextSpan.appendChild(el("span", { className: "sc-next-relative", text: relativeText(record.nextAt) }));
        summary.appendChild(nextSpan);
      }
      content.appendChild(summary);
      button.appendChild(content);
      button.addEventListener("click", function () { selectRecord(record.id); });
      item.appendChild(button);
      listNode.appendChild(item);
    });

    if (filtered.length === 0) {
      emptyNode.hidden = false;
      emptyNode.appendChild(emptyIllustration());
      emptyNode.appendChild(el("h2", { className: "sc-empty-title", text: tr(emptyTitleKey()) }));
      emptyNode.appendChild(el("p", { className: "sc-empty-hint", text: tr(emptyHintKey()) }));
      var action = el("button", { type: "button", className: "sc-btn", text: tr("empty.action") });
      action.addEventListener("click", openManual);
      emptyNode.appendChild(action);

      var showRecs = state.loaded && state.search.trim() === "" &&
        (state.statusFilter === "active" || state.statusFilter === "all");
      if (showRecs) {
        recsNode.hidden = false;
        recsNode.appendChild(el("h2", { className: "sc-recs-heading", text: tr("recommend.heading") }));
        var grid = el("ul", { className: "sc-recs-grid" });
        I18n.RECOMMENDATIONS.forEach(function (id) {
          var tile = el("button", {
            type: "button",
            className: "sc-rec",
            "aria-label": tr("recommend." + id + ".title")
          });
          var tileIcon = el("span", { className: "sc-rec-tile", "aria-hidden": "true" });
          tileIcon.appendChild(iconSpan("clock", "sc-rec-glyph"));
          tileIcon.appendChild(iconSpan("plus", "sc-rec-plus"));
          tile.appendChild(tileIcon);
          var recContent = el("span", { className: "sc-rec-content" });
          recContent.appendChild(el("span", { className: "sc-rec-title", text: tr("recommend." + id + ".title") }));
          recContent.appendChild(el("span", { className: "sc-rec-desc", text: tr("recommend." + id + ".description") }));
          var when = el("span", { className: "sc-rec-when" });
          when.appendChild(iconSpan("clock", "sc-rec-when-glyph"));
          when.appendChild(document.createTextNode(tr("recommend." + id + ".schedule")));
          recContent.appendChild(when);
          tile.appendChild(recContent);
          tile.addEventListener("click", function () { askLead(tr("recommend." + id + ".prompt")); });
          grid.appendChild(el("li", null, [tile]));
        });
        recsNode.appendChild(grid);
      }
    }

    if (previousFocusId && document.activeElement === document.body) {
      var rows = listNode.querySelectorAll("[data-row-id]");
      for (var i = 0; i < rows.length; i += 1) {
        if (rows[i].getAttribute("data-row-id") === previousFocusId) {
          rows[i].focus({ preventScroll: true });
          break;
        }
      }
    }
  }

  function renderFooter() {
    var conn = byId("sc-foot-conn");
    var count = byId("sc-foot-count");
    var time = byId("sc-foot-time");
    if (conn) {
      var label = state.conn === "live" ? tr("conn.live")
        : state.conn === "reconnecting" ? tr("conn.reconnecting")
          : state.conn === "stale" ? tr("conn.stale") : tr("conn.connecting");
      conn.className = "sc-foot-conn sc-conn-" + state.conn;
      conn.textContent = label;
    }
    if (count) count.textContent = tr("foot.count", { total: state.records.length, shown: state.shown });
    if (time) time.textContent = state.lastUpdated ? tr("foot.time", { time: Lib.formatClock(state.lastUpdated, lang) }) : "";
  }

  function formatZoneOption(zone) {
    var label = Lib.zoneLabel(zone, lang);
    var text = zone === label ? zone : zone + " — " + label;
    if (zone === systemZone()) text += tr("timing.zoneSystem");
    return text;
  }

  function markInvalidField(issue) {
    var map = {
      "rule.invalidTitle": "sc-f-title",
      "rule.incomplete": "sc-f-title",
      "rule.invalidInterval": "sc-f-interval",
      "rule.requiredWeekday": null,
      "rule.invalidMonthDay": "sc-f-monthday",
      "rule.invalidTime": "sc-f-time",
      "rule.invalid": "sc-f-rrule"
    };
    var fields = ["sc-f-title", "sc-f-prompt", "sc-f-interval", "sc-f-monthday", "sc-f-date", "sc-f-time", "sc-f-zone", "sc-f-rrule"];
    fields.forEach(function (id) {
      var node = byId(id);
      if (node) node.removeAttribute("aria-invalid");
    });
    if (issue === "rule.incomplete") {
      var title = byId("sc-f-title");
      var prompt = byId("sc-f-prompt");
      if (state.draft && !String(state.draft.title || "").trim() && title) title.setAttribute("aria-invalid", "true");
      if (state.draft && !String(state.draft.prompt || "").trim() && prompt) prompt.setAttribute("aria-invalid", "true");
      return;
    }
    var id = map[issue];
    if (id) {
      var node = byId(id);
      if (node) node.setAttribute("aria-invalid", "true");
    }
  }

  function showFormError(message, issue) {
    var box = byId("sc-form-error");
    if (!box) {
      showToast(message);
      announce(message);
      return;
    }
    box.textContent = message;
    box.hidden = false;
    if (issue) markInvalidField(issue);
    try { box.focus({ preventScroll: false }); } catch (error) { /* ignore */ }
  }

  function clearFormError() {
    var box = byId("sc-form-error");
    if (box) { box.hidden = true; box.textContent = ""; }
    ["sc-f-title", "sc-f-prompt", "sc-f-interval", "sc-f-monthday", "sc-f-date", "sc-f-time", "sc-f-zone", "sc-f-rrule"].forEach(function (id) {
      var node = byId(id);
      if (node) node.removeAttribute("aria-invalid");
    });
  }

  function syncFormState() {
    var dirty = isDirty();
    var busy = state.saving || state.pendingAction !== null;
    var fs = byId("sc-form");
    if (fs) fs.disabled = busy;
    var save = byId("sc-save");
    if (save) {
      save.disabled = busy || !dirty;
      save.textContent = state.saving
        ? tr(state.manualOpen ? "host.creating" : "rule.saving")
        : tr(state.manualOpen ? "host.create" : "rule.save");
    }
    var discard = byId("sc-discard");
    if (discard) discard.disabled = busy;
    var notice = byId("sc-save-notice");
    if (notice) notice.textContent = dirty ? tr("rule.unsaved") : "";
    var pauseBtn = byId("sc-pause-btn");
    if (pauseBtn) {
      var record = state.selectedId ? recordById(state.selectedId) : null;
      var status = record ? Lib.statusOf(record) : "ended";
      pauseBtn.disabled = state.saving || state.pendingAction !== null || dirty || status === "ended";
    }
    var detailMore = byId("sc-detail-more-btn");
    if (detailMore) detailMore.disabled = state.saving || state.pendingAction !== null;
    var closeBtn = byId("sc-detail-close-btn");
    if (closeBtn) closeBtn.disabled = state.saving || state.pendingAction !== null;
    var backBtn = byId("sc-detail-back-btn");
    if (backBtn) backBtn.disabled = state.saving || state.pendingAction !== null;
    var detail = byId("sc-detail");
    if (detail) detail.setAttribute("aria-busy", busy ? "true" : "false");
    var rrule = byId("sc-f-rrule");
    if (rrule) rrule.disabled = busy;
  }

  function renderDetail() {
    var detail = byId("sc-detail");
    var app = byId("sc-app");
    if (!detail || !app) return;
    var existing = state.selectedId ? recordById(state.selectedId) : null;
    if (state.selectedId && !existing) {
      closeDetail(false);
      return;
    }
    if (!state.manualOpen && !existing) {
      detail.hidden = true;
      clearNode(detail);
      app.classList.remove("sc-has-details");
      return;
    }
    detail.hidden = false;
    app.classList.add("sc-has-details");
    detail.setAttribute("aria-label", tr(state.manualOpen ? "host.createTitle" : "detail.label"));
    clearNode(detail);

    var status = existing ? Lib.statusOf(existing) : "active";
    var topBar = el("div", { className: "sc-detail-bar" + (state.manualOpen ? " sc-create-bar" : "") });

    if (state.manualOpen) {
      topBar.appendChild(el("h2", { className: "sc-detail-name sc-create-title", text: tr("host.createTitle") }));
    } else {
      var tabs = el("div", { className: "sc-tabs", role: "tablist", "aria-label": tr("detail.tabs") });
      ["rule", "records"].forEach(function (value) {
        var tab = el("button", {
          type: "button",
          role: "tab",
          id: "sc-tab-" + value,
          className: "sc-tab",
          "aria-selected": state.detailTab === value ? "true" : "false",
          "aria-controls": "sc-tab-panel",
          tabindex: state.detailTab === value ? "0" : "-1",
          text: tr(value === "rule" ? "detail.rule" : "detail.records")
        });
        tab.addEventListener("click", function () { setDetailTab(value); });
        tab.addEventListener("keydown", function (event) {
          if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
          if (["ArrowLeft", "ArrowRight", "Home", "End"].indexOf(event.key) === -1) return;
          event.preventDefault();
          var next = event.key === "Home" ? 0 : event.key === "End" ? 1 : (value === "rule" ? 1 : 0);
          setDetailTab(next === 0 ? "rule" : "records");
          var nextTab = byId("sc-tab-" + (next === 0 ? "rule" : "records"));
          if (nextTab) nextTab.focus();
        });
        tabs.appendChild(tab);
      });
      topBar.appendChild(tabs);
    }

    var actions = el("div", { className: "sc-detail-actions" });
    if (existing && !state.manualOpen) {
      var pauseLabel = tr(status === "active" ? "host.pause" : "host.resume");
      var pauseBtn = iconButton(status === "active" ? "pause" : "play", pauseLabel, "sc-detail-icon", "sc-pause-btn");
      pauseBtn.disabled = state.saving || state.pendingAction !== null || isDirty() || status === "ended";
      pauseBtn.addEventListener("click", function () { togglePause(existing); });
      actions.appendChild(pauseBtn);

      var moreWrap = el("div", { className: "sc-detail-more-wrap" });
      var moreBtn = iconButton("more", tr("detail.more"), "sc-detail-icon", "sc-detail-more-btn");
      moreBtn.setAttribute("aria-haspopup", "menu");
      moreBtn.setAttribute("aria-expanded", state.rowMenuOpen ? "true" : "false");
      moreBtn.setAttribute("aria-controls", "sc-detail-menu");
      moreBtn.disabled = state.saving || state.pendingAction !== null;
      moreBtn.addEventListener("click", function (event) { event.stopPropagation(); toggleDetailMenu(); });
      moreWrap.appendChild(moreBtn);
      var menu = el("div", { id: "sc-detail-menu", className: "sc-menu", role: "menu", hidden: !state.rowMenuOpen });
      var runItem = el("button", {
        type: "button",
        className: "sc-menu-item",
        role: "menuitem",
        text: tr("host.run"),
        disabled: state.saving || state.pendingAction !== null || isDirty()
      });
      runItem.addEventListener("click", function () { closeMenus(); runNow(existing); });
      menu.appendChild(runItem);
      var deleteItem = el("button", {
        type: "button",
        className: "sc-menu-item sc-menu-danger",
        role: "menuitem",
        text: tr("delete.action"),
        disabled: state.saving || state.pendingAction !== null
      });
      deleteItem.addEventListener("click", function () {
        closeMenus();
        openDeleteDialog(existing);
      });
      menu.appendChild(deleteItem);
      moreWrap.appendChild(menu);
      actions.appendChild(moreWrap);
    }
    if (state.manualOpen) {
      var closeCreate = iconButton("close", tr("host.closeCreate"), "sc-detail-icon sc-close-btn", "sc-detail-close-btn");
      closeCreate.disabled = state.saving;
      closeCreate.addEventListener("click", function () { if (!state.saving) closeDetail(true); });
      actions.appendChild(closeCreate);
      actions.appendChild(iconButton("back", tr("detail.back"), "sc-detail-icon sc-back-btn", "sc-detail-back-btn")).disabled = state.saving;
      var backManual = actions.lastChild;
      backManual.addEventListener("click", function () { if (!state.saving) closeDetail(true); });
    } else {
      var closeBtn = iconButton("close", tr("detail.close"), "sc-detail-icon sc-close-btn", "sc-detail-close-btn");
      closeBtn.disabled = state.saving || state.pendingAction !== null;
      closeBtn.addEventListener("click", function () { closeDetail(true); });
      actions.appendChild(closeBtn);
      var backBtn = iconButton("back", tr("detail.back"), "sc-detail-icon sc-back-btn", "sc-detail-back-btn");
      backBtn.disabled = state.saving || state.pendingAction !== null;
      backBtn.addEventListener("click", function () { closeDetail(true); });
      actions.appendChild(backBtn);
    }
    topBar.appendChild(actions);
    detail.appendChild(topBar);

    var tabBody = el("div", {
      id: "sc-tab-panel",
      className: "sc-detail-scroll" + (state.detailTab === "records" && !state.manualOpen ? " sc-detail-records" : ""),
      role: state.manualOpen ? null : "tabpanel",
      "aria-labelledby": state.manualOpen ? null : "sc-tab-" + state.detailTab,
      tabindex: state.manualOpen ? null : "0"
    });
    detail.appendChild(tabBody);

    if (state.detailTab === "records" && existing && !state.manualOpen) {
      var deliveries = el("div", { id: "sc-deliveries", className: "sc-deliveries" });
      tabBody.appendChild(deliveries);
      ensureDeliveries(existing.id);
      renderDeliveries();
      return;
    }

    var draft = state.draft || (existing ? draftFromRecord(existing) : newDraft());
    state.draft = draft;

    if (existing && !state.manualOpen) {
      var header = el("div", { className: "sc-detail-header" });
      header.appendChild(el("h2", { className: "sc-detail-name", text: existing.title }));
      tabBody.appendChild(header);
      var next = el("div", { className: "sc-next-run" });
      if (status === "active" && existing.nextAt != null) {
        next.appendChild(document.createTextNode(tr("detail.nextRun") + " "));
        next.appendChild(el("time", {
          dateTime: new Date(Number(existing.nextAt)).toISOString(),
          text: Lib.formatAbsolute(existing.nextAt, lang)
        }));
        next.appendChild(document.createTextNode(" "));
        next.appendChild(el("span", { id: "sc-detail-next-rel", className: "sc-next-relative", text: relativeText(existing.nextAt) }));
      } else {
        next.appendChild(document.createTextNode(statusLabel(status)));
      }
      tabBody.appendChild(next);
    }

    var errorBox = el("div", {
      id: "sc-form-error",
      className: "sc-form-error",
      role: "alert",
      tabindex: "-1",
      hidden: true,
      text: ""
    });
    tabBody.appendChild(errorBox);

    var form = el("fieldset", { id: "sc-form", className: "sc-form" });
    if (state.saving) form.disabled = true;
    form.appendChild(buildField(
      "sc-f-title",
      tr("detail.name"),
      "input",
      {
        type: "text",
        maxlength: "120",
        "aria-required": "true",
        placeholder: tr("detail.namePlaceholder"),
        value: draft.title
      },
      function (value) { state.draft.title = value; onDraftEdited(); }
    ));
    form.appendChild(buildField(
      "sc-f-prompt",
      tr("detail.instruction"),
      "textarea",
      {
        className: "sc-instruction",
        "aria-required": "true",
        placeholder: tr("detail.instructionPlaceholder"),
        rows: "4"
      },
      function (value) { state.draft.prompt = value; onDraftEdited(); },
      draft.prompt
    ));

    var ruleSection = el("section", { className: "sc-field", "aria-label": tr("rule.title") });
    ruleSection.appendChild(el("h3", { className: "sc-field-title", text: tr("rule.title") }));
    var rows = el("div", { className: "sc-rule-rows" });
    ruleSection.appendChild(rows);
    form.appendChild(ruleSection);

    var frequencyValue = Lib.frequencyValue(draft);
    var frequencyItems = [
      ["weekly", tr("rule.weekly")],
      ["weekdays", tr("rule.weekdays")],
      ["daily", tr("rule.daily")],
      ["hourly", tr("rule.everyHours")],
      ["minutely", tr("rule.everyMinutes")],
      ["monthly", tr("host.frequency.monthly")],
      ["once", tr("rule.once")],
      ["advanced", tr("host.frequency.advanced")]
    ];
    var repeatRow = el("div", { className: "sc-rule-row" });
    repeatRow.appendChild(el("label", { className: "sc-rule-label", for: "sc-f-frequency", text: tr("rule.repeat") }));
    var frequencySelect = el("select", { id: "sc-f-frequency", className: "sc-select" });
    frequencyItems.forEach(function (item) {
      var option = el("option", { value: item[0], text: item[1] });
      if (item[0] === frequencyValue) option.selected = true;
      frequencySelect.appendChild(option);
    });
    frequencySelect.addEventListener("change", function () { changeFrequency(frequencySelect.value); });
    repeatRow.appendChild(frequencySelect);
    rows.appendChild(repeatRow);

    if (draft.frequency !== "once" && draft.frequency !== "advanced") {
      rows.appendChild(buildStepperRow("interval", "sc-f-interval", tr("host.interval"), draft.interval, 1, null,
        tr("timing.intervalDecrease"), tr("timing.intervalIncrease"),
        function (value) { state.draft.interval = String(value); onDraftEdited(false); }));
    }

    if (draft.frequency === "weekly" || draft.frequency === "weekdays") {
      var weekdayRow = el("div", { className: "sc-rule-row sc-weekday-row" });
      weekdayRow.appendChild(el("span", { className: "sc-rule-label", text: tr("rule.weekday") }));
      var chips = el("div", { className: "sc-weekdays", role: "group", "aria-label": tr("rule.weekday") });
      for (var day = 1; day <= 7; day += 1) {
        (function (weekday) {
          var name = tr("frequency.weekday." + weekday);
          var pressed = draft.weekdays.indexOf(weekday) !== -1;
          var chip = el("button", {
            type: "button",
            className: "sc-weekday" + (pressed ? " sc-weekday-on" : ""),
            "aria-pressed": pressed ? "true" : "false",
            "aria-label": tr("rule.weekdayOption", { weekday: name }),
            text: name
          });
          chip.addEventListener("click", function () {
            if (draft.frequency === "weekdays") {
              draft.frequency = "weekly";
              draft.weekdays = [1, 2, 3, 4, 5];
            }
            var idx = draft.weekdays.indexOf(weekday);
            if (idx === -1) draft.weekdays.push(weekday);
            else draft.weekdays.splice(idx, 1);
            draft.weekdays.sort(function (a, b) { return a - b; });
            chip.setAttribute("aria-pressed", draft.weekdays.indexOf(weekday) !== -1 ? "true" : "false");
            chip.className = "sc-weekday" + (draft.weekdays.indexOf(weekday) !== -1 ? " sc-weekday-on" : "");
            var select = byId("sc-f-frequency");
            if (select) select.value = Lib.frequencyValue(draft);
            onDraftEdited();
          });
          chips.appendChild(chip);
        })(day);
      }
      weekdayRow.appendChild(chips);
      rows.appendChild(weekdayRow);
    }

    if (draft.frequency === "monthly") {
      rows.appendChild(buildStepperRow("monthday", "sc-f-monthday", tr("host.monthDay"), draft.monthDay, 1, 31,
        tr("timing.intervalDecrease"), tr("timing.intervalIncrease"),
        function (value) { state.draft.monthDay = Number(value); onDraftEdited(); }));
    }

    if (draft.frequency === "once") {
      var dateRow = el("div", { className: "sc-rule-row" });
      dateRow.appendChild(el("label", { className: "sc-rule-label", for: "sc-f-date", text: tr("timing.date") }));
      var dateInput = el("input", {
        id: "sc-f-date",
        type: "date",
        className: "sc-input sc-control-right",
        value: String(draft.start || "").slice(0, 10)
      });
      dateInput.addEventListener("change", function () {
        state.draft.start = dateInput.value + "T" + (String(state.draft.start || "00:00:00").slice(11) || "00:00:00");
        if (state.draft.start.length === 16) state.draft.start += ":00";
        onDraftEdited();
      });
      dateRow.appendChild(dateInput);
      rows.appendChild(dateRow);
    }

    if (draft.frequency !== "advanced" && draft.frequency !== "minutely" && draft.frequency !== "hourly") {
      var timeRow = el("div", { className: "sc-rule-row" });
      timeRow.appendChild(el("label", { className: "sc-rule-label", for: "sc-f-time", text: tr("timing.time") }));
      var timeValue = draft.frequency === "daily"
        ? String(draft.dailyTime || "09:00")
        : String(draft.start || "09:00:00").slice(11, 19);
      var timeInput = el("input", {
        id: "sc-f-time",
        type: "time",
        step: "1",
        className: "sc-input sc-control-right",
        value: timeValue
      });
      timeInput.addEventListener("change", function () {
        var value = timeInput.value || "09:00";
        if (draft.frequency === "daily") {
          state.draft.dailyTime = value.slice(0, 5);
        } else {
          var datePart = String(state.draft.start || "").slice(0, 10) || "1970-01-01";
          state.draft.start = datePart + "T" + (value.length === 5 ? value + ":00" : value);
        }
        onDraftEdited();
      });
      timeRow.appendChild(timeInput);
      rows.appendChild(timeRow);
    }

    if (draft.frequency !== "advanced") {
      var zoneRow = el("div", { className: "sc-rule-row" });
      zoneRow.appendChild(el("label", { className: "sc-rule-label", for: "sc-f-zone", text: tr("timing.zone") }));
      var zoneSelect = el("select", { id: "sc-f-zone", className: "sc-select sc-zone-select" });
      Lib.zoneChoices(draft.timeZone, systemZone()).forEach(function (zone) {
        var option = el("option", { value: zone, text: formatZoneOption(zone) });
        if (zone === draft.timeZone) option.selected = true;
        zoneSelect.appendChild(option);
      });
      zoneSelect.addEventListener("change", function () { state.draft.timeZone = zoneSelect.value; onDraftEdited(); });
      zoneRow.appendChild(zoneSelect);
      rows.appendChild(zoneRow);
    }

    if (draft.frequency === "advanced") {
      var customField = el("div", { className: "sc-field" });
      var customLabel = el("label", { className: "sc-field-label", for: "sc-f-rrule", text: tr("host.customRule") });
      customField.appendChild(customLabel);
      var textarea = el("textarea", {
        id: "sc-f-rrule",
        className: "sc-instruction sc-rrule",
        rows: "4",
        spellcheck: "false"
      });
      textarea.value = draft.rrule || "";
      textarea.addEventListener("input", function () { state.draft.rrule = textarea.value; onDraftEdited(); });
      customField.appendChild(textarea);
      tabBody.appendChild(form);
      tabBody.appendChild(customField);
    } else {
      tabBody.appendChild(form);
    }

    var footer = el("div", { className: "sc-save-footer" });
    footer.appendChild(el("span", { id: "sc-save-notice", className: "sc-save-notice", text: isDirty() ? tr("rule.unsaved") : "" }));
    var discard = el("button", {
      type: "button",
      id: "sc-discard",
      className: "sc-btn",
      text: tr(state.manualOpen ? "host.cancelCreate" : "rule.cancel")
    });
    discard.disabled = state.saving;
    discard.addEventListener("click", function () {
      if (state.saving) return;
      if (state.manualOpen) closeDetail(true);
      else if (state.draftBase) {
        state.draft = cloneDraft(state.draftBase);
        state.actionError = "";
        renderDetail();
      }
    });
    var save = el("button", {
      type: "button",
      id: "sc-save",
      className: "sc-btn sc-btn-primary",
      text: state.saving
        ? tr(state.manualOpen ? "host.creating" : "rule.saving")
        : tr(state.manualOpen ? "host.create" : "rule.save")
    });
    save.disabled = state.saving || !isDirty();
    save.addEventListener("click", saveDraft);
    footer.appendChild(discard);
    footer.appendChild(save);
    detail.appendChild(footer);

    if (state.actionError) {
      showFormError(tr(state.actionError), state.actionError === "rule.incomplete" ? "rule.incomplete" : null);
    } else {
      clearFormError();
    }
    syncFormState();
    Icons.hydrate(detail);
  }

  function buildField(id, labelText, tag, attrs, onValue, initialText) {
    var field = el("div", { className: "sc-field" });
    field.appendChild(el("label", { className: "sc-field-label", for: id, text: labelText }));
    var input = el(tag, attrs);
    input.id = id;
    if (tag === "textarea") input.value = initialText == null ? "" : initialText;
    else if (attrs && attrs.value !== undefined) input.value = attrs.value;
    input.addEventListener("input", function () { onValue(input.value); });
    field.appendChild(input);
    return field;
  }

  function buildStepperRow(name, inputId, labelText, value, min, max, decLabel, incLabel, onChange) {
    var row = el("div", { className: "sc-rule-row" });
    row.appendChild(el("label", { className: "sc-rule-label", for: inputId, text: labelText }));
    var stepper = el("div", { className: "sc-stepper" });
    var minus = el("button", {
      type: "button",
      className: "sc-stepper-btn",
      "aria-label": decLabel,
      text: "−"
    });
    var input = el("input", {
      id: inputId,
      type: "number",
      className: "sc-stepper-input",
      min: String(min),
      max: max == null ? "" : String(max),
      step: "1",
      inputmode: "numeric",
      value: String(value)
    });
    var plus = el("button", {
      type: "button",
      className: "sc-stepper-btn",
      "aria-label": incLabel,
      text: "+"
    });
    function apply(next) {
      var number = Number(next);
      if (!Number.isFinite(number)) return;
      number = Math.max(min, Math.round(number));
      if (max != null) number = Math.min(max, number);
      input.value = String(number);
      onChange(number);
    }
    minus.addEventListener("click", function () { apply((Number(input.value) || min) - 1); });
    plus.addEventListener("click", function () { apply((Number(input.value) || min) + 1); });
    input.addEventListener("input", function () {
      onChange(input.value === "" ? "" : Number(input.value));
    });
    input.addEventListener("blur", function () {
      if (input.value !== "" && Number.isFinite(Number(input.value))) {
        if (max != null && Number(input.value) > max) apply(input.value);
        else if (Number(input.value) < min) apply(Math.max(min, Number(input.value) || min));
      }
    });
    stepper.appendChild(minus);
    stepper.appendChild(input);
    stepper.appendChild(plus);
    row.appendChild(stepper);
    return row;
  }

  function onDraftEdited(full) {
    state.actionError = "";
    if (!full) {
      clearFormError();
      syncFormState();
      return;
    }
    clearFormError();
    syncFormState();
  }

  function changeFrequency(value) {
    var old = cloneDraft(state.draft);
    var frequency = value === "weekdays" ? "weekly" : value;
    var next = cloneDraft(old);
    next.frequency = frequency;
    if (value === "weekdays") {
      next.weekdays = [1, 2, 3, 4, 5];
      next.interval = "1";
    }
    if (frequency === "advanced") {
      next.rrule = Lib.rruleFromDraft(old, !state.selectedId);
    } else if (old.frequency === "advanced" && old.rrule && old.rrule.trim()) {
      var parsed = Lib.timingFromRecord({ rrule: old.rrule });
      if (parsed.frequency !== "advanced") {
        next.frequency = parsed.frequency;
        next.interval = parsed.interval;
        next.start = parsed.start;
        next.timeZone = parsed.timeZone;
        next.weekdays = parsed.weekdays.slice();
        next.monthDay = parsed.monthDay;
        next.dailyTime = parsed.dailyTime;
        next.rrule = "";
      }
    }
    state.draft = next;
    state.actionError = "";
    renderDetail();
    var select = byId("sc-f-frequency");
    if (select) select.focus();
  }

  function setDetailTab(tab) {
    if (state.detailTab === tab) return;
    if (state.saving || state.pendingAction !== null) return;
    state.detailTab = tab;
    state.actionError = "";
    closeMenus();
    renderDetail();
  }

  function openManual() {
    closeMenus();
    state.manualOpen = true;
    state.selectedId = null;
    state.detailTab = "rule";
    state.actionError = "";
    state.pendingAction = null;
    state.saving = false;
    var base = newDraft();
    state.draftBase = cloneDraft(base);
    state.draft = cloneDraft(base);
    renderList();
    renderFooter();
    renderDetail();
    var detail = byId("sc-detail");
    if (detail) detail.focus({ preventScroll: true });
  }

  function selectRecord(id) {
    if (state.selectedId === id && !state.manualOpen) {
      var current = byId("sc-detail");
      if (current) current.focus({ preventScroll: true });
      return;
    }
    if (state.saving || state.pendingAction !== null) return;
    var record = recordById(id);
    if (!record) return;
    closeMenus();
    state.manualOpen = false;
    state.selectedId = id;
    state.detailTab = "rule";
    state.actionError = "";
    state.rowMenuOpen = false;
    state.draftBase = draftFromRecord(record);
    state.draft = cloneDraft(state.draftBase);
    state.deliveries = { id: null, loading: false, error: "", items: [], requestSeq: state.deliveries.requestSeq + 1 };
    renderList();
    renderDetail();
    var detail = byId("sc-detail");
    if (detail) detail.focus({ preventScroll: true });
  }

  function closeDetail(restoreFocus) {
    if (state.saving) return;
    var closedId = state.selectedId;
    state.manualOpen = false;
    state.selectedId = null;
    state.draft = null;
    state.draftBase = null;
    state.actionError = "";
    state.rowMenuOpen = false;
    closeMenus();
    renderList();
    renderFooter();
    renderDetail();
    if (restoreFocus !== false) {
      var row = closedId ? document.querySelector('[data-row-id="' + closedId + '"]') : null;
      if (row && row.focus) row.focus({ preventScroll: true });
      else {
        var title = byId("sc-title");
        if (title) title.focus({ preventScroll: true });
      }
    }
  }

  function ensureDeliveries(id) {
    if (state.deliveries.id === id && !state.deliveries.loading && !state.deliveries.error) {
      return;
    }
    if (state.deliveries.id === id && state.deliveries.loading) return;
    var seq = state.deliveries.requestSeq + 1;
    state.deliveries = { id: id, loading: true, error: "", items: [], requestSeq: seq };
    fetch(apiBase + "/" + encodeURIComponent(id) + "/deliveries", {
      method: "GET",
      headers: { "x-schedule-access": access, "Cache-Control": "no-store" },
      cache: "no-store"
    })
      .then(function (resp) {
        if (resp.status === 401 || resp.status === 403) {
          var authError = new Error("auth");
          authError.authInvalid = true;
          throw authError;
        }
        if (!resp.ok) return readError(resp).then(function (error) { throw error; });
        return resp.json();
      })
      .then(function (data) {
        if (seq !== state.deliveries.requestSeq || state.deliveries.id !== id) return;
        state.deliveries.loading = false;
        state.deliveries.error = "";
        state.deliveries.items = data && Array.isArray(data.deliveries) ? data.deliveries : [];
        renderDeliveries();
      })
      .catch(function (error) {
        if (seq !== state.deliveries.requestSeq || state.deliveries.id !== id) return;
        if (error && (error.authInvalid || error.name === "AuthInvalid")) { handleAuthInvalid(); return; }
        state.deliveries.loading = false;
        state.deliveries.error = Lib.errorMessage(error);
        renderDeliveries();
      });
  }

  function renderDeliveries() {
    var container = byId("sc-deliveries");
    if (!container || state.detailTab !== "records") return;
    clearNode(container);
    if (state.deliveries.loading) {
      container.appendChild(el("div", { className: "sc-notice", role: "status" }, [el("p", { text: tr("delivery.loading") })]));
      return;
    }
    if (state.deliveries.error) {
      container.appendChild(el("div", { className: "sc-notice", role: "alert" }, [
        el("p", { text: tr("delivery.error") })
      ]));
      var retry = el("button", { type: "button", className: "sc-btn sc-btn-ghost", text: tr("delivery.retry") });
      retry.addEventListener("click", function () {
        state.deliveries = { id: null, loading: false, error: "", items: [], requestSeq: state.deliveries.requestSeq };
        ensureDeliveries(state.selectedId);
        renderDeliveries();
      });
      container.appendChild(retry);
      return;
    }
    if (!state.deliveries.items.length) {
      container.appendChild(el("div", { className: "sc-empty sc-empty-compact", role: "status" }, [
        el("h3", { className: "sc-empty-title", text: tr("delivery.empty") })
      ]));
    } else {
      var list = el("div", { className: "sc-delivery-list" });
      state.deliveries.items.forEach(function (item) {
        var row = el("div", { className: "sc-delivery" });
        row.appendChild(iconSpan("clock", "sc-delivery-glyph"));
        var body = el("div", { className: "sc-delivery-body" });
        var head = el("div", { className: "sc-delivery-head" });
        head.appendChild(el("span", { className: "sc-delivery-time", text: Lib.formatAbsolute(item.occurredAt, lang) }));
        head.appendChild(el("span", { className: "sc-delivery-source", text: tr("delivery.source." + (item.source || "scheduled")) }));
        body.appendChild(head);
        row.appendChild(body);
        list.appendChild(row);
      });
      container.appendChild(list);
    }
    var retention = el("div", { className: "sc-retention" });
    retention.appendChild(el("p", { className: "sc-retention-title", text: tr("delivery.retention") }));
    retention.appendChild(el("p", { text: tr("delivery.retentionBounds", { records: 50, days: 30 }) }));
    retention.appendChild(el("p", { text: tr("delivery.retentionExplanation") }));
    container.appendChild(retention);
  }

  /* --------------------------------------------------------------- mutations */

  function saveDraft() {
    if (state.saving || !state.draft) return;
    var draft = state.draft;
    var issue = Lib.validateDraft(draft);
    if (issue) {
      state.actionError = issue;
      showFormError(tr(issue), issue);
      syncFormState();
      return;
    }
    if (!isDirty()) return;
    var isNew = state.manualOpen;
    var body = {};
    if (isNew) {
      body = {
        title: draft.title.trim(),
        prompt: draft.prompt.trim(),
        rrule: Lib.rruleFromDraft(draft, true)
      };
    } else {
      var base = state.draftBase || {};
      if (String(draft.title).trim() !== String(base.title || "").trim()) body.title = draft.title.trim();
      if (String(draft.prompt).trim() !== String(base.prompt || "").trim()) body.prompt = draft.prompt.trim();
      if (timingComparable(draft) !== timingComparable(base)) {
        body.rrule = Lib.rruleFromDraft(draft, true);
      }
    }
    state.saving = true;
    state.actionError = "";
    clearFormError();
    syncFormState();
    var url = isNew ? apiBase : apiBase + "/" + encodeURIComponent(state.selectedId);
    fetch(url, {
      method: isNew ? "POST" : "PATCH",
      headers: { "x-schedule-access": access, "content-type": "application/json", "Cache-Control": "no-store" },
      cache: "no-store",
      body: JSON.stringify(body)
    })
      .then(function (resp) {
        if (resp.status === 401 || resp.status === 403) {
          var authError = new Error("auth");
          authError.authInvalid = true;
          throw authError;
        }
        if (!resp.ok) return readError(resp).then(function (error) { throw error; });
        return resp.json();
      })
      .then(function (record) {
        state.saving = false;
        replaceRecord(record);
        if (isNew) {
          state.search = "";
          state.statusFilter = "all";
          var searchInput = byId("sc-search");
          if (searchInput) searchInput.value = "";
        }
        state.manualOpen = false;
        state.selectedId = record.id;
        state.detailTab = "rule";
        state.actionError = "";
        state.draftBase = draftFromRecord(record);
        state.draft = cloneDraft(state.draftBase);
        renderDataViews(true);
        renderDetail();
        requestReload(0);
      })
      .catch(function (error) {
        state.saving = false;
        if (error && (error.authInvalid || error.name === "AuthInvalid")) { handleAuthInvalid(); return; }
        var code = error && error.code ? error.code : "";
        var key = isNew
          ? mapActionError(code, "host.createError")
          : mapActionError(code, "host.saveError");
        state.actionError = key;
        showFormError(tr(key), key.indexOf("rule.") === 0 ? key : null);
        syncFormState();
      });
  }

  function togglePause(record) {
    if (!record || state.saving || state.pendingAction !== null) return;
    var pause = Lib.statusOf(record) === "active";
    state.pendingAction = "pause";
    state.actionError = "";
    clearFormError();
    syncFormState();
    fetch(apiBase + "/" + encodeURIComponent(record.id), {
      method: "PATCH",
      headers: { "x-schedule-access": access, "content-type": "application/json", "Cache-Control": "no-store" },
      cache: "no-store",
      body: JSON.stringify({ paused: pause })
    })
      .then(function (resp) {
        if (resp.status === 401 || resp.status === 403) {
          var authError = new Error("auth");
          authError.authInvalid = true;
          throw authError;
        }
        if (!resp.ok) return readError(resp).then(function (error) { throw error; });
        return resp.json();
      })
      .then(function (updated) {
        state.pendingAction = null;
        replaceRecord(updated);
        if (state.selectedId === updated.id) {
          state.draftBase = draftFromRecord(updated);
          state.draft = cloneDraft(state.draftBase);
        }
        state.actionError = "";
        renderDataViews(true);
        renderDetail();
        requestReload(0);
      })
      .catch(function (error) {
        state.pendingAction = null;
        if (error && (error.authInvalid || error.name === "AuthInvalid")) { handleAuthInvalid(); return; }
        var key = mapActionError(error && error.code, "host.saveError");
        state.actionError = key;
        renderDetail();
        showFormError(tr(key), null);
      });
  }

  function runNow(record) {
    if (!record || state.saving || state.pendingAction !== null) return;
    state.pendingAction = "run";
    state.actionError = "";
    closeMenus();
    syncFormState();
    fetch(apiBase + "/" + encodeURIComponent(record.id) + "/run", {
      method: "POST",
      headers: { "x-schedule-access": access, "content-type": "application/json", "Cache-Control": "no-store" },
      cache: "no-store",
      body: "{}"
    })
      .then(function (resp) {
        if (resp.status === 401 || resp.status === 403) {
          var authError = new Error("auth");
          authError.authInvalid = true;
          throw authError;
        }
        if (!resp.ok) return readError(resp).then(function (error) { throw error; });
        return resp.json();
      })
      .then(function (data) {
        state.pendingAction = null;
        if (data && data.schedule) replaceRecord(data.schedule);
        renderDataViews(true);
        renderDetail();
        requestReload(0);
      })
      .catch(function (error) {
        state.pendingAction = null;
        if (error && (error.authInvalid || error.name === "AuthInvalid")) { handleAuthInvalid(); return; }
        showToast(tr("host.runError"));
        announce(tr("host.runError"));
        renderDetail();
      });
  }

  /* --------------------------------------------------------------- lifecycle */

  function updateDetailRelative() {
    var existing = state.selectedId ? recordById(state.selectedId) : null;
    var rel = byId("sc-detail-next-rel");
    if (existing && rel && existing.nextAt != null && Lib.statusOf(existing) === "active") {
      rel.textContent = relativeText(existing.nextAt);
    }
  }

  function tick() {
    if (state.unloaded) return;
    state.now = Date.now();
    renderList();
    renderFooter();
    updateDetailRelative();
  }

  function relocalize() {
    closeMenus();
    if (state.dialog) {
      var dialog = byId("sc-dialog");
      if (dialog && dialog.open) dialog.close();
    }
    renderAll();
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

  function cleanup() {
    if (state.unloaded) return;
    state.unloaded = true;
    if (state.reloadTimer !== null) { window.clearTimeout(state.reloadTimer); state.reloadTimer = null; }
    if (state.sseTimer !== null) { window.clearTimeout(state.sseTimer); state.sseTimer = null; }
    if (state.focusTimer !== null) { window.clearTimeout(state.focusTimer); state.focusTimer = null; }
    if (state.staleTimer !== null) { window.clearTimeout(state.staleTimer); state.staleTimer = null; }
    if (state.toastTimer !== null) { window.clearTimeout(state.toastTimer); state.toastTimer = null; }
    if (state.tickTimer !== null) { window.clearInterval(state.tickTimer); state.tickTimer = null; }
    if (state.sseController) { try { state.sseController.abort(); } catch (error) { /* ignore */ } }
    if (state.focusController) { try { state.focusController.abort(); } catch (error) { /* ignore */ } }
    state.sseController = null;
    state.focusController = null;
  }

  function onDocumentClick(event) {
    if (!event.target || !event.target.closest) { closeMenus(); return; }
    if (state.createMenuOpen && !event.target.closest(".sc-create-wrap")) closeMenus();
    if (state.clearMenuOpen && !event.target.closest("#sc-more-wrap")) closeMenus();
    if (state.rowMenuOpen && !event.target.closest(".sc-detail-more-wrap")) closeMenus();
  }

  function onDocumentKeydown(event) {
    if (event.key === "Enter" || event.key === " ") {
      var target = event.target;
      if (target && target.getAttribute && target.getAttribute("role") === "menuitem" && target.tagName === "BUTTON") {
        event.preventDefault();
        target.click();
      }
      return;
    }
    if (event.key !== "Escape" || event.defaultPrevented) return;
    var dialog = byId("sc-dialog");
    if (dialog && dialog.open) return;
    if (state.createMenuOpen || state.clearMenuOpen || state.rowMenuOpen) {
      closeMenus();
      event.preventDefault();
      return;
    }
    if (!state.manualOpen && !state.selectedId) return;
    if (state.saving || state.pendingAction !== null) return;
    event.preventDefault();
    closeDetail(true);
  }

  function init() {
    startTheme();
    Icons.hydrate(document);
    applyLabels();

    var newBtn = byId("sc-new");
    newBtn.addEventListener("click", function () { closeMenus(); askLead(tr("host.createPrompt")); });
    var newMore = byId("sc-new-more");
    newMore.addEventListener("click", function (event) { event.stopPropagation(); toggleCreateMenu(); });
    var createMenu = byId("sc-create-menu");
    createMenu.addEventListener("click", function (event) {
      var item = event.target.closest ? event.target.closest(".sc-menu-item") : null;
      if (!item) return;
      var action = item.getAttribute("data-action");
      closeMenus();
      if (action === "chat") askLead(tr("host.createPrompt"));
      else if (action === "manual") openManual();
    });
    var search = byId("sc-search");
    search.addEventListener("input", function () {
      state.search = search.value;
      renderList();
      renderFooter();
    });
    var searchClear = byId("sc-search-clear");
    searchClear.addEventListener("click", function () {
      state.search = "";
      search.value = "";
      renderList();
      renderFooter();
      search.focus();
    });
    var moreBtn = byId("sc-more-btn");
    moreBtn.addEventListener("click", function (event) { event.stopPropagation(); toggleClearMenu(); });
    var clearItem = byId("sc-clear-ended-item");
    clearItem.addEventListener("click", function () {
      if (state.pendingAction === "clear" || !state.loaded) return;
      closeMenus();
      openClearDialog();
    });

    document.addEventListener("click", onDocumentClick);
    document.addEventListener("keydown", onDocumentKeydown);
    window.addEventListener("beforeunload", cleanup);
    window.addEventListener("pagehide", cleanup);

    state.tickTimer = window.setInterval(tick, 30000);
    renderAll();
    loadSchedules();
    connectSse();
    scheduleFocus(0);
  }

  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", init);
  else init();
})();

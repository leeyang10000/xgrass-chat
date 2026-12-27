(function () {
  "use strict";

  var Lib = window.TasksLib;
  var Theme = window.XgrassTheme || null;
  var lang = Theme ? Theme.initialLocale() : ((navigator.language || "en").toLowerCase().indexOf("zh") === 0 ? "zh" : "en");
  var TEXT = {
    zh: {
      title: "任务",
      viewList: "列表",
      viewBoard: "看板",
      viewMap: "脑图",
      viewsLabel: "视图",
      searchPlaceholder: "搜索编号、任务内容、执行者、角色或待办…",
      searchLabel: "搜索任务",
      refresh: "刷新",
      retry: "重试",
      loading: "正在加载任务…",
      emptyTitle: "还没有任务",
      emptyHint: "派发 worker 任务后，这里会显示跨会话的任务列表、看板和脑图。",
      noMatches: "没有匹配的任务",
      noMatchesHint: "尝试清空搜索或调整筛选条件。",
      authMissing: "缺少 Tasks 访问凭据，请从启动台重新打开 Tasks。",
      authInvalid: "Tasks 访问凭据无效或已过期，请从启动台重新打开 Tasks。",
      loadFailed: "加载任务失败：{message}",
      refreshFailed: "刷新任务失败：{message}（保留上次成功数据）",
      staleData: "连接已断开，当前数据可能已过期，正在重连…",
      columnEmpty: "暂无任务",
      colPending: "待处理",
      colRunning: "运行中",
      colRetrying: "重试中",
      colWaiting: "等待用户",
      colInterrupted: "已中断",
      colCompleted: "已完成",
      colFailed: "失败",
      colOther: "其他",
      statusPending: "待处理",
      statusRunning: "运行中",
      statusWorking: "运行中",
      statusRetrying: "重试中",
      statusWaiting: "等待用户",
      statusInterrupted: "已中断",
      statusCompleted: "已完成",
      statusFailed: "失败",
      statusSleeping: "未知状态",
      statusUnknown: "未知状态",
      statusFilterLabel: "状态",
      statusAll: "全部状态",
      statusActive: "进行中",
      statusEnded: "已结束",
      executorFilterLabel: "执行者",
      executorAll: "全部执行者",
      hasDeliveries: "有交付",
      progressDone: "已完成 {completed}/{total}",
      progressCancelled: "已取消 {count} 项",
      progressUnknown: "未知 {count} 项",
      progressNext: "下一步：{text}",
      progressCurrent: "正在{text}",
      expandAll: "展开全部 {count} 项",
      collapse: "收起",
      deliveryCount: "交付 {count} 个文件",
      noDelivery: "无交付",
      needReply: "需要你回复",
      currentStep: "当前步骤：{text}",
      lastStep: "最后记录：{text}",
      resultSummary: "结果：{text}",
      failureReason: "失败原因：{text}",
      interruptedReason: "中断原因：{text}",
      worker: "执行者",
      role: "角色",
      updated: "更新 {time}",
      openTaskAria: "打开任务 #{id}：{text}",
      zoomIn: "放大",
      zoomOut: "缩小",
      fit: "适应视口",
      reset: "重置",
      mapHint: "拖动平移，滚轮或按钮缩放；点击任务打开详情",
      totalTasks: "共 {total} 个任务，当前显示 {visible} 个",
      todoColumn: "当前",
      none: "—",
    },
    en: {
      title: "Tasks",
      viewList: "List",
      viewBoard: "Board",
      viewMap: "Mind map",
      viewsLabel: "Views",
      searchPlaceholder: "Search id, task text, worker, role or checklist…",
      searchLabel: "Search tasks",
      refresh: "Refresh",
      retry: "Retry",
      loading: "Loading tasks…",
      emptyTitle: "No tasks yet",
      emptyHint: "After worker tasks are dispatched, their list, board and mind map appear here across sessions.",
      noMatches: "No matching tasks",
      noMatchesHint: "Try clearing the search or adjusting filters.",
      authMissing: "Missing Tasks access capability. Reopen Tasks from the Launchpad.",
      authInvalid: "Tasks access capability is invalid or expired. Reopen Tasks from the Launchpad.",
      loadFailed: "Could not load tasks: {message}",
      refreshFailed: "Could not refresh tasks: {message} (keeping the last successful data)",
      staleData: "Connection lost. Data may be stale while reconnecting…",
      columnEmpty: "No tasks",
      colPending: "Pending",
      colRunning: "Running",
      colRetrying: "Retrying",
      colWaiting: "Waiting user",
      colInterrupted: "Interrupted",
      colCompleted: "Completed",
      colFailed: "Failed",
      colOther: "Other",
      statusPending: "Pending",
      statusRunning: "Running",
      statusWorking: "Running",
      statusRetrying: "Retrying",
      statusWaiting: "Waiting user",
      statusInterrupted: "Interrupted",
      statusCompleted: "Completed",
      statusFailed: "Failed",
      statusSleeping: "Unknown status",
      statusUnknown: "Unknown status",
      statusFilterLabel: "Status",
      statusAll: "All statuses",
      statusActive: "Active",
      statusEnded: "Ended",
      executorFilterLabel: "Worker",
      executorAll: "All workers",
      hasDeliveries: "Has deliveries",
      progressDone: "Completed {completed}/{total}",
      progressCancelled: "{count} cancelled",
      progressUnknown: "{count} unknown",
      progressNext: "Next: {text}",
      progressCurrent: "Working on {text}",
      expandAll: "Show all {count} items",
      collapse: "Collapse",
      deliveryCount: "{count} delivered file(s)",
      noDelivery: "No deliveries",
      needReply: "Your reply is needed",
      currentStep: "Current step: {text}",
      lastStep: "Last recorded: {text}",
      resultSummary: "Result: {text}",
      failureReason: "Failure: {text}",
      interruptedReason: "Interrupted: {text}",
      worker: "Worker",
      role: "Role",
      updated: "Updated {time}",
      openTaskAria: "Open task #{id}: {text}",
      zoomIn: "Zoom in",
      zoomOut: "Zoom out",
      fit: "Fit viewport",
      reset: "Reset",
      mapHint: "Drag to pan, wheel or buttons to zoom; click a task to open details",
      totalTasks: "{total} tasks, {visible} shown",
      todoColumn: "Current",
      none: "—",
    },
  };

  function t(key, params) {
    var text = (TEXT[lang] && TEXT[lang][key]) || TEXT.en[key] || key;
    if (params) {
      Object.keys(params).forEach(function (name) {
        text = text.split("{" + name + "}").join(String(params[name]));
      });
    }
    return text;
  }

  function byId(id) {
    return document.getElementById(id);
  }

  function el(tag, attrs, children) {
    var node = document.createElement(tag);
    if (attrs) {
      Object.keys(attrs).forEach(function (key) {
        var value = attrs[key];
        if (key === "text") node.textContent = value == null ? "" : String(value);
        else if (key === "className") node.className = value;
        else if (key === "onClick") node.addEventListener("click", value);
        else if (key === "disabled") node.disabled = Boolean(value);
        else if (key === "hidden") node.hidden = Boolean(value);
        else if (key === "checked") node.checked = Boolean(value);
        else if (key === "value") node.value = value == null ? "" : String(value);
        else if (value !== undefined && value !== null) node.setAttribute(key, String(value));
      });
    }
    (children || []).forEach(function (child) {
      if (child === null || child === undefined) return;
      node.appendChild(typeof child === "string" ? document.createTextNode(child) : child);
    });
    return node;
  }

  function clear(node) {
    while (node && node.firstChild) node.removeChild(node.firstChild);
    return node;
  }

  function svgEl(tag, attrs, children) {
    var node = document.createElementNS("http://www.w3.org/2000/svg", tag);
    if (attrs) {
      Object.keys(attrs).forEach(function (key) {
        var value = attrs[key];
        if (value === undefined || value === null) return;
        node.setAttribute(key, String(value));
      });
    }
    (children || []).forEach(function (child) {
      if (child === null || child === undefined) return;
      node.appendChild(typeof child === "string" ? document.createTextNode(child) : child);
    });
    return node;
  }

  var access = Lib.parseAccessHash(window.location.hash, "tasksAccess");
  var apiBase = Lib.hostCapabilityBase(window.location.pathname, "tasks");
  var focusUrl = Lib.hostFocusPath(window.location.pathname);
  var MIN_ZOOM = 0.3;
  var MAX_ZOOM = 2.5;

  var state = {
    view: "list",
    query: "",
    statusFilter: "",
    executorFilter: "",
    hasDeliveries: false,
    expanded: {},
    snapshot: null,
    hasLoaded: false,
    loading: true,
    error: "",
    disconnected: false,
    authInvalid: false,
    authMessage: "",
    activated: false,
    parentOrigin: "",
    pendingLibraryTask: null,
    nativeChannel: null,
    parentHandshake: null,
    zoom: 1,
    panX: 0,
    panY: 0,
    mapInitialized: false,
    mapGroup: null,
    layout: null,
    dragJustEnded: false,
    suppressMapClickUntil: 0,
    mapPointers: {},
    mapGesture: null,
    refresher: null,
    focus: null,
    sseController: null,
    sseTimer: null,
    sseBackoff: 1000,
    sseStopped: false,
    focusController: null,
    focusTimer: null,
    focusStopped: false,
    calibrationTimer: null,
    controllers: [],
    listScroll: 0,
    unloaded: false,
    messageHandler: null,
  };

  function trackController(controller) {
    state.controllers.push(controller);
    return controller;
  }

  function releaseController(controller) {
    var index = state.controllers.indexOf(controller);
    if (index !== -1) state.controllers.splice(index, 1);
  }

  function postToParent(message) {
    if (state.nativeChannel) {
      state.nativeChannel.send(message);
      return;
    }
    if (!window.parent || window.parent === window) return;
    if (!state.parentHandshake) return;
    state.parentHandshake.post(message);
  }

  function openTask(taskId) {
    if (!state.focus) return;
    state.focus.openTask(taskId);
  }

  function openLibraryForTask(taskId) {
    try {
      window.localStorage.setItem("xgrass.libraryPendingTask", String(taskId));
    } catch (error) { /* storage unavailable */ }
    var message = { type: "xgrass.openLibraryTask", taskId: taskId };
    if (state.nativeChannel) {
      state.nativeChannel.send(message);
      return;
    }
    if (!window.parent || window.parent === window) return;
    if (state.parentOrigin && state.activated) {
      try { window.parent.postMessage(message, state.parentOrigin); } catch (error) { /* ignore */ }
    } else {
      state.pendingLibraryTask = taskId;
    }
  }

  function readError(resp) {
    return resp.text().then(function (text) {
      var data = null;
      try {
        data = text ? JSON.parse(text) : null;
      } catch (error) {
        data = null;
      }
      return {
        status: resp.status,
        code: (data && data.code) || "HTTP_" + resp.status,
        message: (data && data.message) || resp.statusText || "Request failed",
      };
    });
  }

  function authPromptText() {
    if (state.authMessage) return state.authMessage;
    return access ? t("authInvalid") : t("authMissing");
  }

  function handleAuthInvalid() {
    state.authInvalid = true;
    state.loading = false;
    state.authMessage = t("authInvalid");
    state.error = "";
    state.sseStopped = true;
    state.focusStopped = true;
    if (state.sseController) {
      try { state.sseController.abort(); } catch (error) { /* ignore */ }
      state.sseController = null;
    }
    if (state.focusController) {
      try { state.focusController.abort(); } catch (error) { /* ignore */ }
      state.focusController = null;
    }
    if (state.sseTimer !== null) {
      window.clearTimeout(state.sseTimer);
      state.sseTimer = null;
    }
    if (state.focusTimer !== null) {
      window.clearTimeout(state.focusTimer);
      state.focusTimer = null;
    }
    if (state.calibrationTimer !== null) {
      window.clearInterval(state.calibrationTimer);
      state.calibrationTimer = null;
    }
    render();
  }

  // --------------------------------------------------------------- data load

  function normalizeSnapshot(data) {
    return Lib.normalizeSnapshot(data);
  }

  function loadBoard() {
    if (state.authInvalid || state.unloaded) return Promise.resolve();
    var controller = trackController(new AbortController());
    return fetch(apiBase + "/board", {
      method: "GET",
      headers: { "x-tasks-access": access },
      cache: "no-store",
      signal: controller.signal,
    })
      .then(function (resp) {
        if (resp.status === 401 || resp.status === 403) {
          var authError = { name: "AuthInvalid" };
          authError.authInvalid = true;
          throw authError;
        }
        if (!resp.ok) {
          return readError(resp).then(function (error) { throw error; });
        }
        return resp.json();
      })
      .then(function (data) {
        releaseController(controller);
        if (state.unloaded) return;
        state.snapshot = normalizeSnapshot(data);
        state.hasLoaded = true;
        state.loading = false;
        state.error = "";
        state.authInvalid = false;
        state.authMessage = "";
        render();
      })
      .catch(function (error) {
        releaseController(controller);
        if (state.unloaded) return;
        if (error && error.name === "AbortError") return;
        if (error && (error.authInvalid || error.name === "AuthInvalid")) {
          handleAuthInvalid();
          return;
        }
        state.loading = false;
        state.error = Lib.errorMessage(error);
        render();
      });
  }

  // ------------------------------------------------------------------- SSE

  function scheduleSseReconnect() {
    if (state.unloaded || state.sseStopped || state.authInvalid) return;
    if (state.sseTimer !== null) window.clearTimeout(state.sseTimer);
    var delay = state.sseBackoff;
    state.sseBackoff = Math.min(state.sseBackoff * 2, 30000);
    state.sseTimer = window.setTimeout(function () {
      state.sseTimer = null;
      connectSse();
    }, delay);
  }

  function connectSse() {
    if (state.unloaded || state.sseStopped || state.authInvalid || !access) return;
    if (state.sseController) {
      try { state.sseController.abort(); } catch (error) { /* ignore */ }
      state.sseController = null;
    }
    var controller = trackController(new AbortController());
    state.sseController = controller;
    fetch(apiBase + "/events", {
      method: "GET",
      headers: {
        "x-tasks-access": access,
        "accept": "text/event-stream",
      },
      cache: "no-store",
      signal: controller.signal,
    })
      .then(function (resp) {
        if (resp.status === 401 || resp.status === 403) {
          var authError = { name: "AuthInvalid" };
          authError.authInvalid = true;
          throw authError;
        }
        if (!resp.ok) throw new Error("SSE HTTP " + resp.status);
        if (!resp.body || typeof resp.body.getReader !== "function") {
          throw new Error("stream unavailable");
        }
        state.sseBackoff = 1000;
        if (state.disconnected) {
          state.disconnected = false;
          render();
        }
        // On reconnect, explicitly re-read the snapshot because events may
        // have been missed while disconnected.
        if (state.hasLoaded && state.refresher) state.refresher.kick();
        var reader = resp.body.getReader();
        var decoder = new TextDecoder("utf-8");
        var parser = Lib.createSseParser(function (event) {
          if (event.event === "ready" || event.event === "changed") {
            if (state.refresher) state.refresher.request();
          }
        });
        function pump() {
          return reader.read().then(function (result) {
            if (result.done) {
              parser.push(decoder.decode());
              parser.flush();
              return;
            }
            parser.push(decoder.decode(result.value, { stream: true }));
            return pump();
          });
        }
        return pump();
      })
      .then(function () {
        releaseController(controller);
        if (state.sseController === controller) state.sseController = null;
        if (state.unloaded || state.sseStopped || state.authInvalid) return;
        if (!state.disconnected) {
          state.disconnected = true;
          renderBanner();
        }
        scheduleSseReconnect();
      })
      .catch(function (error) {
        releaseController(controller);
        if (state.sseController === controller) state.sseController = null;
        if (state.unloaded || state.sseStopped || state.authInvalid) return;
        if (error && error.name === "AbortError") return;
        if (error && (error.authInvalid || error.name === "AuthInvalid")) {
          handleAuthInvalid();
          return;
        }
        if (!state.disconnected) {
          state.disconnected = true;
          renderBanner();
        }
        scheduleSseReconnect();
      });
  }

  // ---------------------------------------------------------------- focus

  function scheduleFocus(delay) {
    if (state.unloaded || state.focusStopped || state.authInvalid || !access) return;
    if (state.focusTimer !== null) window.clearTimeout(state.focusTimer);
    state.focusTimer = window.setTimeout(function () {
      state.focusTimer = null;
      pollFocus();
    }, delay);
  }

  function pollFocus() {
    if (state.unloaded || state.focusStopped || state.authInvalid || !access) return;
    var after = state.focus ? state.focus.getAfter() : 0;
    var controller = trackController(new AbortController());
    state.focusController = controller;
    var url = focusUrl + Lib.buildQuery({ after: after, wait: 20000 });
    fetch(url, {
      method: "GET",
      headers: { "x-tasks-access": access },
      cache: "no-store",
      signal: controller.signal,
    })
      .then(function (resp) {
        if (resp.status === 401 || resp.status === 403) {
          var authError = { name: "AuthInvalid" };
          authError.authInvalid = true;
          throw authError;
        }
        if (!resp.ok) throw new Error("focus poll failed");
        return resp.json();
      })
      .then(function (data) {
        releaseController(controller);
        if (state.focusController === controller) state.focusController = null;
        if (state.unloaded) return;
        var intent = data && data.intent;
        if (intent && state.focus) state.focus.handleFocus(intent);
        scheduleFocus(0);
      })
      .catch(function (error) {
        releaseController(controller);
        if (state.focusController === controller) state.focusController = null;
        if (state.unloaded || state.focusStopped || state.authInvalid) return;
        if (error && error.name === "AbortError") return;
        if (error && (error.authInvalid || error.name === "AuthInvalid")) {
          handleAuthInvalid();
          return;
        }
        scheduleFocus(1000);
      });
  }

  // ----------------------------------------------------------- activation

  function startCalibration() {
    if (state.calibrationTimer !== null) window.clearInterval(state.calibrationTimer);
    state.calibrationTimer = null;
    if (!state.activated || state.authInvalid || state.unloaded) return;
    state.calibrationTimer = window.setInterval(function () {
      if (state.unloaded || state.authInvalid || !state.activated) return;
      if (state.refresher) state.refresher.kick();
    }, 30000);
  }

  function stopCalibration() {
    if (state.calibrationTimer !== null) {
      window.clearInterval(state.calibrationTimer);
      state.calibrationTimer = null;
    }
  }

  function handleActivation(active) {
    if (state.focus) state.focus.setActive(active);
    state.activated = active;
    if (active && state.pendingLibraryTask !== null && state.parentOrigin) {
      var pendingTaskId = state.pendingLibraryTask;
      state.pendingLibraryTask = null;
      try {
        window.parent.postMessage(
          { type: "xgrass.openLibraryTask", taskId: pendingTaskId },
          state.parentOrigin,
        );
      } catch (error) { /* ignore */ }
    }
    if (active) {
      startCalibration();
      if (state.refresher && !state.authInvalid && access) {
        state.error = "";
        state.refresher.kick();
      }
    } else {
      stopCalibration();
    }
  }

  // ---------------------------------------------------------------- labels

  function statusLabel(status) {
    var key = String(status || "").trim();
    var map = {
      pending: "statusPending",
      running: "statusRunning",
      working: "statusWorking",
      retrying: "statusRetrying",
      waiting_user: "statusWaiting",
      interrupted: "statusInterrupted",
      completed: "statusCompleted",
      failed: "statusFailed",
      sleeping: "statusSleeping",
    };
    return map[key] ? t(map[key]) : t("statusUnknown");
  }

  function statusGlyph(status) {
    var key = String(status || "").trim();
    var glyphs = {
      pending: "○",
      running: "●",
      working: "◐",
      retrying: "↻",
      waiting_user: "?",
      interrupted: "!",
      completed: "✓",
      failed: "✕",
      sleeping: "?",
    };
    return glyphs[key] || "•";
  }

  function todoGlyph(status) {
    var key = String(status || "").trim();
    if (key === "completed") return "✓";
    if (key === "in_progress") return "◐";
    if (key === "cancelled") return "×";
    if (key === "pending") return "○";
    return "?";
  }

  function todoStatusText(status) {
    var key = String(status || "").trim();
    if (key === "completed") return lang === "zh" ? "已完成" : "Completed";
    if (key === "in_progress") return lang === "zh" ? "进行中" : "In progress";
    if (key === "cancelled") return lang === "zh" ? "已取消" : "Cancelled";
    if (key === "pending") return lang === "zh" ? "待处理" : "Pending";
    return lang === "zh" ? "未知状态" : "Unknown status";
  }

  function columnLabel(key) {
    var map = {
      pending: "colPending",
      running: "colRunning",
      retrying: "colRetrying",
      waiting_user: "colWaiting",
      interrupted: "colInterrupted",
      completed: "colCompleted",
      failed: "colFailed",
      other: "colOther",
    };
    return map[key] ? t(map[key]) : key;
  }

  function applyLabels() {
    document.title = t("title");
    byId("tasks-title").textContent = t("title");
    byId("view-list-btn").textContent = t("viewList");
    byId("view-board-btn").textContent = t("viewBoard");
    byId("view-map-btn").textContent = t("viewMap");
    var views = document.querySelector(".tasks-views");
    if (views) views.setAttribute("aria-label", t("viewsLabel"));
    var search = byId("task-search");
    search.placeholder = t("searchPlaceholder");
    search.setAttribute("aria-label", t("searchLabel"));
    byId("refresh-btn").textContent = t("refresh");
    byId("status-filter-label").textContent = t("statusFilterLabel");
    byId("executor-filter-label").textContent = t("executorFilterLabel");
    byId("has-deliveries-label").textContent = t("hasDeliveries");
    byId("zoom-out-btn").title = t("zoomOut");
    byId("zoom-out-btn").setAttribute("aria-label", t("zoomOut"));
    byId("zoom-in-btn").title = t("zoomIn");
    byId("zoom-in-btn").setAttribute("aria-label", t("zoomIn"));
    byId("fit-btn").textContent = t("fit");
    byId("reset-btn").textContent = t("reset");
    byId("map-hint").textContent = t("mapHint");
    byId("map-svg").setAttribute("aria-label", t("viewMap"));
  }

  function renderFilters() {
    var snapshot = state.snapshot || { tasks: [], subAgents: [] };
    var counts = Lib.statusCounts(snapshot.tasks);
    var statusOptions = [
      ["", t("statusAll") + " (" + counts.all + ")"],
      ["active", t("statusActive") + " (" + counts.active + ")"],
      ["pending", t("statusPending") + " (" + (counts.pending || 0) + ")"],
      ["running", t("statusRunning") + " (" + ((counts.running || 0)) + ")"],
      ["retrying", t("statusRetrying") + " (" + (counts.retrying || 0) + ")"],
      ["waiting_user", t("statusWaiting") + " (" + (counts.waiting_user || 0) + ")"],
      ["completed", t("statusCompleted") + " (" + (counts.completed || 0) + ")"],
      ["failed", t("statusFailed") + " (" + (counts.failed || 0) + ")"],
      ["interrupted", t("statusInterrupted") + " (" + (counts.interrupted || 0) + ")"],
      ["ended", t("statusEnded") + " (" + counts.ended + ")"],
    ];
    if (counts.other > 0) statusOptions.push(["other", t("colOther") + " (" + counts.other + ")"]);
    var statusSelect = clear(byId("status-filter"));
    statusOptions.forEach(function (entry) {
      var option = el("option", { value: entry[0], text: entry[1] });
      if (entry[0] === state.statusFilter) option.selected = true;
      statusSelect.appendChild(option);
    });
    var executorSelect = clear(byId("executor-filter"));
    var allOption = el("option", { value: "", text: t("executorAll") });
    if (!state.executorFilter) allOption.selected = true;
    executorSelect.appendChild(allOption);
    var seen = {};
    snapshot.tasks.forEach(function (task) {
      var key = String(task.subAgentId);
      if (seen[key]) return;
      seen[key] = true;
      var option = el("option", { value: key, text: Lib.subAgentName(snapshot, task) });
      if (key === state.executorFilter) option.selected = true;
      executorSelect.appendChild(option);
    });
    if (state.executorFilter && !seen[state.executorFilter]) {
      var fallback = el("option", { value: state.executorFilter, text: state.executorFilter });
      fallback.selected = true;
      executorSelect.appendChild(fallback);
    }
    var checkbox = byId("has-deliveries");
    checkbox.checked = state.hasDeliveries;
  }

  function showStateMessage(title, detail, retry) {
    var box = clear(byId("state-view"));
    if (title) box.appendChild(el("div", { className: "tasks-state-title", text: title }));
    if (detail) box.appendChild(el("div", { className: "tasks-state-text", text: detail }));
    if (retry) {
      box.appendChild(el("button", {
        type: "button",
        className: "tasks-btn",
        text: t("retry"),
        onClick: retry,
      }));
    }
  }

  function retryLoad() {
    if (state.authInvalid) return;
    state.error = "";
    if (!state.snapshot) state.loading = true;
    render();
    if (state.refresher) state.refresher.kick();
  }

  function renderBanner() {
    var banner = byId("tasks-banner");
    banner.textContent = "";
    banner.hidden = true;
    if (state.authInvalid) {
      banner.hidden = false;
      banner.className = "tasks-banner tasks-banner-error";
      banner.appendChild(el("span", { text: authPromptText() }));
      return;
    }
    if (state.error && state.snapshot) {
      banner.hidden = false;
      banner.className = "tasks-banner tasks-banner-error";
      banner.appendChild(el("span", { text: t("refreshFailed", { message: state.error }) }));
      banner.appendChild(el("button", {
        type: "button",
        className: "tasks-link-btn",
        text: t("retry"),
        onClick: retryLoad,
      }));
      return;
    }
    if (state.disconnected && state.snapshot) {
      banner.hidden = false;
      banner.className = "tasks-banner tasks-banner-warn";
      banner.appendChild(el("span", { text: t("staleData") }));
      banner.appendChild(el("button", {
        type: "button",
        className: "tasks-link-btn",
        text: t("retry"),
        onClick: retryLoad,
      }));
    }
  }

  function renderStatusBar(visibleCount) {
    var bar = byId("tasks-status");
    if (!state.snapshot) {
      bar.hidden = true;
      return;
    }
    bar.hidden = false;
    bar.textContent = t("totalTasks", {
      total: state.snapshot.tasks.length,
      visible: visibleCount,
    });
  }

  // ------------------------------------------------------------ task cards

  function progressLine(task) {
    var todos = Array.isArray(task.todos) ? task.todos : [];
    var progress = Lib.progressFor(todos);
    var bucket = Lib.statusBucket(task.status);
    var active = bucket === "running" || bucket === "retrying";
    var parts = [];
    if (progress.total > 0) {
      parts.push(t("progressDone", { completed: progress.completed, total: progress.total }));
    }
    if (progress.cancelled > 0) {
      parts.push(t("progressCancelled", { count: progress.cancelled }));
    }
    if (progress.unknown > 0) {
      parts.push(t("progressUnknown", { count: progress.unknown }));
    }
    if (todos.length > 0 && active) {
      var current = Lib.currentTodo(todos);
      if (current && current.item && current.item.status === "in_progress") {
        parts.push(t("progressCurrent", { text: current.item.content || "" }));
      } else if (current && current.next) {
        parts.push(t("progressNext", { text: current.item.content || "" }));
      }
    }
    return { text: parts.join(" · "), progress: progress, active: active };
  }

  function buildProgress(task) {
    var todos = Array.isArray(task.todos) ? task.todos : [];
    if (todos.length === 0) return null;
    var line = progressLine(task);
    var progress = line.progress;
    var fill = el("div", { className: "tasks-progress-fill" });
    var percent = progress.total > 0 ? Math.round((progress.completed / progress.total) * 100) : 0;
    fill.style.width = percent + "%";
    if (line.active) fill.className = "tasks-progress-fill tasks-progress-live";
    var node = el("div", { className: "tasks-progress" }, [
      el("span", { className: "tasks-progress-label", text: line.text }),
      progress.total > 0 || progress.cancelled > 0 ? el("div", { className: "tasks-progress-bar" }, [fill]) : null,
    ]);
    if (!line.active) node.setAttribute("data-ended", "true");
    return node;
  }

  function buildTodoList(task, compact) {
    var todos = Array.isArray(task.todos) ? task.todos : [];
    if (todos.length === 0) return null;
    var key = String(task.id);
    var expanded = Boolean(state.expanded[key]);
    var visible = Lib.visibleTodos(todos, expanded, 3);
    var list = el("ul", { className: "tasks-todos" });
    visible.forEach(function (todo) {
      if (!todo || typeof todo !== "object") return;
      var todoStatus = typeof todo.status === "string" ? todo.status : "";
      var content = typeof todo.content === "string" ? todo.content : "";
      list.appendChild(el("li", { className: "tasks-todo", "data-status": todoStatus || "unknown" }, [
        el("span", {
          className: "tasks-todo-mark",
          text: todoGlyph(todoStatus),
          role: "img",
          "aria-label": todoStatusText(todoStatus),
          title: todoStatusText(todoStatus),
        }),
        el("span", { className: "tasks-todo-text", text: content }),
        todoStatus === "in_progress" ? el("span", { className: "tasks-todo-current", text: t("todoColumn") }) : null,
      ]));
    });
    var wrap = el("div", { className: "tasks-card-todos" }, [list]);
    if (todos.length > 3) {
      wrap.appendChild(el("button", {
        type: "button",
        className: "tasks-link-btn tasks-expand-btn",
        "aria-expanded": expanded ? "true" : "false",
        text: expanded ? t("collapse") : t("expandAll", { count: todos.length }),
        onClick: function (event) {
          event.stopPropagation();
          state.expanded[key] = !expanded;
          render();
        },
      }));
    }
    return wrap;
  }

  function contentBlock(task) {
    var bucket = Lib.statusBucket(task.status);
    var todos = Array.isArray(task.todos) ? task.todos : [];
    var children = [];
    if (bucket === "waiting_user") {
      children.push(el("div", { className: "tasks-content-highlight", text: t("needReply") }));
    }
    if (bucket === "running" || bucket === "retrying") {
      var current = Lib.currentTodo(todos);
      if (current && current.item && current.item.status === "in_progress") {
        children.push(el("div", { className: "tasks-content-line", text: t("currentStep", { text: current.item.content || "" }) }));
      }
    } else if (bucket === "completed") {
      var summary = Lib.taskSummaryLine(task);
      if (summary) {
        children.push(el("div", { className: "tasks-content-line", text: t("resultSummary", { text: summary }) }));
      }
    } else if (bucket === "failed" || bucket === "interrupted") {
      var error = Lib.taskErrorLine(task);
      if (error) {
        children.push(el("div", {
          className: "tasks-content-line tasks-content-error",
          text: t(bucket === "failed" ? "failureReason" : "interruptedReason", { text: error }),
        }));
      }
      var lastStep = null;
      for (var i = todos.length - 1; i >= 0; i -= 1) {
        if (todos[i] && typeof todos[i].content === "string" && todos[i].content.trim()) {
          if (lastStep === null || todos[i].status === "in_progress") lastStep = todos[i];
          if (todos[i].status === "in_progress") break;
        }
      }
      if (lastStep) {
        children.push(el("div", { className: "tasks-content-line", text: t("lastStep", { text: lastStep.content }) }));
      }
    }
    if (children.length === 0) return null;
    return el("div", { className: "tasks-content" }, children);
  }

  function buildTaskRow(task, compact) {
    var todos = Array.isArray(task.todos) ? task.todos : [];
    var bucket = Lib.statusBucket(task.status);
    var title = Lib.taskTitle(task);
    var taskText = typeof task.task === "string" ? task.task : "";
    var subName = Lib.subAgentName(state.snapshot, task);
    var roleName = Lib.className(state.snapshot, task.classId);
    var deliveryCount = Number(task.deliveryCount || 0);
    var card = el("article", {
      className: compact ? "tasks-card" : "tasks-row",
      "data-bucket": bucket,
      "data-status": typeof task.status === "string" ? task.status : "",
      "data-task-id": String(task.id),
    });
    var main = el("button", {
      type: "button",
      className: compact ? "tasks-card-main" : "tasks-row-main",
      title: taskText || title,
      "aria-label": t("openTaskAria", { id: task.id, text: title || taskText }),
      onClick: function (event) {
        event.stopPropagation();
        openTask(task.id);
      },
    }, [
      el("div", { className: "tasks-card-head" }, [
        compact ? null : el("span", { className: "tasks-title-text", text: title || t("none") }),
        compact ? el("span", { className: "tasks-card-title", text: title || t("none") }) : null,
        el("span", { className: "tasks-id", text: "#" + String(task.id) }),
      ]),
      el("div", { className: "tasks-card-head-2" }, [
        el("span", {
          className: "tasks-status",
          "data-bucket": bucket,
          "data-status": typeof task.status === "string" ? task.status : "",
        }, [
          el("span", { className: "tasks-status-icon", text: statusGlyph(task.status), "aria-hidden": "true" }),
          el("span", { text: statusLabel(task.status) }),
        ]),
        taskText && taskText.trim() !== (title || "").trim()
          ? el("span", { className: "tasks-card-text", text: Lib.truncateText(taskText, compact ? 90 : 220) })
          : null,
      ]),
    ]);
    card.appendChild(main);
    var meta = el("div", { className: "tasks-meta" });
    if (subName) meta.appendChild(el("span", { className: "tasks-meta-item", text: t("worker") + ": " + subName }));
    if (roleName) meta.appendChild(el("span", { className: "tasks-meta-item", text: t("role") + ": " + roleName }));
    if (task.updatedAt) meta.appendChild(el("span", { className: "tasks-meta-item", text: t("updated", { time: formatShortTime(task.updatedAt) }) }));
    card.appendChild(meta);
    var footer = el("div", { className: "tasks-card-footer" });
    if (deliveryCount > 0) {
      footer.appendChild(el("button", {
        type: "button",
        className: "tasks-delivery-btn",
        text: t("deliveryCount", { count: deliveryCount }),
        onClick: function (event) {
          event.stopPropagation();
          openLibraryForTask(task.id);
        },
      }));
    }
    var progress = buildProgress(task);
    if (progress) footer.appendChild(progress);
    if (footer.childNodes.length > 0) card.appendChild(footer);
    var content = contentBlock(task);
    if (content) card.appendChild(content);
    var todoList = buildTodoList(task, compact);
    if (todoList) card.appendChild(todoList);
    return card;
  }

  function formatShortTime(value) {
    if (!value) return "";
    var date = new Date(value);
    if (Number.isNaN(date.getTime())) return String(value);
    try {
      return date.toLocaleString();
    } catch (error) {
      return String(value);
    }
  }

  function renderList(tasks) {
    var list = clear(byId("task-list"));
    if (tasks.length === 0) {
      list.appendChild(el("div", { className: "tasks-muted tasks-empty", text: t("columnEmpty") }));
      return;
    }
    tasks.forEach(function (task) {
      list.appendChild(buildTaskRow(task, false));
    });
  }

  function captureBoardScroll() {
    var board = byId("board");
    var previous = { left: board.scrollLeft, columns: {} };
    var columns = board.querySelectorAll("[data-column]");
    for (var i = 0; i < columns.length; i += 1) {
      var key = columns[i].getAttribute("data-column");
      var body = columns[i].querySelector(".tasks-col-body");
      if (key && body) previous.columns[key] = body.scrollTop;
    }
    return previous;
  }

  function renderBoard(tasks) {
    var board = byId("board");
    var previous = captureBoardScroll();
    clear(board);
    var columns = Lib.buildBoardColumns(tasks);
    columns.forEach(function (column) {
      var body = el("div", { className: "tasks-col-body" });
      if (column.tasks.length === 0) {
        body.appendChild(el("div", { className: "tasks-col-empty tasks-muted", text: t("columnEmpty") }));
      }
      column.tasks.forEach(function (task) {
        body.appendChild(buildTaskRow(task, true));
      });
      var section = el("section", {
        className: "tasks-col",
        "data-column": column.key,
      }, [
        el("header", { className: "tasks-col-head" }, [
          el("span", { className: "tasks-col-title", text: columnLabel(column.key) }),
          el("span", { className: "tasks-col-count", text: String(column.count) }),
        ]),
        body,
      ]);
      board.appendChild(section);
      if (previous.columns[column.key] !== undefined) {
        body.scrollTop = previous.columns[column.key];
      }
    });
    board.scrollLeft = previous.left;
  }

  // ---------------------------------------------------------------- mind map

  function clampZoom(value) {
    return Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, value));
  }

  function applyMapTransform() {
    if (state.mapGroup) {
      state.mapGroup.setAttribute(
        "transform",
        "translate(" + state.panX + "," + state.panY + ") scale(" + state.zoom + ")",
      );
    }
    var label = byId("zoom-label");
    if (label) label.textContent = Math.round(state.zoom * 100) + "%";
  }

  function fitMap() {
    var layout = state.layout;
    if (!layout || !layout.nodes || layout.nodes.length === 0) return;
    var wrap = byId("map-wrap");
    var width = wrap && wrap.clientWidth ? wrap.clientWidth : 800;
    var height = wrap && wrap.clientHeight ? wrap.clientHeight : 600;
    var margin = 24;
    var scaleX = layout.width > 0 ? (width - margin * 2) / layout.width : 1;
    var scaleY = layout.height > 0 ? (height - margin * 2) / layout.height : 1;
    var scale = Math.min(1.25, Math.max(MIN_ZOOM, Math.min(scaleX, scaleY)));
    var nextZoom = clampZoom(scale);
    var nextPan = clampPan(
      Math.round((width - layout.width * nextZoom) / 2),
      Math.round((height - layout.height * nextZoom) / 2),
      nextZoom,
    );
    state.zoom = nextZoom;
    state.panX = nextPan.panX;
    state.panY = nextPan.panY;
    applyMapTransform();
  }

  function resetMap() {
    var nextPan = clampPan(16, 16, 1);
    state.zoom = 1;
    state.panX = nextPan.panX;
    state.panY = nextPan.panY;
    applyMapTransform();
  }

  function clampPan(panX, panY, zoom) {
    var layout = state.layout;
    var wrap = byId("map-wrap");
    if (!layout || !wrap) return { panX: panX, panY: panY };
    var width = wrap.clientWidth || 800;
    var height = wrap.clientHeight || 600;
    var scaledWidth = layout.width * zoom;
    var scaledHeight = layout.height * zoom;
    var minX = Math.min(0, width - scaledWidth);
    var maxX = Math.max(0, width - scaledWidth);
    var minY = Math.min(0, height - scaledHeight);
    var maxY = Math.max(0, height - scaledHeight);
    return {
      panX: Math.max(minX, Math.min(maxX, panX)),
      panY: Math.max(minY, Math.min(maxY, panY)),
    };
  }

  function setMapPan(panX, panY, zoom) {
    var nextZoom = zoom === undefined ? state.zoom : clampZoom(zoom);
    var clamped = clampPan(panX, panY, nextZoom);
    state.zoom = nextZoom;
    state.panX = clamped.panX;
    state.panY = clamped.panY;
    applyMapTransform();
  }

  function zoomBy(factor, centerX, centerY) {
    var nextZoom = clampZoom(state.zoom * factor);
    if (nextZoom === state.zoom) return;
    var wrap = byId("map-wrap");
    var cx = centerX;
    var cy = centerY;
    if (cx === undefined || cy === undefined) {
      cx = wrap && wrap.clientWidth ? wrap.clientWidth / 2 : 400;
      cy = wrap && wrap.clientHeight ? wrap.clientHeight / 2 : 300;
    }
    var worldX = (cx - state.panX) / state.zoom;
    var worldY = (cy - state.panY) / state.zoom;
    setMapPan(cx - worldX * nextZoom, cy - worldY * nextZoom, nextZoom);
  }

  function renderMap(filteredSnapshot) {
    var svg = byId("map-svg");
    clear(svg);
    state.mapGroup = null;
    var layout = Lib.layoutMindMap(filteredSnapshot, "");
    state.layout = layout;
    if (!layout.nodes || layout.nodes.length === 0) return;
    var group = svgEl("g", { class: "tasks-map-viewport" });
    layout.edges.forEach(function (edge) {
      group.appendChild(svgEl("line", {
        class: "tasks-map-edge",
        x1: edge.x1,
        y1: edge.y1,
        x2: edge.x2,
        y2: edge.y2,
      }));
    });
    layout.nodes.forEach(function (node) {
      var isTask = node.type === "task";
      var nodeAttrs = {
        class: "tasks-map-node",
        "data-type": node.type,
        "data-status": node.status || null,
        transform: "translate(" + node.x + "," + node.y + ")",
      };
      if (isTask) {
        nodeAttrs.tabindex = "0";
        nodeAttrs.role = "button";
        nodeAttrs["data-task-id"] = String(node.taskId);
      }
      var nodeGroup = svgEl("g", nodeAttrs);
      var fullText = node.fullText || node.text || "";
      nodeGroup.appendChild(svgEl("title", {}, [fullText]));
      nodeGroup.appendChild(svgEl("rect", {
        class: "tasks-map-box",
        width: node.width,
        height: node.height,
        rx: 8,
        ry: 8,
      }));
      var maxChars = Math.max(6, Math.floor((node.width - 18) / 7));
      var labelText = node.text || "";
      if (isTask) {
        var title = node.titleText || node.text || "";
        labelText = "#" + String(node.id) + " " + title + (node.progressText || "");
      }
      var label = Lib.truncateText(labelText, maxChars);
      if (isTask) {
        nodeGroup.setAttribute("aria-label", t("openTaskAria", {
          id: node.id,
          text: Lib.truncateText(node.titleText || node.text || "", 60),
        }));
        nodeGroup.addEventListener("click", function (event) {
          event.stopPropagation();
          if (state.dragJustEnded || Date.now() < state.suppressMapClickUntil) return;
          openTask(node.taskId);
        });
        nodeGroup.addEventListener("keydown", function (event) {
          if (event.key === "Enter" || event.key === " " || event.key === "Spacebar") {
            event.preventDefault();
            openTask(node.taskId);
          }
        });
      }
      nodeGroup.appendChild(svgEl("text", {
        class: "tasks-map-label",
        x: 9,
        y: node.height / 2 + 1,
        "dominant-baseline": "middle",
      }, [label]));
      group.appendChild(nodeGroup);
    });
    svg.appendChild(group);
    state.mapGroup = group;
    if (!state.mapInitialized) {
      state.mapInitialized = true;
      fitMap();
    } else {
      applyMapTransform();
    }
  }

  function render() {
    applyLabels();
    renderFilters();
    var listView = byId("list-view");
    var boardView = byId("board-view");
    var mapView = byId("map-view");
    var stateView = byId("state-view");
    listView.hidden = true;
    boardView.hidden = true;
    mapView.hidden = true;
    stateView.hidden = true;
    byId("view-list-btn").setAttribute("aria-selected", state.view === "list" ? "true" : "false");
    byId("view-board-btn").setAttribute("aria-selected", state.view === "board" ? "true" : "false");
    byId("view-map-btn").setAttribute("aria-selected", state.view === "map" ? "true" : "false");
    renderBanner();

    var snapshot = state.snapshot;
    var filtered = snapshot ? Lib.filterSnapshot(snapshot, {
      query: state.query,
      status: state.statusFilter,
      executor: state.executorFilter,
      hasDeliveries: state.hasDeliveries,
    }) : null;
    var filteredSorted = filtered ? Object.assign({}, filtered, { tasks: Lib.sortTasksByUpdated(filtered.tasks) }) : null;
    var hasTasks = Boolean(snapshot && snapshot.tasks.length > 0);
    var hasVisible = Boolean(filteredSorted && filteredSorted.tasks.length > 0);
    var showData = Boolean(snapshot && hasTasks && hasVisible);

    if (!showData) {
      stateView.hidden = false;
      if (!snapshot) {
        if (state.authInvalid) {
          showStateMessage(t("title"), authPromptText(), null);
        } else if (state.loading && !state.error) {
          showStateMessage(t("loading"), "", null);
        } else {
          showStateMessage(t("title"), t("loadFailed", { message: state.error || t("statusUnknown") }), retryLoad);
        }
        renderStatusBar(0);
      } else if (!hasTasks) {
        showStateMessage(t("emptyTitle"), t("emptyHint"), null);
        renderStatusBar(0);
      } else {
        showStateMessage(t("noMatches"), t("noMatchesHint"), null);
        renderStatusBar(0);
      }
      return;
    }

    renderStatusBar(filteredSorted.tasks.length);
    if (state.view === "list") {
      listView.hidden = false;
      var list = byId("task-list");
      var previousListScroll = list.scrollTop || state.listScroll;
      renderList(filteredSorted.tasks);
      list.scrollTop = previousListScroll;
    } else if (state.view === "board") {
      boardView.hidden = false;
      renderBoard(filteredSorted.tasks);
    } else {
      mapView.hidden = false;
      renderMap(filteredSorted);
    }
  }

  // ------------------------------------------------------------ map input

  function mapPointFromEvent(event) {
    var svg = byId("map-svg");
    var rect = svg.getBoundingClientRect();
    return { x: event.clientX - rect.left, y: event.clientY - rect.top };
  }

  function mapPointersList() {
    return Object.keys(state.mapPointers).map(function (id) {
      return state.mapPointers[id];
    });
  }

  function beginSingleMapGesture(pointer) {
    state.mapGesture = {
      type: "pan",
      pointerId: pointer.id,
      startX: pointer.x,
      startY: pointer.y,
      startPanX: state.panX,
      startPanY: state.panY,
      moved: false,
    };
  }

  function beginPinchGesture() {
    var list = mapPointersList();
    if (list.length < 2) return;
    var a = list[0];
    var b = list[1];
    var dx = a.x - b.x;
    var dy = a.y - b.y;
    state.mapGesture = {
      type: "pinch",
      startDist: Math.max(1, Math.sqrt(dx * dx + dy * dy)),
      startZoom: state.zoom,
      startPanX: state.panX,
      startPanY: state.panY,
      startMidX: (a.x + b.x) / 2,
      startMidY: (a.y + b.y) / 2,
      moved: true,
    };
    try {
      var svg = byId("map-svg");
      Object.keys(state.mapPointers).forEach(function (id) {
        try { svg.setPointerCapture(Number(id)); } catch (error) { /* ignore */ }
      });
    } catch (error) { /* ignore */ }
    byId("map-wrap").classList.add("tasks-dragging");
  }

  function onMapWheel(event) {
    if (state.view !== "map") return;
    event.preventDefault();
    var point = mapPointFromEvent(event);
    var factor = Math.exp(-event.deltaY * 0.0015);
    zoomBy(factor, point.x, point.y);
  }

  function onMapPointerDown(event) {
    if (event.pointerType === "mouse" && event.button !== 0) return;
    var id = String(event.pointerId);
    if (state.mapPointers[id]) return;
    if (Object.keys(state.mapPointers).length >= 2) return;
    var point = mapPointFromEvent(event);
    state.dragJustEnded = false;
    state.mapPointers[id] = { id: event.pointerId, x: point.x, y: point.y };
    var count = Object.keys(state.mapPointers).length;
    if (count === 1) {
      beginSingleMapGesture(state.mapPointers[id]);
    } else if (count === 2) {
      beginPinchGesture();
      state.suppressMapClickUntil = Date.now() + 250;
    }
    if (event.pointerType === "touch") event.preventDefault();
  }

  function onMapPointerMove(event) {
    var id = String(event.pointerId);
    var pointer = state.mapPointers[id];
    if (!pointer) return;
    var point = mapPointFromEvent(event);
    pointer.x = point.x;
    pointer.y = point.y;
    var gesture = state.mapGesture;
    if (!gesture) return;
    if (gesture.type === "pinch") {
      var list = mapPointersList();
      if (list.length < 2) return;
      var a = list[0];
      var b = list[1];
      var dx = a.x - b.x;
      var dy = a.y - b.y;
      var distance = Math.max(1, Math.sqrt(dx * dx + dy * dy));
      var nextZoom = clampZoom(gesture.startZoom * (distance / gesture.startDist));
      var midX = (a.x + b.x) / 2;
      var midY = (a.y + b.y) / 2;
      var worldX = (gesture.startMidX - gesture.startPanX) / gesture.startZoom;
      var worldY = (gesture.startMidY - gesture.startPanY) / gesture.startZoom;
      setMapPan(midX - worldX * nextZoom, midY - worldY * nextZoom, nextZoom);
      state.suppressMapClickUntil = Date.now() + 250;
      event.preventDefault();
      return;
    }
    if (gesture.type !== "pan") return;
    var panDx = point.x - gesture.startX;
    var panDy = point.y - gesture.startY;
    if (!gesture.moved && Math.abs(panDx) + Math.abs(panDy) > 4) {
      gesture.moved = true;
      try { byId("map-svg").setPointerCapture(event.pointerId); } catch (error) { /* ignore */ }
      byId("map-wrap").classList.add("tasks-dragging");
    }
    if (!gesture.moved) return;
    setMapPan(gesture.startPanX + panDx, gesture.startPanY + panDy, state.zoom);
    event.preventDefault();
  }

  function mapTaskIdAt(event) {
    var target = event.target;
    if (target && typeof target.closest === "function") {
      var node = target.closest("[data-task-id]");
      if (node) return node.getAttribute("data-task-id");
    }
    if (typeof document.elementFromPoint === "function") {
      var hit = document.elementFromPoint(event.clientX, event.clientY);
      if (hit && typeof hit.closest === "function") {
        var hitNode = hit.closest("[data-task-id]");
        if (hitNode) return hitNode.getAttribute("data-task-id");
      }
    }
    return null;
  }

  function endMapPointer(event) {
    var id = String(event.pointerId);
    if (!state.mapPointers[id]) return;
    var gesture = state.mapGesture;
    var wasPinch = Boolean(gesture && gesture.type === "pinch");
    var moved = Boolean(gesture && gesture.moved);
    delete state.mapPointers[id];
    try {
      var svg = byId("map-svg");
      if (svg.hasPointerCapture(event.pointerId)) svg.releasePointerCapture(event.pointerId);
    } catch (error) { /* ignore */ }
    var remaining = mapPointersList();
    if (remaining.length === 1) {
      state.dragJustEnded = true;
      state.suppressMapClickUntil = Date.now() + 250;
      beginSingleMapGesture(remaining[0]);
      state.mapGesture.moved = true;
      return;
    }
    if (remaining.length >= 2) {
      beginPinchGesture();
      return;
    }
    state.mapGesture = null;
    byId("map-wrap").classList.remove("tasks-dragging");
    if (wasPinch || moved) {
      state.dragJustEnded = true;
      state.suppressMapClickUntil = Date.now() + 250;
      window.setTimeout(function () {
        state.dragJustEnded = false;
      }, 250);
      return;
    }
    if (event.type === "pointerup") {
      var rawId = mapTaskIdAt(event);
      var taskId = Lib.taskIdFromString(rawId);
      if (taskId !== null) {
        state.suppressMapClickUntil = Date.now() + 250;
        openTask(taskId);
      }
    }
  }

  // --------------------------------------------------------------- lifecycle

  function onWindowMessage(event) {
    if (!state.parentHandshake) return;
    if (!window.parent || window.parent === window) return;
    var result = state.parentHandshake.receive({
      sourceOk: event.source === window.parent,
      origin: event.origin,
      data: event.data,
    });
    if (!result) {
      // Record the exact parent origin for display-only host navigation messages
      // (opening the Library filtered by this task); never trust arbitrary origins.
      if (event.source === window.parent && typeof event.origin === "string" && event.origin && event.origin !== "null") {
        if (!state.parentOrigin) state.parentOrigin = event.origin;
      }
      return;
    }
    state.parentOrigin = result.origin || "";
    handleActivation(result.active);
  }

  function cleanup() {
    if (state.unloaded) return;
    state.unloaded = true;
    if (state.refresher) state.refresher.dispose();
    state.controllers.forEach(function (controller) {
      try { controller.abort(); } catch (error) { /* ignore */ }
    });
    state.controllers = [];
    state.sseController = null;
    state.focusController = null;
    stopCalibration();
    if (state.sseTimer !== null) {
      window.clearTimeout(state.sseTimer);
      state.sseTimer = null;
    }
    if (state.focusTimer !== null) {
      window.clearTimeout(state.focusTimer);
      state.focusTimer = null;
    }
    if (state.messageHandler) {
      window.removeEventListener("message", state.messageHandler);
    }
    if (state.nativeChannel) {
      state.nativeChannel.dispose();
      state.nativeChannel = null;
    }
    if (state.parentHandshake) {
      state.parentHandshake.reset();
      state.parentHandshake = null;
    }
    state.mapPointers = {};
    state.mapGesture = null;
  }

  // Re-render every visible string after the host locale changes (live, no reload).
  function relocalize() {
    applyLabels();
    render();
  }

  // Follow host locale / theme / palette / font size live (read-only).
  function startTheme() {
    if (!Theme) return;
    Theme.onChange(function (view) {
      if (view.locale === lang) return;
      lang = view.locale;
      relocalize();
    });
    Theme.start();
  }

  function init() {
    startTheme();
    applyLabels();
    state.focus = Lib.createFocusCoordinator({
      messageType: "xgrass.openTaskPreview",
      send: function (message) {
        postToParent(message);
      },
    });
    state.messageHandler = onWindowMessage;
    window.addEventListener("message", onWindowMessage);

    var nativeBridge = window.parent === window &&
      window.xgrassTasksNative &&
      typeof window.xgrassTasksNative.postMessage === "function"
      ? window.xgrassTasksNative
      : null;
    if (nativeBridge) {
      state.nativeChannel = Lib.createNativeBridgeChannel({
        bridge: nativeBridge,
        postMessage: function (message) {
          nativeBridge.postMessage(JSON.stringify(message));
        },
      });
      state.nativeChannel.install(function (active) {
        handleActivation(active);
      });
    } else if (window.parent && window.parent !== window) {
      state.parentHandshake = Lib.createParentHandshake({
        send: function (message, targetOrigin) {
          if (!window.parent || window.parent === window) return;
          try {
            window.parent.postMessage(message, targetOrigin);
          } catch (error) { /* ignore */ }
        },
      });
    }

    byId("view-list-btn").addEventListener("click", function () {
      if (state.view === "list") return;
      state.view = "list";
      render();
    });
    byId("view-board-btn").addEventListener("click", function () {
      if (state.view === "board") return;
      state.view = "board";
      render();
    });
    byId("view-map-btn").addEventListener("click", function () {
      if (state.view === "map") return;
      state.view = "map";
      render();
    });
    byId("task-search").addEventListener("input", function (event) {
      state.query = event.target.value || "";
      render();
    });
    byId("status-filter").addEventListener("change", function (event) {
      state.statusFilter = event.target.value;
      render();
    });
    byId("executor-filter").addEventListener("change", function (event) {
      state.executorFilter = event.target.value;
      render();
    });
    byId("has-deliveries").addEventListener("change", function (event) {
      state.hasDeliveries = Boolean(event.target.checked);
      render();
    });
    byId("refresh-btn").addEventListener("click", function () {
      if (state.authInvalid) return;
      state.error = "";
      if (!state.snapshot) state.loading = true;
      render();
      if (state.refresher) state.refresher.kick();
    });
    byId("zoom-in-btn").addEventListener("click", function () { zoomBy(1.2); });
    byId("zoom-out-btn").addEventListener("click", function () { zoomBy(1 / 1.2); });
    byId("fit-btn").addEventListener("click", fitMap);
    byId("reset-btn").addEventListener("click", resetMap);

    var svg = byId("map-svg");
    svg.addEventListener("wheel", onMapWheel, { passive: false });
    svg.addEventListener("pointerdown", onMapPointerDown);
    svg.addEventListener("pointermove", onMapPointerMove);
    svg.addEventListener("pointerup", endMapPointer);
    svg.addEventListener("pointercancel", endMapPointer);
    window.addEventListener("resize", function () {
      if (state.view === "map" && state.layout) {
        var clamped = clampPan(state.panX, state.panY, state.zoom);
        state.panX = clamped.panX;
        state.panY = clamped.panY;
        applyMapTransform();
      }
    });
    byId("task-list").addEventListener("scroll", function () {
      state.listScroll = byId("task-list").scrollTop;
    }, { passive: true });

    window.addEventListener("beforeunload", cleanup);
    window.addEventListener("pagehide", cleanup);

    state.refresher = Lib.createBoardRefresher({
      load: loadBoard,
      delayMs: 300,
      maxDelayMs: 1200,
      onError: function () { /* loadBoard reports its own errors */ },
    });

    if (!access) {
      state.authInvalid = true;
      state.loading = false;
      state.authMessage = t("authMissing");
      render();
      return;
    }

    state.loading = true;
    render();
    state.refresher.kick();
    connectSse();
    scheduleFocus(0);
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();

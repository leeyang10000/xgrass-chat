(function () {
  "use strict";

  var Lib = window.TasksLib;
  var lang = (navigator.language || "en").toLowerCase().indexOf("zh") === 0 ? "zh" : "en";
  var TEXT = {
    zh: {
      title: "任务",
      viewBoard: "看板",
      viewMap: "脑图",
      viewsLabel: "视图",
      searchPlaceholder: "搜索任务正文或子智能体名…",
      searchLabel: "搜索任务",
      refresh: "刷新",
      retry: "重试",
      loading: "正在加载任务…",
      emptyTitle: "还没有任务",
      emptyHint: "派发 worker 任务后，这里会显示跨会话的任务看板和脑图。",
      noMatches: "没有匹配的任务",
      noMatchesHint: "尝试清空搜索或使用其他关键词。",
      authMissing: "缺少 Tasks 访问凭据，请从启动台重新打开 Tasks。",
      authInvalid: "Tasks 访问凭据无效或已过期，请从启动台重新打开 Tasks。",
      loadFailed: "加载任务失败：{message}",
      refreshFailed: "刷新任务失败：{message}（保留上次成功数据）",
      columnEmpty: "暂无任务",
      colPending: "待处理",
      colRunning: "运行中",
      colWaiting: "等待用户",
      colInterrupted: "已中断",
      colCompleted: "已完成",
      colFailed: "失败",
      colOther: "其他",
      statusPending: "待处理",
      statusRunning: "运行中",
      statusWorking: "工作中",
      statusRetrying: "重试中",
      statusWaiting: "等待用户",
      statusInterrupted: "已中断",
      statusCompleted: "已完成",
      statusFailed: "失败",
      statusSleeping: "休眠",
      statusUnknown: "未知",
      moreTodos: "还有 {count} 项",
      zoomIn: "放大",
      zoomOut: "缩小",
      fit: "适应视口",
      reset: "重置",
      mapHint: "拖动平移，滚轮或按钮缩放；点击任务打开详情",
      openTaskAria: "打开任务 #{id}：{text}",
      totalTasks: "共 {total} 个任务，当前显示 {visible} 个",
    },
    en: {
      title: "Tasks",
      viewBoard: "Board",
      viewMap: "Mind map",
      viewsLabel: "Views",
      searchPlaceholder: "Search task text or sub-agent name…",
      searchLabel: "Search tasks",
      refresh: "Refresh",
      retry: "Retry",
      loading: "Loading tasks…",
      emptyTitle: "No tasks yet",
      emptyHint: "After worker tasks are dispatched, their board and mind map appear here across sessions.",
      noMatches: "No matching tasks",
      noMatchesHint: "Try clearing the search or using another keyword.",
      authMissing: "Missing Tasks access capability. Reopen Tasks from the Launchpad.",
      authInvalid: "Tasks access capability is invalid or expired. Reopen Tasks from the Launchpad.",
      loadFailed: "Could not load tasks: {message}",
      refreshFailed: "Could not refresh tasks: {message} (keeping the last successful data)",
      columnEmpty: "No tasks",
      colPending: "Pending",
      colRunning: "Running",
      colWaiting: "Waiting user",
      colInterrupted: "Interrupted",
      colCompleted: "Completed",
      colFailed: "Failed",
      colOther: "Other",
      statusPending: "Pending",
      statusRunning: "Running",
      statusWorking: "Working",
      statusRetrying: "Retrying",
      statusWaiting: "Waiting user",
      statusInterrupted: "Interrupted",
      statusCompleted: "Completed",
      statusFailed: "Failed",
      statusSleeping: "Sleeping",
      statusUnknown: "Unknown",
      moreTodos: "{count} more",
      zoomIn: "Zoom in",
      zoomOut: "Zoom out",
      fit: "Fit viewport",
      reset: "Reset",
      mapHint: "Drag to pan, wheel or buttons to zoom; click a task to open details",
      openTaskAria: "Open task #{id}: {text}",
      totalTasks: "{total} tasks, {visible} shown",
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

  var SVG_NS = "http://www.w3.org/2000/svg";

  function svgEl(tag, attrs, children) {
    var node = document.createElementNS(SVG_NS, tag);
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
    view: "board",
    query: "",
    snapshot: null,
    hasLoaded: false,
    loading: true,
    error: "",
    authInvalid: false,
    authMessage: "",
    activated: false,
    parentOrigin: "",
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
          return readError(resp).then(function (error) {
            throw error;
          });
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
    var readerRef = null;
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
        // Subscribed successfully: reset reconnect backoff.
        state.sseBackoff = 1000;
        var reader = resp.body.getReader();
        readerRef = reader;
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
        scheduleSseReconnect();
      });
    return readerRef;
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
    if (active) {
      startCalibration();
      if (state.refresher && !state.authInvalid && access) {
        // Immediately calibrate on every activation (including re-activation
        // after the host hid this iframe away).
        state.error = "";
        state.refresher.kick();
      }
    } else {
      stopCalibration();
    }
  }

  // ---------------------------------------------------------------- render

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
    return map[key] ? t(map[key]) : (key || t("statusUnknown"));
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
      sleeping: "z",
    };
    return glyphs[key] || "•";
  }

  function todoGlyph(status) {
    var key = String(status || "").trim();
    if (key === "completed") return "✓";
    if (key === "in_progress") return "◐";
    if (key === "cancelled") return "–";
    if (key === "pending") return "○";
    return "•";
  }

  function columnLabel(key) {
    var map = {
      pending: "colPending",
      running: "colRunning",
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
    byId("view-board-btn").textContent = t("viewBoard");
    byId("view-map-btn").textContent = t("viewMap");
    var views = document.querySelector(".tasks-views");
    if (views) views.setAttribute("aria-label", t("viewsLabel"));
    var search = byId("task-search");
    search.placeholder = t("searchPlaceholder");
    search.setAttribute("aria-label", t("searchLabel"));
    byId("refresh-btn").textContent = t("refresh");
    byId("zoom-out-btn").title = t("zoomOut");
    byId("zoom-out-btn").setAttribute("aria-label", t("zoomOut"));
    byId("zoom-in-btn").title = t("zoomIn");
    byId("zoom-in-btn").setAttribute("aria-label", t("zoomIn"));
    byId("fit-btn").textContent = t("fit");
    byId("reset-btn").textContent = t("reset");
    byId("map-hint").textContent = t("mapHint");
    byId("map-svg").setAttribute("aria-label", t("viewMap"));
  }

  function showStateMessage(title, detail, retry) {
    var box = byId("state-view");
    box.textContent = "";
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

  function buildCard(task) {
    var todos = Array.isArray(task.todos) ? task.todos : [];
    var bucket = Lib.statusBucket(task.status);
    var taskText = typeof task.task === "string" ? task.task : "";
    var subName = Lib.subAgentName(state.snapshot, task);
    var card = el("button", {
      type: "button",
      className: "tasks-card",
      "data-bucket": bucket,
      "data-status": typeof task.status === "string" ? task.status : "",
      title: taskText,
    });
    var status = el("span", {
      className: "tasks-status",
      "data-bucket": bucket,
      "data-status": typeof task.status === "string" ? task.status : "",
    }, [
      el("span", { className: "tasks-status-icon", text: statusGlyph(task.status), "aria-hidden": "true" }),
      el("span", { text: statusLabel(task.status) }),
    ]);
    card.appendChild(el("div", { className: "tasks-card-head" }, [
      el("span", { className: "tasks-id", text: "#" + String(task.id) }),
      el("span", { className: "tasks-subagent", text: subName, title: subName }),
      status,
    ]));
    card.appendChild(el("div", { className: "tasks-card-text", text: taskText, title: taskText }));
    if (todos.length > 0) {
      var progress = Lib.progressFor(todos);
      var fill = el("div", { className: "tasks-progress-fill" });
      fill.style.width = progress.total > 0
        ? Math.round((progress.completed / progress.total) * 100) + "%"
        : "0%";
      card.appendChild(el("div", { className: "tasks-progress" }, [
        el("span", {
          className: "tasks-progress-label",
          text: String(progress.completed) + "/" + String(progress.total),
        }),
        el("div", { className: "tasks-progress-bar" }, [fill]),
      ]));
      var list = el("div", { className: "tasks-todos" });
      todos.slice(0, 3).forEach(function (todo) {
        var todoStatus = todo && typeof todo.status === "string" ? todo.status : "pending";
        var content = todo && typeof todo.content === "string" ? todo.content : "";
        list.appendChild(el("div", { className: "tasks-todo", "data-status": todoStatus, title: content }, [
          el("span", { className: "tasks-todo-mark", text: todoGlyph(todoStatus), "aria-hidden": "true" }),
          el("span", { className: "tasks-todo-text", text: content }),
        ]));
      });
      if (todos.length > 3) {
        list.appendChild(el("div", {
          className: "tasks-todo-more",
          text: t("moreTodos", { count: todos.length - 3 }),
        }));
      }
      card.appendChild(list);
    }
    card.addEventListener("click", function () {
      openTask(task.id);
    });
    return card;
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
    board.textContent = "";
    var columns = Lib.buildBoardColumns(tasks);
    columns.forEach(function (column) {
      var body = el("div", { className: "tasks-col-body" });
      if (column.tasks.length === 0) {
        body.appendChild(el("div", { className: "tasks-col-empty tasks-muted", text: t("columnEmpty") }));
      }
      column.tasks.forEach(function (task) {
        body.appendChild(buildCard(task));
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

  function renderMap() {
    var svg = byId("map-svg");
    while (svg.firstChild) svg.removeChild(svg.firstChild);
    state.mapGroup = null;
    var layout = Lib.layoutMindMap(state.snapshot, state.query);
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
      if (isTask) labelText = "#" + String(node.id) + " " + labelText;
      var label = Lib.truncateText(labelText, isTask ? maxChars : maxChars);
      if (isTask) {
        nodeGroup.setAttribute("aria-label", t("openTaskAria", {
          id: node.id,
          text: Lib.truncateText(node.text || "", 60),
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
    var boardView = byId("board-view");
    var mapView = byId("map-view");
    var stateView = byId("state-view");
    boardView.hidden = true;
    mapView.hidden = true;
    stateView.hidden = true;
    byId("view-board-btn").setAttribute("aria-selected", state.view === "board" ? "true" : "false");
    byId("view-map-btn").setAttribute("aria-selected", state.view === "map" ? "true" : "false");
    renderBanner();

    var snapshot = state.snapshot;
    var filtered = snapshot ? Lib.filterSnapshot(snapshot, state.query) : null;
    var hasTasks = Boolean(snapshot && snapshot.tasks.length > 0);
    var hasVisible = Boolean(filtered && filtered.tasks.length > 0);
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

    renderStatusBar(filtered.tasks.length);
    if (state.view === "board") {
      boardView.hidden = false;
      renderBoard(filtered.tasks);
    } else {
      mapView.hidden = false;
      renderMap();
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
    } catch (error) {
      /* ignore */
    }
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
    } catch (error) {
      /* ignore */
    }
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
        // Opening happens here instead of on click, because pointer capture
        // can retarget the synthetic click to the SVG root.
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
    if (!result) return;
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

  function init() {
    applyLabels();
    state.focus = Lib.createFocusCoordinator({
      messageType: "xgrass.openTaskPreview",
      send: function (message) {
        postToParent(message);
      },
    });
    state.messageHandler = onWindowMessage;
    window.addEventListener("message", onWindowMessage);

    // Android top-level WebView has no iframe parent: use the trusted native
    // message listener bridge. Desktop/Web iframes use the exact-origin
    // parent handshake; a top-level page without a bridge never messages itself.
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
          } catch (error) {
            /* ignore */
          }
        },
      });
    }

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
    byId("map-wrap").addEventListener("pointerdown", function (event) {
      if (event.target === svg || event.target === svg.ownerSVGElement) {
        /* handled by svg listener */
      }
    });
    window.addEventListener("resize", function () {
      if (state.view === "map" && state.layout) {
        var clamped = clampPan(state.panX, state.panY, state.zoom);
        state.panX = clamped.panX;
        state.panY = clamped.panY;
        applyMapTransform();
      }
    });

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

(function () {
  "use strict";

  var Lib = window.BrowserLib;
  var lang = (navigator.language || "en").toLowerCase().indexOf("zh") === 0 ? "zh" : "en";
  var TEXT = {
    zh: {
      title: "浏览器",
      newTab: "新建标签",
      empty: "没有打开的标签。新建标签只会在浏览器中打开空白页，不会访问外站。",
      newTabBtn: "新建用户标签",
      user: "用户",
      agent: "Agent",
      task: "任务",
      addressPlaceholder: "输入 http(s) 地址后回车",
      back: "后退",
      forward: "前进",
      reload: "刷新",
      connected: "已连接",
      connecting: "正在连接…",
      disconnected: "已断开",
      error: "错误",
      noAccess: "缺少 Browser 访问凭据，请从启动台重新打开 Browser。",
      appStopped: "Browser 应用已停止或重启；旧连接和工具已失效，请重新从启动台打开。",
      userHint: "用户标签仅本机用户可见；Agent 标签对本任务可见且可被任务读取。",
      agentHint: "Agent 标签：在此输入的内容可能被该任务读取。",
      closeTab: "关闭标签",
      stale: "输入已过期，已丢弃。",
      unsupportedUrl: "只允许打开 http(s) 地址。",
      canvasAria: "网页画面",
    },
    en: {
      title: "Browser",
      newTab: "New tab",
      empty: "No open tabs. A new tab starts on a blank internal page and does not visit the web.",
      newTabBtn: "New user tab",
      user: "User",
      agent: "Agent",
      task: "Task",
      addressPlaceholder: "Enter an http(s) address and press Enter",
      back: "Back",
      forward: "Forward",
      reload: "Reload",
      connected: "Connected",
      connecting: "Connecting…",
      disconnected: "Disconnected",
      error: "Error",
      noAccess: "Missing Browser access capability. Reopen Browser from the Launchpad.",
      appStopped: "The Browser app stopped or restarted; old connections and tools are invalid. Reopen it from the Launchpad.",
      userHint: "User tabs are private to you; Agent tabs are visible to and readable by their task.",
      agentHint: "Agent tab: what you type here may be read by that task.",
      closeTab: "Close tab",
      stale: "Input was stale and discarded.",
      unsupportedUrl: "Only http(s) addresses can be opened.",
      canvasAria: "Page canvas",
    },
  };
  function t(key, params) {
    var text = (TEXT[lang] && TEXT[lang][key]) || TEXT.en[key] || key;
    if (params) {
      Object.keys(params).forEach(function (name) {
        text = text.replace("{" + name + "}", String(params[name]));
      });
    }
    return text;
  }

  var access = Lib.parseAccessHash(window.location.hash, "browserAccess");
  var apiBase = "../browser";
  var state = {
    tabs: [],
    activeTabId: null,
    ws: null,
    wsReady: false,
    wsAuthed: false,
    reconnectTimer: null,
    reconnectDelay: 500,
    closedByApp: false,
    subSeq: 0,
    waitingResize: false,
    metadata: null,
    viewport: { width: 800, height: 600, dpr: 1 },
    frameSeq: 0,
    focusSeq: 0,
    dragging: false,
    lastMoveSent: 0,
    lastPoint: { x: 0, y: 0 },
    composing: false,
    pressed: {},
    drawing: false,
  };

  function byId(id) {
    return document.getElementById(id);
  }

  function el(tag, attrs, children) {
    var node = document.createElement(tag);
    if (attrs) {
      Object.keys(attrs).forEach(function (key) {
        if (key === "text") node.textContent = attrs[key];
        else if (key === "className") node.className = attrs[key];
        else if (key === "onClick") node.addEventListener("click", attrs[key]);
        else if (attrs[key] !== undefined && attrs[key] !== null) node.setAttribute(key, String(attrs[key]));
      });
    }
    (children || []).forEach(function (child) {
      if (child === null || child === undefined) return;
      node.appendChild(typeof child === "string" ? document.createTextNode(child) : child);
    });
    return node;
  }

  function showError(message) {
    var bar = byId("error-bar");
    bar.textContent = message || "";
    bar.hidden = !message;
  }

  function setStatus(status, key) {
    var node = byId("connection-status");
    node.setAttribute("data-state", status);
    node.textContent = t(key || status);
  }

  function api(method, path, body, query) {
    if (!access) return Promise.reject({ code: "UNAUTHORIZED", message: t("noAccess") });
    var url = apiBase + path + Lib.buildQuery(query || {});
    var options = { method: method, headers: { "x-browser-access": access }, cache: "no-store" };
    if (method !== "GET" && body !== undefined) {
      options.headers["content-type"] = "application/json";
      options.body = JSON.stringify(body);
    }
    return fetch(url, options).then(function (response) {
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

  function applyLabels() {
    document.title = t("title");
    byId("new-tab").title = t("newTab");
    byId("new-tab").setAttribute("aria-label", t("newTab"));
    byId("empty-text").textContent = t("empty");
    byId("empty-new").textContent = t("newTabBtn");
    byId("address").placeholder = t("addressPlaceholder");
    byId("back-btn").title = t("back");
    byId("back-btn").setAttribute("aria-label", t("back"));
    byId("forward-btn").title = t("forward");
    byId("forward-btn").setAttribute("aria-label", t("forward"));
    byId("reload-btn").title = t("reload");
    byId("reload-btn").setAttribute("aria-label", t("reload"));
    byId("canvas").setAttribute("aria-label", t("canvasAria"));
    byId("ime").setAttribute("aria-label", t("addressPlaceholder"));
  }

  // -------------------------------------------------------------- Tabs UI

  function activeTab() {
    return state.tabs.find(function (tab) { return tab.id === state.activeTabId; }) || null;
  }

  function renderTabs() {
    var list = byId("tab-list");
    list.textContent = "";
    state.tabs.forEach(function (tab) {
      var selected = tab.id === state.activeTabId;
      var isAgent = tab.owner === "worker";
      var titleText = tab.title || (tab.url && tab.url !== "about:blank" ? tab.url : (isAgent ? t("agent") + " " + String(tab.taskId || "") : t("newTab")));
      var close = el("button", {
        type: "button",
        className: "browser-tab-close",
        "aria-label": t("closeTab") + ": " + titleText,
        title: t("closeTab"),
        text: "×",
        onClick: function (event) {
          event.stopPropagation();
          void closeTab(tab.id);
        },
      });
      var tabButton = el("div", {
        className: "browser-tab",
        role: "tab",
        "aria-selected": selected ? "true" : "false",
        tabindex: "0",
        onClick: function () { selectTab(tab.id); },
        onKeydown: function (event) {
          if (event.key === "Enter" || event.key === " ") {
            event.preventDefault();
            selectTab(tab.id);
          }
        },
      }, [
        el("span", {
          className: "browser-tab-badge",
          "data-owner": tab.owner,
          text: isAgent ? t("agent") + (tab.taskId !== null && tab.taskId !== undefined ? " · " + String(tab.taskId) : "") : t("user"),
        }),
        el("span", { className: "browser-tab-title", text: titleText, title: tab.url || "" }),
        close,
      ]);
      list.appendChild(tabButton);
    });
    var current = activeTab();
    var hint = byId("tab-hint");
    if (current) {
      hint.textContent = current.owner === "worker" ? t("agentHint") : t("userHint");
      hint.hidden = false;
    } else {
      hint.hidden = true;
    }
  }

  function updateAddress() {
    var current = activeTab();
    var input = byId("address");
    if (document.activeElement !== input) {
      input.value = current && current.url && current.url !== "about:blank" ? current.url : "";
    }
  }

  function showStage() {
    var current = activeTab();
    byId("empty").hidden = Boolean(current);
    byId("canvas-wrap").hidden = !current;
    if (current) {
      layoutCanvas();
    }
  }

  function refreshTabs() {
    return api("GET", "/tabs")
      .then(function (data) {
        state.tabs = (data && data.tabs) || [];
        if (state.activeTabId && !state.tabs.some(function (tab) { return tab.id === state.activeTabId; })) {
          state.activeTabId = null;
          state.subSeq = 0;
        }
        if (!state.activeTabId && state.tabs.length > 0) {
          selectTab(state.tabs[0].id);
        }
        renderTabs();
        updateAddress();
        showStage();
        if (state.activeTabId && state.wsReady && state.subSeq === 0) {
          sendSubscribe();
        }
      })
      .catch(function (error) {
        showError(Lib.errorMessage(error));
      });
  }

  function createTab(url) {
    showError("");
    return api("POST", "/tabs", url ? { url: url } : {})
      .then(function (tab) {
        state.tabs = state.tabs.filter(function (item) { return item.id !== tab.id; }).concat([tab]);
        renderTabs();
        selectTab(tab.id);
        return tab;
      })
      .catch(function (error) {
        showError(Lib.errorMessage(error));
      });
  }

  function closeTab(tabId) {
    return api("DELETE", "/tabs/" + encodeURIComponent(tabId))
      .then(function () {
        state.tabs = state.tabs.filter(function (tab) { return tab.id !== tabId; });
        if (state.activeTabId === tabId) {
          state.activeTabId = state.tabs.length ? state.tabs[0].id : null;
          state.subSeq = 0;
          state.frameSeq = 0;
          clearCanvas();
          if (state.activeTabId && state.wsReady) {
            sendSubscribe();
          } else if (state.activeTabId && !state.wsReady) {
            connectWs();
          }
        }
        renderTabs();
        updateAddress();
        showStage();
      })
      .catch(function (error) {
        showError(Lib.errorMessage(error));
      });
  }

  function selectTab(tabId) {
    if (!tabId) return;
    state.activeTabId = tabId;
    state.subSeq = 0;
    state.frameSeq = 0;
    state.waitingResize = false;
    clearCanvas();
    renderTabs();
    updateAddress();
    showStage();
    if (state.wsReady) {
      sendSubscribe();
    } else {
      connectWs();
    }
  }

  function clearCanvas() {
    var canvas = byId("canvas");
    var ctx = canvas.getContext("2d");
    if (ctx) ctx.clearRect(0, 0, canvas.width, canvas.height);
    state.metadata = null;
    state.drawing = false;
  }

  // ------------------------------------------------------------- WebSocket

  function connectWs() {
    if (!access || state.closedByApp) return;
    if (state.ws && (state.ws.readyState === WebSocket.OPEN || state.ws.readyState === WebSocket.CONNECTING)) return;
    var wsUrl = Lib.buildWsUrl(window.location.href, "../browser/stream");
    if (!wsUrl) {
      showError(t("noAccess"));
      return;
    }
    setStatus("connecting", "connecting");
    var socket;
    try {
      socket = new WebSocket(wsUrl);
    } catch (error) {
      showError(Lib.errorMessage(error));
      scheduleReconnect();
      return;
    }
    state.ws = socket;
    state.wsReady = false;
    state.wsAuthed = false;
    socket.onopen = function () {
      socket.send(JSON.stringify({ type: "auth", access: access }));
    };
    socket.onmessage = function (event) {
      var msg;
      try {
        msg = JSON.parse(event.data);
      } catch (error) {
        return;
      }
      handleWsMessage(msg);
    };
    socket.onerror = function () {
      setStatus("error", "error");
    };
    socket.onclose = function () {
      if (state.ws === socket) {
        state.ws = null;
        state.wsReady = false;
        state.wsAuthed = false;
        state.subSeq = 0;
      }
      if (!state.closedByApp) {
        setStatus("disconnected", "disconnected");
        scheduleReconnect();
      }
    };
  }

  function scheduleReconnect() {
    if (state.reconnectTimer || state.closedByApp || !access) return;
    var delay = state.reconnectDelay;
    state.reconnectDelay = Math.min(3000, state.reconnectDelay * 2);
    state.reconnectTimer = window.setTimeout(function () {
      state.reconnectTimer = null;
      void refreshTabs();
      connectWs();
    }, delay);
  }

  function wsSend(payload) {
    if (!state.wsReady || !state.ws || state.ws.readyState !== WebSocket.OPEN) return false;
    try {
      state.ws.send(JSON.stringify(payload));
      return true;
    } catch (error) {
      return false;
    }
  }

  function handleWsMessage(msg) {
    if (!msg || typeof msg !== "object") return;
    switch (msg.type) {
      case "auth_ok":
        state.wsAuthed = true;
        state.wsReady = true;
        state.reconnectDelay = 500;
        setStatus("connected", "connected");
        showError("");
        if (state.activeTabId) sendSubscribe();
        break;
      case "tabs":
        state.tabs = Array.isArray(msg.tabs) ? msg.tabs : [];
        if (state.activeTabId && !state.tabs.some(function (tab) { return tab.id === state.activeTabId; })) {
          state.activeTabId = null;
          state.subSeq = 0;
          clearCanvas();
          if (state.tabs.length) {
            selectTab(state.tabs[0].id);
            return;
          }
        }
        if (!state.activeTabId && state.tabs.length) {
          selectTab(state.tabs[0].id);
          return;
        }
        renderTabs();
        updateAddress();
        showStage();
        break;
      case "subscribed":
        if (msg.tabId !== state.activeTabId) break;
        state.waitingResize = false;
        state.subSeq = Number(msg.seq) || 0;
        state.frameSeq = 0;
        state.viewport = Lib.clampViewport(msg.width, msg.height, msg.dpr);
        state.metadata = {
          viewportWidth: state.viewport.width,
          viewportHeight: state.viewport.height,
          dpr: state.viewport.dpr,
        };
        layoutCanvas();
        break;
      case "frame":
        if (msg.tabId !== state.activeTabId) break;
        if (state.waitingResize) break;
        if (!state.subSeq || Number(msg.seq) !== state.subSeq) break;
        if (Number(msg.seq) < state.frameSeq) break;
        state.frameSeq = Number(msg.seq);
        drawFrame(msg.data, msg.metadata || {});
        break;
      case "closed":
        if (msg.reason === "app_stopped") {
          state.closedByApp = true;
          state.wsReady = false;
          state.subSeq = 0;
          showError(t("appStopped"));
          setStatus("disconnected", "disconnected");
          if (state.ws) {
            try { state.ws.close(); } catch (error) { /* ignore */ }
          }
          break;
        }
        if (msg.tabId) {
          state.tabs = state.tabs.filter(function (tab) { return tab.id !== msg.tabId; });
          if (state.activeTabId === msg.tabId) {
            state.activeTabId = null;
            state.subSeq = 0;
            clearCanvas();
            if (state.tabs.length) {
              selectTab(state.tabs[0].id);
              return;
            }
          }
          renderTabs();
          updateAddress();
          showStage();
        }
        break;
      case "error":
        showError(Lib.errorMessage(msg));
        if (msg.code === "TAB_NOT_FOUND") {
          state.subSeq = 0;
          void refreshTabs();
        } else if (msg.code === "STALE_SUBSCRIPTION") {
          /* late input discarded by server */
        }
        break;
      default:
        break;
    }
  }

  function computeViewport(type) {
    var stage = byId("stage");
    var dpr = window.devicePixelRatio || 1;
    var width = stage.clientWidth || 800;
    var height = stage.clientHeight || 600;
    var clamped = Lib.clampViewport(width, height, dpr);
    if (type === "resize" && state.subSeq && state.metadata) {
      // Keep the page viewport dimensions from the subscription; only dpr and
      // available stage size changed subtly. New resize still uses stage size.
    }
    return clamped;
  }

  function sendSubscribe() {
    if (!state.activeTabId) return;
    var vp = computeViewport("subscribe");
    state.viewport = vp;
    state.waitingResize = false;
    wsSend({ type: "subscribe", tabId: state.activeTabId, width: vp.width, height: vp.height, dpr: vp.dpr });
  }

  var resizeTimer = null;
  function onStageResize() {
    if (resizeTimer) window.clearTimeout(resizeTimer);
    resizeTimer = window.setTimeout(function () {
      resizeTimer = null;
      if (!state.activeTabId || !state.wsReady || !state.subSeq) {
        layoutCanvas();
        return;
      }
      var vp = computeViewport("resize");
      state.waitingResize = true;
      wsSend({ type: "resize", width: vp.width, height: vp.height, dpr: vp.dpr });
    }, 120);
  }

  function metaViewport(meta) {
    var m = meta || state.metadata || state.viewport;
    return {
      viewportWidth: Number(m.viewportWidth) || state.viewport.width,
      viewportHeight: Number(m.viewportHeight) || state.viewport.height,
      dpr: Number(m.dpr) || state.viewport.dpr,
    };
  }

  function layoutCanvas() {
    var canvas = byId("canvas");
    var stage = byId("stage");
    var meta = metaViewport(state.metadata);
    var box = Lib.fitCanvasBox(stage.clientWidth || 800, stage.clientHeight || 600, meta.viewportWidth, meta.viewportHeight);
    canvas.style.width = box.width + "px";
    canvas.style.height = box.height + "px";
  }

  function drawFrame(data, metadata) {
    if (typeof data !== "string" || !data) return;
    state.metadata = metadata || state.metadata;
    var seqAtLoad = state.frameSeq;
    var img = new Image();
    img.onload = function () {
      if (state.frameSeq !== seqAtLoad || !state.activeTabId) return;
      var canvas = byId("canvas");
      canvas.width = img.naturalWidth || img.width || 1;
      canvas.height = img.naturalHeight || img.height || 1;
      var ctx = canvas.getContext("2d");
      if (!ctx) return;
      ctx.drawImage(img, 0, 0);
      state.drawing = true;
      layoutCanvas();
    };
    img.src = "data:image/jpeg;base64," + data;
  }

  // ---------------------------------------------------------- Input events

  function currentMeta() {
    return metaViewport(state.metadata);
  }

  function pointFromEvent(event) {
    var canvas = byId("canvas");
    var rect = canvas.getBoundingClientRect();
    return Lib.mapCanvasPoint(event.clientX, event.clientY, rect, currentMeta());
  }

  function sendPointer(type, point, button) {
    if (!state.subSeq) return;
    wsSend({
      type: "pointer",
      event: type,
      x: point.x,
      y: point.y,
      button: button || "left",
      seq: state.subSeq,
    });
  }

  function focusInput() {
    var ime = byId("ime");
    try {
      ime.focus({ preventScroll: true });
    } catch (error) {
      ime.focus();
    }
  }

  function releaseInputs() {
    Object.keys(state.pressed).forEach(function (key) {
      var pressed = state.pressed[key];
      wsSend({
        type: "key",
        phase: "up",
        key: pressed.key,
        code: pressed.code,
        modifiers: 0,
        seq: state.subSeq,
      });
    });
    state.pressed = {};
    if (state.dragging) {
      state.dragging = false;
      sendPointer("mouseReleased", state.lastPoint, "left");
    }
  }

  function wireInputs() {
    var canvas = byId("canvas");
    canvas.addEventListener("pointerdown", function (event) {
      if (event.button !== 0) return;
      focusInput();
      try { canvas.setPointerCapture(event.pointerId); } catch (error) { /* ignore */ }
      var point = pointFromEvent(event);
      state.lastPoint = point;
      state.dragging = true;
      sendPointer("mousePressed", point, "left");
      event.preventDefault();
    });
    canvas.addEventListener("pointermove", function (event) {
      var now = performance.now();
      if (now - state.lastMoveSent < 30 && !state.dragging) return;
      state.lastMoveSent = now;
      var point = pointFromEvent(event);
      state.lastPoint = point;
      sendPointer("mouseMoved", point, "none");
    });
    var endPointer = function (event) {
      if (!state.dragging) return;
      state.dragging = false;
      var point = pointFromEvent(event);
      state.lastPoint = point;
      sendPointer("mouseReleased", point, "left");
    };
    canvas.addEventListener("pointerup", endPointer);
    canvas.addEventListener("pointercancel", endPointer);
    canvas.addEventListener("contextmenu", function (event) { event.preventDefault(); });
    canvas.addEventListener("wheel", function (event) {
      if (!state.subSeq) return;
      event.preventDefault();
      var point = pointFromEvent(event);
      wsSend({
        type: "wheel",
        deltaX: event.deltaX,
        deltaY: event.deltaY,
        x: point.x,
        y: point.y,
        seq: state.subSeq,
      });
    }, { passive: false });

    var ime = byId("ime");
    ime.addEventListener("compositionstart", function () { state.composing = true; });
    ime.addEventListener("compositionend", function (event) {
      state.composing = false;
      var text = event.data || ime.value;
      ime.value = "";
      if (text) wsSend({ type: "text", text: text, seq: state.subSeq });
    });
    ime.addEventListener("input", function () {
      if (state.composing) return;
      var text = ime.value;
      ime.value = "";
      if (text) wsSend({ type: "text", text: text, seq: state.subSeq });
    });
    ime.addEventListener("paste", function (event) {
      event.preventDefault();
      var text = event.clipboardData ? event.clipboardData.getData("text") : "";
      if (text) wsSend({ type: "text", text: text, seq: state.subSeq });
    });
    var isKeyCommand = function (event) {
      var mods = Lib.modifiersBitmask(event);
      if (mods & (1 | 2 | 4)) return true;
      return ["Enter", "Backspace", "Delete", "Tab", "Escape", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown", "F5", "F11", "F12"].indexOf(event.key) !== -1;
    };
    ime.addEventListener("keydown", function (event) {
      if (state.composing) return;
      if (!isKeyCommand(event)) return; // printable text arrives through input/composition
      event.preventDefault();
      if (event.repeat && event.ctrlKey && (event.key === "c" || event.key === "v")) {
        return;
      }
      state.pressed[event.code || event.key] = { key: event.key, code: event.code };
      wsSend({
        type: "key",
        phase: "down",
        key: event.key,
        code: event.code || "",
        modifiers: Lib.modifiersBitmask(event),
        seq: state.subSeq,
      });
    });
    ime.addEventListener("keyup", function (event) {
      var id = event.code || event.key;
      if (!state.pressed[id]) return;
      event.preventDefault();
      delete state.pressed[id];
      wsSend({
        type: "key",
        phase: "up",
        key: event.key,
        code: event.code || "",
        modifiers: Lib.modifiersBitmask(event),
        seq: state.subSeq,
      });
    });
    window.addEventListener("blur", releaseInputs);
    window.addEventListener("resize", onStageResize);
    if (typeof ResizeObserver === "function") {
      new ResizeObserver(onStageResize).observe(byId("stage"));
    }
  }

  // ----------------------------------------------------------------- Focus

  function pollFocus() {
    if (!access) return;
    var url = "../focus" + Lib.buildQuery({ after: state.focusSeq, wait: 20000 });
    fetch(url, { method: "GET", headers: { "x-browser-access": access }, cache: "no-store" })
      .then(function (response) {
        if (!response.ok) throw new Error("focus poll failed");
        return response.json();
      })
      .then(function (data) {
        var intent = data && data.intent;
        if (intent && typeof intent.seq === "number" && intent.seq > state.focusSeq) {
          state.focusSeq = intent.seq;
          if (intent.kind === "tab" && intent.id) {
            var exists = state.tabs.some(function (tab) { return tab.id === intent.id; });
            if (exists) {
              selectTab(intent.id);
            } else {
              void refreshTabs().then(function () {
                if (state.tabs.some(function (tab) { return tab.id === intent.id; })) {
                  selectTab(intent.id);
                }
              });
            }
          }
        }
      })
      .catch(function () {})
      .finally(function () {
        window.setTimeout(pollFocus, 400);
      });
  }

  // ---------------------------------------------------------------- Wiring

  function navigateFromAddress() {
    if (!state.activeTabId || !state.subSeq) {
      showError(t("noAccess"));
      return;
    }
    var input = byId("address");
    var raw = input.value.trim();
    if (!raw) return;
    var normalized = Lib.normalizeAddress(raw);
    if (!/^https?:\/\//i.test(normalized)) {
      showError(t("unsupportedUrl"));
      return;
    }
    showError("");
    var ok = wsSend({ type: "navigate", url: normalized, seq: state.subSeq });
    if (!ok) showError(t("stale"));
    input.blur();
  }

  function init() {
    applyLabels();
    byId("new-tab").addEventListener("click", function () { void createTab(null); });
    byId("empty-new").addEventListener("click", function () { void createTab(null); });
    byId("back-btn").addEventListener("click", function () {
      wsSend({ type: "back", seq: state.subSeq });
    });
    byId("forward-btn").addEventListener("click", function () {
      wsSend({ type: "forward", seq: state.subSeq });
    });
    byId("reload-btn").addEventListener("click", function () {
      wsSend({ type: "reload", seq: state.subSeq });
    });
    byId("address-form").addEventListener("submit", function (event) {
      event.preventDefault();
      navigateFromAddress();
    });
    wireInputs();
    if (!access) {
      showError(t("noAccess"));
      setStatus("error", "error");
      byId("empty").hidden = false;
      byId("empty-text").textContent = t("noAccess");
      byId("empty-new").hidden = true;
      return;
    }
    void refreshTabs().then(function () {
      connectWs();
    });
    pollFocus();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();

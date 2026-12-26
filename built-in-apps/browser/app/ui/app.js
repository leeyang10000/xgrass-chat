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
      webrtcDirect: "WebRTC 直连",
      relayPreview: "中继",
      localPreview: "本地预览",
      noAccess: "缺少 Browser 访问凭据，请从启动台重新打开 Browser。",
      appStopped: "Browser 应用已停止或重启；旧连接和工具已失效，请重新从启动台打开。",
      userHint: "用户标签仅本机用户可见；Agent 标签对本任务可见且可被任务读取。",
      agentHint: "Agent 标签：在此输入的内容可能被该任务读取。",
      closeTab: "关闭标签",
      takeControl: "获取控制",
      releaseControl: "交还控制",
      agentControllingHint: "智能体正在控制此页面。获取控制后可操作，操作内容可能被该任务读取。",
      quality: "画质",
      qualitySmooth: "流畅",
      qualityBalanced: "均衡",
      qualitySharp: "清晰",
      stale: "输入已过期，已丢弃。",
      busy: "输入过快，浏览器尚未处理完上一批操作，请稍候再试。",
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
      webrtcDirect: "WebRTC direct",
      relayPreview: "Relay",
      localPreview: "Local preview",
      noAccess: "Missing Browser access capability. Reopen Browser from the Launchpad.",
      appStopped: "The Browser app stopped or restarted; old connections and tools are invalid. Reopen it from the Launchpad.",
      userHint: "User tabs are private to you; Agent tabs are visible to and readable by their task.",
      agentHint: "Agent tab: what you type here may be read by that task.",
      closeTab: "Close tab",
      takeControl: "Take control",
      releaseControl: "Return control",
      agentControllingHint: "The agent is controlling this page. Take control to interact; what you do may be read by this task.",
      quality: "Quality",
      qualitySmooth: "Smooth",
      qualityBalanced: "Balanced",
      qualitySharp: "Sharp",
      stale: "Input was stale and discarded.",
      busy: "Input is arriving too fast for the browser to process; please wait a moment.",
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

  function loadQuality() {
    try {
      return Lib.normalizeQuality(window.localStorage.getItem("xgrass.browser.quality"));
    } catch (error) {
      return "balanced";
    }
  }

  function saveQuality(value) {
    try {
      window.localStorage.setItem("xgrass.browser.quality", value);
    } catch (error) {
      /* storage may be unavailable */
    }
  }

  var access = Lib.parseAccessHash(window.location.hash, "browserAccess");
  var apiBase = Lib.hostCapabilityBase(window.location.pathname, "browser");
  var focusUrl = Lib.hostFocusPath(window.location.pathname);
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
    lastSubscribeKey: "",
    waitingResize: false,
    metadata: null,
    viewport: { width: 800, height: 600, dpr: 1 },
    lastFrameId: 0,
    shownFrameId: 0,
    binaryFrames: false,
    capabilities: [],
    relay: false,
    streamVisible: true,
    panelVisible: true,
    rtc: null,
    frameScheduler: null,
    readyPaint: null,
    paintScheduled: false,
    focusSeq: 0,
    dragging: false,
    lastMoveSent: 0,
    lastMovePoint: null,
    lastPressAt: 0,
    lastPressPoint: null,
    lastPressButton: "",
    lastClickCount: 1,
    lastPoint: { x: 0, y: 0 },
    composing: false,
    pressed: {},
    drawing: false,
    quality: loadQuality(),
    tabBusy: false,
    touchGesture: null,
    wheelCoalescer: null,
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
        else if (key === "disabled") node.disabled = Boolean(attrs[key]);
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

  function connectionLabelKey() {
    if (state.rtc && state.rtc.presented) return "webrtcDirect";
    if (state.relay) return "relayPreview";
    return "localPreview";
  }

  function setStatus(status, key) {
    var node = byId("connection-status");
    node.setAttribute("data-state", status);
    if (status === "connected" && !key) key = connectionLabelKey();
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
    var quality = byId("quality");
    quality.setAttribute("aria-label", t("quality"));
    quality.querySelector('option[value="smooth"]').textContent = t("qualitySmooth");
    quality.querySelector('option[value="balanced"]').textContent = t("qualityBalanced");
    quality.querySelector('option[value="sharp"]').textContent = t("qualitySharp");
    quality.value = state.quality;
  }

  // -------------------------------------------------------------- Tabs UI

  function activeTab() {
    return state.tabs.find(function (tab) { return tab.id === state.activeTabId; }) || null;
  }

  function tabHeldByAgent(tab) {
    return Boolean(tab) && tab.owner === "worker" && tab.controller !== "user";
  }

  function isControlLocked() {
    return tabHeldByAgent(activeTab());
  }

  function normalizeTab(tab, previous) {
    var copy = {};
    Object.keys(tab || {}).forEach(function (key) { copy[key] = tab[key]; });
    if (copy.controller !== "agent" && copy.controller !== "user") {
      copy.controller = copy.owner === "worker"
        ? (previous && (previous.controller === "user" || previous.controller === "agent") ? previous.controller : "agent")
        : "user";
    }
    return copy;
  }

  function applyTabs(list) {
    var previous = {};
    state.tabs.forEach(function (tab) { previous[tab.id] = tab; });
    state.tabs = (Array.isArray(list) ? list : []).map(function (tab) {
      return normalizeTab(tab, previous[tab.id]);
    });
  }

  function sendControl(type, tabId) {
    if (!tabId) return;
    wsSend({ type: type, tabId: tabId });
  }

  function renderControlOverlay() {
    var held = tabHeldByAgent(activeTab());
    var overlay = byId("control-overlay");
    overlay.hidden = !held;
    byId("control-overlay-text").textContent = t("agentControllingHint");
    byId("control-overlay-btn").textContent = t("takeControl");
    byId("address").disabled = held;
    byId("back-btn").disabled = held;
    byId("forward-btn").disabled = held;
    byId("reload-btn").disabled = held;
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
        disabled: state.tabBusy,
        onClick: function (event) {
          event.stopPropagation();
          void closeTab(tab.id);
        },
      });
      var children = [
        el("span", {
          className: "browser-tab-badge",
          "data-owner": tab.owner,
          text: isAgent ? t("agent") + (tab.taskId !== null && tab.taskId !== undefined ? " · " + String(tab.taskId) : "") : t("user"),
        }),
        el("span", { className: "browser-tab-title", text: titleText, title: tab.url || "" }),
      ];
      if (isAgent) {
        var held = tabHeldByAgent(tab);
        var controlType = held ? "takeControl" : "releaseControl";
        children.push(el("button", {
          type: "button",
          className: "browser-tab-control",
          text: t(controlType),
          onClick: function (event) {
            event.stopPropagation();
            sendControl(controlType, tab.id);
          },
        }));
      }
      children.push(close);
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
      }, children);
      list.appendChild(tabButton);
    });
    byId("new-tab").disabled = state.tabBusy;
    byId("empty-new").disabled = state.tabBusy;
    var current = activeTab();
    var hint = byId("tab-hint");
    if (current) {
      hint.textContent = tabHeldByAgent(current)
        ? t("agentControllingHint")
        : current.owner === "worker" ? t("agentHint") : t("userHint");
      hint.hidden = false;
    } else {
      hint.hidden = true;
    }
    renderControlOverlay();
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
        applyTabs(data && data.tabs);
        if (state.activeTabId && !state.tabs.some(function (tab) { return tab.id === state.activeTabId; })) {
          state.activeTabId = null;
          state.subSeq = 0;
          state.lastSubscribeKey = "";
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
    if (state.tabBusy) return Promise.resolve();
    state.tabBusy = true;
    renderTabs();
    showError("");
    return api("POST", "/tabs", url ? { url: url } : {})
      .then(function (tab) {
        var normalized = normalizeTab(tab, null);
        state.tabs = state.tabs.filter(function (item) { return item.id !== normalized.id; }).concat([normalized]);
        renderTabs();
        selectTab(normalized.id);
        return normalized;
      })
      .catch(function (error) {
        showError(Lib.errorMessage(error));
      })
      .finally(function () {
        state.tabBusy = false;
        renderTabs();
      });
  }

  function closeTab(tabId) {
    if (state.tabBusy) return Promise.resolve();
    state.tabBusy = true;
    renderTabs();
    return api("DELETE", "/tabs/" + encodeURIComponent(tabId))
      .then(function () {
        state.tabs = state.tabs.filter(function (tab) { return tab.id !== tabId; });
        if (state.activeTabId === tabId) {
          state.activeTabId = state.tabs.length ? state.tabs[0].id : null;
          state.subSeq = 0;
          state.lastSubscribeKey = "";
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
      })
      .finally(function () {
        state.tabBusy = false;
        renderTabs();
      });
  }

  function selectTab(tabId) {
    if (!tabId) return;
    if (tabId === state.activeTabId && state.subSeq && state.wsReady && !state.waitingResize) return;
    stopRtc("tab-change", true);
    state.activeTabId = tabId;
    state.subSeq = 0;
    state.lastSubscribeKey = "";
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

  function resetStreamFrames() {
    if (state.frameScheduler) state.frameScheduler.reset();
    if (state.readyPaint && state.readyPaint.decoded && typeof state.readyPaint.decoded.close === "function") {
      try { state.readyPaint.decoded.close(); } catch (error) { /* ignore */ }
    }
    state.readyPaint = null;
    state.paintScheduled = false;
    state.lastFrameId = 0;
    state.shownFrameId = 0;
  }

  function clearCanvas() {
    resetStreamFrames();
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
    var wsUrl = Lib.buildWsUrl(window.location.href, apiBase + "/stream");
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
    state.binaryFrames = false;
    state.capabilities = [];
    socket.binaryType = "arraybuffer";
    socket.onopen = function () {
      socket.send(JSON.stringify({ type: "auth", access: access, capabilities: ["binary-jpeg-v1", "webrtc-v1"] }));
    };
    socket.onmessage = function (event) {
      if (event.data instanceof ArrayBuffer) {
        handleBinaryFrame(event.data);
        return;
      }
      if (event.data && typeof event.data === "object" && typeof event.data.arrayBuffer === "function") {
        event.data.arrayBuffer().then(handleBinaryFrame).catch(function () {});
        return;
      }
      if (typeof event.data !== "string") return;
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
        stopRtc("ws-close", true);
        state.ws = null;
        state.wsReady = false;
        state.wsAuthed = false;
        state.subSeq = 0;
        state.lastSubscribeKey = "";
        state.binaryFrames = false;
        state.capabilities = [];
        state.relay = false;
        state.waitingResize = false;
        state.streamVisible = true;
        clearCanvas();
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
        state.capabilities = Array.isArray(msg.capabilities) ? msg.capabilities : [];
        state.binaryFrames = state.capabilities.indexOf("binary-jpeg-v1") !== -1;
        state.relay = Boolean(msg.relay);
        setStatus("connected");
        showError("");
        if (state.activeTabId) sendSubscribe();
        break;
      case "tabs":
        applyTabs(msg.tabs);
        if (state.activeTabId && !state.tabs.some(function (tab) { return tab.id === state.activeTabId; })) {
          state.activeTabId = null;
          state.subSeq = 0;
          state.lastSubscribeKey = "";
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
        resetStreamFrames();
        state.viewport = Lib.clampViewport(msg.width, msg.height, msg.dpr);
        state.lastSubscribeKey = subscriptionKey(state.activeTabId, state.viewport);
        state.metadata = {
          viewportWidth: state.viewport.width,
          viewportHeight: state.viewport.height,
          dpr: state.viewport.dpr,
        };
        state.streamVisible = true;
        layoutCanvas();
        if (!effectiveVisible()) {
          state.streamVisible = false;
          stopRtc("hidden", true);
          if (state.binaryFrames && state.subSeq) {
            wsSend({ type: "setVisible", visible: false });
          }
        } else {
          startRtcIfCapable();
        }
        break;
      case "rtcAnswer":
        handleRtcAnswer(msg);
        break;
      case "rtcIce":
        handleRtcIce(msg);
        break;
      case "rtcStop":
        if (state.rtc && msg.rtcId === state.rtc.rtcId) {
          fallbackFromRtc("host-stop");
        }
        break;
      case "frame":
        acceptJsonFrame(msg);
        break;
      case "control":
        if (msg.tabId) {
          var controlled = state.tabs.find(function (tab) { return tab.id === msg.tabId; });
          if (controlled) {
            controlled.controller = msg.controller === "user" ? "user" : "agent";
            renderTabs();
            renderControlOverlay();
          }
        }
        break;
      case "closed":
        if (msg.reason === "app_stopped") {
          state.closedByApp = true;
          state.wsReady = false;
          state.subSeq = 0;
          state.lastSubscribeKey = "";
          resetStreamFrames();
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
            state.lastSubscribeKey = "";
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
        if (msg.code === "BUSY") {
          showError(t("busy"));
          break;
        }
        if (msg.code === "RTC_UNSUPPORTED" || msg.code === "RTC_BUSY" || msg.code === "RTC_FAILED") {
          fallbackFromRtc(msg.code);
          break;
        }
        showError(Lib.errorMessage(msg));
        if (state.waitingResize && (msg.code === "BROWSER_STREAM_FAILED" || msg.code === "INVALID_ARGUMENTS" || msg.code === "BROWSER_EXITED")) {
          state.waitingResize = false;
        }
        if (msg.code === "TAB_NOT_FOUND") {
          state.subSeq = 0;
          state.lastSubscribeKey = "";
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

  function subscriptionKey(tabId, vp) {
    return String(tabId) + "|" + vp.width + "x" + vp.height + "@" + vp.dpr + "|" + state.quality;
  }

  function sendSubscribe(force) {
    if (!state.activeTabId) return;
    var vp = computeViewport("subscribe");
    var key = subscriptionKey(state.activeTabId, vp);
    if (!force && state.subSeq && !state.waitingResize && key === state.lastSubscribeKey) return;
    state.viewport = vp;
    state.waitingResize = false;
    state.lastSubscribeKey = key;
    wsSend({ type: "subscribe", tabId: state.activeTabId, width: vp.width, height: vp.height, dpr: vp.dpr, quality: state.quality });
  }

  function effectiveVisible() {
    return state.panelVisible && !document.hidden;
  }

  function applyVisibility(force) {
    var visible = effectiveVisible();
    if (!force && visible === state.streamVisible) return;
    state.streamVisible = visible;
    if (!state.activeTabId || !state.subSeq) {
      if (!visible) resetStreamFrames();
      return;
    }
    wsSend({ type: "setVisible", visible: visible });
    if (!visible) {
      stopRtc("hidden", true);
      resetStreamFrames();
      return;
    }
    startRtcIfCapable();
  }

  var resizeTimer = null;
  function onStageResize() {
    if (resizeTimer) window.clearTimeout(resizeTimer);
    resizeTimer = window.setTimeout(function () {
      resizeTimer = null;
      if (!effectiveVisible()) {
        layoutCanvas();
        return;
      }
      if (!state.activeTabId || !state.wsReady || !state.subSeq) {
        layoutCanvas();
        return;
      }
      var vp = computeViewport("resize");
      state.waitingResize = true;
      state.lastSubscribeKey = subscriptionKey(state.activeTabId, vp);
      if (!wsSend({ type: "resize", width: vp.width, height: vp.height, dpr: vp.dpr, quality: state.quality })) {
        state.waitingResize = false;
      }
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

  function isCrispScale(scale) {
    return Math.abs((Number(scale) || 0) - 1) < 0.02;
  }

  function layoutCanvas() {
    var canvas = byId("canvas");
    var video = byId("preview-video");
    var stage = byId("stage");
    var meta = metaViewport(state.metadata);
    var box = Lib.fitCanvasBox(stage.clientWidth || 800, stage.clientHeight || 600, meta.viewportWidth, meta.viewportHeight);
    canvas.style.width = box.width + "px";
    canvas.style.height = box.height + "px";
    canvas.style.imageRendering = isCrispScale(box.scale) ? "crisp-edges" : "auto";
    if (video) {
      video.style.width = box.width + "px";
      video.style.height = box.height + "px";
    }
  }

  function previewSurface() {
    var video = byId("preview-video");
    if (video && state.rtc && state.rtc.presented && !video.hidden) return video;
    return byId("canvas");
  }

  function setVideoVisible(visible) {
    var video = byId("preview-video");
    var canvas = byId("canvas");
    if (!video) return;
    video.hidden = !visible;
    canvas.hidden = Boolean(visible);
    if (!visible) {
      try { video.srcObject = null; } catch (error) { /* ignore */ }
    }
    layoutCanvas();
  }

  function rtcCapable() {
    return Lib.hasWebRtcCapability(state.capabilities)
      && typeof RTCPeerConnection === "function"
      && effectiveVisible()
      && state.wsReady
      && state.subSeq
      && state.activeTabId;
  }

  function startRtcIfCapable() {
    if (!rtcCapable()) return;
    if (state.rtc && state.rtc.pc && state.rtc.tabId === state.activeTabId && state.rtc.pc.connectionState !== "failed") {
      state.rtc.seq = state.subSeq;
      return;
    }
    void startRtc();
  }

  function startRtc() {
    if (!rtcCapable()) return;
    var generation = (state.rtc && state.rtc.generation ? state.rtc.generation : 0) + 1;
    stopRtc("restart", true);
    var pc;
    try {
      pc = new RTCPeerConnection({ iceServers: [] });
    } catch (error) {
      return;
    }
    var rtc = {
      pc: pc,
      rtcId: null,
      seq: state.subSeq,
      tabId: state.activeTabId,
      presented: false,
      retry: state.rtc && state.rtc.retry ? state.rtc.retry : 0,
      timer: null,
      iceQueue: [],
      generation: generation,
      pendingRemoteIce: [],
    };
    state.rtc = rtc;
    try {
      pc.addTransceiver("video", { direction: "recvonly" });
    } catch (error) {
      fallbackFromRtc("no-transceiver");
      return;
    }
    pc.onicecandidate = function (event) {
      if (!state.rtc || state.rtc.generation !== generation) return;
      if (!event.candidate) return;
      var payload = event.candidate.toJSON ? event.candidate.toJSON() : {
        candidate: event.candidate.candidate,
        sdpMid: event.candidate.sdpMid,
        sdpMLineIndex: event.candidate.sdpMLineIndex,
      };
      if (state.rtc.rtcId) {
        wsSend({ type: "rtcIce", seq: state.rtc.seq, rtcId: state.rtc.rtcId, candidate: payload });
      } else if (state.rtc.iceQueue.length < 32) {
        state.rtc.iceQueue.push(payload);
      }
    };
    pc.onconnectionstatechange = function () {
      if (!state.rtc || state.rtc.generation !== generation) return;
      var conn = pc.connectionState;
      if (conn === "failed") fallbackFromRtc("failed");
      else if (conn === "disconnected") {
        window.setTimeout(function () {
          if (!state.rtc || state.rtc.generation !== generation) return;
          if (pc.connectionState === "disconnected" || pc.connectionState === "failed") {
            fallbackFromRtc("disconnected");
          }
        }, 1000);
      }
    };
    pc.ontrack = function (event) {
      if (!state.rtc || state.rtc.generation !== generation) return;
      var stream = event.streams && event.streams[0];
      var video = byId("preview-video");
      if (!video) return;
      video.srcObject = stream || new MediaStream(event.track ? [event.track] : []);
      video.muted = true;
      var presented = false;
      function markPresented() {
        if (presented || !state.rtc || state.rtc.generation !== generation) return;
        if (!(video.videoWidth > 0 && video.videoHeight > 0)) return;
        presented = true;
        if (rtc.timer) {
          window.clearTimeout(rtc.timer);
          rtc.timer = null;
        }
        state.rtc.presented = true;
        state.rtc.retry = 0;
        setVideoVisible(true);
        setStatus("connected");
        wsSend({ type: "rtcPresented", seq: state.rtc.seq, rtcId: state.rtc.rtcId });
      }
      if (typeof video.requestVideoFrameCallback === "function") {
        video.requestVideoFrameCallback(function () { markPresented(); });
      }
      video.addEventListener("playing", markPresented);
      video.addEventListener("loadeddata", markPresented);
      var play = video.play();
      if (play && typeof play.catch === "function") play.catch(function () {});
    };
    rtc.timer = window.setTimeout(function () {
      if (!state.rtc || state.rtc.generation !== generation || state.rtc.presented) return;
      fallbackFromRtc("first-frame-timeout");
    }, 5000);
    pc.createOffer({ offerToReceiveVideo: true, offerToReceiveAudio: false })
      .then(function (offer) {
        if (!state.rtc || state.rtc.generation !== generation) return null;
        return pc.setLocalDescription(offer).then(function () { return offer; });
      })
      .then(function (offer) {
        if (!offer || !state.rtc || state.rtc.generation !== generation) return;
        wsSend({
          type: "rtcOffer",
          tabId: state.activeTabId,
          seq: state.subSeq,
          sdp: offer.sdp,
        });
      })
      .catch(function () {
        fallbackFromRtc("offer-failed");
      });
  }

  function handleRtcAnswer(msg) {
    if (!state.rtc || !state.rtc.pc) return;
    if (msg.tabId && msg.tabId !== state.activeTabId) return;
    if (Number(msg.seq) !== state.rtc.seq && Number(msg.seq) !== state.subSeq) return;
    state.rtc.rtcId = msg.rtcId;
    state.rtc.seq = Number(msg.seq) || state.rtc.seq;
    var pending = state.rtc.iceQueue.splice(0, state.rtc.iceQueue.length);
    var remote = state.rtc.pendingRemoteIce.splice(0, state.rtc.pendingRemoteIce.length);
    state.rtc.pc.setRemoteDescription({ type: "answer", sdp: msg.sdp }).then(function () {
      if (!state.rtc || !state.rtc.pc) return;
      pending.forEach(function (candidate) {
        wsSend({ type: "rtcIce", seq: state.rtc.seq, rtcId: state.rtc.rtcId, candidate: candidate });
      });
      remote.forEach(function (candidate) {
        try { state.rtc.pc.addIceCandidate(candidate); } catch (error) { /* ignore */ }
      });
    }).catch(function () {
      fallbackFromRtc("answer-failed");
    });
  }

  function handleRtcIce(msg) {
    if (!state.rtc || msg.rtcId !== state.rtc.rtcId) return;
    var list = [];
    if (msg.candidate) list.push(msg.candidate);
    if (Array.isArray(msg.candidates)) list = list.concat(msg.candidates);
    list.forEach(function (candidate) {
      var value = typeof candidate === "string" ? { candidate: candidate, sdpMLineIndex: 0 } : candidate;
      if (!state.rtc.pc || !state.rtc.pc.remoteDescription) {
        if (state.rtc.pendingRemoteIce.length < 32) state.rtc.pendingRemoteIce.push(value);
        return;
      }
      try { state.rtc.pc.addIceCandidate(value); } catch (error) { /* ignore */ }
    });
  }

  function stopRtc(reason, keepPreview) {
    var rtc = state.rtc;
    if (!rtc) {
      if (!keepPreview) setVideoVisible(false);
      return;
    }
    if (rtc.timer) {
      window.clearTimeout(rtc.timer);
      rtc.timer = null;
    }
    if (rtc.pc) {
      try { rtc.pc.onicecandidate = null; } catch (error) { /* ignore */ }
      try { rtc.pc.ontrack = null; } catch (error) { /* ignore */ }
      try { rtc.pc.close(); } catch (error) { /* ignore */ }
    }
    if (rtc.rtcId && state.wsReady) {
      wsSend({ type: "rtcStop", seq: rtc.seq || state.subSeq, rtcId: rtc.rtcId });
    }
    state.rtc = {
      pc: null,
      rtcId: null,
      seq: rtc.seq,
      tabId: rtc.tabId,
      presented: false,
      retry: rtc.retry || 0,
      timer: null,
      iceQueue: [],
      generation: rtc.generation,
      pendingRemoteIce: [],
      lastReason: reason || "",
    };
    setVideoVisible(false);
    setStatus("connected");
  }

  function fallbackFromRtc(reason) {
    var retry = state.rtc && state.rtc.retry ? state.rtc.retry : 0;
    var canRetry = reason !== "RTC_UNSUPPORTED" && reason !== "no-transceiver" && effectiveVisible() && state.wsReady;
    stopRtc(reason, true);
    setStatus("connected");
    if (!canRetry) return;
    if (retry >= 2) return;
    var delay = retry === 0 ? 5000 : 15000;
    if (!state.rtc) return;
    state.rtc.retry = retry + 1;
    window.setTimeout(function () {
      if (!effectiveVisible() || !state.wsReady || !state.subSeq) return;
      startRtcIfCapable();
    }, delay);
  }

  function acceptJsonFrame(msg) {
    if (!msg || typeof msg.data !== "string" || !msg.data) return;
    var frameId = typeof msg.frameId === "number" && isFinite(msg.frameId) && msg.frameId >= 0
      ? msg.frameId
      : state.lastFrameId + 1;
    acceptFrame({
      tabId: msg.tabId,
      seq: Number(msg.seq),
      frameId: frameId,
      metadata: msg.metadata && typeof msg.metadata === "object" ? msg.metadata : {},
      data: msg.data,
      jpeg: null,
    });
  }

  function handleBinaryFrame(buffer) {
    var decoded = Lib.decodeBinaryFrame(buffer);
    if (!decoded) return;
    acceptFrame({
      tabId: decoded.tabId,
      seq: decoded.seq,
      frameId: decoded.frameId,
      metadata: decoded.metadata,
      data: null,
      jpeg: decoded.jpeg,
    });
  }

  function acceptFrame(frame) {
    if (!state.wsReady || !state.subSeq || state.waitingResize) return;
    if (!effectiveVisible()) return;
    if (state.rtc && state.rtc.presented) return;
    if (frame.tabId !== state.activeTabId) return;
    if (Number(frame.seq) !== state.subSeq) return;
    if (!(frame.frameId > state.lastFrameId)) return;
    var meta = frame.metadata || {};
    var vw = Number(meta.viewportWidth);
    var vh = Number(meta.viewportHeight);
    if (!(vw > 0 && vh > 0)) return;
    state.lastFrameId = frame.frameId;
    state.metadata = {
      deviceWidth: Number(meta.deviceWidth) || 0,
      deviceHeight: Number(meta.deviceHeight) || 0,
      pageScaleFactor: Number(meta.pageScaleFactor) || 1,
      offsetTop: meta.offsetTop,
      offsetLeft: meta.offsetLeft,
      scrollOffsetX: meta.scrollOffsetX,
      scrollOffsetY: meta.scrollOffsetY,
      viewportWidth: vw,
      viewportHeight: vh,
      dpr: Number(meta.dpr) || state.viewport.dpr,
    };
    if (state.frameScheduler) state.frameScheduler.enqueue(frame);
  }

  function decodeWithImage(frame) {
    return new Promise(function (resolve, reject) {
      var img = new Image();
      var objectUrl = null;
      var cleanup = function () {
        if (objectUrl) {
          try { URL.revokeObjectURL(objectUrl); } catch (error) { /* ignore */ }
          objectUrl = null;
        }
      };
      img.onload = function () {
        cleanup();
        resolve({
          width: img.naturalWidth || img.width || 1,
          height: img.naturalHeight || img.height || 1,
          draw: function (ctx) { ctx.drawImage(img, 0, 0); },
          close: function () {},
        });
      };
      img.onerror = function () {
        cleanup();
        reject(new Error("image decode failed"));
      };
      try {
        if (frame.jpeg) {
          objectUrl = URL.createObjectURL(new Blob([frame.jpeg], { type: "image/jpeg" }));
          img.src = objectUrl;
        } else {
          img.src = "data:image/jpeg;base64," + frame.data;
        }
      } catch (error) {
        cleanup();
        reject(error);
      }
    });
  }

  function decodeFrame(frame) {
    if (typeof createImageBitmap === "function" && typeof Blob === "function") {
      var bytes = null;
      try {
        bytes = frame.jpeg ? frame.jpeg : (frame.data ? Lib.base64ToBytes(frame.data) : null);
      } catch (error) {
        bytes = null;
      }
      if (bytes) {
        return createImageBitmap(new Blob([bytes], { type: "image/jpeg" }))
          .then(function (bitmap) {
            return {
              width: bitmap.width || 1,
              height: bitmap.height || 1,
              draw: function (ctx) { ctx.drawImage(bitmap, 0, 0); },
              close: function () { if (typeof bitmap.close === "function") bitmap.close(); },
            };
          })
          .catch(function () { return decodeWithImage(frame); });
      }
    }
    return decodeWithImage(frame);
  }

  function frameStillCurrent(frame) {
    return Boolean(
      state.wsReady &&
      state.activeTabId === frame.tabId &&
      state.subSeq === frame.seq &&
      effectiveVisible()
    );
  }

  function sendFrameAck(frame) {
    if (!state.binaryFrames || !state.wsReady) return;
    wsSend({
      type: "frameAck",
      tabId: frame.tabId,
      seq: frame.seq,
      frameId: frame.frameId,
      drawn: true,
    });
  }

  function presentFrame(decoded, frame) {
    if (!frameStillCurrent(frame)) {
      if (decoded && typeof decoded.close === "function") decoded.close();
      return;
    }
    if (state.readyPaint && state.readyPaint.decoded && typeof state.readyPaint.decoded.close === "function") {
      try { state.readyPaint.decoded.close(); } catch (error) { /* ignore */ }
    }
    state.readyPaint = { decoded: decoded, frame: frame };
    if (!state.paintScheduled) {
      state.paintScheduled = true;
      window.requestAnimationFrame(flushPaint);
    }
  }

  function flushPaint() {
    state.paintScheduled = false;
    var entry = state.readyPaint;
    state.readyPaint = null;
    if (!entry) return;
    var decoded = entry.decoded;
    var frame = entry.frame;
    try {
      if (!frameStillCurrent(frame)) return;
      var canvas = byId("canvas");
      var width = decoded.width || 1;
      var height = decoded.height || 1;
      // Only resize the backing store when dimensions actually change.
      if (canvas.width !== width) canvas.width = width;
      if (canvas.height !== height) canvas.height = height;
      var ctx = canvas.getContext("2d");
      if (!ctx) return;
      var stage = byId("stage");
      var meta = metaViewport(state.metadata);
      var box = Lib.fitCanvasBox(stage.clientWidth || 800, stage.clientHeight || 600, meta.viewportWidth, meta.viewportHeight);
      ctx.imageSmoothingEnabled = !isCrispScale(box.scale);
      decoded.draw(ctx);
      state.drawing = true;
      state.shownFrameId = frame.frameId;
      layoutCanvas();
      sendFrameAck(frame);
    } finally {
      if (decoded && typeof decoded.close === "function") {
        try { decoded.close(); } catch (error) { /* ignore */ }
      }
    }
  }

  // ---------------------------------------------------------- Input events

  function currentMeta() {
    return metaViewport(state.metadata);
  }

  function pointFromEvent(event) {
    var surface = previewSurface();
    var rect = surface.getBoundingClientRect();
    return Lib.mapCanvasPoint(event.clientX, event.clientY, rect, currentMeta());
  }

  function sendPointer(type, point, button, clickCount) {
    if (isControlLocked()) return;
    if (!state.subSeq) return;
    var payload = {
      type: "pointer",
      event: type,
      x: point.x,
      y: point.y,
      button: button || "left",
      seq: state.subSeq,
    };
    if (clickCount) payload.clickCount = clickCount;
    wsSend(payload);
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
    var locked = isControlLocked();
    if (!locked) {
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
    }
    state.pressed = {};
    if (state.touchGesture) state.touchGesture.reset();
    if (state.wheelCoalescer) state.wheelCoalescer.cancel();
    if (state.dragging) {
      state.dragging = false;
      if (!locked) sendPointer("mouseReleased", state.lastPoint, "left", state.lastClickCount);
    }
  }

  function isTouchPointer(event) {
    return event.pointerType === "touch" || event.pointerType === "pen";
  }

  function sendTap(point, now) {
    var previous = state.lastPressAt
      ? { button: state.lastPressButton || "left", at: state.lastPressAt, point: state.lastPressPoint }
      : null;
    var clickCount = Lib.clickCountFor(previous, { button: "left", at: now, point: point });
    state.lastPressAt = now;
    state.lastPressPoint = { x: point.x, y: point.y };
    state.lastPressButton = "left";
    state.lastClickCount = clickCount;
    state.lastPoint = point;
    sendPointer("mousePressed", point, "left", clickCount);
    sendPointer("mouseReleased", point, "left", clickCount);
  }

  function wireInputs() {
    var canvas = byId("canvas-wrap");
    state.touchGesture = Lib.createTouchGesture({ threshold: 8 });
    state.wheelCoalescer = Lib.createWheelCoalescer({
      intervalMs: 32,
      flush: function (delta) {
        if (isControlLocked() || !state.subSeq) return;
        wsSend({
          type: "wheel",
          deltaX: delta.deltaX,
          deltaY: delta.deltaY,
          x: delta.x,
          y: delta.y,
          seq: state.subSeq,
        });
      },
    });
    function fromControlOverlay(event) {
      var target = event.target;
      return Boolean(target && target.closest && target.closest("#control-overlay"));
    }
    canvas.addEventListener("pointerdown", function (event) {
      if (fromControlOverlay(event) || isControlLocked()) return;
      if (isTouchPointer(event)) {
        if (state.touchGesture.state()) return;
        focusInput();
        state.touchGesture.begin(event.pointerId, event.clientX, event.clientY);
        try { canvas.setPointerCapture(event.pointerId); } catch (error) { /* ignore */ }
        event.preventDefault();
        return;
      }
      if (event.button !== 0) return;
      focusInput();
      try { canvas.setPointerCapture(event.pointerId); } catch (error) { /* ignore */ }
      var point = pointFromEvent(event);
      var now = performance.now();
      var previous = state.lastPressAt
        ? { button: state.lastPressButton || "left", at: state.lastPressAt, point: state.lastPressPoint }
        : null;
      var clickCount = Lib.clickCountFor(previous, { button: "left", at: now, point: point });
      state.lastPressAt = now;
      state.lastPressPoint = { x: point.x, y: point.y };
      state.lastPressButton = "left";
      state.lastClickCount = clickCount;
      state.lastPoint = point;
      state.lastMovePoint = { x: point.x, y: point.y };
      state.dragging = true;
      sendPointer("mousePressed", point, "left", clickCount);
      event.preventDefault();
    });
    canvas.addEventListener("pointermove", function (event) {
      if (fromControlOverlay(event) || isControlLocked()) return;
      if (isTouchPointer(event)) {
        var gesture = state.touchGesture.move(event.pointerId, event.clientX, event.clientY);
        if (!gesture) return;
        event.preventDefault();
        if (!gesture.scrolling) return;
        var rect = canvas.getBoundingClientRect();
        var meta = currentMeta();
        var delta = Lib.mapCanvasDelta(gesture.dx, gesture.dy, rect, meta);
        var wheelPoint = Lib.mapCanvasPoint(event.clientX, event.clientY, rect, meta);
        // Finger drag down scrolls the page up, matching touch scrolling.
        if (state.wheelCoalescer) {
          state.wheelCoalescer.push(wheelPoint, -delta.dx, -delta.dy);
        }
        return;
      }
      var now = performance.now();
      if (!Lib.pointerMoveAllowed(now, state.lastMoveSent, state.dragging)) return;
      var point = pointFromEvent(event);
      if (state.lastMovePoint) {
        var dx = point.x - state.lastMovePoint.x;
        var dy = point.y - state.lastMovePoint.y;
        if (dx * dx + dy * dy < 4) return;
      }
      state.lastMoveSent = now;
      state.lastMovePoint = { x: point.x, y: point.y };
      state.lastPoint = point;
      sendPointer("mouseMoved", point, "none");
    });
    var endPointer = function (event) {
      if (isTouchPointer(event)) {
        if (event.type === "pointercancel") {
          state.touchGesture.cancel(event.pointerId);
          if (state.wheelCoalescer) state.wheelCoalescer.cancel();
        } else {
          var ended = state.touchGesture.end(event.pointerId);
          if (!ended) return;
          event.preventDefault();
          if (ended.tap && !isControlLocked()) {
            sendTap(pointFromEvent(event), performance.now());
          }
        }
        try {
          if (canvas.hasPointerCapture(event.pointerId)) canvas.releasePointerCapture(event.pointerId);
        } catch (error) { /* ignore */ }
        return;
      }
      if (!state.dragging) return;
      state.dragging = false;
      var point = pointFromEvent(event);
      state.lastPoint = point;
      state.lastMovePoint = { x: point.x, y: point.y };
      sendPointer("mouseReleased", point, "left", state.lastClickCount);
    };
    canvas.addEventListener("pointerup", endPointer);
    canvas.addEventListener("pointercancel", endPointer);
    canvas.addEventListener("contextmenu", function (event) { event.preventDefault(); });
    canvas.addEventListener("wheel", function (event) {
      if (fromControlOverlay(event) || isControlLocked() || !state.subSeq) return;
      event.preventDefault();
      var point = pointFromEvent(event);
      if (state.wheelCoalescer) {
        state.wheelCoalescer.push(point, event.deltaX, event.deltaY);
      }
    }, { passive: false });

    var ime = byId("ime");
    ime.addEventListener("compositionstart", function () { state.composing = true; });
    ime.addEventListener("compositionend", function (event) {
      state.composing = false;
      var text = event.data || ime.value;
      ime.value = "";
      if (text && !isControlLocked()) wsSend({ type: "text", text: text, seq: state.subSeq });
    });
    ime.addEventListener("input", function () {
      if (state.composing) return;
      var text = ime.value;
      ime.value = "";
      if (text && !isControlLocked()) wsSend({ type: "text", text: text, seq: state.subSeq });
    });
    ime.addEventListener("paste", function (event) {
      event.preventDefault();
      var text = event.clipboardData ? event.clipboardData.getData("text") : "";
      if (text && !isControlLocked()) wsSend({ type: "text", text: text, seq: state.subSeq });
    });
    var isKeyCommand = function (event) {
      var mods = Lib.modifiersBitmask(event);
      if (mods & (1 | 2 | 4)) return true;
      return ["Enter", "Backspace", "Delete", "Tab", "Escape", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown", "F5", "F11", "F12"].indexOf(event.key) !== -1;
    };
    ime.addEventListener("keydown", function (event) {
      if (state.composing || isControlLocked()) return;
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
      if (isControlLocked()) return;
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
    document.addEventListener("visibilitychange", function () {
      applyVisibility();
    });
    window.addEventListener("message", function (event) {
      if (event.origin !== window.location.origin) return;
      if (event.source !== window.parent && event.source !== window) return;
      var data = event.data;
      if (!data || typeof data !== "object" || data.type !== "xgrass.app.visibility") return;
      state.panelVisible = Boolean(data.visible);
      applyVisibility();
    });
    if (typeof ResizeObserver === "function") {
      new ResizeObserver(onStageResize).observe(byId("stage"));
    }
  }

  // ----------------------------------------------------------------- Focus

  function pollFocus() {
    if (!access) return;
    var url = focusUrl + Lib.buildQuery({ after: state.focusSeq, wait: 20000 });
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
    if (isControlLocked()) return;
    if (!access) {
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
    if (!state.activeTabId) {
      input.blur();
      void createTab(normalized);
      return;
    }
    if (!state.subSeq) {
      showError(t("stale"));
      input.blur();
      return;
    }
    var ok = wsSend({ type: "navigate", url: normalized, seq: state.subSeq });
    if (!ok) showError(t("stale"));
    input.blur();
  }

  function init() {
    applyLabels();
    state.frameScheduler = Lib.createFrameScheduler({
      decode: decodeFrame,
      deliver: presentFrame,
    });
    state.panelVisible = true;
    byId("new-tab").addEventListener("click", function () { void createTab(null); });
    byId("empty-new").addEventListener("click", function () { void createTab(null); });
    byId("back-btn").addEventListener("click", function () {
      if (isControlLocked()) return;
      wsSend({ type: "back", seq: state.subSeq });
    });
    byId("forward-btn").addEventListener("click", function () {
      if (isControlLocked()) return;
      wsSend({ type: "forward", seq: state.subSeq });
    });
    byId("reload-btn").addEventListener("click", function () {
      if (isControlLocked()) return;
      wsSend({ type: "reload", seq: state.subSeq });
    });
    byId("address-form").addEventListener("submit", function (event) {
      event.preventDefault();
      navigateFromAddress();
    });
    byId("control-overlay-btn").addEventListener("click", function () {
      var current = activeTab();
      if (current) sendControl("takeControl", current.id);
    });
    byId("quality").addEventListener("change", function (event) {
      var next = Lib.normalizeQuality(event.target.value);
      state.quality = next;
      event.target.value = next;
      saveQuality(next);
      if (state.activeTabId && state.subSeq) {
        var vp = state.viewport || computeViewport("resize");
        if (wsSend({
          type: "resize",
          width: vp.width,
          height: vp.height,
          dpr: vp.dpr,
          quality: state.quality,
        })) {
          state.waitingResize = true;
        }
      }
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

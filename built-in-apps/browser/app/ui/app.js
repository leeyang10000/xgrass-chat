(function () {
  "use strict";

  var Lib = window.BrowserLib;
  var Theme = window.XgrassTheme || null;
  var lang = Theme ? Theme.initialLocale() : ((navigator.language || "en").toLowerCase().indexOf("zh") === 0 ? "zh" : "en");
  var TEXT = {
    zh: {
      title: "浏览器",
      newTab: "新建标签",
      emptyTitle: "还没有打开的标签",
      empty: "新建标签打开空白网页视图。在地址栏输入网址即可访问。Agent 自动化请用“后台打开”。",
      newTabBtn: "新建标签",
      user: "你的",
      agent: "Agent",
      task: "任务",
      tabsLabel: "标签",
      tabSelect: "切换标签",
      groupUser: "你的标签",
      groupAgent: "Agent · 任务 {id}",
      navGroup: "页面导航",
      addressLabel: "地址栏",
      addressPlaceholder: "输入 http(s) 网址，回车打开",
      back: "后退",
      forward: "前进",
      reload: "刷新",
      connection: "连接",
      connIdle: "未连接",
      connState: "状态",
      connRoute: "通道",
      connRouteNone: "—",
      reconnect: "重新连接",
      connected: "已连接",
      connecting: "正在连接…",
      disconnected: "已断开",
      error: "错误",
      webrtcDirect: "直连",
      relayPreview: "中继",
      localPreview: "本地",
      backgroundOpen: "后台打开",
      backgroundOpenHint: "用本机浏览器引擎在后台打开当前网址，供 Agent 自动化使用。",
      webviewFrame: "网页视图",
      noAccessTitle: "无法连接浏览器",
      noAccess: "缺少 Browser 访问凭据，请从启动台重新打开 Browser。",
      appStopped: "Browser 应用已停止或重启；旧连接和工具已失效，请重新从启动台打开。",
      userHint: "你的标签只有你能看到。",
      agentHint: "在 Agent 标签里输入的内容可能被该任务读取。",
      closeTab: "关闭标签",
      dismiss: "关闭提示",
      takeControl: "获取控制",
      releaseControl: "交还控制",
      controlRegion: "控制权",
      driverAgent: "Agent 正在操作此标签",
      driverUser: "你正在控制此标签",
      agentControllingHint: "Agent 正在控制此页面。获取控制后才能操作，你的输入可能被该任务读取。",
      lockedToast: "Agent 正在操作此标签，点击“获取控制”后才能输入。",
      quality: "画质",
      qualitySmooth: "流畅",
      qualityBalanced: "均衡",
      qualitySharp: "清晰",
      prefsSaveFailed: "偏好未能保存到宿主，将自动重试。",
      stale: "输入已过期，已丢弃。",
      staleNotExecuted: "输入已过期，未执行。",
      syncing: "正在同步…",
      syncFailed: "预览同步失败，点击重新连接。",
      inputTimeout: "浏览器输入未及时完成，已取消切换并丢弃未执行输入，请重试。",
      busy: "输入过快，浏览器尚未处理完上一批操作，请稍候再试。",
      unsupportedUrl: "请输入 http(s) 网址，例如 example.com。",
      canvasAria: "网页画面",
      imeAria: "网页文字输入",
      creating: "正在新建标签…",
      creatingText: "请稍候。",
      help: "键盘快捷键",
      helpNewTab: "新建标签",
      helpCloseTab: "关闭当前标签",
      helpNextTab: "下一个标签",
      helpPrevTab: "上一个标签",
      helpAddress: "聚焦地址栏",
      helpTabs: "标签条内移动 / 切换 / 关闭",
      helpPopover: "关闭弹层",
      helpOpen: "显示快捷键",
    },
    en: {
      title: "Browser",
      newTab: "New tab",
      emptyTitle: "No tabs open",
      empty: "A new tab opens a blank webview. Type an address above to visit a site. Use Open in background for Agent automation.",
      newTabBtn: "New tab",
      user: "You",
      agent: "Agent",
      task: "Task",
      tabsLabel: "Tabs",
      tabSelect: "Switch tab",
      groupUser: "Your tabs",
      groupAgent: "Agent · task {id}",
      navGroup: "Page navigation",
      addressLabel: "Address bar",
      addressPlaceholder: "Enter an http(s) address and press Enter",
      back: "Back",
      forward: "Forward",
      reload: "Reload",
      connection: "Connection",
      connIdle: "Not connected",
      connState: "Status",
      connRoute: "Route",
      connRouteNone: "—",
      reconnect: "Reconnect",
      connected: "Connected",
      connecting: "Connecting…",
      disconnected: "Disconnected",
      error: "Error",
      webrtcDirect: "Direct",
      relayPreview: "Relay",
      localPreview: "Local",
      backgroundOpen: "Open in background",
      backgroundOpenHint: "Open the current address with the local browser engine so an Agent can automate it.",
      webviewFrame: "Webview",
      noAccessTitle: "Can't reach the browser",
      noAccess: "Missing Browser access capability. Reopen Browser from the Launchpad.",
      appStopped: "The Browser app stopped or restarted; old connections and tools are invalid. Reopen it from the Launchpad.",
      userHint: "Your tabs are visible only to you.",
      agentHint: "What you type in an Agent tab may be read by that task.",
      closeTab: "Close tab",
      dismiss: "Dismiss",
      takeControl: "Take control",
      releaseControl: "Return control",
      controlRegion: "Control",
      driverAgent: "The Agent is operating this tab",
      driverUser: "You are controlling this tab",
      agentControllingHint: "The Agent is controlling this page. Take control to interact; what you do may be read by this task.",
      lockedToast: "The Agent is operating this tab. Take control to type or click.",
      quality: "Quality",
      qualitySmooth: "Smooth",
      qualityBalanced: "Balanced",
      qualitySharp: "Sharp",
      prefsSaveFailed: "Couldn't save preferences to the host; retrying.",
      stale: "Input was stale and discarded.",
      staleNotExecuted: "Input was stale and was not executed.",
      syncing: "Syncing…",
      syncFailed: "Preview sync failed. Click to reconnect.",
      inputTimeout: "Browser input did not finish in time; the pending switch was cancelled and pending input was discarded. Try again.",
      busy: "Input is arriving too fast for the browser to process; please wait a moment.",
      unsupportedUrl: "Enter an http(s) address, for example example.com.",
      canvasAria: "Page canvas",
      imeAria: "Page text input",
      creating: "Creating tab…",
      creatingText: "One moment.",
      help: "Keyboard shortcuts",
      helpNewTab: "New tab",
      helpCloseTab: "Close current tab",
      helpNextTab: "Next tab",
      helpPrevTab: "Previous tab",
      helpAddress: "Focus address bar",
      helpTabs: "Move / switch / close in the tab strip",
      helpPopover: "Close a popover",
      helpOpen: "Show shortcuts",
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

  // The quality preference lives in the host app state. Until it is ready the
  // default ("balanced") is used; applyHostQuality() switches afterwards.
  var HostState = window.XgrassHostState || null;
  var QUALITY_HOST_KEY = "browser.quality";
  var LEGACY_PREFS = {
    "xgrass.browser.quality": {
      key: QUALITY_HOST_KEY,
      transform: function (raw) { return Lib.normalizeQuality(raw) === raw ? raw : undefined; },
    },
  };

  function loadQuality() {
    return Lib.normalizeQuality(HostState ? HostState.get(QUALITY_HOST_KEY, "balanced") : "balanced");
  }

  function saveQuality(value) {
    if (HostState) HostState.set(QUALITY_HOST_KEY, value);
  }

  var access = Lib.parseAccessHash(window.location.hash, "browserAccess");
  var apiBase = Lib.hostCapabilityBase(window.location.pathname, "browser");
  var focusUrl = Lib.hostFocusPath(window.location.pathname);
  var state = {
    tabs: [],
    activeTabId: null,
    tabParents: {},
    autoSelectedPopups: {},
    ws: null,
    wsReady: false,
    wsAuthed: false,
    connId: 0,
    reconnectTimer: null,
    reconnectDelay: 500,
    closedByApp: false,
    subSeq: 0,
    lastSubscribeKey: "",
    waitingResize: false,
    subTarget: null,
    subPending: null,
    confirmed: null,
    requestCounter: 0,
    recoveryUsed: false,
    manualReconnect: false,
    staleCounts: {},
    rejectedInputCount: 0,
    lastRejectedNoticeAt: 0,
    metadata: null,
    displayMeta: null,
    displayTabId: "",
    displaySeq: 0,
    viewport: { width: 800, height: 600, dpr: 1 },
    lastFrameId: 0,
    shownFrameId: 0,
    binaryFrames: false,
    capabilities: [],
    relay: false,
    streamVisible: true,
    panelVisible: true,
    rtc: null,
    rtcGen: 0,
    rtcRetry: 0,
    rtcRetryTimer: null,
    frameScheduler: null,
    readyPaint: null,
    paintScheduled: false,
    focusSeq: 0,
    dragging: false,
    dragEntry: null,
    capturedPointers: {},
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
    touchGesture: null,
    wheelCoalescer: null,
    resizeDeferred: false,
    toastTimer: null,
    tabsRevision: -1,
    pendingCreates: [],
    createRequests: {},
    createCounter: 0,
    closingTabs: {},
    closedTabIds: {},
    staleRequestIds: {},
    selectionEpoch: 0,
    activePendingId: null,
    lastAcceptedRequestId: "",
    lastSubscribeSentAt: 0,
    lastFramePerfSeq: 0,
    lastInputReadySeq: 0,
    perf: {},
    emptyKind: "none",
    openPopover: "",
    webviewTabs: [],
    webviewFrames: {},
    webviewCounter: 0,
  };
  var MAX_PENDING_CREATES = 8;
  var MAX_TRACKED_IDS = 128;

  function perfNow() {
    try {
      if (typeof performance !== "undefined" && typeof performance.now === "function") {
        return performance.now();
      }
    } catch (error) { /* ignore */ }
    return Date.now();
  }

  function recordPerf(name, duration, detail) {
    var value = Math.max(0, Number(duration) || 0);
    var entry = state.perf[name];
    if (!entry) {
      entry = state.perf[name] = { count: 0, total: 0, max: 0, last: 0, samples: [] };
    }
    entry.count += 1;
    entry.total += value;
    entry.last = value;
    if (value > entry.max) entry.max = value;
    if (entry.samples.length < 200) entry.samples.push(Math.round(value * 100) / 100);
    if (detail) entry.detail = detail;
  }

  function isPendingId(id) {
    return typeof id === "string" && id.indexOf("pending:") === 0;
  }

  function pruneTrackedIds(map) {
    var keys = Object.keys(map);
    if (keys.length <= MAX_TRACKED_IDS) return;
    keys.slice(0, keys.length - MAX_TRACKED_IDS).forEach(function (key) {
      delete map[key];
    });
  }

  function byId(id) {
    return document.getElementById(id);
  }

  function el(tag, attrs, children) {
    var node = document.createElement(tag);
    if (attrs) {
      Object.keys(attrs).forEach(function (key) {
        var value = attrs[key];
        if (key === "text") node.textContent = value;
        else if (key === "className") node.className = value;
        else if (/^on[A-Z]/.test(key)) node.addEventListener(key.slice(2).toLowerCase(), value);
        else if (key === "disabled") node.disabled = Boolean(value);
        else if (value !== undefined && value !== null) node.setAttribute(key, String(value));
      });
    }
    (children || []).forEach(function (child) {
      if (child === null || child === undefined) return;
      node.appendChild(typeof child === "string" ? document.createTextNode(child) : child);
    });
    return node;
  }

  // Inline SVG icon backed by the sprite in index.html. Returns null when the
  // document cannot create SVG nodes (static test doubles).
  var SVG_NS = "http://www.w3.org/2000/svg";
  function icon(name) {
    if (typeof document.createElementNS !== "function") return null;
    var svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("class", "ico");
    svg.setAttribute("aria-hidden", "true");
    svg.setAttribute("focusable", "false");
    var use = document.createElementNS(SVG_NS, "use");
    use.setAttribute("href", "#i-" + name);
    svg.appendChild(use);
    return svg;
  }

  function containsNode(container, node) {
    return Boolean(container && node && typeof container.contains === "function" && container.contains(node));
  }

  function showError(message) {
    var bar = byId("error-bar");
    bar.textContent = message || "";
    bar.hidden = !message;
    var item = byId("error-item");
    if (item) item.hidden = !message;
  }

  function showToast(message) {
    var toast = byId("toast");
    if (!toast) return;
    var item = byId("toast-item");
    toast.textContent = message || "";
    toast.hidden = !message;
    if (item) item.hidden = !message;
    if (state.toastTimer) {
      window.clearTimeout(state.toastTimer);
      state.toastTimer = null;
    }
    if (message) {
      state.toastTimer = window.setTimeout(function () {
        state.toastTimer = null;
        toast.hidden = true;
        toast.textContent = "";
        if (item) item.hidden = true;
      }, 2200);
    }
  }

  function connectionReady() {
    return Boolean(
      access &&
      !state.closedByApp &&
      state.ws &&
      state.ws.readyState === WebSocket.OPEN &&
      state.wsReady &&
      state.wsAuthed
    );
  }

  function wsCanSendRaw() {
    return Boolean(
      state.wsReady &&
      state.ws &&
      state.ws.readyState === WebSocket.OPEN
    );
  }

  function notifyNotExecuted() {
    var now = Date.now();
    if (now - state.lastRejectedNoticeAt < 1200) return;
    state.lastRejectedNoticeAt = now;
    state.rejectedInputCount += 1;
    showToast(t("staleNotExecuted"));
  }

  function canSendInput(critical, requireDisplay) {
    if (isControlLocked()) return false;
    if (!connectionReady() || !effectiveVisible()) {
      if (critical) notifyNotExecuted();
      return false;
    }
    if (
      !state.activeTabId ||
      !state.confirmed ||
      state.confirmed.tabId !== state.activeTabId ||
      state.confirmed.connId !== state.connId ||
      !(state.subSeq > 0) ||
      !(state.confirmed.seq > 0) ||
      state.subPending
    ) {
      if (critical) notifyNotExecuted();
      return false;
    }
    if (requireDisplay && !hasCurrentDisplay()) {
      if (critical) notifyNotExecuted();
      return false;
    }
    return true;
  }

  function hasCurrentDisplay() {
    if (
      state.rtc &&
      state.rtc.presented &&
      state.rtc.tabId === state.activeTabId &&
      state.rtc.seq === state.subSeq
    ) {
      return true;
    }
    return Boolean(
      state.displayMeta &&
      state.displayTabId === state.activeTabId &&
      state.displaySeq === state.subSeq
    );
  }

  function updateReadinessUI() {
    var indicator = byId("sync-indicator");
    if (indicator) {
      var syncState = "";
      if (state.manualReconnect && state.activeTabId) {
        syncState = "error";
      } else if (
        state.activeTabId &&
        !isWebviewActive() &&
        (state.subPending ||
          (connectionReady() &&
            (!state.confirmed ||
              state.confirmed.tabId !== state.activeTabId ||
              state.confirmed.connId !== state.connId ||
              state.confirmed.key !== (state.subTarget && state.subTarget.key))))
      ) {
        syncState = "syncing";
      }
      var syncItem = byId("sync-item");
      var syncUse = byId("sync-use");
      if (syncState) {
        indicator.hidden = false;
        indicator.setAttribute("data-state", syncState);
        indicator.textContent = syncState === "error" ? t("syncFailed") : t("syncing");
        indicator.disabled = syncState !== "error";
      } else {
        indicator.hidden = true;
        indicator.textContent = "";
        indicator.disabled = true;
      }
      if (syncItem) {
        syncItem.hidden = !syncState;
        syncItem.setAttribute("data-state", syncState || "idle");
      }
      if (syncUse) syncUse.setAttribute("href", syncState === "error" ? "#i-alert" : "#i-sync");
    }
    var locked = isControlLocked();
    var webview = isWebviewActive();
    var ready = canSendInput(false, false);
    var back = byId("back-btn");
    var forward = byId("forward-btn");
    var reload = byId("reload-btn");
    if (webview) {
      var historyTab = activeTab();
      var index = historyTab ? historyTab.historyIndex : -1;
      var history = historyTab && Array.isArray(historyTab.history) ? historyTab.history : [];
      if (back) back.disabled = locked || index <= 0;
      if (forward) forward.disabled = locked || index < 0 || index >= history.length - 1;
      if (reload) reload.disabled = locked || !(historyTab && historyTab.url);
    } else {
      if (back) back.disabled = locked || !ready;
      if (forward) forward.disabled = locked || !ready;
      if (reload) reload.disabled = locked || !ready;
    }
    // With no tab open the address bar stays usable: submitting opens a new webview tab.
    var address = byId("address");
    if (address) {
      var emptyAndOpen = !state.activeTabId && !state.activePendingId && !state.closedByApp;
      address.disabled = locked || !(ready || emptyAndOpen || webview);
    }
    var reconnect = byId("reconnect-btn");
    if (reconnect) reconnect.disabled = state.closedByApp || !access;
    if (
      state.activeTabId &&
      state.subSeq > 0 &&
      state.confirmed &&
      state.confirmed.startedAt &&
      state.lastInputReadySeq !== state.subSeq &&
      canSendInput(false, true)
    ) {
      state.lastInputReadySeq = state.subSeq;
      recordPerf("inputReadyMs", perfNow() - state.confirmed.startedAt);
    }
  }

  function connectionLabelKey() {
    if (state.rtc && state.rtc.presented) return "webrtcDirect";
    if (state.relay) return "relayPreview";
    return "localPreview";
  }

  // Remembered so the label can be re-rendered when the host locale changes.
  var lastStatusArgs = null;

  function setStatus(status, key) {
    lastStatusArgs = [status, key];
    renderConnection();
  }

  // The connection pill (address bar, right) and its popover rows.
  function renderConnection() {
    var status = lastStatusArgs ? lastStatusArgs[0] : "idle";
    var key = lastStatusArgs ? lastStatusArgs[1] : "";
    var connected = status === "connected";
    var route = connectionLabelKey();
    var stateLabel = status === "idle" ? t("connIdle") : t(connected ? "connected" : (key || status));
    var pill = connected ? t(key || route) : stateLabel;
    var node = byId("connection-status");
    node.setAttribute("data-state", status);
    node.textContent = pill;
    var button = byId("connection-btn");
    button.setAttribute("data-state", status);
    button.setAttribute("aria-label", t("connection") + ": " + pill);
    var glyph = status === "connecting" ? "#i-sync" : (status === "disconnected" || status === "error") ? "#i-alert" : "#i-signal";
    byId("connection-use").setAttribute("href", glyph);
    byId("conn-state-text").textContent = stateLabel;
    byId("conn-route-text").textContent = connected ? t(route) : t("connRouteNone");
    var reconnect = byId("reconnect-btn");
    if (reconnect) reconnect.disabled = state.closedByApp || !access;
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

  function setLabel(id, key, params) {
    var node = byId(id);
    if (node) node.textContent = t(key, params);
  }

  function setNamed(id, key) {
    var node = byId(id);
    if (!node) return;
    var text = t(key);
    node.setAttribute("aria-label", text);
    node.title = text;
  }

  var HELP_ROWS = [
    ["help-new", "helpNewTab"],
    ["help-close-tab", "helpCloseTab"],
    ["help-next", "helpNextTab"],
    ["help-prev", "helpPrevTab"],
    ["help-address", "helpAddress"],
    ["help-tabs", "helpTabs"],
    ["help-popover", "helpPopover"],
    ["help-open", "helpOpen"],
  ];

  function syncQualityRadios() {
    ["smooth", "balanced", "sharp"].forEach(function (name) {
      var radio = byId("quality-" + name);
      if (radio) radio.checked = state.quality === name;
    });
  }

  function applyLabels() {
    document.title = t("title");
    setNamed("new-tab", "newTab");
    setNamed("back-btn", "back");
    setNamed("forward-btn", "forward");
    setNamed("reload-btn", "reload");
    setNamed("tab-close-current", "closeTab");
    setNamed("help-btn", "help");
    setNamed("help-close", "dismiss");
    setNamed("error-dismiss", "dismiss");
    byId("tab-list").setAttribute("aria-label", t("tabsLabel"));
    byId("tab-select").setAttribute("aria-label", t("tabSelect"));
    byId("nav-group").setAttribute("aria-label", t("navGroup"));
    byId("control-overlay").setAttribute("aria-label", t("controlRegion"));
    var address = byId("address");
    address.placeholder = t("addressPlaceholder");
    address.setAttribute("aria-label", t("addressLabel"));
    byId("canvas").setAttribute("aria-label", t("canvasAria"));
    byId("ime").setAttribute("aria-label", t("imeAria"));
    setLabel("connection-title", "connection");
    setLabel("conn-state-label", "connState");
    setLabel("conn-route-label", "connRoute");
    setLabel("quality-label", "quality");
    setLabel("quality-smooth-label", "qualitySmooth");
    setLabel("quality-balanced-label", "qualityBalanced");
    setLabel("quality-sharp-label", "qualitySharp");
    setLabel("reconnect-label", "reconnect");
    setLabel("empty-new-label", "newTabBtn");
    setLabel("background-open-label", "backgroundOpen");
    setNamed("background-open", "backgroundOpen");
    var background = byId("background-open");
    if (background) background.title = t("backgroundOpenHint");
    setLabel("help-title", "help");
    HELP_ROWS.forEach(function (row) { setLabel(row[0], row[1]); });
    syncQualityRadios();
    renderConnection();
  }

  // -------------------------------------------------------------- Tabs UI

  function findTab(id) {
    if (!id) return null;
    var i;
    for (i = 0; i < state.webviewTabs.length; i += 1) {
      if (state.webviewTabs[i].id === id) return state.webviewTabs[i];
    }
    for (i = 0; i < state.tabs.length; i += 1) {
      if (state.tabs[i].id === id) return state.tabs[i];
    }
    return null;
  }

  function activeTab() {
    return findTab(state.activeTabId);
  }

  function isWebviewActive() {
    return Lib.isWebviewTab(activeTab());
  }

  function activePendingCreate() {
    if (!state.activePendingId) return null;
    return state.pendingCreates.find(function (record) {
      return record.clientId === state.activePendingId && !record.cancelled && !record.boundTabId;
    }) || null;
  }

  function visiblePendingRecords() {
    return state.pendingCreates.filter(function (record) {
      return !record.cancelled && !record.boundTabId;
    });
  }

  function displayTabs() {
    var list = state.webviewTabs.concat(state.tabs).map(function (tab) {
      return { id: tab.id, pending: false, tab: tab };
    });
    visiblePendingRecords().forEach(function (record) {
      list.push({ id: record.clientId, pending: true, record: record });
    });
    return list;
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

  function removePendingFromList(clientId) {
    state.pendingCreates = state.pendingCreates.filter(function (record) {
      return record.clientId !== clientId;
    });
  }

  function rememberOpenerParents() {
    state.tabs.forEach(function (tab) {
      if (Object.prototype.hasOwnProperty.call(tab, "openerTabId")) {
        if (tab.openerTabId) state.tabParents[tab.id] = String(tab.openerTabId);
        else delete state.tabParents[tab.id];
      }
    });
  }

  function sendControl(type, tabId) {
    if (!tabId) return;
    wsSend({ type: type, tabId: tabId });
  }

  // The driver bar: shown above the canvas whenever the active tab belongs to
  // an Agent. While the Agent holds it, a transparent shield keeps the page
  // from receiving input; once the person takes control the bar flips to
  // "return control" and keeps the privacy note in view.
  function renderControlOverlay() {
    var tab = activeTab();
    var isAgentTab = Boolean(tab) && tab.owner === "worker";
    var held = tabHeldByAgent(tab);
    var bar = byId("control-overlay");
    bar.hidden = !isAgentTab;
    bar.setAttribute("data-state", held ? "agent" : "user");
    byId("control-overlay-text").textContent = held ? t("driverAgent") : t("driverUser");
    byId("tab-hint").textContent = t("agentHint");
    byId("driver-use").setAttribute("href", held ? "#i-agent" : "#i-user");
    var button = byId("control-overlay-btn");
    button.setAttribute("data-variant", held ? "primary" : "secondary");
    byId("control-overlay-label").textContent = held ? t("takeControl") : t("releaseControl");
    byId("control-overlay-use").setAttribute("href", held ? "#i-pointer" : "#i-return");
    var shield = byId("control-shield");
    if (shield) shield.hidden = !held;
    byId("stage").setAttribute("data-locked", held ? "true" : "false");
    updateReadinessUI();
  }

  var lastScrolledTabId = "";

  function tabEntryTitle(entry) {
    if (entry.pending) return entry.record.url || t("creating");
    var tab = entry.tab;
    var isAgent = tab.owner === "worker";
    return tab.title || (tab.url && tab.url !== "about:blank" ? tab.url : (isAgent ? t("agent") + " " + String(tab.taskId || "") : t("newTab")));
  }

  function tabEntryOwner(entry) {
    if (entry.pending || entry.tab.owner !== "worker") return t("user");
    var taskId = entry.tab.taskId;
    return t("agent") + (taskId !== null && taskId !== undefined ? " · " + String(taskId) : "");
  }

  function tabEntryGroupKey(entry) {
    if (entry.pending || entry.tab.owner !== "worker") return "user";
    var taskId = entry.tab.taskId;
    return "agent:" + String(taskId === null || taskId === undefined ? "" : taskId);
  }

  function tabNodes() {
    var list = byId("tab-list");
    var out = [];
    for (var i = 0; i < list.children.length; i += 1) out.push(list.children[i]);
    return out;
  }

  // Roving tabindex: exactly one tab is a Tab stop; arrows move focus within the strip.
  // The strip is grouped visually with CSS order while the DOM keeps the host's
  // tab order, so keyboard movement follows the visual order, not the DOM order.
  function visualTabNodes() {
    return tabNodes()
      .map(function (node, index) {
        return { node: node, index: index, order: Number(node.style && node.style.order) || 0 };
      })
      .sort(function (a, b) { return a.order - b.order || a.index - b.index; })
      .map(function (item) { return item.node; });
  }

  // Roving tabindex: exactly one tab is a Tab stop; arrows move focus within the strip.
  function setRovingNode(target, moveFocus) {
    tabNodes().forEach(function (node) {
      node.setAttribute("tabindex", node === target ? "0" : "-1");
    });
    if (moveFocus && target) target.focus();
  }

  function focusSelectedTab() {
    var nodes = visualTabNodes();
    for (var i = 0; i < nodes.length; i += 1) {
      if (nodes[i].getAttribute("aria-selected") === "true") {
        setRovingNode(nodes[i], true);
        return;
      }
    }
    if (nodes.length) setRovingNode(nodes[0], true);
  }

  function onTabKeydown(event, id) {
    var key = event.key;
    if (key === "Enter" || key === " ") {
      event.preventDefault();
      selectTab(id);
      return;
    }
    if (key === "Delete") {
      event.preventDefault();
      void closeTab(id);
      focusSelectedTab();
      return;
    }
    var nodes = visualTabNodes();
    var current = -1;
    nodes.forEach(function (node, index) {
      if (node.getAttribute("data-tab-id") === id) current = index;
    });
    var next = Lib.rovingIndex(nodes.length, current, key);
    if (next < 0) return;
    event.preventDefault();
    setRovingNode(nodes[next], true);
  }

  function renderTabs() {
    var list = byId("tab-list");
    var focusedId = "";
    var focused = document.activeElement;
    if (focused && focused.parentNode === list && typeof focused.getAttribute === "function") {
      focusedId = focused.getAttribute("data-tab-id") || "";
    }
    list.textContent = "";
    // DOM order stays the host's tab order; grouping is visual (CSS order) so the
    // person's tabs sit first and each Agent task's tabs follow.
    var domEntries = displayTabs();
    var visual = Lib.orderTabEntries(domEntries);
    var visualIndex = {};
    visual.forEach(function (entry, index) { visualIndex[entry.id] = index; });
    var currentId = state.activePendingId || state.activeTabId || "";
    var selectedNode = null;
    var focusNode = null;
    domEntries.forEach(function (entry) {
      var id = entry.id;
      var position = visualIndex[id];
      var isAgent = !entry.pending && entry.tab.owner === "worker";
      var selected = entry.pending ? id === state.activePendingId : id === state.activeTabId;
      var title = tabEntryTitle(entry);
      var owner = tabEntryOwner(entry);
      var groupKey = tabEntryGroupKey(entry);
      var groupStart = position === 0 || tabEntryGroupKey(visual[position - 1]) !== groupKey;
      var tooltip = [entry.pending ? "" : (entry.tab.url || ""), isAgent ? t("agentHint") : t("userHint")]
        .filter(Boolean)
        .join("\n");
      var badge = el("span", {
        className: "tab-badge",
        "data-owner": isAgent ? "worker" : "user",
      }, [icon(isAgent ? "agent" : "user"), el("span", { text: owner })]);
      var close = el("button", {
        type: "button",
        className: "tab-close",
        tabindex: "-1",
        "aria-label": t("closeTab") + ": " + title,
        title: t("closeTab"),
        onClick: function (event) {
          event.stopPropagation();
          void closeTab(id);
        },
      }, [icon("x")]);
      var node = el("div", {
        className: "tab",
        role: "tab",
        tabindex: "-1",
        title: tooltip,
        "aria-selected": selected ? "true" : "false",
        "aria-label": owner + ": " + title,
        "data-tab-id": id,
        "data-group": isAgent ? "agent" : "user",
        "data-group-start": groupStart ? "true" : "false",
        "data-lead": position === 0 ? "true" : "false",
        "data-pending": entry.pending ? "true" : "false",
        onClick: function () { selectTab(id); },
        onMousedown: function (event) {
          // Middle-click autoscroll must not steal the close gesture.
          if (event.button === 1) event.preventDefault();
        },
        onAuxclick: function (event) {
          if (event.button !== 1) return;
          event.preventDefault();
          event.stopPropagation();
          void closeTab(id);
        },
        onKeydown: function (event) { onTabKeydown(event, id); },
      }, [
        badge,
        el("span", { className: "tab-title", text: title }),
        close,
      ]);
      node.style.order = String(position);
      list.appendChild(node);
      if (selected) selectedNode = node;
      if (id === focusedId) focusNode = node;
    });
    if (focusNode) setRovingNode(focusNode, true);
    else setRovingNode(selectedNode || visualTabNodes()[0] || null, false);
    if (selectedNode && currentId !== lastScrolledTabId) {
      lastScrolledTabId = currentId;
      if (typeof selectedNode.scrollIntoView === "function") {
        try { selectedNode.scrollIntoView({ block: "nearest", inline: "nearest" }); } catch (error) { /* ignore */ }
      }
    }

    // Narrow screens swap the strip for a grouped dropdown (same entries, visual order).
    var select = byId("tab-select");
    select.textContent = "";
    var optionKey = "";
    var groupNode = null;
    visual.forEach(function (entry) {
      var key = tabEntryGroupKey(entry);
      if (key !== optionKey) {
        optionKey = key;
        var taskId = entry.pending ? "" : entry.tab.taskId;
        var label = key === "user"
          ? t("groupUser")
          : t("groupAgent", { id: String(taskId === null || taskId === undefined ? "" : taskId) });
        groupNode = el("optgroup", { label: label });
        select.appendChild(groupNode);
      }
      groupNode.appendChild(el("option", { value: entry.id, text: tabEntryTitle(entry) }));
    });
    select.value = currentId;
    select.disabled = visual.length === 0;
    byId("tab-close-current").disabled = !currentId;

    var atCreateCap = visiblePendingRecords().length >= MAX_PENDING_CREATES;
    var background = byId("background-open");
    if (background) background.disabled = atCreateCap || state.closedByApp || !access;
    byId("new-tab").disabled = false;
    byId("empty-new").disabled = false;
    renderControlOverlay();
  }

  // Inline validation for the omnibox: the message sits under the field, the
  // field is marked invalid, and no page-level error is raised.
  function setAddressHint(message) {
    var hint = byId("address-hint");
    byId("address-hint-text").textContent = message || "";
    hint.hidden = !message;
    byId("address").setAttribute("aria-invalid", message ? "true" : "false");
    byId("address-form").setAttribute("data-invalid", message ? "true" : "false");
  }

  function updateAddress() {
    var current = activeTab();
    var pending = activePendingCreate();
    var input = byId("address");
    if (document.activeElement !== input) {
      if (current) {
        input.value = current.url && current.url !== "about:blank" ? current.url : "";
      } else if (pending) {
        input.value = pending.url || "";
      } else {
        input.value = "";
      }
      setAddressHint("");
    }
  }

  function renderEmpty() {
    var kind = state.emptyKind || "none";
    var title = byId("empty-title");
    var text = byId("empty-text");
    var button = byId("empty-new");
    if (kind === "creating") {
      title.textContent = t("creating");
      text.textContent = t("creatingText");
      button.hidden = true;
    } else if (kind === "noaccess") {
      title.textContent = t("noAccessTitle");
      text.textContent = t("noAccess");
      button.hidden = true;
    } else {
      title.textContent = t("emptyTitle");
      text.textContent = t("empty");
      button.hidden = false;
    }
  }

  function showStage() {
    var current = activeTab();
    var pending = activePendingCreate();
    var empty = byId("empty");
    var canvasWrap = byId("canvas-wrap");
    var pageWrap = byId("page-frame-wrap");
    if (current && Lib.isWebviewTab(current)) {
      empty.hidden = true;
      if (canvasWrap) canvasWrap.hidden = true;
      if (pageWrap) pageWrap.hidden = false;
      showWebviewFrame(current);
    } else if (current) {
      empty.hidden = true;
      if (pageWrap) pageWrap.hidden = true;
      hideWebviewFrames();
      canvasWrap.hidden = false;
      layoutCanvas();
    } else if (pending) {
      state.emptyKind = "creating";
      renderEmpty();
      empty.hidden = false;
      canvasWrap.hidden = true;
      if (pageWrap) pageWrap.hidden = true;
      hideWebviewFrames();
    } else {
      state.emptyKind = access ? "none" : "noaccess";
      renderEmpty();
      empty.hidden = false;
      canvasWrap.hidden = true;
      if (pageWrap) pageWrap.hidden = true;
      hideWebviewFrames();
    }
  }

  function cancelPendingTimer(pending) {
    if (pending && pending.timer) {
      window.clearTimeout(pending.timer);
      pending.timer = null;
    }
  }

  function cancelPendingSubscriptionForSwitch() {
    var pending = state.subPending;
    if (!pending) return;
    cancelPendingTimer(pending);
    if (pending.id) state.staleRequestIds[pending.id] = true;
    pruneTrackedIds(state.staleRequestIds);
    state.subPending = null;
    state.waitingResize = false;
  }

  function resetStreamSubscriptionState() {
    state.subSeq = 0;
    state.confirmed = null;
    state.subTarget = null;
    state.waitingResize = false;
    state.lastSubscribeKey = "";
    state.lastAcceptedRequestId = "";
    state.displayMeta = null;
    state.displayTabId = "";
    state.displaySeq = 0;
    state.recoveryUsed = false;
    state.manualReconnect = false;
  }

  function fallbackAfterRemoval(closedId, previousOrder) {
    var remaining = displayTabs().map(function (entry) { return entry.id; });
    if (!remaining.length) return null;
    var parent = state.tabParents[closedId];
    if (parent && remaining.indexOf(parent) !== -1) return parent;
    var order = Array.isArray(previousOrder) && previousOrder.length
      ? previousOrder.slice()
      : remaining.slice();
    var index = order.indexOf(closedId);
    if (index !== -1) {
      for (var distance = 1; distance < order.length; distance += 1) {
        var after = order[index + distance];
        if (after && after !== closedId && remaining.indexOf(after) !== -1) return after;
        var before = order[index - distance];
        if (before && before !== closedId && remaining.indexOf(before) !== -1) return before;
      }
    }
    return remaining[0];
  }

  function nextTabAfterClose(closedId) {
    return fallbackAfterRemoval(closedId, displayTabs().map(function (entry) { return entry.id; }));
  }

  function clearActiveTabState() {
    cleanupInteraction(true);
    stopRtc("no-tabs", true);
    state.rtcRetry = 0;
    cancelPendingSubscriptionForSwitch();
    state.activeTabId = null;
    state.activePendingId = null;
    state.selectionEpoch += 1;
    resetStreamSubscriptionState();
    clearCanvas();
    renderTabs();
    updateAddress();
    showStage();
    updateReadinessUI();
  }

  function applyTabsSnapshot(list, revision) {
    if (typeof revision === "number" && isFinite(revision)) {
      if (revision < state.tabsRevision) return false;
      state.tabsRevision = revision;
    }
    var previousOrder = displayTabs().map(function (entry) { return entry.id; });
    var previous = {};
    state.tabs.forEach(function (tab) { previous[tab.id] = tab; });
    var activePendingClientId = state.activePendingId;
    var pendingSelectId = null;
    var nextTabs = [];
    (Array.isArray(list) ? list : []).forEach(function (raw) {
      if (!raw || typeof raw !== "object" || !raw.id) return;
      var tab = normalizeTab(raw, previous[raw.id]);
      if (state.closedTabIds[tab.id] || state.closingTabs[tab.id]) return;
      var clientId = typeof tab.clientRequestId === "string" ? tab.clientRequestId : "";
      var record = clientId ? state.createRequests[clientId] : null;
      if (record) {
        if (record.cancelled) {
          // The user cancelled the placeholder; hide the late tab and close
          // the real id exactly once.
          void closeHiddenTab(tab.id);
          return;
        }
        if (!record.boundTabId) {
          record.boundTabId = tab.id;
          removePendingFromList(record.clientId);
          if (activePendingClientId === record.clientId) pendingSelectId = tab.id;
        }
      }
      nextTabs.push(tab);
    });
    state.tabs = nextTabs;
    rememberOpenerParents();
    if (pendingSelectId) {
      state.activePendingId = null;
      selectTab(pendingSelectId);
      return true;
    }
    if (state.activeTabId && !state.tabs.some(function (tab) { return tab.id === state.activeTabId; })) {
      var closed = state.activeTabId;
      state.closedTabIds[closed] = true;
      var fallback = fallbackAfterRemoval(closed, previousOrder);
      cleanupInteraction(true);
      stopRtc("tab-change", true);
      state.rtcRetry = 0;
      cancelPendingSubscriptionForSwitch();
      state.activeTabId = null;
      resetStreamSubscriptionState();
      clearCanvas();
      if (fallback && isPendingId(fallback)) {
        selectPendingTab(fallback);
      } else if (fallback) {
        selectTab(fallback);
      } else {
        clearActiveTabState();
      }
      return true;
    }
    if (!state.activeTabId && !state.activePendingId && state.tabs.length > 0) {
      selectTab(state.tabs[0].id);
      return true;
    }
    renderTabs();
    updateAddress();
    showStage();
    if (state.activeTabId) updateSubscriptionTarget();
    updateReadinessUI();
    return true;
  }

  function refreshTabs() {
    return api("GET", "/tabs")
      .then(function (data) {
        applyTabsSnapshot(data && data.tabs, data && data.revision);
      })
      .catch(function (error) {
        showError(Lib.errorMessage(error));
      });
  }

  function finishCreateFailure(record, error) {
    record.settled = true;
    delete state.createRequests[record.clientId];
    removePendingFromList(record.clientId);
    if (!record.cancelled) showError(Lib.errorMessage(error));
    if (state.activePendingId === record.clientId) {
      state.activePendingId = null;
      var fallback = record.previousSelectedId;
      var exists = Boolean(fallback) && (isPendingId(fallback)
        ? visiblePendingRecords().some(function (item) { return item.clientId === fallback; })
        : Boolean(findTab(fallback)));
      if (exists) {
        if (isPendingId(fallback)) selectPendingTab(fallback);
        else selectTab(fallback);
      } else {
        var remaining = displayTabs();
        if (remaining.length) {
          if (remaining[0].pending) selectPendingTab(remaining[0].id);
          else selectTab(remaining[0].id);
        } else {
          clearActiveTabState();
        }
      }
    } else {
      renderTabs();
      updateAddress();
      showStage();
      updateReadinessUI();
    }
    if (!record.cancelled) void refreshTabs();
  }

  function finishCreateSuccess(record, tab) {
    if (!tab || !tab.id) {
      finishCreateFailure(record, { message: "browser returned no tab id" });
      return Promise.resolve(null);
    }
    record.settled = true;
    if (record.cancelled) {
      delete state.createRequests[record.clientId];
      removePendingFromList(record.clientId);
      void closeHiddenTab(tab.id);
      return Promise.resolve(null);
    }
    if (record.boundTabId === tab.id) {
      delete state.createRequests[record.clientId];
      removePendingFromList(record.clientId);
      var existing = state.tabs.find(function (item) { return item.id === tab.id; });
      if (existing) {
        var merged = normalizeTab(tab, existing);
        state.tabs = state.tabs.map(function (item) { return item.id === tab.id ? merged : item; });
      }
      if (state.activeTabId === tab.id) updateAddress();
      renderTabs();
      showStage();
      updateReadinessUI();
      return Promise.resolve(merged || existing || tab);
    }
    if (state.closedTabIds[tab.id] || state.closingTabs[tab.id]) {
      delete state.createRequests[record.clientId];
      removePendingFromList(record.clientId);
      if (state.activePendingId === record.clientId) {
        state.activePendingId = null;
        if (state.tabs.length) selectTab(state.tabs[0].id);
        else clearActiveTabState();
      } else {
        renderTabs();
        showStage();
      }
      return Promise.resolve(null);
    }
    record.boundTabId = tab.id;
    delete state.createRequests[record.clientId];
    removePendingFromList(record.clientId);
    state.tabs = state.tabs.filter(function (item) { return item.id !== tab.id; }).concat([tab]);
    rememberOpenerParents();
    if (state.activePendingId === record.clientId) {
      state.activePendingId = null;
      selectTab(tab.id);
    } else {
      renderTabs();
      updateAddress();
      showStage();
      updateReadinessUI();
    }
    return Promise.resolve(tab);
  }

  function pageFrameFor(tab) {
    var existing = state.webviewFrames[tab.id];
    if (existing) return existing;
    var wrap = byId("page-frame-wrap");
    if (!wrap) return null;
    var frame = el("iframe", {
      className: "page-frame",
      title: t("webviewFrame"),
      referrerpolicy: "no-referrer-when-downgrade",
    });
    frame.setAttribute("allow", "fullscreen");
    wrap.appendChild(frame);
    state.webviewFrames[tab.id] = frame;
    return frame;
  }

  function hideWebviewFrames() {
    Object.keys(state.webviewFrames).forEach(function (id) {
      var frame = state.webviewFrames[id];
      if (frame) frame.hidden = true;
    });
  }

  function showWebviewFrame(tab) {
    hideWebviewFrames();
    var frame = pageFrameFor(tab);
    if (!frame) return;
    var src = tab.url && tab.url !== "about:blank" ? tab.url : "about:blank";
    if (frame.src !== src) frame.src = src;
    frame.hidden = false;
  }

  function removeWebviewFrame(tabId) {
    var frame = state.webviewFrames[tabId];
    delete state.webviewFrames[tabId];
    if (!frame) return;
    try { frame.src = "about:blank"; } catch (error) { /* ignore */ }
    if (frame.parentNode && typeof frame.parentNode.removeChild === "function") {
      try { frame.parentNode.removeChild(frame); } catch (error) { /* ignore */ }
    } else {
      frame.hidden = true;
    }
  }

  function createWebviewTab(url) {
    if (state.closedByApp) return null;
    showError("");
    var href = url || "";
    var tab = {
      id: "webview:" + String(++state.webviewCounter),
      owner: "user",
      controller: "user",
      surface: "webview",
      url: href,
      title: Lib.webviewTitleFromUrl(href),
      history: href ? [href] : [],
      historyIndex: href ? 0 : -1,
      taskId: null,
    };
    state.webviewTabs.push(tab);
    selectTab(tab.id);
    return tab;
  }

  function navigateWebview(url) {
    var tab = activeTab();
    if (!Lib.isWebviewTab(tab)) return;
    var history = Array.isArray(tab.history) ? tab.history.slice() : [];
    var index = typeof tab.historyIndex === "number" ? tab.historyIndex : -1;
    if (index >= 0 && index < history.length - 1) history = history.slice(0, index + 1);
    if (history[history.length - 1] !== url) {
      history.push(url);
      index = history.length - 1;
    } else {
      index = history.length - 1;
    }
    tab.history = history;
    tab.historyIndex = index;
    tab.url = url;
    tab.title = Lib.webviewTitleFromUrl(url);
    showWebviewFrame(tab);
    renderTabs();
    updateAddress();
    updateReadinessUI();
  }

  function webviewGo(delta) {
    var tab = activeTab();
    if (!Lib.isWebviewTab(tab)) return;
    var history = Array.isArray(tab.history) ? tab.history : [];
    var next = (typeof tab.historyIndex === "number" ? tab.historyIndex : -1) + delta;
    if (next < 0 || next >= history.length) return;
    tab.historyIndex = next;
    tab.url = history[next] || "";
    tab.title = Lib.webviewTitleFromUrl(tab.url);
    showWebviewFrame(tab);
    renderTabs();
    updateAddress();
    updateReadinessUI();
  }

  function reloadWebview() {
    var tab = activeTab();
    if (!Lib.isWebviewTab(tab)) return;
    var frame = pageFrameFor(tab);
    if (!frame) return;
    var src = tab.url && tab.url !== "about:blank" ? tab.url : "about:blank";
    frame.src = src;
  }

  function closeWebviewTab(tabId) {
    var index = state.webviewTabs.findIndex(function (tab) { return tab.id === tabId; });
    if (index < 0) return;
    var previousOrder = displayTabs().map(function (entry) { return entry.id; });
    var wasActive = state.activeTabId === tabId;
    state.webviewTabs = state.webviewTabs.filter(function (tab) { return tab.id !== tabId; });
    removeWebviewFrame(tabId);
    if (wasActive) {
      state.selectionEpoch += 1;
      var fallback = fallbackAfterRemoval(tabId, previousOrder);
      if (fallback && isPendingId(fallback)) {
        selectPendingTab(fallback);
      } else if (fallback) {
        selectTab(fallback);
      } else {
        clearActiveTabState();
      }
    } else {
      renderTabs();
      updateAddress();
      showStage();
      updateReadinessUI();
    }
  }

  function currentAddressUrl() {
    var input = byId("address");
    var typed = input && input.value ? input.value.trim() : "";
    if (typed) {
      var checked = Lib.validateAddress(typed);
      if (checked.ok) return checked.url;
    }
    var tab = activeTab();
    if (tab && tab.url && tab.url !== "about:blank") {
      var fromTab = Lib.validateAddress(tab.url);
      if (fromTab.ok) return fromTab.url;
    }
    return "";
  }

  function openInBackground() {
    if (isControlLocked()) return;
    if (!access) {
      showError(t("noAccess"));
      return;
    }
    var url = currentAddressUrl();
    if (!url) {
      setAddressHint(t("unsupportedUrl"));
      return;
    }
    setAddressHint("");
    void createEngineTab(url);
  }

  function createEngineTab(url) {
    if (state.closedByApp) return Promise.resolve(null);
    if (visiblePendingRecords().length >= MAX_PENDING_CREATES) return Promise.resolve(null);
    showError("");
    var clickStart = perfNow();
    var clientId = "pending:" + String(++state.createCounter);
    var record = {
      clientId: clientId,
      url: url || "",
      cancelled: false,
      boundTabId: null,
      settled: false,
      previousSelectedId: state.activePendingId || state.activeTabId || null,
      startedAt: clickStart,
    };
    state.createRequests[clientId] = record;
    state.pendingCreates.push(record);
    selectPendingTab(clientId);
    recordPerf("createClickToRenderMs", perfNow() - clickStart);
    var body = { clientRequestId: clientId };
    if (url) body.url = url;
    var httpStart = perfNow();
    return api("POST", "/tabs", body).then(function (tab) {
      recordPerf("createHttpMs", perfNow() - httpStart);
      return finishCreateSuccess(record, normalizeTab(tab, null));
    }, function (error) {
      recordPerf("createHttpMs", perfNow() - httpStart);
      finishCreateFailure(record, error);
      return null;
    });
  }

  function cancelPendingCreate(clientId) {
    var record = state.createRequests[clientId];
    if (!record) return;
    if (record.boundTabId) {
      record.cancelled = true;
      delete state.createRequests[clientId];
      void closeTab(record.boundTabId);
      return;
    }
    if (record.cancelled) return;
    var clickStart = perfNow();
    record.cancelled = true;
    removePendingFromList(clientId);
    if (state.activePendingId === clientId) {
      state.activePendingId = null;
      var fallback = record.previousSelectedId;
      var exists = Boolean(fallback) && (isPendingId(fallback)
        ? visiblePendingRecords().some(function (item) { return item.clientId === fallback; })
        : Boolean(findTab(fallback)));
      if (exists) {
        if (isPendingId(fallback)) selectPendingTab(fallback);
        else selectTab(fallback);
      } else {
        var remaining = displayTabs();
        if (remaining.length) {
          if (remaining[0].pending) selectPendingTab(remaining[0].id);
          else selectTab(remaining[0].id);
        } else {
          clearActiveTabState();
        }
      }
    } else {
      renderTabs();
      updateAddress();
      showStage();
      updateReadinessUI();
    }
    recordPerf("cancelCreateClickToRenderMs", perfNow() - clickStart);
  }

  function confirmTabClosed(tabId) {
    var record = state.closingTabs[tabId];
    if (record) record.confirmed = true;
    state.closedTabIds[tabId] = true;
    pruneTrackedIds(state.closedTabIds);
    delete state.closingTabs[tabId];
    delete state.autoSelectedPopups[tabId];
    renderTabs();
    updateAddress();
    showStage();
    updateReadinessUI();
  }

  function handleCloseFailure(record, error) {
    if (!record || record.confirmed) return;
    if (state.closedTabIds[record.tabId] && !state.closingTabs[record.tabId]) return;
    if (error && (error.code === "TAB_NOT_FOUND" || error.status === 404)) {
      confirmTabClosed(record.tabId);
      void refreshTabs();
      return;
    }
    delete state.closingTabs[record.tabId];
    if (record.hidden) {
      delete state.closedTabIds[record.tabId];
      showError(Lib.errorMessage(error));
      void refreshTabs();
      return;
    }
    if (!state.tabs.some(function (tab) { return tab.id === record.tabId; }) && record.tab) {
      var insertIndex = Math.min(
        record.index >= 0 ? record.index : state.tabs.length,
        state.tabs.length
      );
      state.tabs.splice(insertIndex, 0, normalizeTab(record.tab, record.tab));
      if (record.wasActive) {
        var currentSelected = state.activePendingId || state.activeTabId;
        var selectionUnchanged = state.selectionEpoch === record.selectionEpochAfter &&
          currentSelected === (record.fallbackId || null);
        if (selectionUnchanged) {
          selectTab(record.tabId);
        } else {
          renderTabs();
          updateAddress();
          showStage();
          updateReadinessUI();
        }
      } else {
        renderTabs();
        updateAddress();
        showStage();
        updateReadinessUI();
      }
    }
    showError(Lib.errorMessage(error));
    void refreshTabs();
  }

  function closeHiddenTab(tabId) {
    if (!tabId) return Promise.resolve();
    if (state.closingTabs[tabId]) return state.closingTabs[tabId].promise || Promise.resolve();
    if (state.closedTabIds[tabId] && !state.tabs.some(function (tab) { return tab.id === tabId; })) {
      return Promise.resolve();
    }
    state.closedTabIds[tabId] = true;
    state.tabs = state.tabs.filter(function (tab) { return tab.id !== tabId; });
    var record = {
      tabId: tabId,
      tab: null,
      wasActive: false,
      hidden: true,
      confirmed: false,
      promise: null,
    };
    state.closingTabs[tabId] = record;
    record.promise = api("DELETE", "/tabs/" + encodeURIComponent(tabId)).then(function () {
      confirmTabClosed(tabId);
      return { closed: true, id: tabId };
    }, function (error) {
      handleCloseFailure(record, error);
      return { closed: false, id: tabId, error: error };
    });
    return record.promise;
  }

  function closeTab(tabId) {
    if (isPendingId(tabId)) {
      cancelPendingCreate(tabId);
      return Promise.resolve();
    }
    if (Lib.isWebviewTabId(tabId)) {
      closeWebviewTab(tabId);
      return Promise.resolve();
    }
    if (state.closingTabs[tabId]) {
      return state.closingTabs[tabId].promise || Promise.resolve();
    }
    var tab = state.tabs.find(function (item) { return item.id === tabId; });
    if (!tab) return Promise.resolve();
    var clickStart = perfNow();
    var previousOrder = displayTabs().map(function (entry) { return entry.id; });
    var wasActive = state.activeTabId === tabId;
    var index = state.tabs.findIndex(function (item) { return item.id === tabId; });
    state.tabs = state.tabs.filter(function (item) { return item.id !== tabId; });
    delete state.autoSelectedPopups[tabId];
    var record = {
      tabId: tabId,
      tab: tab,
      wasActive: wasActive,
      index: index,
      previousOrder: previousOrder,
      hidden: false,
      confirmed: false,
      fallbackId: null,
      selectionEpochAfter: 0,
      promise: null,
    };
    state.closingTabs[tabId] = record;
    if (wasActive) {
      state.selectionEpoch += 1;
      cleanupInteraction(true);
      stopRtc("tab-change", true);
      state.rtcRetry = 0;
      var fallback = fallbackAfterRemoval(tabId, previousOrder);
      if (fallback && isPendingId(fallback)) {
        selectPendingTab(fallback);
      } else if (fallback) {
        selectTab(fallback);
      } else {
        clearActiveTabState();
      }
      record.fallbackId = fallback;
      record.selectionEpochAfter = state.selectionEpoch;
    } else {
      renderTabs();
      updateAddress();
      showStage();
      updateReadinessUI();
    }
    recordPerf("closeClickToRenderMs", perfNow() - clickStart);
    var httpStart = perfNow();
    record.promise = api("DELETE", "/tabs/" + encodeURIComponent(tabId)).then(function () {
      recordPerf("closeHttpMs", perfNow() - httpStart);
      confirmTabClosed(tabId);
      return { closed: true, id: tabId };
    }, function (error) {
      recordPerf("closeHttpMs", perfNow() - httpStart);
      handleCloseFailure(record, error);
      return { closed: false, id: tabId, error: error };
    });
    return record.promise;
  }

  function handleRemoteClosed(tabId) {
    if (!tabId) return;
    if (state.closingTabs[tabId]) {
      confirmTabClosed(tabId);
      return;
    }
    state.closedTabIds[tabId] = true;
    var previousOrder = displayTabs().map(function (entry) { return entry.id; });
    var wasActive = state.activeTabId === tabId;
    state.tabs = state.tabs.filter(function (tab) { return tab.id !== tabId; });
    delete state.autoSelectedPopups[tabId];
    var record = state.createRequests[tabId];
    if (record) {
      record.boundTabId = null;
      removePendingFromList(record.clientId);
    }
    if (wasActive) {
      state.selectionEpoch += 1;
      cleanupInteraction(true);
      stopRtc("tab-change", true);
      state.rtcRetry = 0;
      cancelPendingSubscriptionForSwitch();
      state.activeTabId = null;
      resetStreamSubscriptionState();
      clearCanvas();
      var fallback = fallbackAfterRemoval(tabId, previousOrder);
      if (fallback && isPendingId(fallback)) {
        selectPendingTab(fallback);
      } else if (fallback) {
        selectTab(fallback);
      } else {
        clearActiveTabState();
      }
    } else {
      renderTabs();
      updateAddress();
      showStage();
      updateReadinessUI();
    }
  }

  function selectPendingTab(clientId) {
    if (!clientId) return;
    var record = state.pendingCreates.find(function (item) {
      return item.clientId === clientId && !item.cancelled && !item.boundTabId;
    });
    if (!record) return;
    if (state.activePendingId === clientId && !state.activeTabId) return;
    state.selectionEpoch += 1;
    cleanupInteraction(true);
    stopRtc("tab-change", true);
    state.rtcRetry = 0;
    cancelPendingSubscriptionForSwitch();
    state.activeTabId = null;
    state.activePendingId = clientId;
    resetStreamSubscriptionState();
    clearCanvas();
    renderTabs();
    updateAddress();
    showStage();
    updateReadinessUI();
  }

  function selectTab(tabId) {
    if (!tabId) return;
    if (isPendingId(tabId)) {
      selectPendingTab(tabId);
      return;
    }
    if (tabId === state.activeTabId) {
      var wasManual = state.manualReconnect;
      state.recoveryUsed = false;
      state.manualReconnect = false;
      if (!state.subPending && (wasManual || !(state.confirmed && state.confirmed.tabId === tabId && state.confirmed.connId === state.connId && state.confirmed.seq > 0))) {
        state.confirmed = null;
        state.subSeq = 0;
        state.subTarget = null;
      }
      updateSubscriptionTarget();
      updateReadinessUI();
      if (!state.ws && access && !state.closedByApp) connectWs();
      return;
    }
    state.selectionEpoch += 1;
    cleanupInteraction(true);
    stopRtc("tab-change", true);
    state.rtcRetry = 0;
    cancelPendingSubscriptionForSwitch();
    state.activePendingId = null;
    state.activeTabId = tabId;
    state.subSeq = 0;
    state.confirmed = null;
    state.subTarget = null;
    state.lastSubscribeKey = "";
    state.waitingResize = false;
    state.displayMeta = null;
    state.displayTabId = "";
    state.displaySeq = 0;
    state.recoveryUsed = false;
    state.manualReconnect = false;
    clearCanvas();
    renderTabs();
    updateAddress();
    showStage();
    updateSubscriptionTarget();
    updateReadinessUI();
    if (access && !state.closedByApp && (!state.ws || state.ws.readyState === WebSocket.CLOSED || state.ws.readyState === WebSocket.CLOSING)) {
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
    state.displayMeta = null;
    state.displayTabId = "";
    state.displaySeq = 0;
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
    if (state.subPending) {
      cancelPendingTimer(state.subPending);
      state.subPending = null;
      state.waitingResize = false;
    }
    state.staleRequestIds = {};
    state.lastAcceptedRequestId = "";
    state.lastFramePerfSeq = 0;
    state.lastInputReadySeq = 0;
    stopRtc("reconnect", true);
    state.confirmed = null;
    state.subSeq = 0;
    state.lastSubscribeKey = "";
    state.displayMeta = null;
    state.displayTabId = "";
    state.displaySeq = 0;
    var connId = ++state.connId;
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
    state.relay = false;
    socket.binaryType = "arraybuffer";
    socket.onopen = function () {
      if (state.ws !== socket) return;
      socket.send(JSON.stringify({ type: "auth", access: access, capabilities: ["binary-jpeg-v1", "webrtc-v1"] }));
    };
    socket.onmessage = function (event) {
      if (state.ws !== socket || state.connId !== connId) return;
      if (event.data instanceof ArrayBuffer) {
        handleBinaryFrame(event.data, connId);
        return;
      }
      if (event.data && typeof event.data === "object" && typeof event.data.arrayBuffer === "function") {
        var blob = event.data;
        blob.arrayBuffer().then(function (buffer) {
          if (state.ws === socket && state.connId === connId) handleBinaryFrame(buffer, connId);
        }).catch(function () {});
        return;
      }
      if (typeof event.data !== "string") return;
      var msg;
      try {
        msg = JSON.parse(event.data);
      } catch (error) {
        return;
      }
      if (state.ws !== socket || state.connId !== connId) return;
      handleWsMessage(msg);
    };
    socket.onerror = function () {
      if (state.ws !== socket) return;
      setStatus("error", "error");
    };
    socket.onclose = function () {
      if (state.ws !== socket) return;
      stopRtc("ws-close", true);
      state.ws = null;
      state.wsReady = false;
      state.wsAuthed = false;
      state.subSeq = 0;
      state.lastSubscribeKey = "";
      state.binaryFrames = false;
      state.capabilities = [];
      state.relay = false;
      state.streamVisible = true;
      state.confirmed = null;
      state.subTarget = null;
      state.waitingResize = false;
      if (state.subPending) {
        cancelPendingTimer(state.subPending);
        state.subPending = null;
      }
      state.recoveryUsed = false;
      state.manualReconnect = false;
      state.rtcRetry = 0;
      cleanupInteraction(false);
      clearCanvas();
      updateReadinessUI();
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

  function handleTabOpened(msg) {
    if (!msg || !msg.tabId) return;
    var tabId = msg.tabId;
    if (msg.openerTabId) state.tabParents[tabId] = String(msg.openerTabId);
    var shouldSelect = Boolean(
      msg.userGesture === true &&
      msg.openerTabId &&
      msg.openerTabId === state.activeTabId &&
      !state.activePendingId &&
      !state.closedByApp &&
      !state.autoSelectedPopups[tabId] &&
      state.wsReady &&
      state.wsAuthed
    );
    if (!shouldSelect) return;
    state.autoSelectedPopups[tabId] = true;
    if (state.tabs.some(function (tab) { return tab.id === tabId; })) {
      selectTab(tabId);
      return;
    }
    void refreshTabs().then(function () {
      if (state.activeTabId === msg.openerTabId && state.tabs.some(function (tab) { return tab.id === tabId; })) {
        selectTab(tabId);
      }
    });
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
        updateSubscriptionTarget();
        break;
      case "tabs":
        applyTabsSnapshot(msg.tabs, msg.revision);
        break;
      case "subscribed":
        handleSubscribed(msg);
        break;
      case "tabOpened":
        handleTabOpened(msg);
        break;
      case "rtcAnswer":
        handleRtcAnswer(msg);
        break;
      case "rtcIce":
        handleRtcIce(msg);
        break;
      case "rtcStop":
        if (state.rtc && !state.rtc.closed && msg.rtcId === state.rtc.rtcId) {
          fallbackFromRtc("host-stop");
        }
        break;
      case "frame":
        acceptJsonFrame(msg, state.connId);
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
          state.wsAuthed = false;
          state.subSeq = 0;
          state.lastSubscribeKey = "";
          state.confirmed = null;
          state.subTarget = null;
          state.waitingResize = false;
          if (state.subPending) {
            cancelPendingTimer(state.subPending);
            state.subPending = null;
          }
          state.pendingCreates = [];
          state.createRequests = {};
          state.activePendingId = null;
          resetStreamFrames();
          cleanupInteraction(false);
          showError(t("appStopped"));
          setStatus("disconnected", "disconnected");
          renderTabs();
          updateAddress();
          showStage();
          if (state.ws) {
            try { state.ws.close(); } catch (error) { /* ignore */ }
          }
          updateReadinessUI();
          break;
        }
        if (msg.tabId) handleRemoteClosed(msg.tabId);
        break;
      case "error":
        if (msg.requestId && state.staleRequestIds[msg.requestId]) {
          state.staleCounts.oldError = (state.staleCounts.oldError || 0) + 1;
          break;
        }
        if (
          msg.requestId &&
          msg.code !== "STALE_SUBSCRIPTION" &&
          msg.code !== "RTC_UNSUPPORTED" &&
          msg.code !== "RTC_BUSY" &&
          msg.code !== "RTC_FAILED" &&
          (!state.subPending || state.subPending.id !== msg.requestId)
        ) {
          state.staleCounts.oldError = (state.staleCounts.oldError || 0) + 1;
          break;
        }
        if (msg.code === "BUSY") {
          showError(t("busy"));
          if (state.subPending) failPendingRequest(state.subPending, "busy");
          break;
        }
        if (msg.code === "RTC_UNSUPPORTED" || msg.code === "RTC_BUSY" || msg.code === "RTC_FAILED") {
          fallbackFromRtc(msg.code);
          break;
        }
        if (msg.code === "STALE_SUBSCRIPTION") {
          handleStaleError(msg);
          break;
        }
        if (msg.code === "INPUT_TIMEOUT") {
          if (msg.tabId && msg.tabId !== state.activeTabId) break;
          showToast(msg.message || t("inputTimeout"));
          if (state.subPending) failPendingRequest(state.subPending, "input-timeout");
          break;
        }
        if (msg.code === "BROWSER_STREAM_FAILED" || msg.code === "BROWSER_EXITED") {
          if (msg.tabId && msg.tabId !== state.activeTabId) break;
          showError(Lib.errorMessage(msg));
          if (state.subPending) failPendingRequest(state.subPending, msg.code);
          break;
        }
        showError(Lib.errorMessage(msg));
        if (msg.code === "TAB_NOT_FOUND") {
          if (state.subPending) {
            cancelPendingTimer(state.subPending);
            state.subPending = null;
            state.waitingResize = false;
          }
          state.confirmed = null;
          state.subSeq = 0;
          state.lastSubscribeKey = "";
          updateReadinessUI();
          void refreshTabs();
          break;
        }
        if (state.subPending && msg.code === "INVALID_ARGUMENTS") {
          failPendingRequest(state.subPending, msg.code);
        }
        break;
      default:
        break;
    }
  }

  function computeViewport() {
    var box = Lib.readElementBox(byId("stage"));
    if (!box) return null;
    return Lib.clampViewport(box.width, box.height, window.devicePixelRatio || 1);
  }

  function makeSubscriptionTarget(tabId) {
    var vp = computeViewport();
    if (!vp) return null;
    return {
      tabId: tabId,
      width: vp.width,
      height: vp.height,
      dpr: vp.dpr,
      quality: state.quality,
      key: Lib.subscriptionKey(tabId, vp, state.quality),
    };
  }

  function updateSubscriptionTarget() {
    if (!state.activeTabId || isWebviewActive()) {
      state.subTarget = null;
      updateReadinessUI();
      return;
    }
    var target = makeSubscriptionTarget(state.activeTabId);
    if (!target) {
      state.subTarget = null;
      updateReadinessUI();
      return;
    }
    state.subTarget = target;
    maybeSendSubscription();
    updateReadinessUI();
  }

  function maybeSendSubscription(forceSubscribe) {
    var target = state.subTarget;
    if (!target || !state.activeTabId || target.tabId !== state.activeTabId) {
      updateReadinessUI();
      return;
    }
    if (!connectionReady() || state.subPending || state.manualReconnect) {
      updateReadinessUI();
      return;
    }
    var confirmed = state.confirmed;
    var isConfirmed = Boolean(
      confirmed &&
      confirmed.tabId === target.tabId &&
      confirmed.connId === state.connId &&
      confirmed.seq > 0
    );
    if (!forceSubscribe && isConfirmed && confirmed.key === target.key) {
      updateReadinessUI();
      return;
    }
    var kind = forceSubscribe ? "subscribe" : (isConfirmed ? "resize" : "subscribe");
    var id = "req-" + (++state.requestCounter);
    var req = {
      id: id,
      kind: kind,
      tabId: target.tabId,
      key: target.key,
      width: target.width,
      height: target.height,
      dpr: target.dpr,
      quality: target.quality,
      timer: null,
      sentAt: perfNow(),
    };
    state.lastSubscribeSentAt = req.sentAt;
    req.timer = window.setTimeout(function () {
      if (state.subPending === req) failPendingRequest(req, "timeout");
    }, 5000);
    state.subPending = req;
    state.waitingResize = true;
    var payload = {
      type: kind,
      requestId: id,
      width: req.width,
      height: req.height,
      dpr: req.dpr,
      quality: req.quality,
    };
    if (kind === "subscribe") payload.tabId = req.tabId;
    else payload.tabId = req.tabId;
    updateReadinessUI();
    if (!wsSend(payload)) {
      failPendingRequest(req, "send-failed");
    }
  }

  function enterManualReconnect() {
    state.manualReconnect = true;
    updateReadinessUI();
  }

  function failPendingRequest(req, reason) {
    if (!req || state.subPending !== req) return;
    cancelPendingTimer(req);
    if (req.id) state.staleRequestIds[req.id] = true;
    pruneTrackedIds(state.staleRequestIds);
    state.subPending = null;
    state.waitingResize = false;
    updateReadinessUI();
    if (!state.activeTabId) return;
    if (req.tabId !== state.activeTabId) {
      maybeSendSubscription();
      return;
    }
    if (state.manualReconnect || !connectionReady()) return;
    if (state.recoveryUsed) {
      enterManualReconnect();
      return;
    }
    state.recoveryUsed = true;
    state.subTarget = makeSubscriptionTarget(state.activeTabId);
    if (!state.subTarget) {
      updateReadinessUI();
      return;
    }
    var confirmedStillMatches = Boolean(
      state.confirmed &&
      state.confirmed.tabId === state.subTarget.tabId &&
      state.confirmed.connId === state.connId &&
      state.confirmed.key === state.subTarget.key &&
      state.confirmed.seq > 0
    );
    maybeSendSubscription(confirmedStillMatches || req.kind === "subscribe");
  }

  function resyncCurrentTab() {
    if (!state.activeTabId || state.subPending || !connectionReady() || state.manualReconnect) return;
    if (state.recoveryUsed) {
      enterManualReconnect();
      return;
    }
    state.recoveryUsed = true;
    state.subTarget = makeSubscriptionTarget(state.activeTabId);
    if (!state.subTarget) return;
    maybeSendSubscription(true);
  }

  function handleSubscribed(msg) {
    var tabId = msg.tabId;
    if (msg.requestId && state.staleRequestIds[msg.requestId]) {
      state.staleCounts.oldSubscribe = (state.staleCounts.oldSubscribe || 0) + 1;
      return;
    }
    if (tabId !== state.activeTabId) {
      var stalePending = state.subPending;
      if (stalePending && (msg.requestId ? msg.requestId === stalePending.id : stalePending.tabId === tabId)) {
        cancelPendingTimer(stalePending);
        if (stalePending.id) state.staleRequestIds[stalePending.id] = true;
        state.subPending = null;
        state.waitingResize = false;
        updateReadinessUI();
        maybeSendSubscription();
      }
      return;
    }
    var pending = state.subPending;
    if (pending && msg.requestId && msg.requestId !== pending.id) {
      state.staleCounts.oldSubscribe = (state.staleCounts.oldSubscribe || 0) + 1;
      return;
    }
    if (
      msg.requestId &&
      (!pending || msg.requestId !== pending.id) &&
      msg.requestId !== state.lastAcceptedRequestId
    ) {
      state.staleCounts.oldSubscribe = (state.staleCounts.oldSubscribe || 0) + 1;
      return;
    }
    var vp = Lib.clampViewport(msg.width, msg.height, msg.dpr);
    var quality = Lib.normalizeQuality(msg.quality || state.quality);
    var key = Lib.subscriptionKey(tabId, vp, quality);
    var seq = Number(msg.seq) || 0;
    var previous = state.confirmed;
    if (
      seq &&
      previous &&
      previous.connId === state.connId &&
      previous.tabId === tabId &&
      seq < previous.seq
    ) {
      state.staleCounts.oldSubscribe = (state.staleCounts.oldSubscribe || 0) + 1;
      return;
    }
    if (pending) {
      cancelPendingTimer(pending);
      state.subPending = null;
      state.waitingResize = false;
      if (pending.sentAt) {
        recordPerf("subscribeConfirmMs", perfNow() - pending.sentAt);
      }
    }
    if (msg.requestId) state.lastAcceptedRequestId = msg.requestId;
    if (!seq) {
      updateReadinessUI();
      maybeSendSubscription();
      return;
    }
    var duplicate = Boolean(
      previous &&
      previous.tabId === tabId &&
      previous.seq === seq &&
      previous.key === key &&
      previous.connId === state.connId
    );
    state.subSeq = seq;
    state.viewport = vp;
    state.confirmed = {
      tabId: tabId,
      key: key,
      width: vp.width,
      height: vp.height,
      dpr: vp.dpr,
      quality: quality,
      seq: seq,
      connId: state.connId,
      startedAt: (pending && pending.sentAt) ||
        (state.lastSubscribeSentAt || 0) ||
        (previous && previous.startedAt) ||
        perfNow(),
    };
    state.lastSubscribeKey = key;
    state.metadata = {
      viewportWidth: vp.width,
      viewportHeight: vp.height,
      dpr: vp.dpr,
      pageScaleFactor: 1,
    };
    if (!duplicate) {
      resetStreamFrames();
      layoutCanvas();
    }
    state.recoveryUsed = false;
    state.manualReconnect = false;
    state.streamVisible = true;
    if (!effectiveVisible()) {
      state.streamVisible = false;
      stopRtc("hidden", true);
      if (state.binaryFrames && state.subSeq) {
        wsSend({ type: "setVisible", visible: false });
      }
    } else if (state.rtc && state.rtc.tabId === tabId && !state.rtc.closed) {
      if (duplicate || state.rtc.presented) {
        state.rtc.seq = seq;
        if (state.rtc.presented) {
          state.displayTabId = tabId;
          state.displaySeq = seq;
          if (!duplicate || !state.displayMeta) {
            state.displayMeta = {
              viewportWidth: vp.width,
              viewportHeight: vp.height,
              dpr: vp.dpr,
              pageScaleFactor: 1,
            };
          }
        }
      } else {
        stopRtc("resubscribe", true);
        startRtcIfCapable();
      }
    } else {
      if (state.rtc && state.rtc.tabId !== tabId) stopRtc("tab-change", true);
      startRtcIfCapable();
    }
    updateReadinessUI();
    maybeSendSubscription();
  }

  function handleStaleError(msg) {
    var op = msg.operation || "";
    var kind = msg.kind || ((op === "rtcOffer" || op === "rtcIce" || op === "rtcPresented" || op === "rtcStop") ? "rtc" : "input");
    var hasFields = typeof msg.receivedSeq === "number" && typeof msg.activeSeq === "number";
    var pointerEvent = msg.event || "";
    var replaceable = op === "wheel" || (op === "pointer" && pointerEvent === "mouseMoved");
    var oldGeneration = hasFields && msg.receivedSeq !== msg.activeSeq;
    var currentInSync = Boolean(
      hasFields &&
      msg.activeSeq === state.subSeq &&
      state.confirmed &&
      state.confirmed.seq === state.subSeq &&
      state.confirmed.tabId === state.activeTabId &&
      state.confirmed.connId === state.connId
    );
    if (kind === "rtc" || op.indexOf("rtc") === 0) {
      if (oldGeneration || !currentInSync) {
        state.staleCounts.oldRtc = (state.staleCounts.oldRtc || 0) + 1;
      } else {
        state.staleCounts.staleRtc = (state.staleCounts.staleRtc || 0) + 1;
      }
      if (!currentInSync) maybeResyncAfterStale(msg);
      return;
    }
    if (!hasFields) {
      if (replaceable) {
        state.staleCounts.legacyStaleMove = (state.staleCounts.legacyStaleMove || 0) + 1;
      } else {
        state.staleCounts.legacyStale = (state.staleCounts.legacyStale || 0) + 1;
        notifyNotExecuted();
      }
      maybeResyncAfterStale(msg);
      return;
    }
    if (oldGeneration && replaceable) {
      state.staleCounts.oldMove = (state.staleCounts.oldMove || 0) + 1;
      if (!currentInSync) maybeResyncAfterStale(msg);
      return;
    }
    if (oldGeneration) {
      state.staleCounts.oldInput = (state.staleCounts.oldInput || 0) + 1;
      notifyNotExecuted();
      if (!currentInSync) maybeResyncAfterStale(msg);
      return;
    }
    if (replaceable) {
      state.staleCounts.staleMove = (state.staleCounts.staleMove || 0) + 1;
    } else {
      state.staleCounts.staleInput = (state.staleCounts.staleInput || 0) + 1;
      notifyNotExecuted();
    }
    if (!currentInSync) maybeResyncAfterStale(msg);
  }

  function maybeResyncAfterStale(msg) {
    if (!connectionReady() || !state.activeTabId || state.subPending || state.manualReconnect) return;
    var hasFields = typeof msg.receivedSeq === "number" && typeof msg.activeSeq === "number";
    var synced = Boolean(
      state.confirmed &&
      state.confirmed.tabId === state.activeTabId &&
      state.confirmed.connId === state.connId &&
      state.confirmed.seq === state.subSeq &&
      state.subSeq > 0
    );
    if (hasFields && msg.activeSeq === state.subSeq && synced) return;
    if (!hasFields && synced && state.confirmed.key === (state.subTarget && state.subTarget.key)) {
      // Legacy host without stale metadata: only re-confirm once when no request is in flight.
    }
    resyncCurrentTab();
  }

  function effectiveVisible() {
    return state.panelVisible && !document.hidden;
  }

  function applyVisibility(force) {
    var visible = effectiveVisible();
    if (!force && visible === state.streamVisible) return;
    if (!visible) cleanupInteraction(true);
    state.streamVisible = visible;
    if (!state.activeTabId || !state.subSeq || !state.confirmed) {
      if (!visible) resetStreamFrames();
      updateReadinessUI();
      return;
    }
    wsSend({ type: "setVisible", visible: visible });
    if (!visible) {
      stopRtc("hidden", true);
      resetStreamFrames();
      updateReadinessUI();
      return;
    }
    updateSubscriptionTarget();
    startRtcIfCapable();
    updateReadinessUI();
  }

  var resizeTimer = null;
  function interactionActive() {
    return Boolean(
      state.dragging ||
      state.dragEntry ||
      state.composing ||
      Object.keys(state.pressed).length > 0 ||
      (state.touchGesture && state.touchGesture.state())
    );
  }
  function scheduleStageResizeCheck() {
    var waitingForBox = Boolean(state.activeTabId && !isWebviewActive() && !state.subTarget);
    if (waitingForBox && Lib.readElementBox(byId("stage"))) {
      if (resizeTimer) window.clearTimeout(resizeTimer);
      resizeTimer = null;
      onStageResize();
      return;
    }
    if (resizeTimer) window.clearTimeout(resizeTimer);
    resizeTimer = window.setTimeout(onStageResize, 120);
  }
  function onStageResize() {
    if (resizeTimer) {
      window.clearTimeout(resizeTimer);
      resizeTimer = null;
    }
    if (!effectiveVisible()) {
      layoutCanvas();
      return;
    }
    if (interactionActive()) {
      state.resizeDeferred = true;
      resizeTimer = window.setTimeout(onStageResize, 120);
      return;
    }
    state.resizeDeferred = false;
    if (!state.activeTabId) {
      layoutCanvas();
      return;
    }
    updateSubscriptionTarget();
  }
  function maybeFlushDeferredResize() {
    if (!state.resizeDeferred || interactionActive()) return;
    state.resizeDeferred = false;
    scheduleStageResizeCheck();
  }

  function metaViewport(meta) {
    var m = meta || state.displayMeta || state.metadata || state.viewport;
    return {
      viewportWidth: Number(m.viewportWidth) || state.viewport.width,
      viewportHeight: Number(m.viewportHeight) || state.viewport.height,
      dpr: Number(m.dpr) || state.viewport.dpr,
    };
  }

  function bitmapMatchesBox(canvas, box) {
    var dpr = window.devicePixelRatio || 1;
    if (!canvas || !box || !box.width) return false;
    return Math.abs((Number(canvas.width) || 0) / box.width - dpr) < 0.08;
  }

  function layoutCanvas() {
    var canvas = byId("canvas");
    var video = byId("preview-video");
    var stageBox = Lib.readElementBox(byId("stage"));
    if (!stageBox) return;
    var meta = metaViewport(state.metadata);
    var box = Lib.fitCanvasBox(stageBox.width, stageBox.height, meta.viewportWidth, meta.viewportHeight);
    canvas.style.width = box.width + "px";
    canvas.style.height = box.height + "px";
    canvas.style.imageRendering = bitmapMatchesBox(canvas, box) ? "crisp-edges" : "auto";
    if (video) {
      video.style.width = box.width + "px";
      video.style.height = box.height + "px";
    }
  }

  function previewSurface() {
    var video = byId("preview-video");
    if (video && state.rtc && !state.rtc.closed && state.rtc.presented && !video.hidden) return video;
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
    return Lib.hasWebRtcCapability(state.capabilities) &&
      typeof RTCPeerConnection === "function" &&
      effectiveVisible() &&
      connectionReady() &&
      !state.subPending &&
      state.subSeq > 0 &&
      state.activeTabId &&
      state.confirmed &&
      state.confirmed.tabId === state.activeTabId &&
      state.confirmed.seq === state.subSeq &&
      state.confirmed.connId === state.connId;
  }

  function startRtcIfCapable() {
    if (!rtcCapable()) return;
    if (state.rtc && !state.rtc.closed && state.rtc.pc && state.rtc.tabId === state.activeTabId && state.rtc.generation === state.rtcGen) {
      if (state.rtc.presented || state.rtc.seq === state.subSeq) {
        state.rtc.seq = state.subSeq;
        return;
      }
      stopRtc("resubscribe", true);
    } else if (state.rtc && !state.rtc.closed && state.rtc.tabId !== state.activeTabId) {
      stopRtc("tab-change", true);
    }
    void startRtc();
  }

  function startRtc() {
    if (!rtcCapable()) return;
    if (state.rtc && !state.rtc.closed) stopRtc("restart", true);
    var generation = (state.rtcGen || 0) + 1;
    state.rtcGen = generation;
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
      retry: state.rtcRetry || 0,
      timer: null,
      iceQueue: [],
      generation: generation,
      pendingRemoteIce: [],
      closed: false,
      videoListeners: [],
    };
    state.rtc = rtc;
    function current() {
      return state.rtc === rtc && !rtc.closed && rtc.generation === generation && rtc.generation === state.rtcGen;
    }
    try {
      pc.addTransceiver("video", { direction: "recvonly" });
    } catch (error) {
      fallbackFromRtc("no-transceiver");
      return;
    }
    pc.onicecandidate = function (event) {
      if (!current()) return;
      if (!event.candidate) return;
      var payload = event.candidate.toJSON ? event.candidate.toJSON() : {
        candidate: event.candidate.candidate,
        sdpMid: event.candidate.sdpMid,
        sdpMLineIndex: event.candidate.sdpMLineIndex,
      };
      if (rtc.rtcId) {
        wsSend({ type: "rtcIce", seq: rtc.seq, rtcId: rtc.rtcId, candidate: payload, tabId: rtc.tabId });
      } else if (rtc.iceQueue.length < 32) {
        rtc.iceQueue.push(payload);
      }
    };
    pc.onconnectionstatechange = function () {
      if (!current()) return;
      var conn = pc.connectionState;
      if (conn === "failed") fallbackFromRtc("failed");
      else if (conn === "disconnected") {
        window.setTimeout(function () {
          if (!current()) return;
          if (pc.connectionState === "disconnected" || pc.connectionState === "failed") {
            fallbackFromRtc("disconnected");
          }
        }, 1000);
      }
    };
    pc.ontrack = function (event) {
      if (!current()) return;
      var stream = event.streams && event.streams[0];
      var video = byId("preview-video");
      if (!video) return;
      video.srcObject = stream || new MediaStream(event.track ? [event.track] : []);
      video.muted = true;
      var presented = false;
      function markPresented() {
        if (presented || !current()) return;
        if (!(video.videoWidth > 0 && video.videoHeight > 0)) return;
        presented = true;
        if (rtc.timer) {
          window.clearTimeout(rtc.timer);
          rtc.timer = null;
        }
        rtc.presented = true;
        rtc.retry = 0;
        state.rtcRetry = 0;
        var vp = state.confirmed || {};
        state.displayMeta = {
          viewportWidth: Number(vp.width) || state.viewport.width,
          viewportHeight: Number(vp.height) || state.viewport.height,
          dpr: Number(vp.dpr) || state.viewport.dpr,
          pageScaleFactor: 1,
        };
        state.displayTabId = rtc.tabId;
        state.displaySeq = rtc.seq;
        setVideoVisible(true);
        setStatus("connected");
        wsSend({ type: "rtcPresented", seq: rtc.seq, rtcId: rtc.rtcId, tabId: rtc.tabId });
      }
      if (typeof video.requestVideoFrameCallback === "function") {
        video.requestVideoFrameCallback(function () {
          if (!current()) return;
          markPresented();
        });
      }
      var onPlaying = function () { markPresented(); };
      var onLoaded = function () { markPresented(); };
      video.addEventListener("playing", onPlaying);
      video.addEventListener("loadeddata", onLoaded);
      rtc.videoListeners = [onPlaying, onLoaded];
      var play = video.play();
      if (play && typeof play.catch === "function") play.catch(function () {});
    };
    rtc.timer = window.setTimeout(function () {
      if (!current() || rtc.presented) return;
      fallbackFromRtc("first-frame-timeout");
    }, 5000);
    pc.createOffer({ offerToReceiveVideo: true, offerToReceiveAudio: false })
      .then(function (offer) {
        if (!current()) return null;
        return pc.setLocalDescription(offer).then(function () { return offer; });
      })
      .then(function (offer) {
        if (!offer || !current()) return;
        wsSend({
          type: "rtcOffer",
          tabId: rtc.tabId,
          seq: rtc.seq,
          sdp: offer.sdp,
        });
      })
      .catch(function () {
        if (current()) fallbackFromRtc("offer-failed");
      });
  }

  function handleRtcAnswer(msg) {
    var rtc = state.rtc;
    if (!rtc || rtc.closed || !rtc.pc) return;
    if (rtc.generation !== state.rtcGen) return;
    if (rtc.tabId !== state.activeTabId) return;
    if (msg.tabId && msg.tabId !== state.activeTabId) return;
    if (Number(msg.seq) !== rtc.seq && Number(msg.seq) !== state.subSeq) return;
    if (rtc.rtcId && msg.rtcId && rtc.rtcId !== msg.rtcId) return;
    rtc.rtcId = msg.rtcId;
    rtc.seq = Number(msg.seq) || rtc.seq;
    var pending = rtc.iceQueue.splice(0, rtc.iceQueue.length);
    var remote = rtc.pendingRemoteIce.splice(0, rtc.pendingRemoteIce.length);
    rtc.pc.setRemoteDescription({ type: "answer", sdp: msg.sdp }).then(function () {
      if (state.rtc !== rtc || rtc.closed || rtc.generation !== state.rtcGen) return;
      pending.forEach(function (candidate) {
        wsSend({ type: "rtcIce", seq: rtc.seq, rtcId: rtc.rtcId, candidate: candidate, tabId: rtc.tabId });
      });
      remote.forEach(function (candidate) {
        try { rtc.pc.addIceCandidate(candidate); } catch (error) { /* ignore */ }
      });
    }).catch(function () {
      if (state.rtc === rtc && !rtc.closed) fallbackFromRtc("answer-failed");
    });
  }

  function handleRtcIce(msg) {
    var rtc = state.rtc;
    if (!rtc || rtc.closed || !rtc.pc) return;
    if (rtc.generation !== state.rtcGen) return;
    if (rtc.tabId !== state.activeTabId) return;
    if (msg.rtcId !== rtc.rtcId) return;
    var list = [];
    if (msg.candidate) list.push(msg.candidate);
    if (Array.isArray(msg.candidates)) list = list.concat(msg.candidates);
    list.forEach(function (candidate) {
      var value = typeof candidate === "string" ? { candidate: candidate, sdpMLineIndex: 0 } : candidate;
      if (!rtc.pc || !rtc.pc.remoteDescription) {
        if (rtc.pendingRemoteIce.length < 32) rtc.pendingRemoteIce.push(value);
        return;
      }
      try { rtc.pc.addIceCandidate(value); } catch (error) { /* ignore */ }
    });
  }

  function stopRtc(reason, keepPreview) {
    var rtc = state.rtc;
    if (!rtc) {
      if (!keepPreview) setVideoVisible(false);
      return;
    }
    rtc.closed = true;
    if (rtc.timer) {
      window.clearTimeout(rtc.timer);
      rtc.timer = null;
    }
    if (state.rtcRetryTimer) {
      window.clearTimeout(state.rtcRetryTimer);
      state.rtcRetryTimer = null;
    }
    var video = byId("preview-video");
    if (video && rtc.videoListeners && rtc.videoListeners.length) {
      rtc.videoListeners.forEach(function (fn) {
        try {
          video.removeEventListener("playing", fn);
          video.removeEventListener("loadeddata", fn);
        } catch (error) { /* ignore */ }
      });
    }
    rtc.videoListeners = [];
    if (rtc.pc) {
      try { rtc.pc.onicecandidate = null; } catch (error) { /* ignore */ }
      try { rtc.pc.ontrack = null; } catch (error) { /* ignore */ }
      try { rtc.pc.onconnectionstatechange = null; } catch (error) { /* ignore */ }
      try { rtc.pc.close(); } catch (error) { /* ignore */ }
    }
    if (rtc.rtcId && wsCanSendRaw()) {
      wsSend({ type: "rtcStop", seq: rtc.seq || state.subSeq, rtcId: rtc.rtcId, tabId: rtc.tabId });
    }
    if (state.rtc === rtc) state.rtc = null;
    state.displayMeta = null;
    state.displayTabId = "";
    state.displaySeq = 0;
    setVideoVisible(false);
    setStatus("connected");
  }

  function fallbackFromRtc(reason) {
    var retry = (state.rtc && state.rtc.retry) || state.rtcRetry || 0;
    var connId = state.connId;
    var tabId = state.activeTabId;
    var seq = state.subSeq;
    var canRetry = reason !== "RTC_UNSUPPORTED" && reason !== "no-transceiver" &&
      effectiveVisible() && connectionReady() && seq > 0 && state.confirmed &&
      state.confirmed.tabId === tabId && state.confirmed.seq === seq;
    stopRtc(reason, true);
    setStatus("connected");
    if (!canRetry) return;
    if (retry >= 2) return;
    var delay = retry === 0 ? 5000 : 15000;
    state.rtcRetry = retry + 1;
    state.rtcRetryTimer = window.setTimeout(function () {
      state.rtcRetryTimer = null;
      if (connId !== state.connId || tabId !== state.activeTabId || seq !== state.subSeq) return;
      if (!effectiveVisible() || !connectionReady() || !state.subSeq) return;
      startRtcIfCapable();
    }, delay);
  }

  function acceptJsonFrame(msg, connId) {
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
      connId: connId,
    });
  }

  function handleBinaryFrame(buffer, connId) {
    var decoded = Lib.decodeBinaryFrame(buffer);
    if (!decoded) return;
    acceptFrame({
      tabId: decoded.tabId,
      seq: decoded.seq,
      frameId: decoded.frameId,
      metadata: decoded.metadata,
      data: null,
      jpeg: decoded.jpeg,
      connId: connId,
    });
  }

  function acceptFrame(frame) {
    if (!state.wsReady || !state.subSeq || state.subPending || !state.confirmed) return;
    if (!effectiveVisible()) return;
    if (state.rtc && state.rtc.presented) return;
    if (frame.connId !== state.connId || state.confirmed.connId !== state.connId) return;
    if (frame.tabId !== state.activeTabId || state.confirmed.tabId !== frame.tabId) return;
    if (Number(frame.seq) !== state.subSeq || state.confirmed.seq !== state.subSeq) return;
    if (!(frame.frameId > state.lastFrameId)) return;
    var meta = frame.metadata || {};
    var vw = Number(meta.viewportWidth);
    var vh = Number(meta.viewportHeight);
    if (!(vw > 0 && vh > 0)) return;
    state.lastFrameId = frame.frameId;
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
      connectionReady() &&
      frame.connId === state.connId &&
      state.activeTabId === frame.tabId &&
      state.subSeq === frame.seq &&
      state.confirmed &&
      state.confirmed.tabId === frame.tabId &&
      state.confirmed.seq === frame.seq &&
      state.confirmed.connId === frame.connId &&
      !state.subPending &&
      effectiveVisible() &&
      !(state.rtc && state.rtc.presented && state.rtc.tabId === frame.tabId)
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
      var meta = frame.metadata || {};
      state.displayMeta = {
        deviceWidth: Number(meta.deviceWidth) || 0,
        deviceHeight: Number(meta.deviceHeight) || 0,
        pageScaleFactor: Number(meta.pageScaleFactor) || 1,
        offsetTop: meta.offsetTop,
        offsetLeft: meta.offsetLeft,
        scrollOffsetX: meta.scrollOffsetX,
        scrollOffsetY: meta.scrollOffsetY,
        viewportWidth: Number(meta.viewportWidth) || state.viewport.width,
        viewportHeight: Number(meta.viewportHeight) || state.viewport.height,
        dpr: Number(meta.dpr) || state.viewport.dpr,
      };
      state.displayTabId = frame.tabId;
      state.displaySeq = frame.seq;
      var stageBox = Lib.readElementBox(byId("stage"));
      if (!stageBox) return;
      var box = Lib.fitCanvasBox(
        stageBox.width,
        stageBox.height,
        state.displayMeta.viewportWidth,
        state.displayMeta.viewportHeight
      );
      ctx.imageSmoothingEnabled = !bitmapMatchesBox(canvas, box);
      decoded.draw(ctx);
      state.drawing = true;
      state.shownFrameId = frame.frameId;
      layoutCanvas();
      if (state.lastFramePerfSeq !== frame.seq) {
        state.lastFramePerfSeq = frame.seq;
        var startedAt = state.confirmed && state.confirmed.startedAt;
        if (startedAt) recordPerf("firstFrameMs", perfNow() - startedAt);
      }
      sendFrameAck(frame);
    } finally {
      if (decoded && typeof decoded.close === "function") {
        try { decoded.close(); } catch (error) { /* ignore */ }
      }
    }
  }

  // ---------------------------------------------------------- Input events

  function currentMeta() {
    var m = state.displayMeta || state.metadata || {
      viewportWidth: state.viewport.width,
      viewportHeight: state.viewport.height,
      dpr: state.viewport.dpr,
      pageScaleFactor: 1,
    };
    return {
      viewportWidth: Number(m.viewportWidth) || state.viewport.width,
      viewportHeight: Number(m.viewportHeight) || state.viewport.height,
      dpr: Number(m.dpr) || state.viewport.dpr,
      pageScaleFactor: Number(m.pageScaleFactor) || 1,
    };
  }

  function surfaceRectForInput() {
    var meta = currentMeta();
    var video = byId("preview-video");
    if (
      state.rtc &&
      !state.rtc.closed &&
      state.rtc.presented &&
      state.rtc.tabId === state.activeTabId &&
      video &&
      !video.hidden
    ) {
      var videoRect = video.getBoundingClientRect();
      return Lib.effectiveVideoRect(
        videoRect,
        video.videoWidth || 1280,
        video.videoHeight || 720,
        meta.viewportWidth,
        meta.viewportHeight
      );
    }
    return previewSurface().getBoundingClientRect();
  }

  function pointFromEvent(event) {
    var rect = surfaceRectForInput();
    return Lib.mapCanvasPoint(event.clientX, event.clientY, rect, currentMeta());
  }

  function sendPointer(type, point, button, clickCount, critical) {
    if (!canSendInput(Boolean(critical), true)) return false;
    var payload = {
      type: "pointer",
      event: type,
      x: point.x,
      y: point.y,
      button: button || "left",
      seq: state.subSeq,
      tabId: state.activeTabId,
    };
    if (clickCount) payload.clickCount = clickCount;
    return wsSend(payload);
  }

  function focusInput() {
    var ime = byId("ime");
    try {
      ime.focus({ preventScroll: true });
    } catch (error) {
      ime.focus();
    }
  }

  function cleanupInteraction(sendRelease) {
    var ready = wsCanSendRaw() && state.wsReady;
    var locked = isControlLocked();
    if (sendRelease && ready && !locked) {
      Object.keys(state.pressed).forEach(function (id) {
        var entry = state.pressed[id];
        if (!entry || entry.tabId !== state.activeTabId) return;
        wsSend({
          type: "key",
          phase: "up",
          key: entry.key,
          code: entry.code,
          modifiers: 0,
          seq: entry.seq,
          tabId: entry.tabId,
        });
      });
      if (state.dragEntry && state.dragEntry.tabId === state.activeTabId) {
        wsSend({
          type: "pointer",
          event: "mouseReleased",
          x: state.lastPoint.x,
          y: state.lastPoint.y,
          button: "left",
          clickCount: state.lastClickCount,
          seq: state.dragEntry.seq,
          tabId: state.dragEntry.tabId,
        });
      }
    }
    state.pressed = {};
    var wrap = byId("canvas-wrap");
    var canvas = byId("canvas");
    Object.keys(state.capturedPointers).forEach(function (id) {
      var pointerId = Number(id);
      [wrap, canvas].forEach(function (node) {
        try {
          if (node && typeof node.hasPointerCapture === "function" && node.hasPointerCapture(pointerId)) {
            node.releasePointerCapture(pointerId);
          }
        } catch (error) { /* ignore */ }
      });
    });
    state.capturedPointers = {};
    state.dragging = false;
    state.dragEntry = null;
    if (state.touchGesture) state.touchGesture.reset();
    if (state.wheelCoalescer) state.wheelCoalescer.cancel();
    state.composing = false;
    try { byId("ime").value = ""; } catch (error) { /* ignore */ }
    state.lastMovePoint = null;
    state.lastPressAt = 0;
    state.lastClickCount = 1;
  }

  function releaseInputs() {
    cleanupInteraction(true);
  }

  function isTouchPointer(event) {
    return event.pointerType === "touch" || event.pointerType === "pen";
  }

  function sendTap(point, now) {
    if (!canSendInput(true, true)) return;
    var previous = state.lastPressAt
      ? { button: state.lastPressButton || "left", at: state.lastPressAt, point: state.lastPressPoint }
      : null;
    var clickCount = Lib.clickCountFor(previous, { button: "left", at: now, point: point });
    state.lastPressAt = now;
    state.lastPressPoint = { x: point.x, y: point.y };
    state.lastPressButton = "left";
    state.lastClickCount = clickCount;
    state.lastPoint = point;
    sendPointer("mousePressed", point, "left", clickCount, false);
    sendPointer("mouseReleased", point, "left", clickCount, false);
  }

  function wireInputs() {
    var canvas = byId("canvas-wrap");
    state.touchGesture = Lib.createTouchGesture({ threshold: 8 });
    state.wheelCoalescer = Lib.createWheelCoalescer({
      intervalMs: 32,
      flush: function (delta) {
        if (!canSendInput(false, true)) return;
        wsSend({
          type: "wheel",
          deltaX: delta.deltaX,
          deltaY: delta.deltaY,
          x: delta.x,
          y: delta.y,
          seq: state.subSeq,
          tabId: state.activeTabId,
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
        if (!canSendInput(true, true)) {
          event.preventDefault();
          return;
        }
        focusInput();
        state.touchGesture.begin(event.pointerId, event.clientX, event.clientY);
        state.capturedPointers[event.pointerId] = true;
        try { canvas.setPointerCapture(event.pointerId); } catch (error) { /* ignore */ }
        event.preventDefault();
        return;
      }
      if (event.button !== 0) return;
      if (!canSendInput(true, true)) {
        event.preventDefault();
        return;
      }
      focusInput();
      state.capturedPointers[event.pointerId] = true;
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
      state.dragEntry = { tabId: state.activeTabId, seq: state.subSeq };
      sendPointer("mousePressed", point, "left", clickCount, false);
      event.preventDefault();
    });
    canvas.addEventListener("pointermove", function (event) {
      if (fromControlOverlay(event) || isControlLocked()) return;
      if (isTouchPointer(event)) {
        var gesture = state.touchGesture.move(event.pointerId, event.clientX, event.clientY);
        if (!gesture) return;
        event.preventDefault();
        if (!gesture.scrolling) return;
        if (!canSendInput(false, true)) return;
        var rect = surfaceRectForInput();
        var meta = currentMeta();
        var delta = Lib.mapCanvasDelta(gesture.dx, gesture.dy, rect, meta);
        var wheelPoint = Lib.mapCanvasPoint(event.clientX, event.clientY, rect, meta);
        // Finger drag down scrolls the page up, matching touch scrolling.
        if (state.wheelCoalescer) {
          state.wheelCoalescer.push(wheelPoint, -delta.dx, -delta.dy);
        }
        return;
      }
      if (!canSendInput(false, true)) return;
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
      sendPointer("mouseMoved", point, "none", 0, false);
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
          if (ended.tap) {
            sendTap(pointFromEvent(event), performance.now());
          }
        }
        delete state.capturedPointers[event.pointerId];
        try {
          if (canvas.hasPointerCapture(event.pointerId)) canvas.releasePointerCapture(event.pointerId);
        } catch (error) { /* ignore */ }
        maybeFlushDeferredResize();
        return;
      }
      if (!state.dragging) return;
      state.dragging = false;
      var dragEntry = state.dragEntry;
      state.dragEntry = null;
      delete state.capturedPointers[event.pointerId];
      try {
        if (canvas.hasPointerCapture(event.pointerId)) canvas.releasePointerCapture(event.pointerId);
      } catch (error) { /* ignore */ }
      var point = pointFromEvent(event);
      state.lastPoint = point;
      state.lastMovePoint = { x: point.x, y: point.y };
      if (dragEntry) {
        sendPointer("mouseReleased", point, "left", state.lastClickCount, true);
      }
      maybeFlushDeferredResize();
    };
    canvas.addEventListener("pointerup", endPointer);
    canvas.addEventListener("pointercancel", endPointer);
    canvas.addEventListener("contextmenu", function (event) { event.preventDefault(); });
    canvas.addEventListener("wheel", function (event) {
      if (fromControlOverlay(event) || isControlLocked()) return;
      event.preventDefault();
      if (!canSendInput(false, true)) return;
      var point = pointFromEvent(event);
      if (state.wheelCoalescer) {
        state.wheelCoalescer.push(point, event.deltaX, event.deltaY);
      }
    }, { passive: false });

    var ime = byId("ime");
    ime.addEventListener("compositionstart", function () {
      if (!canSendInput(false, false)) return;
      state.composing = true;
    });
    ime.addEventListener("compositionend", function (event) {
      var wasComposing = state.composing;
      state.composing = false;
      var text = event.data || ime.value;
      ime.value = "";
      if (!wasComposing || !text) return;
      if (!canSendInput(true, false)) return;
      wsSend({ type: "text", text: text, seq: state.subSeq, tabId: state.activeTabId });
      maybeFlushDeferredResize();
    });
    ime.addEventListener("input", function () {
      if (state.composing) return;
      var text = ime.value;
      ime.value = "";
      if (!text) return;
      if (!canSendInput(true, false)) return;
      wsSend({ type: "text", text: text, seq: state.subSeq, tabId: state.activeTabId });
    });
    ime.addEventListener("paste", function (event) {
      event.preventDefault();
      var text = event.clipboardData ? event.clipboardData.getData("text") : "";
      if (!text) return;
      if (!canSendInput(true, false)) return;
      wsSend({ type: "text", text: text, seq: state.subSeq, tabId: state.activeTabId });
    });
    var isKeyCommand = function (event) {
      var mods = Lib.modifiersBitmask(event);
      if (mods & (1 | 2 | 4)) return true;
      return ["Enter", "Backspace", "Delete", "Tab", "Escape", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown", "F5", "F11", "F12"].indexOf(event.key) !== -1;
    };
    ime.addEventListener("keydown", function (event) {
      if (state.composing || isControlLocked()) return;
      if (!isKeyCommand(event)) return;
      event.preventDefault();
      if (event.repeat && event.ctrlKey && (event.key === "c" || event.key === "v")) {
        return;
      }
      if (!canSendInput(true, false)) return;
      var entry = {
        key: event.key,
        code: event.code || "",
        seq: state.subSeq,
        tabId: state.activeTabId,
      };
      state.pressed[event.code || event.key] = entry;
      wsSend({
        type: "key",
        phase: "down",
        key: event.key,
        code: event.code || "",
        modifiers: Lib.modifiersBitmask(event),
        seq: entry.seq,
        tabId: entry.tabId,
      });
    });
    ime.addEventListener("keyup", function (event) {
      var id = event.code || event.key;
      var entry = state.pressed[id];
      if (!entry) return;
      event.preventDefault();
      delete state.pressed[id];
      if (isControlLocked()) return;
      if (wsCanSendRaw() && state.wsReady && entry.tabId === state.activeTabId && state.subSeq > 0) {
        wsSend({
          type: "key",
          phase: "up",
          key: event.key,
          code: event.code || "",
          modifiers: Lib.modifiersBitmask(event),
          seq: entry.seq,
          tabId: entry.tabId,
        });
      }
      maybeFlushDeferredResize();
    });
    window.addEventListener("blur", releaseInputs);
    window.addEventListener("resize", scheduleStageResizeCheck);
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
      new ResizeObserver(scheduleStageResizeCheck).observe(byId("stage"));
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
          if (intent.kind === "url" && intent.id) {
            var checked = Lib.validateAddress(intent.id);
            if (checked.ok) createWebviewTab(checked.url);
          } else if (intent.kind === "tab" && intent.id) {
            var exists = Boolean(findTab(intent.id));
            if (exists) {
              selectTab(intent.id);
            } else {
              void refreshTabs().then(function () {
                if (findTab(intent.id)) selectTab(intent.id);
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
    var input = byId("address");
    var raw = input.value.trim();
    if (!raw) {
      setAddressHint("");
      return;
    }
    var checked = Lib.validateAddress(raw);
    if (!checked.ok) {
      setAddressHint(t("unsupportedUrl"));
      return;
    }
    setAddressHint("");
    var normalized = checked.url;
    showError("");
    if (!state.activeTabId || isWebviewActive()) {
      input.blur();
      if (state.activeTabId) navigateWebview(normalized);
      else createWebviewTab(normalized);
      return;
    }
    if (!access) {
      showError(t("noAccess"));
      return;
    }
    if (!canSendInput(true, false)) {
      input.blur();
      return;
    }
    var ok = wsSend({
      type: "navigate",
      url: normalized,
      seq: state.subSeq,
      tabId: state.activeTabId,
    });
    if (!ok) notifyNotExecuted();
    input.blur();
  }

  // ------------------------------------------------ Shell: popovers & keys

  var POPOVERS = {
    connection: { button: "connection-btn", pop: "connection-pop" },
    help: { button: "help-btn", pop: "help-pop" },
  };

  function closePopover(restoreFocus) {
    var name = state.openPopover;
    if (!name) return;
    var cfg = POPOVERS[name];
    var button = byId(cfg.button);
    byId(cfg.pop).hidden = true;
    button.setAttribute("aria-expanded", "false");
    state.openPopover = "";
    if (restoreFocus) {
      try { button.focus(); } catch (error) { /* ignore */ }
    }
  }

  function openPopover(name) {
    if (!POPOVERS[name]) return;
    closePopover(false);
    var cfg = POPOVERS[name];
    byId(cfg.pop).hidden = false;
    byId(cfg.button).setAttribute("aria-expanded", "true");
    state.openPopover = name;
    if (name === "connection") {
      renderConnection();
      syncQualityRadios();
    }
    var first = name === "connection" ? byId("quality-" + state.quality) : byId("help-close");
    try { first.focus(); } catch (error) { /* ignore */ }
  }

  function togglePopover(name) {
    if (state.openPopover === name) closePopover(true);
    else openPopover(name);
  }

  // A non-modal popover: leaving it with Tab (focus moves to something outside) closes it.
  function wirePopoverDismiss(name) {
    var cfg = POPOVERS[name];
    var pop = byId(cfg.pop);
    pop.addEventListener("focusout", function (event) {
      if (state.openPopover !== name) return;
      var next = event.relatedTarget;
      if (!next) return;
      if (containsNode(pop, next) || next === byId(cfg.button)) return;
      closePopover(false);
    });
  }

  function onGlobalPointerDown(event) {
    if (!state.openPopover) return;
    var cfg = POPOVERS[state.openPopover];
    if (containsNode(byId(cfg.pop), event.target) || containsNode(byId(cfg.button), event.target)) return;
    closePopover(false);
  }

  function isTypingTarget(target) {
    if (!target) return false;
    var tag = String(target.tagName || "").toUpperCase();
    return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || Boolean(target.isContentEditable);
  }

  function focusAddress() {
    var input = byId("address");
    if (input.disabled) {
      if (isControlLocked()) showToast(t("lockedToast"));
      return;
    }
    try { input.focus(); } catch (error) { /* ignore */ }
    if (typeof input.select === "function") input.select();
  }

  function runShortcut(action) {
    if (action === "newTab") {
      createWebviewTab(null);
    } else if (action === "closeTab") {
      var id = state.activePendingId || state.activeTabId;
      if (id) void closeTab(id);
    } else if (action === "focusAddress") {
      focusAddress();
    } else if (action === "nextTab" || action === "prevTab") {
      var ids = Lib.orderTabEntries(displayTabs()).map(function (entry) { return entry.id; });
      var target = Lib.cycleTabId(ids, state.activePendingId || state.activeTabId || "", action === "nextTab" ? 1 : -1);
      if (target) selectTab(target);
    }
  }

  // Capture phase on the document so the shell shortcuts win over the hidden
  // text-input layer that otherwise forwards every Ctrl/Cmd combination to the page.
  function onGlobalKeydown(event) {
    if (event.key === "Escape" && state.openPopover) {
      event.preventDefault();
      event.stopPropagation();
      closePopover(true);
      return;
    }
    if (event.isComposing || state.composing) return;
    var action = Lib.shortcutAction(event);
    if (action) {
      event.preventDefault();
      event.stopPropagation();
      runShortcut(action);
      return;
    }
    if (event.key === "?" && !event.ctrlKey && !event.metaKey && !event.altKey && !isTypingTarget(event.target)) {
      event.preventDefault();
      openPopover("help");
    }
  }

  // Same path the old sync-failed chip used, but available any time from the connection popover.
  function manualReconnectNow() {
    if (!access) return;
    state.manualReconnect = false;
    state.recoveryUsed = false;
    updateReadinessUI();
    if (state.ws) {
      try { state.ws.close(); } catch (error) { /* ignore */ }
    } else {
      connectWs();
    }
  }

  function wireShell() {
    byId("tab-select").addEventListener("change", function (event) {
      var value = event.target && event.target.value;
      if (value) selectTab(value);
    });
    byId("tab-close-current").addEventListener("click", function () {
      var id = state.activePendingId || state.activeTabId;
      if (id) void closeTab(id);
    });
    byId("connection-btn").addEventListener("click", function () { togglePopover("connection"); });
    byId("help-btn").addEventListener("click", function () { togglePopover("help"); });
    byId("help-close").addEventListener("click", function () { closePopover(true); });
    byId("reconnect-btn").addEventListener("click", function () { manualReconnectNow(); });
    byId("error-dismiss").addEventListener("click", function () { showError(""); });
    byId("control-shield").addEventListener("pointerdown", function (event) {
      event.preventDefault();
      showToast(t("lockedToast"));
    });
    var address = byId("address");
    address.addEventListener("input", function () { setAddressHint(""); });
    address.addEventListener("keydown", function (event) {
      if (event.key !== "Escape") return;
      address.blur();
      setAddressHint("");
      updateAddress();
    });
    wirePopoverDismiss("connection");
    wirePopoverDismiss("help");
    document.addEventListener("keydown", onGlobalKeydown, true);
    document.addEventListener("pointerdown", onGlobalPointerDown, true);
  }

  // Re-render every visible string after the host locale changes (live, no reload).
  function relocalize() {
    applyLabels();
    renderTabs();
    renderControlOverlay();
    renderEmpty();
  }

  // Follow host locale / theme / palette / font size live (read-only). Only the
  // browser chrome is themed; the remote page canvas is never touched.
  function startTheme() {
    if (!Theme) return;
    Theme.onChange(function (view) {
      if (view.locale === lang) return;
      lang = view.locale;
      relocalize();
    });
    Theme.start();
  }

  function applyHostQuality() {
    var next = loadQuality();
    if (next === state.quality) return;
    state.quality = next;
    syncQualityRadios();
    if (state.activeTabId) updateSubscriptionTarget();
  }

  function startHostState() {
    if (!HostState) return;
    HostState.start();
    HostState.onChange(function (keys) {
      if (keys.indexOf(QUALITY_HOST_KEY) !== -1) applyHostQuality();
    });
    HostState.onStatus(function (status) {
      if (status === "error") showToast(t("prefsSaveFailed"));
    });
    // Registered before the ready handler so a migrated value is already in the
    // mirror when the quality is applied.
    HostState.migrateLegacy(LEGACY_PREFS);
    HostState.ready.then(applyHostQuality);
  }

  function init() {
    startHostState();
    startTheme();
    applyLabels();
    try { window.__xgrassBrowserPerf = state.perf; } catch (error) { /* ignore */ }
    state.frameScheduler = Lib.createFrameScheduler({
      decode: decodeFrame,
      deliver: presentFrame,
    });
    state.panelVisible = true;
    byId("new-tab").addEventListener("click", function () { createWebviewTab(null); });
    byId("empty-new").addEventListener("click", function () { createWebviewTab(null); });
    byId("background-open").addEventListener("click", function () { openInBackground(); });
    byId("back-btn").addEventListener("click", function () {
      if (isWebviewActive()) {
        webviewGo(-1);
        return;
      }
      if (!canSendInput(true, false)) return;
      wsSend({ type: "back", seq: state.subSeq, tabId: state.activeTabId });
    });
    byId("forward-btn").addEventListener("click", function () {
      if (isWebviewActive()) {
        webviewGo(1);
        return;
      }
      if (!canSendInput(true, false)) return;
      wsSend({ type: "forward", seq: state.subSeq, tabId: state.activeTabId });
    });
    byId("reload-btn").addEventListener("click", function () {
      if (isWebviewActive()) {
        reloadWebview();
        return;
      }
      if (!canSendInput(true, false)) return;
      wsSend({ type: "reload", seq: state.subSeq, tabId: state.activeTabId });
    });
    byId("address-form").addEventListener("submit", function (event) {
      event.preventDefault();
      navigateFromAddress();
    });
    byId("control-overlay-btn").addEventListener("click", function () {
      var current = activeTab();
      if (!current) return;
      sendControl(tabHeldByAgent(current) ? "takeControl" : "releaseControl", current.id);
    });
    // The radios live in the connection popover; their change events bubble to this group.
    byId("quality").addEventListener("change", function (event) {
      var next = Lib.normalizeQuality(event.target.value);
      state.quality = next;
      saveQuality(next);
      syncQualityRadios();
      if (state.activeTabId) updateSubscriptionTarget();
    });
    var syncIndicator = byId("sync-indicator");
    if (syncIndicator) {
      syncIndicator.addEventListener("click", function () {
        if (!state.manualReconnect) return;
        state.manualReconnect = false;
        state.recoveryUsed = false;
        updateReadinessUI();
        if (state.ws) {
          try { state.ws.close(); } catch (error) { /* ignore */ }
        } else {
          connectWs();
        }
      });
    }
    wireShell();
    wireInputs();
    renderControlOverlay();
    if (!access) {
      showError(t("noAccess"));
      setStatus("error", "error");
      state.emptyKind = "noaccess";
      renderEmpty();
      byId("empty").hidden = false;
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

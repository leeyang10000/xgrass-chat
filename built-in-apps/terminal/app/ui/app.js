(function () {
  "use strict";

  var TerminalPaths = window.XgrassTerminalPaths;
  var TerminalGeometry = window.XgrassTerminalGeometry || null;
  var appRoot =
    TerminalPaths && typeof TerminalPaths.appBasePath === "function"
      ? TerminalPaths.appBasePath(window.location.pathname)
      : null;

  var tabList = document.getElementById("tab-list");
  var newTabButton = document.getElementById("new-tab");
  var panesEl = document.getElementById("terminal-panes");
  var status = document.getElementById("status");
  var statusText = document.getElementById("status-text");
  var reconnectButton = document.getElementById("reconnect");

  var MESSAGES = {
    zh: {
      title: "终端",
      tabTitle: "终端 {n}",
      agentTab: "Agent · {name}",
      agentTabFallback: "Agent {n}",
      newTab: "新建终端",
      closeTab: "关闭 {title}",
      closeTabNumber: "关闭终端 {n}",
      reconnect: "重新连接",
      sessionExited: "会话已退出（退出码未知）",
      sessionAlive: "会话存活",
      exitedBanner: "[会话已退出]",
      disconnected: "已断开",
      connectionError: "连接错误",
      connectionFailed: "终端连接失败",
      sharedHint: "共享标签：此标签的输入与输出对 worker 可见",
      activityWriteStarted: "worker 正在写入…",
      activityWriteSubmitted: "worker 已写入并提交",
      activityWriteUnsubmitted: "worker 已写入（未提交）",
      activityRead: "worker 已读取第 {begin}–{end} 行，共 {total} 行",
      activityReadTruncated:
        "worker 已读取第 {begin}–{end} 行，共 {total} 行（已截断）",
      activityCreateStarted: "worker 正在创建 Agent 会话…",
      activityCreateSucceeded: "worker 已创建 Agent 会话",
      activityCloseStarted: "worker 正在关闭 Agent 会话…",
      activityCloseSucceeded: "worker 已关闭 Agent 会话",
      activityListStarted: "worker 正在查询会话列表…",
      activityListSucceeded: "worker 已查询会话列表",
      activityRunning: "worker 正在执行 {tool}…",
      activityFailed: "操作失败：{tool}（{code}）",
      activityCancelled: "操作已取消：{tool}",
      activityFailedUnknownCode: "未知错误",
      sizeTooSmall: "空间不足，无法显示终端。请扩大终端区域以恢复显示。",
    },
    en: {
      title: "Terminal",
      tabTitle: "Terminal {n}",
      agentTab: "Agent · {name}",
      agentTabFallback: "Agent {n}",
      newTab: "New terminal",
      closeTab: "Close {title}",
      closeTabNumber: "Close terminal {n}",
      reconnect: "Reconnect",
      sessionExited: "Session exited (exit code unknown)",
      sessionAlive: "Session alive",
      exitedBanner: "[session exited]",
      disconnected: "Disconnected",
      connectionError: "Connection error",
      connectionFailed: "Terminal connection failed",
      sharedHint:
        "Shared tab: input and output in this tab are visible to workers",
      activityWriteStarted: "Worker is writing…",
      activityWriteSubmitted: "Worker wrote and submitted input",
      activityWriteUnsubmitted: "Worker wrote input (not submitted)",
      activityRead: "Worker read lines {begin}–{end} of {total}",
      activityReadTruncated:
        "Worker read lines {begin}–{end} of {total} (truncated)",
      activityCreateStarted: "Worker is creating an Agent session…",
      activityCreateSucceeded: "Worker created an Agent session",
      activityCloseStarted: "Worker is closing an Agent session…",
      activityCloseSucceeded: "Worker closed an Agent session",
      activityListStarted: "Worker is listing sessions…",
      activityListSucceeded: "Worker listed sessions",
      activityRunning: "Worker is running {tool}…",
      activityFailed: "Operation failed: {tool} ({code})",
      activityCancelled: "Operation cancelled: {tool}",
      activityFailedUnknownCode: "unknown error",
      sizeTooSmall:
        "Not enough space. Enlarge the terminal area to resume.",
    },
  };

  var LIGHT_ANSI = {
    black: "#5c6670",
    red: "#c73a3a",
    green: "#2f8a46",
    yellow: "#a66a00",
    blue: "#2f6fb0",
    magenta: "#9b4a9f",
    cyan: "#1d7f8f",
    white: "#7a828c",
    brightBlack: "#7c8794",
    brightRed: "#e05a5a",
    brightGreen: "#47a862",
    brightYellow: "#c58a1a",
    brightBlue: "#4b8bd0",
    brightMagenta: "#b968bd",
    brightCyan: "#36a0b1",
    brightWhite: "#a3abb5",
  };

  var DARK_ANSI = {
    black: "#484f58",
    red: "#ff7b72",
    green: "#3fb950",
    yellow: "#d29922",
    blue: "#58a6ff",
    magenta: "#bc8cff",
    cyan: "#39c5cf",
    white: "#b1bac4",
    brightBlack: "#6e7681",
    brightRed: "#ffa198",
    brightGreen: "#56d364",
    brightYellow: "#e3b341",
    brightBlue: "#79c0ff",
    brightMagenta: "#d2a8ff",
    brightCyan: "#56d4dd",
    brightWhite: "#ffffff",
  };

  function skin(bg, fg, cursor, selection, ansi) {
    var out = {
      background: bg,
      foreground: fg,
      cursor: cursor,
      cursorAccent: bg,
      selectionBackground: selection,
      statusBg: bg,
      border: fg,
    };
    for (var key in ansi) out[key] = ansi[key];
    return out;
  }

  var lightBorder = "rgba(31, 35, 40, 0.16)";
  var darkBorder = "rgba(241, 242, 244, 0.18)";
  var lightSelection = "rgba(56, 139, 253, 0.22)";
  var darkSelection = "rgba(56, 139, 253, 0.35)";
  // Explicit light/dark skins for each host palette preset.
  var PALETTES = {
    neutral: {
      light: Object.assign(
        skin("#ffffff", "#1f2328", "#333333", lightSelection, LIGHT_ANSI),
        { border: lightBorder }
      ),
      dark: Object.assign(
        skin("#1b1d21", "#f1f2f4", "#f1f2f4", darkSelection, DARK_ANSI),
        { border: darkBorder }
      ),
    },
    warm: {
      light: Object.assign(
        skin("#fffcf4", "#3d2f22", "#7a5330", lightSelection, LIGHT_ANSI),
        { border: lightBorder }
      ),
      dark: Object.assign(
        skin("#221b15", "#eee3d2", "#eee3d2", darkSelection, DARK_ANSI),
        { border: darkBorder }
      ),
    },
    forest: {
      light: Object.assign(
        skin("#fbfdf8", "#1e2b20", "#3f6b47", lightSelection, LIGHT_ANSI),
        { border: lightBorder }
      ),
      dark: Object.assign(
        skin("#171f18", "#cfe5d1", "#cfe5d1", darkSelection, DARK_ANSI),
        { border: darkBorder }
      ),
    },
    ocean: {
      light: Object.assign(
        skin("#fafdfe", "#17313a", "#2f6473", lightSelection, LIGHT_ANSI),
        { border: lightBorder }
      ),
      dark: Object.assign(
        skin("#131e23", "#c6e4ef", "#c6e4ef", darkSelection, DARK_ANSI),
        { border: darkBorder }
      ),
    },
    dusk: {
      light: Object.assign(
        skin("#fdf9fb", "#3a2632", "#7c4a62", lightSelection, LIGHT_ANSI),
        { border: lightBorder }
      ),
      dark: Object.assign(
        skin("#211a20", "#ecd6e9", "#ecd6e9", darkSelection, DARK_ANSI),
        { border: darkBorder }
      ),
    },
    graphite: {
      light: Object.assign(
        skin("#fafbfc", "#222a35", "#3c4658", lightSelection, LIGHT_ANSI),
        { border: lightBorder }
      ),
      dark: Object.assign(
        skin("#171b20", "#ecf1f5", "#ecf1f5", darkSelection, DARK_ANSI),
        { border: darkBorder }
      ),
    },
  };
  var ALLOWED_FONT_SIZES = [12, 13, 14, 15, 16, 18];

  var currentSkin = PALETTES.neutral.dark;
  var hostSettings = null;
  var settingsSource = null;
  var ptyAccess = "";
  try {
    ptyAccess =
      new URLSearchParams(window.location.search).get("ptyAccess") || "";
  } catch (error) {
    ptyAccess = "";
  }
  var activitySource = null;
  var activityConnectedAt = 0;
  var activitySeen = {};
  var activitySeenCount = 0;
  var activityGeneration = null;
  var pendingInitialTargetKey = null;
  var pendingLiveSelectKey = null;
  var pendingWorkerActivity = {};
  var globalActivity = null;

  var sessions = [];
  var activeSessionId = null;
  var userInteracted = false;
  var listRequestSeq = 0;
  var appliedListSeq = 0;
  var listEpoch = 0;
  var refreshTimer = null;
  var creatingUser = false;
  // True once POST /pty/sessions returned a sessionId and we are waiting for
  // the authoritative list refresh to replace the pending tab.
  var pendingUserPostSettled = false;
  var pendingSelectSessionId = null;
  var pendingPaneEl = null;
  var activeBeforePendingKey = null;
  var initialLoadDone = false;

  function xtermTheme(skinValue) {
    var out = {
      background: skinValue.background,
      foreground: skinValue.foreground,
      cursor: skinValue.cursor,
      cursorAccent: skinValue.cursorAccent,
      selectionBackground: skinValue.selectionBackground,
    };
    var ansiKeys = [
      "black",
      "red",
      "green",
      "yellow",
      "blue",
      "magenta",
      "cyan",
      "white",
      "brightBlack",
      "brightRed",
      "brightGreen",
      "brightYellow",
      "brightBlue",
      "brightMagenta",
      "brightCyan",
      "brightWhite",
    ];
    for (var i = 0; i < ansiKeys.length; i += 1) {
      out[ansiKeys[i]] = skinValue[ansiKeys[i]];
    }
    return out;
  }

  function messages() {
    var locale = hostSettings && hostSettings.locale === "en" ? "en" : "zh";
    return MESSAGES[locale] || MESSAGES.zh;
  }

  function formatMessage(template, values) {
    var text = template;
    if (typeof values === "object" && values !== null) {
      for (var key in values) {
        text = text.replace(
          new RegExp("\\{" + key + "\\}", "g"),
          String(values[key])
        );
      }
      return text;
    }
    return text.replace("{n}", String(values));
  }

  function appBasePath() {
    return appRoot;
  }

  function sessionKey(owner, id) {
    return owner + ":" + id;
  }

  function ptyAccessQuery() {
    return TerminalPaths && typeof TerminalPaths.ptyAccessQuery === "function"
      ? TerminalPaths.ptyAccessQuery(ptyAccess)
      : "";
  }

  function ptyUrl(session) {
    if (
      !TerminalPaths ||
      typeof TerminalPaths.ptyUrl !== "function" ||
      !appRoot
    ) {
      return null;
    }
    return TerminalPaths.ptyUrl({
      protocol: window.location.protocol,
      host: window.location.host,
      basePath: appRoot,
      owner: session.owner,
      sessionId: session.id,
      ptyAccess: ptyAccess,
    });
  }

  function sessionById(key) {
    for (var i = 0; i < sessions.length; i += 1) {
      if (sessions[i].key === key) return sessions[i];
    }
    return null;
  }

  function activeSession() {
    if (!activeSessionId) return null;
    return sessionById(activeSessionId);
  }

  function workerSessionById(id) {
    for (var i = 0; i < sessions.length; i += 1) {
      if (sessions[i].owner === "worker" && sessions[i].id === id) {
        return sessions[i];
      }
    }
    return null;
  }

  function setConnectionStatus(session, key) {
    session.statusKey = key;
    if (activeSessionId === session.key) renderStatus();
  }

  function setSessionActivity(session, event) {
    if (!session) {
      globalActivity = event;
      if (activeSessionId) renderStatus();
      return;
    }
    session.activity = event;
    if (activeSessionId === session.key) renderStatus();
  }

  function activityText(session) {
    var copy = messages();
    var event = session ? session.activity : globalActivity;
    if (!event) return "";
    var detail = event.detail || {};
    var tool = event.tool || "tool";
    if (event.phase === "started") {
      if (tool === "write") return copy.activityWriteStarted;
      if (tool === "read") return copy.activityRunning.replace("{tool}", "read");
      if (tool === "create") return copy.activityCreateStarted;
      if (tool === "close") return copy.activityCloseStarted;
      if (tool === "list") return copy.activityListStarted;
      return copy.activityRunning.replace("{tool}", tool);
    }
    if (event.phase === "failed") {
      return copy.activityFailed
        .replace("{tool}", tool)
        .replace(
          "{code}",
          typeof detail.code === "string" && detail.code
            ? detail.code
            : copy.activityFailedUnknownCode
        );
    }
    if (event.phase === "cancelled") {
      return copy.activityCancelled.replace("{tool}", tool);
    }
    if (tool === "write") {
      return detail.submitted === false
        ? copy.activityWriteUnsubmitted
        : copy.activityWriteSubmitted;
    }
    if (tool === "read") {
      var template =
        detail.truncated === true
          ? copy.activityReadTruncated
          : copy.activityRead;
      return template
        .replace("{begin}", String((detail.lineBegin || 0) + 1))
        .replace("{end}", String(detail.lineEnd || 0))
        .replace("{total}", String(detail.totalLines || 0));
    }
    if (tool === "create") return copy.activityCreateSucceeded;
    if (tool === "close") return copy.activityCloseSucceeded;
    if (tool === "list") return copy.activityListSucceeded;
    return "";
  }

  function renderStatus() {
    var session = activeSession();
    if (!session) {
      status.hidden = true;
      return;
    }
    var copy = messages();
    var parts = [];
    var statusKey = session.statusKey;
    var hasConnectionFailure =
      statusKey === "disconnected" ||
      statusKey === "connectionError" ||
      statusKey === "connectionFailed";
    // Connection failures and the reconnect action take priority over activity
    // details; the detail remains reachable by scrolling the focused status.
    if (hasConnectionFailure) {
      parts.push(copy[statusKey] || statusKey);
    }
    var text = activityText(session);
    if (!text && !session.activity) text = activityText(null);
    if (text) parts.push(text);
    parts.push(session.alive ? copy.sessionAlive : copy.sessionExited);
    if (statusKey && !hasConnectionFailure) {
      parts.push(copy[statusKey] || statusKey);
    }
    var fullText = parts.join(" · ");
    statusText.textContent = fullText;
    statusText.title = fullText;
    statusText.scrollLeft = 0;
    var canReconnect =
      !!statusKey &&
      session.alive &&
      (statusKey === "disconnected" ||
        statusKey === "connectionError" ||
        statusKey === "connectionFailed");
    reconnectButton.hidden = !canReconnect;
    reconnectButton.textContent = copy.reconnect;
    status.hidden = false;
  }

  function safeAgentName(session) {
    var name = (session.name || "").trim();
    if (!name || name === "shell" || name === "user") return "";
    return name;
  }

  function sessionTitle(session, index) {
    var copy = messages();
    if (session.owner === "worker") {
      var agentName = safeAgentName(session);
      if (agentName) return copy.agentTab.replace("{name}", agentName);
      var workerIndex = 0;
      for (var i = 0; i <= index && i < sessions.length; i += 1) {
        if (sessions[i].owner === "worker") workerIndex += 1;
      }
      return copy.agentTabFallback.replace("{n}", String(workerIndex || 1));
    }
    var userIndex = 0;
    for (var j = 0; j <= index && j < sessions.length; j += 1) {
      if (sessions[j].owner === "user") userIndex += 1;
    }
    return copy.tabTitle.replace("{n}", String(userIndex || 1));
  }

  function pendingUserTabTitle() {
    var userCount = 0;
    for (var i = 0; i < sessions.length; i += 1) {
      if (sessions[i].owner === "user") userCount += 1;
    }
    return messages().tabTitle.replace("{n}", String(userCount + 1));
  }

  function renderTabs() {
    tabList.textContent = "";
    var copy = messages();
    for (var i = 0; i < sessions.length; i += 1) {
      (function (session, index) {
        var wrapper = document.createElement("div");
        wrapper.className = "terminal-tab";
        wrapper.dataset.sessionId = session.id;
        wrapper.dataset.owner = session.owner;
        var selected = session.key === activeSessionId;
        if (selected) wrapper.dataset.selected = "true";

        var main = document.createElement("button");
        main.type = "button";
        main.className = "terminal-tab-main";
        main.setAttribute("role", "tab");
        main.setAttribute("aria-selected", selected ? "true" : "false");
        var title = sessionTitle(session, index);
        var label = document.createElement("span");
        label.className = "terminal-tab-label";
        label.textContent = title;
        main.appendChild(label);
        main.title = title;
        if (session.owner === "worker") {
          main.dataset.shared = "true";
        }
        main.addEventListener("click", function () {
          userInteracted = true;
          selectSession(session.key);
        });

        var close = document.createElement("button");
        close.type = "button";
        close.className = "terminal-tab-close";
        var closeLabel = formatMessage(copy.closeTab, { title: title });
        close.setAttribute("aria-label", closeLabel);
        close.title = closeLabel;
        close.textContent = "\u00d7";
        close.addEventListener("click", function (event) {
          event.stopPropagation();
          closeSessionByUser(session.key);
        });

        wrapper.appendChild(main);
        wrapper.appendChild(close);
        tabList.appendChild(wrapper);
      })(sessions[i], i);
    }
    if (creatingUser) {
      var pendingWrap = document.createElement("div");
      pendingWrap.className = "terminal-tab terminal-tab-pending";
      pendingWrap.dataset.pending = "true";
      pendingWrap.dataset.selected = "true";
      var pendingMain = document.createElement("button");
      pendingMain.type = "button";
      pendingMain.className = "terminal-tab-main";
      pendingMain.setAttribute("role", "tab");
      pendingMain.setAttribute("aria-selected", "true");
      var pendingTitle = pendingUserTabTitle();
      var pendingLabel = document.createElement("span");
      pendingLabel.className = "terminal-tab-label";
      pendingLabel.textContent = pendingTitle;
      pendingMain.appendChild(pendingLabel);
      pendingMain.title = pendingTitle;
      pendingMain.disabled = true;
      pendingWrap.appendChild(pendingMain);
      tabList.appendChild(pendingWrap);
    }
    newTabButton.textContent = "+";
    newTabButton.title = copy.newTab;
    newTabButton.setAttribute("aria-label", copy.newTab);
    newTabButton.disabled = creatingUser;
    var selectedTab = tabList.querySelector('.terminal-tab[data-selected="true"]');
    if (selectedTab) {
      var listRect = tabList.getBoundingClientRect();
      var tabRect = selectedTab.getBoundingClientRect();
      if (listRect.width > 0 && tabRect.width > 0) {
        if (tabRect.left < listRect.left) {
          tabList.scrollLeft -= listRect.left - tabRect.left;
        } else if (tabRect.right > listRect.right) {
          tabList.scrollLeft += tabRect.right - listRect.right;
        }
      }
    }
  }

  function sendJson(session, payload) {
    if (!session.socket || session.socket.readyState !== WebSocket.OPEN) {
      return false;
    }
    session.socket.send(JSON.stringify(payload));
    return true;
  }

  function sendResize(session) {
    if (!session.term) return false;
    session.lastSize = { cols: session.term.cols, rows: session.term.rows };
    return sendJson(session, {
      type: "resize",
      cols: session.lastSize.cols,
      rows: session.lastSize.rows,
    });
  }

  function setSizeNotice(session, visible) {
    var notice = session.sizeNoticeEl;
    if (!notice) return;
    notice.textContent = visible ? messages().sizeTooSmall : "";
    notice.hidden = !visible;
  }

  function measureCellSize(session) {
    if (!session.term || !session.term.element) return null;
    var screen = session.term.element.querySelector(".xterm-screen");
    if (!screen) return null;
    var rect = screen.getBoundingClientRect();
    if (TerminalGeometry && typeof TerminalGeometry.cellSizeFromScreen === "function") {
      var size = TerminalGeometry.cellSizeFromScreen(
        rect.width,
        rect.height,
        session.term.cols,
        session.term.rows
      );
      return size;
    }
    if (rect.width <= 0 || rect.height <= 0) return null;
    if (!(session.term.cols > 0) || !(session.term.rows > 0)) return null;
    return {
      width: rect.width / session.term.cols,
      height: rect.height / session.term.rows,
    };
  }

  function isFollowingBottom(session) {
    try {
      var buffer =
        session.term &&
        session.term.buffer &&
        session.term.buffer.active;
      if (!buffer) return true;
      if (TerminalGeometry && typeof TerminalGeometry.isViewportFollowingBottom === "function") {
        return TerminalGeometry.isViewportFollowingBottom(buffer);
      }
      if (
        typeof buffer.viewportY !== "number" ||
        typeof buffer.baseY !== "number"
      ) {
        return true;
      }
      return buffer.viewportY >= buffer.baseY;
    } catch (error) {
      return true;
    }
  }

  function fitSession(session) {
    if (!session || session.disposed) return false;
    if (session.key !== activeSessionId) return false;
    var fitEl = session.fitEl;
    if (!fitEl || !session.paneEl || session.paneEl.style.display === "none") {
      return false;
    }
    if (document.visibilityState === "hidden") return false;
    // Hidden host containers (for example a keep-alive iframe in a closed
    // AppPane tab) report a zero box; leave the session untouched until both
    // axes are measurable so FitAddon cannot propose a one-sided grid.
    if (fitEl.clientWidth <= 0 || fitEl.clientHeight <= 0) return false;
    var cell = measureCellSize(session);
    var fits =
      !cell ||
      !TerminalGeometry ||
      typeof TerminalGeometry.canFitGrid !== "function"
        ? true
        : TerminalGeometry.canFitGrid(
            fitEl.clientWidth,
            fitEl.clientHeight,
            cell.width,
            cell.height,
            2,
            1
          );
    if (!fits) {
      setSizeNotice(session, true);
      return false;
    }
    setSizeNotice(session, false);
    var followBottom = isFollowingBottom(session);
    var beforeCols = session.term ? session.term.cols : 0;
    var beforeRows = session.term ? session.term.rows : 0;
    try {
      session.fitAddon.fit();
    } catch (error) {
      // The iframe may be hidden; fit again once it becomes visible.
      return false;
    }
    if (
      followBottom &&
      session.term &&
      (session.term.cols !== beforeCols || session.term.rows !== beforeRows) &&
      typeof session.term.scrollToBottom === "function"
    ) {
      try {
        session.term.scrollToBottom();
      } catch (error) {
        // ignore
      }
    }
    if (session.needsSizeSync) {
      // New connections and reconnects sync once even when the measured grid
      // did not change; term.onResize already cleared this on a real resize.
      if (sendResize(session)) session.needsSizeSync = false;
    }
    return true;
  }

  function scheduleFit(session, onFit) {
    if (!session || session.disposed) return;
    if (typeof onFit === "function") {
      if (!session.fitCallbacks) session.fitCallbacks = [];
      session.fitCallbacks.push(onFit);
    }
    if (session.resizeFrame) return;
    session.resizeFrame = window.requestAnimationFrame(function () {
      session.resizeFrame = null;
      var callbacks = session.fitCallbacks || [];
      session.fitCallbacks = [];
      fitSession(session);
      for (var i = 0; i < callbacks.length; i += 1) {
        try {
          callbacks[i]();
        } catch (error) {
          // ignore
        }
      }
    });
  }

  function selectSession(key) {
    var target = sessionById(key);
    if (!target) return;
    activeSessionId = key;
    for (var i = 0; i < sessions.length; i += 1) {
      sessions[i].paneEl.style.display =
        sessions[i].key === key ? "flex" : "none";
    }
    renderTabs();
    renderStatus();
    scheduleFit(target, function () {
      if (activeSessionId !== key || target.disposed) return;
      if (target.term && target.alive) target.term.focus();
    });
  }

  function scheduleReconnect(session) {
    if (
      session.closing ||
      session.disposed ||
      session.exited ||
      !session.alive ||
      session.reconnectTimer
    ) {
      return;
    }
    session.reconnectTimer = window.setTimeout(function () {
      session.reconnectTimer = null;
      connectSession(session);
    }, 800);
  }

  function markExited(session, writeBanner) {
    if (session.exited) return;
    session.exited = true;
    session.alive = false;
    if (session.reconnectTimer) {
      window.clearTimeout(session.reconnectTimer);
      session.reconnectTimer = null;
    }
    if (writeBanner && session.term) {
      session.term.write(
        "\r\n\x1b[90m" + messages().exitedBanner + "\x1b[0m\r\n"
      );
    }
    setConnectionStatus(session, null);
    if (activeSessionId === session.key) renderStatus();
    renderTabs();
  }

  function connectSession(session) {
    if (session.closing || session.disposed) return;
    if (!session.alive && session.everConnected) return;
    if (
      session.socket &&
      (session.socket.readyState === WebSocket.OPEN ||
        session.socket.readyState === WebSocket.CONNECTING)
    ) {
      return;
    }
    setConnectionStatus(session, null);
    var ws;
    try {
      ws = new WebSocket(ptyUrl(session));
    } catch (error) {
      setConnectionStatus(session, "connectionFailed");
      return;
    }
    session.socket = ws;
    session.firstSnapshot = true;

    ws.onopen = function () {
      if (session.socket !== ws) return;
      session.everConnected = true;
      session.connectFailures = 0;
      setConnectionStatus(session, null);
      // Reconnects always sync the current valid size once fit succeeds, even
      // when cols/rows happen to match the previous connection.
      session.needsSizeSync = true;
      scheduleFit(session, function () {
        if (
          activeSessionId === session.key &&
          session.term &&
          session.alive &&
          session.paneEl.style.display !== "none"
        ) {
          session.term.focus();
        }
      });
    };

    ws.onmessage = function (event) {
      if (session.socket !== ws) return;
      var message;
      try {
        message = JSON.parse(event.data);
      } catch (error) {
        return;
      }
      if (!message || typeof message.type !== "string") return;
      if (message.type === "raw_snapshot") {
        if (session.firstSnapshot) {
          // The snapshot replays the full retained raw buffer; clear any
          // previous connection's screen so reconnect never duplicates it.
          session.term.reset();
          session.firstSnapshot = false;
        }
        if (typeof message.data === "string" && message.data.length > 0) {
          session.term.write(message.data);
        }
        if (!session.alive) {
          markExited(session, false);
          if (ws.readyState === WebSocket.OPEN) ws.close();
        }
      } else if (message.type === "data") {
        if (typeof message.data === "string" && message.data.length > 0) {
          session.term.write(message.data);
        }
      } else if (message.type === "exit") {
        markExited(session, true);
      }
    };

    ws.onclose = function () {
      if (session.socket !== ws) return;
      session.socket = null;
      if (session.closing || session.disposed) return;
      if (session.exited || !session.alive) {
        setConnectionStatus(session, null);
        return;
      }
      session.connectFailures = (session.connectFailures || 0) + 1;
      setConnectionStatus(session, "disconnected");
      if (session.connectFailures >= 2) {
        // The target may have been closed by the user or a worker; refresh
        // the authoritative list instead of reconnecting forever.
        scheduleRefresh();
      }
      scheduleReconnect(session);
    };

    ws.onerror = function () {
      if (session.socket !== ws) return;
      if (!session.exited && session.alive) {
        setConnectionStatus(session, "connectionError");
      }
    };
  }

  function createSession(info, activate) {
    var key = sessionKey(info.owner, info.id);
    if (sessionById(key)) return sessionById(key);
    var pane = document.createElement("div");
    pane.className = "terminal-pane";
    pane.dataset.sessionId = info.id;
    pane.dataset.owner = info.owner;
    pane.setAttribute("role", "tabpanel");
    pane.style.display = "none";
    if (info.owner === "worker") {
      var hint = document.createElement("div");
      hint.className = "terminal-shared-hint";
      hint.textContent = messages().sharedHint;
      pane.appendChild(hint);
    }
    var hostEl = document.createElement("div");
    hostEl.className = "terminal-host";
    var fitEl = document.createElement("div");
    fitEl.className = "terminal-fit";
    var sizeNoticeEl = document.createElement("div");
    sizeNoticeEl.className = "terminal-size-notice";
    sizeNoticeEl.setAttribute("role", "status");
    sizeNoticeEl.hidden = true;
    hostEl.appendChild(fitEl);
    hostEl.appendChild(sizeNoticeEl);
    pane.appendChild(hostEl);
    panesEl.appendChild(pane);

    var initialFontSize =
      hostSettings && hostSettings.fontSize ? hostSettings.fontSize : 13;
    var term = new Terminal({
      cursorBlink: true,
      convertEol: false,
      fontFamily:
        '"Cascadia Mono", Consolas, Menlo, "DejaVu Sans Mono", monospace',
      fontSize: initialFontSize,
      lineHeight: 1.15,
      scrollback: 5000,
      theme: xtermTheme(currentSkin),
    });
    var fitAddon = new FitAddon.FitAddon();
    term.loadAddon(fitAddon);

    var session = {
      key: key,
      id: info.id,
      owner: info.owner,
      name: info.name || "shell",
      alive: info.alive !== false,
      totalLines: info.totalLines || 0,
      paneEl: pane,
      fitEl: fitEl,
      sizeNoticeEl: sizeNoticeEl,
      term: term,
      fitAddon: fitAddon,
      socket: null,
      reconnectTimer: null,
      statusKey: null,
      activity: null,
      lastSize: { cols: term.cols, rows: term.rows },
      needsSizeSync: false,
      firstSnapshot: true,
      everConnected: false,
      connectFailures: 0,
      exited: info.alive === false,
      closing: false,
      disposed: false,
      resizeFrame: null,
      fitCallbacks: [],
      resizeObserver: null,
    };
    if (pendingWorkerActivity[info.id]) {
      session.activity = pendingWorkerActivity[info.id];
      delete pendingWorkerActivity[info.id];
    }
    sessions.push(session);

    term.open(fitEl);
    if (typeof ResizeObserver !== "undefined") {
      session.resizeObserver = new ResizeObserver(function () {
        scheduleFit(session);
      });
      session.resizeObserver.observe(fitEl);
    }

    term.onData(function (data) {
      if (!session.alive) return;
      sendJson(session, { type: "input", data: data });
    });

    term.onResize(function (size) {
      if (
        size.cols === session.lastSize.cols &&
        size.rows === session.lastSize.rows
      ) {
        return;
      }
      if (sendResize(session)) session.needsSizeSync = false;
    });

    renderTabs();
    if (activate !== false) selectSession(key);
    connectSession(session);
    return session;
  }

  function deletePtySession(session) {
    if (!appRoot) return;
    try {
      fetch(
        appBasePath() +
          "/pty/sessions/" +
          encodeURIComponent(session.id) +
          "?owner=" +
          encodeURIComponent(session.owner) +
          ptyAccessQuery(),
        {
          method: "DELETE",
          keepalive: true,
        }
      )
        .then(function () {
          scheduleRefresh(0);
        })
        .catch(function () {
          // The app may already be stopping; refresh shows real state.
          scheduleRefresh(0);
        });
    } catch (error) {
      // ignore
    }
  }

  function disposeSession(session) {
    session.closing = true;
    session.disposed = true;
    if (session.reconnectTimer) {
      window.clearTimeout(session.reconnectTimer);
      session.reconnectTimer = null;
    }
    var oldSocket = session.socket;
    session.socket = null;
    if (oldSocket) {
      try {
        oldSocket.close();
      } catch (error) {
        // ignore
      }
    }
    if (session.resizeFrame) {
      window.cancelAnimationFrame(session.resizeFrame);
      session.resizeFrame = null;
    }
    session.fitCallbacks = [];
    if (session.resizeObserver) {
      session.resizeObserver.disconnect();
      session.resizeObserver = null;
    }
    if (session.term) {
      try {
        session.term.dispose();
      } catch (error) {
        // ignore
      }
      session.term = null;
    }
    if (session.paneEl && session.paneEl.parentNode) {
      session.paneEl.parentNode.removeChild(session.paneEl);
    }
  }

  function removeSession(session, deleteRemote) {
    var index = sessions.indexOf(session);
    if (index === -1) return;
    var wasActive = activeSessionId === session.key;
    var neighbor = sessions[index - 1] || sessions[index + 1] || null;
    sessions.splice(index, 1);
    disposeSession(session);
    if (deleteRemote) deletePtySession(session);
    if (wasActive) {
      activeSessionId = null;
      if (neighbor && !neighbor.disposed) {
        selectSession(neighbor.key);
      } else {
        renderTabs();
        renderStatus();
      }
    } else {
      renderTabs();
      renderStatus();
    }
  }

  function closeSessionByUser(key) {
    var session = sessionById(key);
    if (!session) return;
    // Invalidate any in-flight list response so it cannot resurrect this tab.
    listEpoch += 1;
    removeSession(session, true);
    if (sessions.length === 0) {
      ensureUserTab();
    }
  }

  function removePendingUserPane() {
    if (pendingPaneEl && pendingPaneEl.parentNode) {
      pendingPaneEl.parentNode.removeChild(pendingPaneEl);
    }
    pendingPaneEl = null;
  }

  function showPendingUserTab() {
    if (!activeSessionId) {
      activeBeforePendingKey = null;
    } else if (sessionById(activeSessionId)) {
      activeBeforePendingKey = activeSessionId;
    }
    if (!pendingPaneEl) {
      pendingPaneEl = document.createElement("div");
      pendingPaneEl.className = "terminal-pane terminal-pane-pending";
      pendingPaneEl.dataset.pending = "true";
      panesEl.appendChild(pendingPaneEl);
    }
    pendingPaneEl.style.display = "flex";
    for (var i = 0; i < sessions.length; i += 1) {
      sessions[i].paneEl.style.display = "none";
    }
    activeSessionId = null;
    renderTabs();
    renderStatus();
  }

  function failPendingUser(requestFailed) {
    creatingUser = false;
    pendingUserPostSettled = false;
    pendingSelectSessionId = null;
    removePendingUserPane();
    var restoreKey = null;
    if (activeBeforePendingKey && sessionById(activeBeforePendingKey)) {
      restoreKey = activeBeforePendingKey;
    } else if (sessions.length > 0) {
      restoreKey = sessions[sessions.length - 1].key;
    }
    activeBeforePendingKey = null;
    if (restoreKey) {
      selectSession(restoreKey);
    } else {
      renderTabs();
      renderStatus();
    }
    if (requestFailed) {
      statusText.textContent = messages().connectionFailed;
      statusText.title = messages().connectionFailed;
      statusText.scrollLeft = 0;
      status.hidden = false;
      reconnectButton.hidden = true;
    }
  }

  function createUserSessionRequest() {
    if (creatingUser) return;
    if (!appRoot) {
      failPendingUser(true);
      return;
    }
    creatingUser = true;
    pendingUserPostSettled = false;
    pendingSelectSessionId = null;
    showPendingUserTab();
    fetch(
      appBasePath() +
        "/pty/sessions" +
        (ptyAccess ? "?ptyAccess=" + encodeURIComponent(ptyAccess) : ""),
      {
        method: "POST",
        cache: "no-store",
      }
    )
      .then(function (response) {
        return response.ok ? response.json() : null;
      })
      .then(function (payload) {
        if (payload && typeof payload.sessionId === "string") {
          pendingUserPostSettled = true;
          pendingSelectSessionId = payload.sessionId;
          // Merge the optimistic slot only after the server confirms it.
          scheduleRefresh(0);
        } else {
          failPendingUser(false);
        }
      })
      .catch(function () {
        failPendingUser(true);
      });
  }

  function ensureUserTab() {
    if (sessions.length > 0 || creatingUser) return;
    createUserSessionRequest();
  }

  function createUserTab() {
    userInteracted = true;
    if (creatingUser) return;
    createUserSessionRequest();
  }

  function scheduleRefresh(delay) {
    if (refreshTimer) return;
    var wait = typeof delay === "number" ? delay : 30;
    refreshTimer = window.setTimeout(function () {
      refreshTimer = null;
      refreshSessions();
    }, wait);
  }

  function refreshSessions() {
    if (!appRoot) return Promise.resolve();
    var seq = ++listRequestSeq;
    var epoch = listEpoch;
    return fetch(
      appBasePath() + "/pty/sessions?view=all" + ptyAccessQuery(),
      {
        cache: "no-store",
      }
    )
      .then(function (response) {
        return response.ok ? response.json() : null;
      })
      .then(function (payload) {
        if (!payload || !Array.isArray(payload.sessions)) return;
        if (epoch !== listEpoch || seq < appliedListSeq) return;
        appliedListSeq = seq;
        if (creatingUser && pendingUserPostSettled) {
          var listedCreatedSession = false;
          if (pendingSelectSessionId) {
            for (var i = 0; i < payload.sessions.length; i += 1) {
              var raw = payload.sessions[i];
              if (
                raw &&
                raw.owner === "user" &&
                raw.id === pendingSelectSessionId
              ) {
                listedCreatedSession = true;
                break;
              }
            }
          }
          if (listedCreatedSession) {
            creatingUser = false;
            pendingUserPostSettled = false;
            activeBeforePendingKey = null;
            removePendingUserPane();
          } else {
            // A refresh started before the POST may race it; keep the pending
            // tab and poll again instead of spawning a duplicate session.
            applySessionList(payload.sessions);
            scheduleRefresh(0);
            initialLoadDone = true;
            return;
          }
        }
        applySessionList(payload.sessions);
        if (sessions.length === 0 && !creatingUser) ensureUserTab();
        initialLoadDone = true;
      })
      .catch(function () {
        if (creatingUser && pendingUserPostSettled) {
          failPendingUser(false);
        }
      });
  }

  function applySessionList(incoming) {
    var seenKeys = {};
    var orderedKeys = [];
    var infos = [];
    var incomingByKey = {};
    for (var i = 0; i < incoming.length; i += 1) {
      var raw = incoming[i];
      if (!raw || typeof raw.id !== "string" || !raw.id) continue;
      var owner = raw.owner === "worker" ? "worker" : raw.owner === "user" ? "user" : null;
      if (!owner) continue;
      var key = sessionKey(owner, raw.id);
      if (seenKeys[key]) continue;
      seenKeys[key] = true;
      orderedKeys.push(key);
      var info = {
        id: raw.id,
        owner: owner,
        name: typeof raw.name === "string" && raw.name ? raw.name : "shell",
        alive: raw.alive !== false,
        totalLines: typeof raw.totalLines === "number" ? raw.totalLines : 0,
      };
      infos.push(info);
      incomingByKey[key] = info;
    }

    // Update existing sessions in place (keeping xterm + WS alive) and remove
    // ones the authoritative list no longer contains.
    var existingByKey = {};
    for (var j = 0; j < sessions.length; j += 1) {
      existingByKey[sessions[j].key] = sessions[j];
    }
    var nextSessions = [];
    for (var k = 0; k < orderedKeys.length; k += 1) {
      var nextKey = orderedKeys[k];
      var found = existingByKey[nextKey];
      var incomingInfo = incomingByKey[nextKey];
      if (found) {
        found.name = incomingInfo.name;
        found.totalLines = incomingInfo.totalLines;
        if (incomingInfo.alive === false && found.alive) {
          markExited(found, !found.exited);
        }
        found.alive = incomingInfo.alive && !found.exited;
        nextSessions.push(found);
        delete existingByKey[nextKey];
      } else {
        var created = createSession(incomingInfo, false);
        nextSessions.push(created);
      }
    }
    for (var orphanKey in existingByKey) {
      if (Object.prototype.hasOwnProperty.call(existingByKey, orphanKey)) {
        removeSession(existingByKey[orphanKey], false);
      }
    }
    // Preserve server creation order while keeping existing session objects.
    sessions.length = 0;
    for (var s = 0; s < nextSessions.length; s += 1) {
      if (!nextSessions[s].disposed) sessions.push(nextSessions[s]);
    }

    if (creatingUser) {
      // A pending user tab owns the selection while its POST is in flight.
      activeSessionId = null;
      for (var p = 0; p < sessions.length; p += 1) {
        sessions[p].paneEl.style.display = "none";
      }
      if (pendingPaneEl) pendingPaneEl.style.display = "flex";
      renderTabs();
      renderStatus();
      return;
    }

    if (sessions.length === 0) {
      activeSessionId = null;
      renderTabs();
      renderStatus();
      return;
    }

    // Drop pending live selection if the target disappeared.
    if (pendingLiveSelectKey && !sessionById(pendingLiveSelectKey)) {
      pendingLiveSelectKey = null;
    }
    if (pendingInitialTargetKey && !sessionById(pendingInitialTargetKey)) {
      pendingInitialTargetKey = null;
    }

    var desiredKey = null;
    if (pendingSelectSessionId) {
      var createdKey = sessionKey("user", pendingSelectSessionId);
      pendingSelectSessionId = null;
      if (sessionById(createdKey)) desiredKey = createdKey;
    }
    if (!desiredKey && pendingLiveSelectKey && sessionById(pendingLiveSelectKey)) {
      desiredKey = pendingLiveSelectKey;
      pendingLiveSelectKey = null;
    } else if (
      !desiredKey &&
      !userInteracted &&
      pendingInitialTargetKey &&
      sessionById(pendingInitialTargetKey)
    ) {
      desiredKey = pendingInitialTargetKey;
    } else if (
      !desiredKey &&
      (!activeSessionId || !sessionById(activeSessionId))
    ) {
      desiredKey = sessions[0].key;
    }
    if (desiredKey) {
      selectSession(desiredKey);
    } else {
      renderTabs();
      renderStatus();
      var active = activeSession();
      if (active) scheduleFit(active);
    }
  }

  function recordActivitySeen(id) {
    if (!id) return false;
    if (activitySeen[id]) return true;
    activitySeen[id] = true;
    activitySeenCount += 1;
    if (activitySeenCount > 512) {
      activitySeen = {};
      activitySeen[id] = true;
      activitySeenCount = 1;
    }
    return false;
  }

  function handleActivityEvent(event, isReplay) {
    if (!event || typeof event !== "object") return;
    var phase = event.phase;
    var tool = event.tool || "";
    var detail = event.detail || {};
    var workerSessionId =
      typeof detail.sessionId === "string" && detail.sessionId
        ? detail.sessionId
        : null;
    var targetKey = workerSessionId
      ? sessionKey("worker", workerSessionId)
      : null;

    if (phase === "started" || phase === "succeeded" || phase === "failed" || phase === "cancelled") {
      if (
        (phase === "started" || phase === "succeeded") &&
        (tool === "create" || tool === "write") &&
        targetKey
      ) {
        if (!isReplay) {
          pendingLiveSelectKey = targetKey;
        } else if (!pendingInitialTargetKey) {
          pendingInitialTargetKey = targetKey;
        }
      }
      if (phase === "started") {
        var target = workerSessionById(workerSessionId);
        if (target) {
          setSessionActivity(target, event);
        } else if (workerSessionId) {
          pendingWorkerActivity[workerSessionId] = event;
          scheduleRefresh();
        } else if (tool === "create" || tool === "list") {
          setSessionActivity(null, event);
        }
      } else {
        var session = workerSessionById(workerSessionId);
        if (session) {
          setSessionActivity(session, event);
        } else if (workerSessionId) {
          pendingWorkerActivity[workerSessionId] = event;
        } else {
          setSessionActivity(null, event);
        }
        scheduleRefresh();
      }
      if (tool === "read" || tool === "write") {
        var readSession = workerSessionById(workerSessionId);
        if (readSession) renderStatus();
      }
    }

    if (!isReplay && pendingLiveSelectKey && sessionById(pendingLiveSelectKey)) {
      userInteracted = true;
      selectSession(pendingLiveSelectKey);
      pendingLiveSelectKey = null;
    }
    if (
      isReplay &&
      !userInteracted &&
      initialLoadDone &&
      pendingInitialTargetKey &&
      sessionById(pendingInitialTargetKey)
    ) {
      selectSession(pendingInitialTargetKey);
    }
  }

  function handleSnapshot(data) {
    if (!data || typeof data !== "object") return;
    if (typeof data.generation === "number") {
      activityGeneration = data.generation;
    }
    var events = Array.isArray(data.events) ? data.events : [];
    var snapshotTarget = null;
    for (var i = 0; i < events.length; i += 1) {
      var item = events[i];
      if (!item || typeof item !== "object") continue;
      var seq = typeof item.seq === "number" ? item.seq : null;
      var id =
        typeof data.generation === "number" && seq !== null
          ? data.generation + ":" + seq
          : null;
      if (recordActivitySeen(id)) continue;
      handleActivityEvent(item, true);
      if (
        (item.phase === "succeeded" || item.phase === "started") &&
        (item.tool === "create" || item.tool === "write") &&
        item.detail &&
        typeof item.detail.sessionId === "string"
      ) {
        snapshotTarget = sessionKey("worker", item.detail.sessionId);
      }
    }
    if (snapshotTarget) {
      pendingInitialTargetKey = snapshotTarget;
      if (!userInteracted && initialLoadDone && sessionById(snapshotTarget)) {
        selectSession(snapshotTarget);
      }
    }
  }

  function connectActivity() {
    if (typeof EventSource === "undefined" || !appRoot) return;
    activitySource = new EventSource(appBasePath() + "/host/activity/events");
    activitySource.onopen = function () {
      activityConnectedAt = Date.now();
    };
    activitySource.addEventListener("snapshot", function (event) {
      try {
        handleSnapshot(JSON.parse(event.data));
      } catch (error) {
        // Ignore malformed snapshot frames; keep the last state.
      }
    });
    activitySource.addEventListener("activity", function (event) {
      var data;
      try {
        data = JSON.parse(event.data);
      } catch (error) {
        return;
      }
      if (!data || typeof data !== "object") return;
      var id = event.lastEventId || "";
      if (recordActivitySeen(id)) return;
      var connectedAt = activityConnectedAt || 0;
      var isReplay =
        connectedAt > 0 &&
        typeof data.ts === "number" &&
        data.ts < connectedAt - 250;
      handleActivityEvent(data, isReplay);
    });
  }

  function applyHostSettings(raw) {
    if (!raw || typeof raw !== "object") return;
    var locale = raw.locale === "en" ? "en" : "zh";
    var theme =
      raw.theme === "light" || raw.theme === "dark" ? raw.theme : "system";
    var palette = Object.prototype.hasOwnProperty.call(PALETTES, raw.palette)
      ? raw.palette
      : "neutral";
    var requestedSize = Number(raw.fontSize);
    var fontSize =
      ALLOWED_FONT_SIZES.indexOf(requestedSize) !== -1 ? requestedSize : 14;
    var scheme;
    if (theme === "system") {
      if (window.matchMedia) {
        scheme = window.matchMedia("(prefers-color-scheme: dark)").matches
          ? "dark"
          : "light";
      } else {
        scheme = raw.colorScheme === "dark" ? "dark" : "light";
      }
    } else {
      scheme = theme;
    }
    hostSettings = {
      locale: locale,
      theme: theme,
      palette: palette,
      fontSize: fontSize,
      workdir: typeof raw.workdir === "string" ? raw.workdir : "",
      colorScheme: scheme,
    };

    var paletteSkins = PALETTES[palette] || PALETTES.neutral;
    var current = paletteSkins[scheme] || paletteSkins.dark;
    currentSkin = current;
    var root = document.documentElement;
    root.dataset.theme = scheme;
    root.dataset.palette = palette;
    root.style.colorScheme = scheme;
    root.style.setProperty("--term-bg", current.background);
    root.style.setProperty("--term-fg", current.foreground);
    root.style.setProperty("--term-status-bg", current.background);
    root.style.setProperty("--term-border", current.border);
    root.style.setProperty(
      "--term-button-bg",
      scheme === "dark" ? "rgba(255,255,255,0.08)" : "rgba(0,0,0,0.06)"
    );
    root.style.setProperty(
      "--term-button-hover",
      scheme === "dark" ? "rgba(255,255,255,0.16)" : "rgba(0,0,0,0.12)"
    );
    root.style.setProperty(
      "--term-tabbar-bg",
      scheme === "dark" ? "rgba(255,255,255,0.03)" : "rgba(0,0,0,0.02)"
    );
    root.style.setProperty(
      "--term-tab-active",
      scheme === "dark" ? "rgba(255,255,255,0.10)" : "rgba(0,0,0,0.07)"
    );
    root.style.setProperty(
      "--term-tab-hover",
      scheme === "dark" ? "rgba(255,255,255,0.06)" : "rgba(0,0,0,0.04)"
    );

    document.documentElement.lang = locale === "en" ? "en" : "zh-CN";
    document.title = messages().title;
    reconnectButton.textContent = messages().reconnect;
    for (var h = 0; h < sessions.length; h += 1) {
      if (sessions[h].owner !== "worker") continue;
      var paneHint = sessions[h].paneEl.querySelector(".terminal-shared-hint");
      if (paneHint) paneHint.textContent = messages().sharedHint;
    }
    for (var n = 0; n < sessions.length; n += 1) {
      if (sessions[n].sizeNoticeEl && !sessions[n].sizeNoticeEl.hidden) {
        sessions[n].sizeNoticeEl.textContent = messages().sizeTooSmall;
      }
    }
    renderTabs();
    renderStatus();

    for (var i = 0; i < sessions.length; i += 1) {
      var session = sessions[i];
      if (!session.term) continue;
      session.term.options.theme = xtermTheme(current);
      if (session.term.options.fontSize !== fontSize) {
        session.term.options.fontSize = fontSize;
      }
      scheduleFit(session);
    }
  }

  function connectHostSettings() {
    if (!appRoot) return;
    var base = appBasePath();
    fetch(base + "/host/settings", { cache: "no-store" })
      .then(function (response) {
        return response.ok ? response.json() : null;
      })
      .then(function (view) {
        if (view) applyHostSettings(view);
      })
      .catch(function () {
        // SSE will deliver the current snapshot when available.
      });
    if (typeof EventSource !== "undefined") {
      settingsSource = new EventSource(base + "/host/settings/events");
      settingsSource.addEventListener("settings", function (event) {
        try {
          applyHostSettings(JSON.parse(event.data));
        } catch (error) {
          // Ignore malformed frames; keep the last snapshot.
        }
      });
    }
  }

  newTabButton.addEventListener("click", function () {
    createUserTab();
  });

  reconnectButton.addEventListener("click", function () {
    var session = activeSession();
    if (!session || !session.alive) return;
    if (session.reconnectTimer) {
      window.clearTimeout(session.reconnectTimer);
      session.reconnectTimer = null;
    }
    var old = session.socket;
    session.socket = null;
    if (old) {
      try {
        old.close();
      } catch (error) {
        // ignore
      }
    }
    connectSession(session);
  });

  panesEl.addEventListener("mousedown", function () {
    window.setTimeout(function () {
      var session = activeSession();
      if (session && session.term && session.alive) session.term.focus();
    }, 0);
  });

  var visualViewport = window.visualViewport || null;

  function scheduleActiveFit() {
    var session = activeSession();
    if (session) scheduleFit(session);
  }

  function onViewportResize() {
    scheduleActiveFit();
  }

  function onVisualViewportChange() {
    scheduleActiveFit();
  }

  function onVisibilityChange() {
    if (document.hidden) return;
    scheduleActiveFit();
    scheduleRefresh(0);
  }

  function removeViewportListeners() {
    window.removeEventListener("resize", onViewportResize);
    window.removeEventListener("orientationchange", onViewportResize);
    if (visualViewport) {
      visualViewport.removeEventListener("resize", onVisualViewportChange);
      visualViewport.removeEventListener("scroll", onVisualViewportChange);
    }
    document.removeEventListener("visibilitychange", onVisibilityChange);
  }

  window.addEventListener("resize", onViewportResize);
  window.addEventListener("orientationchange", onViewportResize);
  if (visualViewport) {
    visualViewport.addEventListener("resize", onVisualViewportChange);
    visualViewport.addEventListener("scroll", onVisualViewportChange);
  }
  document.addEventListener("visibilitychange", onVisibilityChange);
  window.addEventListener("pagehide", removeViewportListeners);

  if (window.matchMedia) {
    var darkQuery = window.matchMedia("(prefers-color-scheme: dark)");
    var onSchemeChange = function () {
      if (hostSettings && hostSettings.theme === "system") {
        applyHostSettings(hostSettings);
      }
    };
    if (darkQuery.addEventListener) {
      darkQuery.addEventListener("change", onSchemeChange);
    } else if (darkQuery.addListener) {
      darkQuery.addListener(onSchemeChange);
    }
  }

  window.addEventListener("beforeunload", function () {
    removeViewportListeners();
    if (refreshTimer) {
      window.clearTimeout(refreshTimer);
      refreshTimer = null;
    }
    for (var i = 0; i < sessions.length; i += 1) {
      var session = sessions[i];
      session.disposed = true;
      if (session.reconnectTimer) {
        window.clearTimeout(session.reconnectTimer);
        session.reconnectTimer = null;
      }
      if (session.resizeFrame) {
        window.cancelAnimationFrame(session.resizeFrame);
        session.resizeFrame = null;
      }
      session.fitCallbacks = [];
      if (session.resizeObserver) {
        session.resizeObserver.disconnect();
        session.resizeObserver = null;
      }
      var socket = session.socket;
      session.socket = null;
      if (socket) {
        try {
          socket.close();
        } catch (error) {
          // ignore
        }
      }
      if (session.term) {
        try {
          session.term.dispose();
        } catch (error) {
          // ignore
        }
        session.term = null;
      }
    }
    if (settingsSource) {
      try {
        settingsSource.close();
      } catch (error) {
        // ignore
      }
    }
    if (activitySource) {
      try {
        activitySource.close();
      } catch (error) {
        // ignore
      }
    }
  });

  if (appRoot) {
    connectActivity();
    connectHostSettings();
    refreshSessions();
  } else {
    status.hidden = false;
    statusText.textContent = messages().connectionFailed;
    statusText.title = messages().connectionFailed;
    reconnectButton.hidden = true;
  }
})();

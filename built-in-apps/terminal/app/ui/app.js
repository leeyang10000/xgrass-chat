(function () {
  "use strict";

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
      newTab: "新建终端",
      closeTab: "关闭终端 {n}",
      reconnect: "重新连接",
      sessionExited: "会话已结束",
      exitedBanner: "[会话已结束]",
      disconnected: "已断开",
      connectionError: "连接错误",
      connectionFailed: "终端连接失败",
    },
    en: {
      title: "Terminal",
      tabTitle: "Terminal {n}",
      newTab: "New terminal",
      closeTab: "Close terminal {n}",
      reconnect: "Reconnect",
      sessionExited: "Session exited",
      exitedBanner: "[session exited]",
      disconnected: "Disconnected",
      connectionError: "Connection error",
      connectionFailed: "Terminal connection failed",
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
  var sessions = [];
  var activeSessionId = null;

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

  function formatMessage(template, n) {
    return template.replace("{n}", String(n));
  }

  function appBasePath() {
    var parts = window.location.pathname.split("/").filter(Boolean);
    if (parts[0] === "apps" && parts[1] === "release" && parts.length >= 3) {
      return "/apps/release/" + encodeURIComponent(parts[2]);
    }
    if (parts[0] === "apps" && parts[1] === "dev" && parts.length >= 4) {
      return (
        "/apps/dev/" +
        encodeURIComponent(parts[2]) +
        "/" +
        encodeURIComponent(parts[3])
      );
    }
    return "/apps/release/terminal";
  }

  function newSessionId() {
    if (window.crypto && typeof window.crypto.randomUUID === "function") {
      return window.crypto.randomUUID();
    }
    return (
      "session-" +
      Date.now().toString(36) +
      "-" +
      Math.random().toString(36).slice(2, 10)
    );
  }

  function ptyUrl(sessionId) {
    var protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
    return (
      protocol +
      "//" +
      window.location.host +
      appBasePath() +
      "/pty?session=" +
      encodeURIComponent(sessionId)
    );
  }

  function sessionById(id) {
    for (var i = 0; i < sessions.length; i += 1) {
      if (sessions[i].id === id) return sessions[i];
    }
    return null;
  }

  function activeSession() {
    if (!activeSessionId) return null;
    return sessionById(activeSessionId);
  }

  function setStatus(session, key) {
    session.statusKey = key;
    if (activeSessionId === session.id) renderStatus();
  }

  function hideStatus(session) {
    session.statusKey = null;
    if (activeSessionId === session.id) renderStatus();
  }

  function renderStatus() {
    var session = activeSession();
    if (!session || !session.statusKey) {
      status.hidden = true;
      return;
    }
    var text = messages()[session.statusKey] || session.statusKey;
    statusText.textContent = text;
    reconnectButton.hidden = false;
    reconnectButton.textContent = messages().reconnect;
    status.hidden = false;
  }

  function renderTabs() {
    tabList.textContent = "";
    var copy = messages();
    for (var i = 0; i < sessions.length; i += 1) {
      (function (session, index) {
        var wrapper = document.createElement("div");
        wrapper.className = "terminal-tab";
        wrapper.dataset.sessionId = session.id;
        var selected = session.id === activeSessionId;
        if (selected) wrapper.dataset.selected = "true";

        var main = document.createElement("button");
        main.type = "button";
        main.className = "terminal-tab-main";
        main.setAttribute("role", "tab");
        main.setAttribute("aria-selected", selected ? "true" : "false");
        var title = formatMessage(copy.tabTitle, index + 1);
        main.textContent = title;
        main.title = title;
        main.addEventListener("click", function () {
          selectSession(session.id);
        });

        var close = document.createElement("button");
        close.type = "button";
        close.className = "terminal-tab-close";
        var label = formatMessage(copy.closeTab, index + 1);
        close.setAttribute("aria-label", label);
        close.title = label;
        close.textContent = "\u00d7";
        close.addEventListener("click", function (event) {
          event.stopPropagation();
          closeSession(session.id);
        });

        wrapper.appendChild(main);
        wrapper.appendChild(close);
        tabList.appendChild(wrapper);
      })(sessions[i], i);
    }
    newTabButton.textContent = "+";
    newTabButton.title = copy.newTab;
    newTabButton.setAttribute("aria-label", copy.newTab);
  }

  function sendJson(session, payload) {
    if (
      !session.socket ||
      session.socket.readyState !== WebSocket.OPEN
    ) {
      return false;
    }
    session.socket.send(JSON.stringify(payload));
    return true;
  }

  function sendResize(session) {
    if (!session.term) return;
    session.lastSize = { cols: session.term.cols, rows: session.term.rows };
    sendJson(session, {
      type: "resize",
      cols: session.lastSize.cols,
      rows: session.lastSize.rows,
    });
  }

  function fitSession(session) {
    if (!session || session.disposed) return;
    if (session.id !== activeSessionId) return;
    try {
      session.fitAddon.fit();
    } catch (error) {
      // The iframe may be hidden; fit again once it becomes visible.
    }
  }

  function scheduleFit(session) {
    if (!session || session.disposed || session.resizeFrame) return;
    session.resizeFrame = window.requestAnimationFrame(function () {
      session.resizeFrame = null;
      fitSession(session);
    });
  }

  function selectSession(id) {
    var target = sessionById(id);
    if (!target) return;
    activeSessionId = id;
    for (var i = 0; i < sessions.length; i += 1) {
      sessions[i].paneEl.style.display = sessions[i].id === id ? "block" : "none";
    }
    renderTabs();
    renderStatus();
    scheduleFit(target);
    window.requestAnimationFrame(function () {
      if (activeSessionId !== id || target.disposed) return;
      fitSession(target);
      sendResize(target);
      if (target.term) target.term.focus();
    });
  }

  function scheduleReconnect(session) {
    if (session.closing || session.disposed || session.reconnectTimer) return;
    session.reconnectTimer = window.setTimeout(function () {
      session.reconnectTimer = null;
      connectSession(session);
    }, 800);
  }

  function connectSession(session) {
    if (session.closing || session.disposed) return;
    if (
      session.socket &&
      (session.socket.readyState === WebSocket.OPEN ||
        session.socket.readyState === WebSocket.CONNECTING)
    ) {
      return;
    }
    hideStatus(session);
    var ws;
    try {
      ws = new WebSocket(ptyUrl(session.id));
    } catch (error) {
      setStatus(session, "connectionFailed");
      return;
    }
    session.socket = ws;
    session.firstSnapshot = true;

    ws.onopen = function () {
      if (session.socket !== ws) return;
      hideStatus(session);
      fitSession(session);
      sendResize(session);
      if (activeSessionId === session.id && session.term) {
        session.term.focus();
      }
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
      } else if (message.type === "data") {
        if (typeof message.data === "string" && message.data.length > 0) {
          session.term.write(message.data);
        }
      } else if (message.type === "exit") {
        session.term.write(
          "\r\n\x1b[90m" + messages().exitedBanner + "\x1b[0m\r\n"
        );
        setStatus(session, "sessionExited");
      }
    };

    ws.onclose = function () {
      if (session.socket !== ws) return;
      session.socket = null;
      if (session.closing || session.disposed) return;
      if (session.statusKey === "sessionExited") {
        scheduleReconnect(session);
      } else {
        setStatus(session, "disconnected");
      }
    };

    ws.onerror = function () {
      if (session.socket !== ws) return;
      setStatus(session, "connectionError");
    };
  }

  function createSession(id, activate) {
    var pane = document.createElement("div");
    pane.className = "terminal-pane";
    pane.dataset.sessionId = id;
    pane.setAttribute("role", "tabpanel");
    pane.style.display = "none";
    var hostEl = document.createElement("div");
    hostEl.className = "terminal-host";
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
      id: id,
      paneEl: pane,
      hostEl: hostEl,
      term: term,
      fitAddon: fitAddon,
      socket: null,
      reconnectTimer: null,
      statusKey: null,
      lastSize: { cols: term.cols, rows: term.rows },
      firstSnapshot: true,
      closing: false,
      disposed: false,
      resizeFrame: null,
      resizeObserver: null,
    };
    sessions.push(session);

    term.open(hostEl);
    if (typeof ResizeObserver !== "undefined") {
      session.resizeObserver = new ResizeObserver(function () {
        scheduleFit(session);
      });
      session.resizeObserver.observe(hostEl);
    }

    term.onData(function (data) {
      sendJson(session, { type: "input", data: data });
    });

    term.onResize(function (size) {
      if (
        size.cols === session.lastSize.cols &&
        size.rows === session.lastSize.rows
      ) {
        return;
      }
      session.lastSize = { cols: size.cols, rows: size.rows };
      sendJson(session, { type: "resize", cols: size.cols, rows: size.rows });
    });

    renderTabs();
    if (activate !== false) selectSession(id);
    connectSession(session);
    return session;
  }

  function deletePtySession(id) {
    try {
      fetch(appBasePath() + "/pty/sessions/" + encodeURIComponent(id), {
        method: "DELETE",
        keepalive: true,
      }).catch(function () {
        // The app may already be stopping; nothing else to clean up.
      });
    } catch (error) {
      // ignore
    }
  }

  function removeSession(session, deleteRemote) {
    var index = sessions.indexOf(session);
    if (index === -1) return;
    var wasActive = activeSessionId === session.id;
    var neighbor = sessions[index - 1] || sessions[index + 1] || null;
    sessions.splice(index, 1);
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
    if (deleteRemote) deletePtySession(session.id);
    if (wasActive) {
      if (neighbor) {
        selectSession(neighbor.id);
      } else {
        activeSessionId = null;
        renderTabs();
        renderStatus();
      }
    } else {
      renderTabs();
      renderStatus();
    }
  }

  function closeSession(id) {
    var session = sessionById(id);
    if (!session) return;
    if (sessions.length <= 1) {
      // Keep at least one session tab: create its replacement immediately.
      createSession(newSessionId(), true);
      removeSession(session, true);
      return;
    }
    removeSession(session, true);
  }

  function createNewSession() {
    return createSession(newSessionId(), true);
  }

  function initSessions() {
    fetch(appBasePath() + "/pty/sessions", { cache: "no-store" })
      .then(function (response) {
        return response.ok ? response.json() : null;
      })
      .then(function (payload) {
        var ids = [];
        if (payload && Array.isArray(payload.sessions)) {
          for (var i = 0; i < payload.sessions.length; i += 1) {
            var value = payload.sessions[i];
            if (typeof value === "string" && value && ids.indexOf(value) === -1) {
              ids.push(value);
            }
          }
        }
        if (ids.length === 0) {
          ids.push(newSessionId());
        }
        for (var j = 0; j < ids.length; j += 1) {
          createSession(ids[j], j === 0);
        }
        if (ids.length > 1) selectSession(ids[0]);
      })
      .catch(function () {
        createSession(newSessionId(), true);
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
    window.requestAnimationFrame(function () {
      var active = activeSession();
      if (!active) return;
      fitSession(active);
      sendResize(active);
    });
  }

  function connectHostSettings() {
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
    createNewSession();
  });

  reconnectButton.addEventListener("click", function () {
    var session = activeSession();
    if (!session) return;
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
      if (session && session.term) session.term.focus();
    }, 0);
  });

  window.addEventListener("resize", function () {
    var session = activeSession();
    if (session) scheduleFit(session);
  });

  document.addEventListener("visibilitychange", function () {
    if (document.hidden) return;
    var session = activeSession();
    if (session) scheduleFit(session);
  });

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
    for (var i = 0; i < sessions.length; i += 1) {
      var socket = sessions[i].socket;
      if (socket) {
        try {
          socket.close();
        } catch (error) {
          // ignore
        }
      }
    }
    if (settingsSource) {
      try {
        settingsSource.close();
      } catch (error) {
        // ignore
      }
    }
  });

  connectHostSettings();
  initSessions();
})();

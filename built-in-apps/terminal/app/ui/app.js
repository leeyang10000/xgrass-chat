(function () {
  "use strict";

  var host = document.getElementById("terminal-host");
  var status = document.getElementById("status");
  var statusText = document.getElementById("status-text");
  var reconnectButton = document.getElementById("reconnect");

  var MESSAGES = {
    zh: {
      title: "终端",
      reconnect: "重新连接",
      sessionExited: "会话已结束",
      exitedBanner: "[会话已结束]",
      disconnected: "已断开",
      connectionError: "连接错误",
      connectionFailed: "终端连接失败",
    },
    en: {
      title: "Terminal",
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

  var defaultSkin = PALETTES.neutral.dark;
  var term = new Terminal({
    cursorBlink: true,
    convertEol: false,
    fontFamily: '"Cascadia Mono", Consolas, Menlo, "DejaVu Sans Mono", monospace',
    fontSize: 13,
    lineHeight: 1.15,
    scrollback: 5000,
    theme: xtermTheme(defaultSkin),
  });
  var fitAddon = new FitAddon.FitAddon();
  term.loadAddon(fitAddon);
  term.open(host);
  fitAddon.fit();
  term.focus();

  var socket = null;
  var settingsSource = null;
  var reconnectTimer = null;
  var lastSize = { cols: term.cols, rows: term.rows };
  var hostSettings = null;
  var statusKey = null;

  function xtermTheme(skin) {
    var out = {
      background: skin.background,
      foreground: skin.foreground,
      cursor: skin.cursor,
      cursorAccent: skin.cursorAccent,
      selectionBackground: skin.selectionBackground,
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
      out[ansiKeys[i]] = skin[ansiKeys[i]];
    }
    return out;
  }

  function messages() {
    var locale = hostSettings && hostSettings.locale === "en" ? "en" : "zh";
    return MESSAGES[locale] || MESSAGES.zh;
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

  function ptyUrl() {
    var protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
    return protocol + "//" + window.location.host + appBasePath() + "/pty";
  }

  function renderStatus() {
    if (!statusKey) return;
    var text = messages()[statusKey] || statusKey;
    statusText.textContent = text;
    reconnectButton.hidden = false;
    reconnectButton.textContent = messages().reconnect;
    status.hidden = false;
  }

  function showStatus(key) {
    statusKey = key;
    renderStatus();
  }

  function hideStatus() {
    statusKey = null;
    status.hidden = true;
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
    var currentSkin = paletteSkins[scheme] || paletteSkins.dark;
    var root = document.documentElement;
    root.dataset.theme = scheme;
    root.dataset.palette = palette;
    root.style.colorScheme = scheme;
    root.style.setProperty("--term-bg", currentSkin.background);
    root.style.setProperty("--term-fg", currentSkin.foreground);
    root.style.setProperty("--term-status-bg", currentSkin.background);
    root.style.setProperty("--term-border", currentSkin.border);
    root.style.setProperty(
      "--term-button-bg",
      scheme === "dark" ? "rgba(255,255,255,0.08)" : "rgba(0,0,0,0.06)"
    );
    root.style.setProperty(
      "--term-button-hover",
      scheme === "dark" ? "rgba(255,255,255,0.16)" : "rgba(0,0,0,0.12)"
    );
    term.options.theme = xtermTheme(currentSkin);

    document.documentElement.lang = locale === "en" ? "en" : "zh-CN";
    document.title = messages().title;
    reconnectButton.textContent = messages().reconnect;
    renderStatus();

    if (term.options.fontSize !== fontSize) {
      term.options.fontSize = fontSize;
    }
    scheduleFit();
    window.requestAnimationFrame(function () {
      sendResize();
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

  function sendJson(payload) {
    if (!socket || socket.readyState !== WebSocket.OPEN) return false;
    socket.send(JSON.stringify(payload));
    return true;
  }

  function sendResize() {
    lastSize = { cols: term.cols, rows: term.rows };
    sendJson({ type: "resize", cols: lastSize.cols, rows: lastSize.rows });
  }

  function scheduleReconnect() {
    if (reconnectTimer) return;
    reconnectTimer = window.setTimeout(function () {
      reconnectTimer = null;
      connect();
    }, 800);
  }

  function connect() {
    if (
      socket &&
      (socket.readyState === WebSocket.OPEN ||
        socket.readyState === WebSocket.CONNECTING)
    ) {
      return;
    }
    hideStatus();
    var ws;
    try {
      ws = new WebSocket(ptyUrl());
    } catch (error) {
      showStatus("connectionFailed");
      return;
    }
    socket = ws;
    var firstSnapshot = true;

    ws.onopen = function () {
      if (socket !== ws) return;
      hideStatus();
      fitAddon.fit();
      sendResize();
      term.focus();
    };

    ws.onmessage = function (event) {
      if (socket !== ws) return;
      var message;
      try {
        message = JSON.parse(event.data);
      } catch (error) {
        return;
      }
      if (!message || typeof message.type !== "string") return;
      if (message.type === "raw_snapshot") {
        if (firstSnapshot) {
          // The snapshot replays the full retained raw buffer; clear any
          // previous connection's screen so reconnect never duplicates it.
          term.reset();
          firstSnapshot = false;
        }
        if (typeof message.data === "string" && message.data.length > 0) {
          term.write(message.data);
        }
      } else if (message.type === "data") {
        if (typeof message.data === "string" && message.data.length > 0) {
          term.write(message.data);
        }
      } else if (message.type === "exit") {
        term.write(
          "\r\n\x1b[90m" + messages().exitedBanner + "\x1b[0m\r\n"
        );
        showStatus("sessionExited");
      }
    };

    ws.onclose = function () {
      if (socket !== ws) return;
      socket = null;
      if (statusKey === "sessionExited") {
        scheduleReconnect();
      } else {
        showStatus("disconnected");
      }
    };

    ws.onerror = function () {
      if (socket !== ws) return;
      showStatus("connectionError");
    };
  }

  term.onData(function (data) {
    sendJson({ type: "input", data: data });
  });

  term.onResize(function (size) {
    if (size.cols === lastSize.cols && size.rows === lastSize.rows) return;
    lastSize = { cols: size.cols, rows: size.rows };
    sendJson({ type: "resize", cols: size.cols, rows: size.rows });
  });

  var resizeFrame = null;
  function scheduleFit() {
    if (resizeFrame) return;
    resizeFrame = window.requestAnimationFrame(function () {
      resizeFrame = null;
      try {
        fitAddon.fit();
      } catch (error) {
        // The iframe may be hidden (display:none); fit once it becomes visible.
      }
    });
  }

  if (typeof ResizeObserver !== "undefined") {
    new ResizeObserver(scheduleFit).observe(host);
  }
  window.addEventListener("resize", scheduleFit);
  document.addEventListener("visibilitychange", function () {
    if (!document.hidden) scheduleFit();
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

  reconnectButton.addEventListener("click", function () {
    if (reconnectTimer) {
      window.clearTimeout(reconnectTimer);
      reconnectTimer = null;
    }
    if (socket) {
      try {
        socket.close();
      } catch (error) {
        // ignore
      }
      socket = null;
    }
    connect();
  });

  host.addEventListener("mousedown", function () {
    window.setTimeout(function () {
      term.focus();
    }, 0);
  });

  window.addEventListener("beforeunload", function () {
    if (socket) {
      try {
        socket.close();
      } catch (error) {
        // ignore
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
  connect();
})();

(function () {
  "use strict";

  var TerminalPaths = window.XgrassTerminalPaths;
  var TerminalGeometry = window.XgrassTerminalGeometry || null;
  var Activity = window.XgrassTerminalActivity;
  var Interaction = window.XgrassTerminalInteraction;
  var Messages = window.XgrassTerminalMessages;
  var Theme = window.XgrassTheme || null;
  var appRoot =
    TerminalPaths && typeof TerminalPaths.appBasePath === "function"
      ? TerminalPaths.appBasePath(window.location.pathname)
      : null;
  var isMac = Interaction.isMacPlatform(
    (navigator.userAgentData && navigator.userAgentData.platform) ||
      navigator.platform ||
      ""
  );

  function byId(id) {
    return document.getElementById(id);
  }

  var el = {
    app: byId("app"),
    sidebar: byId("sidebar"),
    scrim: byId("scrim"),
    btnNew: byId("btn-new"),
    btnPalette: byId("btn-palette"),
    nav: byId("session-nav"),
    listUser: byId("list-user"),
    listWorker: byId("list-worker"),
    countUser: byId("count-user"),
    countWorker: byId("count-worker"),
    btnSwitch: byId("btn-switch"),
    switchName: byId("switch-name"),
    infoMeta: byId("info-meta"),
    btnFind: byId("btn-find"),
    btnFontDown: byId("btn-font-down"),
    btnFontUp: byId("btn-font-up"),
    btnReconnectTop: byId("btn-reconnect-top"),
    btnHelp: byId("btn-help"),
    sharedNote: byId("shared-note"),
    banner: byId("banner"),
    bannerText: byId("banner-text"),
    btnReconnect: byId("btn-reconnect"),
    panes: byId("panes"),
    findbar: byId("findbar"),
    findInput: byId("find-input"),
    findCount: byId("find-count"),
    findPrev: byId("find-prev"),
    findNext: byId("find-next"),
    findClose: byId("find-close"),
    empty: byId("empty"),
    emptyTitle: byId("empty-title"),
    emptyHint: byId("empty-hint"),
    timeline: byId("timeline"),
    timelineToggle: byId("timeline-toggle"),
    timelineTitle: byId("timeline-title"),
    timelineCount: byId("timeline-count"),
    timelineList: byId("timeline-list"),
    timelineEmpty: byId("timeline-empty"),
    conn: byId("conn"),
    connText: byId("conn-text"),
    statusCount: byId("status-count"),
    statusTime: byId("status-time"),
    statusSave: byId("status-save"),
    live: byId("live"),
    palette: byId("palette"),
    paletteTitle: byId("palette-title"),
    paletteInput: byId("palette-input"),
    paletteList: byId("palette-list"),
    help: byId("help"),
    helpTitle: byId("help-title"),
    helpClose: byId("help-close"),
    helpKeys: byId("help-keys")
  };

  // ------------------------------------------------------------------ state
  // Durable preferences (font size, timeline open, session aliases) live in
  // the host app state; nothing here is persisted in the browser.
  var HostState = window.XgrassHostState || null;
  var PREF_FONT = Interaction.PREF_FONT;
  var PREF_TIMELINE = Interaction.PREF_TIMELINE;

  var hostSettings = null;
  var ptyAccess = "";
  try {
    ptyAccess =
      new URLSearchParams(window.location.search).get("ptyAccess") || "";
  } catch (error) {
    ptyAccess = "";
  }

  var sessions = [];
  var activeKey = null;
  var listState = "loading"; // loading | ready | failed
  var lastUpdate = 0;
  var activityState = "connecting"; // connecting | live | reconnecting
  var userInteracted = false;
  var initialLoadDone = false;

  var listRequestSeq = 0;
  var appliedListSeq = 0;
  var listEpoch = 0;
  var refreshTimer = null;

  var creatingUser = false;
  var pendingUserPostSettled = false;
  var pendingSelectSessionId = null;
  var activeBeforePendingKey = null;

  var pendingLiveSelectKey = null;
  var pendingInitialTargetKey = null;
  var activitySource = null;
  var activityConnectedAt = 0;
  var activityGeneration = null;

  var timeline = Activity.createTimeline({ limit: 200 });
  var highlightedId = "";
  var highlightTimer = null;
  var timelineOpen = true; // default; the host value is applied once ready
  var focusedRowKey = null;
  var confirmingKey = null;
  var renamingKey = null;
  var fontOverride = null;
  var memAliases = {}; // aliases of sessions whose key cannot be a host state key
  var prefsSaveFailed = false;
  var lastFocusBeforeOverlay = null;

  function hostGet(key, fallback) {
    return HostState ? HostState.get(key, fallback) : fallback;
  }

  function hostSet(key, value) {
    if (HostState) HostState.set(key, value);
  }

  function hostRemove(key) {
    if (HostState) HostState.remove(key);
  }

  // ------------------------------------------------------------------- i18n
  function locale() {
    var view = hostSettings || (Theme ? Theme.get() : null);
    return view && view.locale === "en" ? "en" : "zh";
  }

  function t(key, values) {
    var dict = Messages[locale()] || Messages.zh;
    var text = typeof dict[key] === "string" ? dict[key] : key;
    if (values && typeof values === "object") {
      for (var name in values) {
        if (Object.prototype.hasOwnProperty.call(values, name)) {
          text = text.split("{" + name + "}").join(String(values[name]));
        }
      }
    }
    return text;
  }

  function eachNode(selector, fn) {
    var nodes = document.querySelectorAll(selector);
    for (var i = 0; i < nodes.length; i += 1) fn(nodes[i]);
  }

  function applyStaticCopy() {
    eachNode("[data-i18n]", function (node) {
      node.textContent = t(node.getAttribute("data-i18n"));
    });
    eachNode("[data-i18n-label]", function (node) {
      var text = t(node.getAttribute("data-i18n-label"));
      node.setAttribute("aria-label", text);
      node.setAttribute("title", text);
    });
    eachNode("[data-i18n-aria]", function (node) {
      node.setAttribute("aria-label", t(node.getAttribute("data-i18n-aria")));
    });
    document.title = t('title');
    el.findInput.setAttribute("placeholder", t('findPlaceholder'));
    el.paletteTitle.textContent = t('paletteTitle');
    el.paletteInput.setAttribute("placeholder", t('palettePlaceholder'));
    el.paletteInput.setAttribute("aria-label", t('paletteTitle'));
    el.helpTitle.textContent = t('helpTitle');
    el.timelineTitle.textContent = t('timelineTitle');
    el.btnReconnect.textContent = t('reconnect');
    el.sharedNote.textContent = t('sharedNote');
  }

  function modKey() {
    return isMac ? "\u2318" : "Ctrl+";
  }

  function newSessionKeyLabel() {
    return isMac ? "\u21e7\u2318T" : "Ctrl+Shift+T";
  }

  // ----------------------------------------------------------- live region
  var liveTimer = null;
  function announce(text) {
    if (!text) return;
    el.live.textContent = "";
    if (liveTimer) window.clearTimeout(liveTimer);
    liveTimer = window.setTimeout(function () {
      liveTimer = null;
      el.live.textContent = text;
    }, 30);
  }

  function timeText(ms) {
    if (!(ms > 0)) return "";
    var d = new Date(ms);
    function two(n) {
      return n < 10 ? "0" + n : String(n);
    }
    return two(d.getHours()) + ":" + two(d.getMinutes()) + ":" + two(d.getSeconds());
  }

  // ------------------------------------------------------- xterm skin/theme
  // xterm cannot read CSS variables, so the terminal palette is derived from
  // the resolved host tokens (theme.css) and nudged to >= 4.5:1 contrast on
  // the live surface colour, for light/dark and every host palette.
  function cssToken(name, fallback) {
    var value = "";
    try {
      value = window
        .getComputedStyle(document.documentElement)
        .getPropertyValue(name);
    } catch (error) {
      value = "";
    }
    value = value ? value.trim() : "";
    return value || fallback;
  }

  function buildXtermTheme() {
    var view = Theme ? Theme.get() : null;
    var dark = !!view && view.colorScheme === "dark";
    var bg = cssToken("--surface", dark ? "#202124" : "#ffffff");
    if (!Interaction.parseColor(bg)) bg = dark ? "#202124" : "#ffffff";
    var fg = Interaction.ensureContrast(
      cssToken("--text", dark ? "#f4f5f7" : "#0f1115"),
      bg,
      4.5
    );
    var accentRaw = cssToken("--blue", dark ? "#7aaaff" : "#4176e6");
    var cursor = Interaction.ensureContrast(accentRaw, bg, 3);
    var rgb = Interaction.parseColor(accentRaw) || { r: 65, g: 118, b: 230 };
    var theme = {
      background: bg,
      foreground: fg,
      cursor: cursor,
      cursorAccent: bg,
      selectionBackground:
        "rgba(" + rgb.r + ", " + rgb.g + ", " + rgb.b + ", 0.32)"
    };
    var ansi = Interaction.buildAnsiPalette(dark, bg, 4.5);
    for (var i = 0; i < Interaction.ANSI_KEYS.length; i += 1) {
      theme[Interaction.ANSI_KEYS[i]] = ansi[Interaction.ANSI_KEYS[i]];
    }
    return theme;
  }

  function termFontFamily() {
    return cssToken(
      "--mono",
      '"Cascadia Mono", Consolas, Menlo, "DejaVu Sans Mono", monospace'
    );
  }

  function termFontSize() {
    if (typeof fontOverride === "number") return fontOverride;
    var view = hostSettings || (Theme ? Theme.get() : null);
    return view && typeof view.fontSize === "number" ? view.fontSize : 13;
  }

  // ------------------------------------------------------------ app paths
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
      ptyAccess: ptyAccess
    });
  }

  // --------------------------------------------------------- session lookup
  function sessionByKey(key) {
    for (var i = 0; i < sessions.length; i += 1) {
      if (sessions[i].key === key) return sessions[i];
    }
    return null;
  }

  function activeSession() {
    return activeKey ? sessionByKey(activeKey) : null;
  }

  function workerSessionById(id) {
    for (var i = 0; i < sessions.length; i += 1) {
      if (sessions[i].owner === "worker" && sessions[i].id === id) {
        return sessions[i];
      }
    }
    return null;
  }

  function sessionsOf(owner) {
    var out = [];
    for (var i = 0; i < sessions.length; i += 1) {
      if (sessions[i].owner === owner) out.push(sessions[i]);
    }
    return out;
  }

  function defaultName(session) {
    var group = sessionsOf(session.owner);
    var index = group.indexOf(session) + 1 || 1;
    if (session.owner === "worker") {
      var name = (session.name || "").trim();
      if (name && name !== "shell" && name !== "user") return name;
      return t('agentFallback', { n: index });
    }
    return t('termFallback', { n: index });
  }

  function aliasOf(session) {
    var hostKey = HostState ? Interaction.aliasHostKey(session.key) : null;
    if (!hostKey) return memAliases[session.key] || "";
    return Interaction.normalizeAlias(hostGet(hostKey, "")) || "";
  }

  function displayName(session) {
    return aliasOf(session) || defaultName(session);
  }

  function setAlias(session, value) {
    var alias = Interaction.normalizeAlias(value);
    var hostKey = HostState ? Interaction.aliasHostKey(session.key) : null;
    if (!hostKey) {
      if (alias) memAliases[session.key] = alias;
      else delete memAliases[session.key];
    } else if (alias) {
      hostSet(hostKey, alias);
    } else {
      hostRemove(hostKey);
    }
  }

  // Returns one of: running | reconnecting | exited.  `alive` only proves the
  // shell process exists; it never means a command finished.
  function sessionState(session) {
    if (!session.alive || session.exited) return "exited";
    if (
      session.statusKey === "disconnected" ||
      session.statusKey === "connectionError" ||
      session.statusKey === "connectionFailed"
    ) {
      return "reconnecting";
    }
    return "running";
  }

  // ---------------------------------------------------------------- icons
  var SVG_NS = "http://www.w3.org/2000/svg";
  var PATH = {
    dot: "M8 3.5a4.5 4.5 0 100 9 4.5 4.5 0 000-9z",
    retry: "M13 8a5 5 0 11-1.5-3.5M13 3v3h-3",
    stop: "M4 4h8v8H4z",
    pencil: "M10.5 3.5l2 2L6 12l-2.8.8L4 10l6.5-6.5z",
    x: "M4 4l8 8M12 4l-8 8",
    lock: "M4.5 7.5h7v5.5h-7zM6 7.5V5.5a2 2 0 014 0v2",
    eye: "M1.5 8s2.3-4 6.5-4 6.5 4 6.5 4-2.3 4-6.5 4-6.5-4-6.5-4zM8 9.8a1.8 1.8 0 100-3.6 1.8 1.8 0 000 3.6z",
    spin: "M8 2.5a5.5 5.5 0 105.5 5.5",
    check: "M3.5 8.5l3 3 6-6.5",
    dash: "M3.5 8h9"
  };

  function icon(d, cls) {
    var svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("viewBox", "0 0 16 16");
    svg.setAttribute("aria-hidden", "true");
    if (cls) svg.setAttribute("class", cls);
    var path = document.createElementNS(SVG_NS, "path");
    path.setAttribute("d", d);
    svg.appendChild(path);
    return svg;
  }

  function node(tag, cls, text) {
    var n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text !== undefined) n.textContent = text;
    return n;
  }

  function iconButton(act, pathKey, label) {
    var b = node("button", "btn btn-icon btn-ghost act-" + act);
    b.type = "button";
    b.tabIndex = -1;
    b.dataset.act = act;
    b.setAttribute("aria-label", label);
    b.title = label;
    b.appendChild(icon(PATH[pathKey], "ic"));
    return b;
  }

  function ownerBadge(owner) {
    var shared = owner === "worker";
    var b = node("span", "badge");
    b.dataset.kind = shared ? "shared" : "private";
    b.title = shared ? t('sharedNote') : t('privateTitle');
    b.appendChild(icon(shared ? PATH.eye : PATH.lock, "ic-sm"));
    b.appendChild(document.createTextNode(shared ? t('sharedBadge') : t('privateBadge')));
    return b;
  }

  function exitText(session) {
    return typeof session.exitCode === "number"
      ? t('exitCode', { code: session.exitCode })
      : t('exitUnknown');
  }

  function stateLabel(session) {
    var state = sessionState(session);
    if (state === "running") return t('stateRunning');
    if (state === "reconnecting") return t('stateReconnecting');
    return t('stateExited') + " \u00b7 " + exitText(session);
  }

  function stateNode(session) {
    var state = sessionState(session);
    var s = node("span", "state");
    s.dataset.state = state;
    if (state === "running") s.title = t('stateRunningTitle');
    s.appendChild(icon(state === "running" ? PATH.dot : state === "reconnecting" ? PATH.retry : PATH.stop));
    s.appendChild(document.createTextNode(stateLabel(session)));
    return s;
  }

  // -------------------------------------------------------------- sidebar
  function rowEl(key) {
    var rows = el.nav.querySelectorAll(".session");
    for (var i = 0; i < rows.length; i += 1) {
      if (rows[i].dataset.key === key) return rows[i];
    }
    return null;
  }

  function focusRow(key, role) {
    var row = rowEl(key);
    if (!row) return false;
    var sel = {
      main: ".row-main",
      rename: ".rename-input",
      close: ".act-close",
      yes: ".confirm-yes",
      no: ".confirm-no"
    }[role || "main"];
    var target = row.querySelector(sel) || row.querySelector(".row-main");
    if (!target) return false;
    target.focus();
    return true;
  }

  function setRoving(key) {
    var mains = el.nav.querySelectorAll(".row-main");
    for (var i = 0; i < mains.length; i += 1) {
      var li = mains[i].closest(".session");
      mains[i].tabIndex = li && li.dataset.key === key ? 0 : -1;
    }
  }

  function buildRow(session) {
    var li = node("li", "session");
    li.dataset.key = session.key;
    li.dataset.owner = session.owner;
    li.dataset.selected = session.key === activeKey ? "true" : "false";
    if (session.owner === "worker" && highlightedId && session.id === highlightedId) {
      li.dataset.highlight = "true";
    }
    var name = displayName(session);

    if (renamingKey === session.key) {
      var input = node("input", "input rename-input");
      input.type = "text";
      input.value = name;
      input.maxLength = 80;
      input.autocomplete = "off";
      input.spellcheck = false;
      input.setAttribute("aria-label", t('renameSession', { name: name }));
      input.title = t('renameHint');
      li.appendChild(input);
      return li;
    }

    var main = node("button", "row-main");
    main.type = "button";
    main.dataset.act = "open";
    main.setAttribute(
      "aria-label",
      name + ", " + (session.owner === "worker" ? t('sharedBadge') : t('privateBadge')) + ", " + stateLabel(session)
    );
    if (session.key === activeKey) main.setAttribute("aria-current", "true");
    var line = node("span", "row-line");
    line.appendChild(node("span", "row-name", name));
    line.appendChild(ownerBadge(session.owner));
    var sub = node("span", "row-sub");
    sub.appendChild(stateNode(session));
    var tail = Interaction.cwdTail(session.cwd);
    if (tail) {
      var cwd = node("span", "row-cwd", tail);
      cwd.title = tail;
      sub.appendChild(cwd);
    }
    main.appendChild(line);
    main.appendChild(sub);
    li.appendChild(main);

    if (confirmingKey === session.key) {
      li.dataset.confirming = "true";
      var box = node("div", "confirm");
      box.setAttribute("role", "group");
      box.appendChild(
        node("span", "", session.owner === "worker" ? t('closeConfirmShared', { name: name }) : t('closeConfirm', { name: name }))
      );
      var yes = node("button", "btn btn-danger confirm-yes", t('confirmYes'));
      yes.type = "button";
      yes.dataset.act = "yes";
      var no = node("button", "btn confirm-no", t('confirmNo'));
      no.type = "button";
      no.dataset.act = "no";
      box.appendChild(yes);
      box.appendChild(no);
      li.appendChild(box);
    } else {
      var actions = node("div", "row-actions");
      actions.appendChild(iconButton("rename", "pencil", t('renameSession', { name: name })));
      actions.appendChild(iconButton("close", "x", t('closeSession', { name: name })));
      li.appendChild(actions);
    }
    return li;
  }

  function renderGroup(owner, listEl, countEl) {
    var group = sessionsOf(owner);
    var pending = owner === "user" && creatingUser;
    countEl.textContent = String(group.length + (pending ? 1 : 0));
    listEl.textContent = "";
    if (listState === "loading" && sessions.length === 0) {
      for (var s = 0; s < 2; s += 1) {
        var sk = node("li", "skel");
        sk.setAttribute("aria-hidden", "true");
        listEl.appendChild(sk);
      }
      return;
    }
    if (!group.length && !pending) {
      listEl.appendChild(node("li", "group-empty", owner === "user" ? t('groupEmptyUser') : t('groupEmptyWorker')));
      return;
    }
    for (var i = 0; i < group.length; i += 1) listEl.appendChild(buildRow(group[i]));
    if (pending) {
      var wait = node("li", "group-empty", t('creatingTitle'));
      wait.setAttribute("role", "status");
      listEl.appendChild(wait);
    }
  }

  function renderSidebar() {
    if (renamingKey && el.nav.querySelector(".rename-input")) return;
    var active = document.activeElement;
    var keepKey = null;
    var keepRole = "main";
    if (active && el.nav.contains(active)) {
      var host = active.closest(".session");
      if (host) {
        keepKey = host.dataset.key;
        if (active.classList.contains("rename-input")) keepRole = "rename";
        else if (active.classList.contains("act-close")) keepRole = "close";
        else if (active.classList.contains("confirm-yes")) keepRole = "yes";
        else if (active.classList.contains("confirm-no")) keepRole = "no";
      }
    }
    renderGroup("user", el.listUser, el.countUser);
    renderGroup("worker", el.listWorker, el.countWorker);
    var tabKey = focusedRowKey && sessionByKey(focusedRowKey) ? focusedRowKey : activeKey;
    if (!tabKey && sessions.length) tabKey = sessions[0].key;
    setRoving(tabKey);
    if (keepKey && sessionByKey(keepKey)) focusRow(keepKey, keepRole);
  }

  function moveRow(key, step, absolute) {
    var mains = el.nav.querySelectorAll(".row-main");
    if (!mains.length) return;
    var index = 0;
    for (var i = 0; i < mains.length; i += 1) {
      var li = mains[i].closest(".session");
      if (li && li.dataset.key === key) index = i;
    }
    var next = absolute === "first" ? 0 : absolute === "last" ? mains.length - 1 : Math.max(0, Math.min(mains.length - 1, index + step));
    mains[next].focus();
  }

  function startRename(key) {
    var session = sessionByKey(key);
    if (!session) return;
    if (confirmingKey) confirmingKey = null;
    renamingKey = key;
    renderSidebar();
    var input = rowEl(key) && rowEl(key).querySelector(".rename-input");
    if (input) {
      input.focus();
      input.select();
    }
  }

  function finishRename(commit, value) {
    var key = renamingKey;
    if (!key) return;
    renamingKey = null;
    var session = sessionByKey(key);
    if (commit && session) {
      var text = typeof value === "string" ? value.trim() : "";
      setAlias(session, text === defaultName(session) ? "" : text);
    }
    render();
    focusRow(key, "main");
  }

  function askClose(key) {
    if (!sessionByKey(key)) return;
    if (isNarrow() && el.app.dataset.sidebar !== "open") setSidebarOpen(true);
    confirmingKey = key;
    renderSidebar();
    focusRow(key, "no");
  }

  function cancelClose(key) {
    confirmingKey = null;
    renderSidebar();
    focusRow(key, "main");
  }

  function confirmClose(key) {
    var session = sessionByKey(key);
    confirmingKey = null;
    if (!session) {
      render();
      return;
    }
    var name = displayName(session);
    closeSessionByUser(key);
    announce(t('liveClosed', { name: name }));
    var next = activeKey && rowEl(activeKey) ? activeKey : sessions.length ? sessions[0].key : null;
    if (next) focusRow(next, "main");
    else el.btnNew.focus();
  }

  function isNarrow() {
    return window.matchMedia && window.matchMedia("(max-width: 719px)").matches;
  }

  function setSidebarOpen(open) {
    el.app.dataset.sidebar = open ? "open" : "closed";
    el.btnSwitch.setAttribute("aria-expanded", open ? "true" : "false");
    if (open) {
      var key = activeKey && rowEl(activeKey) ? activeKey : null;
      if (key) focusRow(key, "main");
      else {
        var first = el.nav.querySelector(".row-main");
        if (first) first.focus();
      }
    }
  }

  el.nav.addEventListener("click", function (event) {
    var btn = event.target.closest ? event.target.closest("[data-act]") : null;
    var li = btn ? btn.closest(".session") : null;
    if (!btn || !li) return;
    var key = li.dataset.key;
    var act = btn.dataset.act;
    userInteracted = true;
    if (act === "open") openSession(key);
    else if (act === "rename") startRename(key);
    else if (act === "close") askClose(key);
    else if (act === "yes") confirmClose(key);
    else if (act === "no") cancelClose(key);
  });

  el.nav.addEventListener("focusin", function (event) {
    var target = event.target;
    if (target.classList && target.classList.contains("row-main")) {
      var li = target.closest(".session");
      if (li) {
        focusedRowKey = li.dataset.key;
        setRoving(focusedRowKey);
      }
    }
  });

  el.nav.addEventListener("keydown", function (event) {
    var target = event.target;
    var li = target.closest ? target.closest(".session") : null;
    if (!li) return;
    var key = li.dataset.key;
    if (target.classList.contains("rename-input")) {
      if (event.key === "Enter") {
        event.preventDefault();
        finishRename(true, target.value);
      } else if (event.key === "Escape") {
        event.preventDefault();
        finishRename(false);
      }
      return;
    }
    if (confirmingKey === key) {
      if (event.key === "Escape") {
        event.preventDefault();
        cancelClose(key);
      }
      return;
    }
    if (!target.classList.contains("row-main")) return;
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      moveRow(key, 1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      moveRow(key, -1);
    } else if (event.key === "Home") {
      event.preventDefault();
      moveRow(key, 0, "first");
    } else if (event.key === "End") {
      event.preventDefault();
      moveRow(key, 0, "last");
    } else if (event.key === "Enter") {
      event.preventDefault();
      userInteracted = true;
      openSession(key);
    } else if (event.key === "F2") {
      event.preventDefault();
      startRename(key);
    } else if (event.key === "Delete") {
      event.preventDefault();
      askClose(key);
    } else if (event.key === "Escape") {
      if (isNarrow() && el.app.dataset.sidebar === "open") {
        event.preventDefault();
        setSidebarOpen(false);
        el.btnSwitch.focus();
      } else {
        focusTerminal();
      }
    }
  });

  el.nav.addEventListener("focusout", function (event) {
    var target = event.target;
    if (target.classList && target.classList.contains("rename-input") && renamingKey) {
      finishRename(true, target.value);
    }
  });

  // ------------------------------------------------------- info bar & banner
  function renderInfobar() {
    var session = activeSession();
    el.switchName.textContent = session ? displayName(session) : t('noSession');
    el.infoMeta.textContent = "";
    el.sharedNote.hidden = !(session && session.owner === "worker");
    el.btnReconnectTop.disabled = !(session && session.alive && !session.exited);
    el.btnFind.disabled = !session;
    if (!session) return;
    el.infoMeta.appendChild(node("span", "info-title", displayName(session)));
    el.infoMeta.appendChild(ownerBadge(session.owner));
    el.infoMeta.appendChild(stateNode(session));
  }

  function renderBanner() {
    var session = activeSession();
    var text = "";
    var canReconnect = false;
    if (session) {
      var key = session.statusKey;
      if (key === "disconnected") text = t('disconnected');
      else if (key === "connectionError") text = t('connectionError');
      else if (key === "connectionFailed") text = t('connectionFailed');
      canReconnect = !!text && session.alive && !session.exited;
    }
    if (!text && listState === "failed" && sessions.length) text = t('connStale');
    el.banner.hidden = !text;
    el.bannerText.textContent = text;
    el.btnReconnect.hidden = !canReconnect;
  }

  function renderEmpty() {
    var visible = !activeSession();
    el.empty.hidden = !visible;
    if (!visible) return;
    if (listState === "loading") {
      el.emptyTitle.textContent = t('loadingTitle');
      el.emptyHint.textContent = "";
    } else if (creatingUser) {
      el.emptyTitle.textContent = t('creatingTitle');
      el.emptyHint.textContent = "";
    } else if (listState === "failed") {
      el.emptyTitle.textContent = t('failedTitle');
      el.emptyHint.textContent = t('failedHint');
    } else {
      el.emptyTitle.textContent = t('emptyTitle');
      el.emptyHint.textContent = t('emptyHint', { key: newSessionKeyLabel() });
    }
  }

  // ------------------------------------------------------------- timeline
  function applyTimelineOpen(open) {
    timelineOpen = !!open;
    el.timeline.dataset.open = timelineOpen ? "true" : "false";
    el.timelineToggle.setAttribute("aria-expanded", timelineOpen ? "true" : "false");
    scheduleActiveFit();
  }

  function setTimelineOpen(open) {
    applyTimelineOpen(open);
    hostSet(PREF_TIMELINE, timelineOpen);
  }

  function statusIcon(status) {
    if (status === "running") return PATH.spin;
    if (status === "ok") return PATH.check;
    if (status === "failed") return PATH.x;
    return PATH.dash;
  }

  function statusLabel(status) {
    if (status === "running") return t('tlRunning');
    if (status === "ok") return t('tlOk');
    if (status === "failed") return t('tlFailed');
    return t('tlCancelled');
  }

  // Failed and cancelled rows already carry the status word in their own
  // column, so the text column only names the tool and the error code.
  function timelineText(entry, info) {
    if (info.status === "failed" || info.status === "cancelled") {
      return Activity.toolLabel(entry.tool, locale() !== "en") + (info.detail ? " \u00b7 " + info.detail : "");
    }
    return info.text;
  }

  function renderTimeline() {
    var counts = timeline.counts();
    el.timelineCount.textContent = counts.active > 0 ? t('timelineActive', { n: counts.active }) : String(counts.total);
    el.timelineEmpty.textContent = counts.total === 0 ? t('timelineEmpty') : "";
    var active = document.activeElement;
    var keepKey = active && el.timelineList.contains(active) ? active.dataset.key : null;
    el.timelineList.textContent = "";
    var entries = timeline.entries().reverse();
    for (var i = 0; i < entries.length; i += 1) {
      var entry = entries[i];
      var info = Activity.describe(entry, locale());
      var gone = entry.sessionId && !workerSessionById(entry.sessionId);
      var li = node("li");
      var row = node("button", "tl-row");
      row.type = "button";
      row.dataset.key = entry.key;
      row.dataset.sessionId = entry.sessionId || "";
      row.dataset.status = info.status;
      row.tabIndex = i === 0 ? 0 : -1;
      if (entry.sessionId && entry.sessionId === highlightedId) row.dataset.highlight = "true";
      var st = node("span", "tl-status");
      st.appendChild(icon(statusIcon(info.status)));
      st.appendChild(document.createTextNode(statusLabel(info.status)));
      var who = "";
      if (entry.sessionId) {
        var target = workerSessionById(entry.sessionId);
        who = target ? displayName(target) : t('sessionGone');
      }
      row.appendChild(node("span", "tl-time", timeText(entry.ts)));
      row.appendChild(st);
      row.appendChild(node("span", "tl-text", timelineText(entry, info)));
      row.appendChild(node("span", "tl-session", who));
      row.title = info.text + (who ? " \u00b7 " + who : "");
      if (gone) row.dataset.gone = "true";
      li.appendChild(row);
      el.timelineList.appendChild(li);
    }
    if (keepKey) {
      var again = el.timelineList.querySelectorAll(".tl-row");
      for (var j = 0; j < again.length; j += 1) {
        if (again[j].dataset.key === keepKey) again[j].focus();
      }
    }
  }

  function highlightSession(sessionId) {
    if (!sessionId) return;
    var session = workerSessionById(sessionId);
    if (!session) {
      announce(t('sessionGone'));
      return;
    }
    highlightedId = sessionId;
    if (highlightTimer) window.clearTimeout(highlightTimer);
    highlightTimer = window.setTimeout(function () {
      highlightTimer = null;
      highlightedId = "";
      renderSidebar();
      renderTimeline();
    }, 4000);
    renderSidebar();
    renderTimeline();
    var row = rowEl(session.key);
    if (row && row.scrollIntoView) row.scrollIntoView({ block: "nearest" });
    announce(t('liveHighlight', { name: displayName(session) }));
    if (isNarrow()) openSession(session.key);
  }

  el.timelineToggle.addEventListener("click", function () {
    setTimelineOpen(!timelineOpen);
  });

  el.timelineList.addEventListener("click", function (event) {
    var row = event.target.closest ? event.target.closest(".tl-row") : null;
    if (row) highlightSession(row.dataset.sessionId);
  });

  el.timelineList.addEventListener("keydown", function (event) {
    var rows = el.timelineList.querySelectorAll(".tl-row");
    var current = event.target.closest ? event.target.closest(".tl-row") : null;
    if (!current || !rows.length) return;
    var index = Array.prototype.indexOf.call(rows, current);
    var next = -1;
    if (event.key === "ArrowDown") next = Math.min(rows.length - 1, index + 1);
    else if (event.key === "ArrowUp") next = Math.max(0, index - 1);
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = rows.length - 1;
    else if (event.key === "Escape") {
      event.preventDefault();
      focusTerminal();
      return;
    }
    if (next < 0) return;
    event.preventDefault();
    for (var i = 0; i < rows.length; i += 1) rows[i].tabIndex = i === next ? 0 : -1;
    rows[next].focus();
  });

  // ------------------------------------------------------------ status bar
  function connState() {
    if (listState === "failed") return "stale";
    if (listState === "loading") return "connecting";
    var session = activeSession();
    if (session && sessionState(session) === "reconnecting") return "reconnecting";
    if (activityState === "reconnecting") return "reconnecting";
    return activityState === "live" ? "live" : "connecting";
  }

  var CONN_KEYS = {
    live: "connLive",
    reconnecting: "connReconnecting",
    stale: "connStale",
    connecting: "connConnecting"
  };

  function renderStatusbar() {
    var state = connState();
    el.conn.dataset.state = state;
    el.connText.textContent = t(CONN_KEYS[state]);
    el.statusCount.textContent = t('counts', { n: sessions.length, m: sessionsOf("worker").length });
    el.statusSave.hidden = !prefsSaveFailed;
    el.statusSave.textContent = prefsSaveFailed ? t('prefsSaveFailed') : "";
    el.statusTime.textContent = lastUpdate ? t('updatedAt', { time: timeText(lastUpdate) }) : t('noUpdate');
  }

  function render() {
    pruneAliases();
    renderSidebar();
    renderInfobar();
    renderBanner();
    renderEmpty();
    renderTimeline();
    renderStatusbar();
  }

  // ----------------------------------------------------- PTY session engine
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
      rows: session.lastSize.rows
    });
  }

  function setSizeNotice(session, visible) {
    var notice = session.sizeNoticeEl;
    if (!notice) return;
    notice.textContent = visible ? t('sizeTooSmall') : "";
    notice.hidden = !visible;
  }

  function measureCellSize(session) {
    if (!session.term || !session.term.element) return null;
    var screen = session.term.element.querySelector(".xterm-screen");
    if (!screen) return null;
    var rect = screen.getBoundingClientRect();
    if (TerminalGeometry && typeof TerminalGeometry.cellSizeFromScreen === "function") {
      return TerminalGeometry.cellSizeFromScreen(
        rect.width,
        rect.height,
        session.term.cols,
        session.term.rows
      );
    }
    if (rect.width <= 0 || rect.height <= 0) return null;
    if (!(session.term.cols > 0) || !(session.term.rows > 0)) return null;
    return {
      width: rect.width / session.term.cols,
      height: rect.height / session.term.rows
    };
  }

  function isFollowingBottom(session) {
    try {
      var buffer =
        session.term && session.term.buffer && session.term.buffer.active;
      if (!buffer) return true;
      if (TerminalGeometry && typeof TerminalGeometry.isViewportFollowingBottom === "function") {
        return TerminalGeometry.isViewportFollowingBottom(buffer);
      }
      if (typeof buffer.viewportY !== "number" || typeof buffer.baseY !== "number") {
        return true;
      }
      return buffer.viewportY >= buffer.baseY;
    } catch (error) {
      return true;
    }
  }

  function fitSession(session) {
    if (!session || session.disposed) return false;
    if (session.key !== activeKey) return false;
    var fitEl = session.fitEl;
    if (!fitEl || !session.paneEl || session.paneEl.style.display === "none") {
      return false;
    }
    if (document.visibilityState === "hidden") return false;
    // A hidden host container reports a zero box; leave the session untouched
    // until both axes are measurable so FitAddon cannot propose a one-sided grid.
    if (fitEl.clientWidth <= 0 || fitEl.clientHeight <= 0) return false;
    var cell = measureCellSize(session);
    var fits =
      !cell || !TerminalGeometry || typeof TerminalGeometry.canFitGrid !== "function"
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

  function scheduleActiveFit() {
    var session = activeSession();
    if (session) scheduleFit(session);
  }

  // Touch/mouse: tapping outside the terminal releases xterm focus so the soft
  // keyboard can hide; tapping the terminal still focuses it as before.
  document.addEventListener("pointerdown", function (event) {
    var target = event.target;
    if (target && target.closest && target.closest(".xterm")) return;
    var active = document.activeElement;
    if (active && (active.tagName === "TEXTAREA" || active.tagName === "INPUT") && active.closest && active.closest(".xterm")) {
      active.blur();
    }
  }, true);

  function focusTerminal() {
    var session = activeSession();
    if (session && session.term && session.alive) session.term.focus();
  }

  function selectSession(key, focusIt) {
    var target = sessionByKey(key);
    if (!target) return;
    var changed = activeKey !== key;
    activeKey = key;
    for (var i = 0; i < sessions.length; i += 1) {
      sessions[i].paneEl.style.display = sessions[i].key === key ? "flex" : "none";
    }
    if (changed) closeFind();
    render();
    scheduleFit(target, function () {
      if (activeKey !== key || target.disposed) return;
      if (focusIt !== false && target.term && target.alive && !overlayOpen()) {
        target.term.focus();
      }
    });
  }

  function openSession(key) {
    userInteracted = true;
    selectSession(key, true);
    if (isNarrow() && el.app.dataset.sidebar === "open") setSidebarOpen(false);
    focusTerminal();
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

  function setConnectionStatus(session, key) {
    var before = session.statusKey;
    session.statusKey = key;
    if (before !== key) {
      var bad = function (k) {
        return k === "disconnected" || k === "connectionError" || k === "connectionFailed";
      };
      if (bad(key) && !bad(before)) {
        announce(t('liveDisconnected', { name: displayName(session) }));
      } else if (!key && bad(before)) {
        announce(t('liveReconnected', { name: displayName(session) }));
      }
    }
    render();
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
      session.term.write("\r\n\x1b[90m" + t('exitedBanner') + "\x1b[0m\r\n");
    }
    session.statusKey = null;
    announce(t('liveExited', { name: displayName(session) }));
    render();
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
          activeKey === session.key &&
          session.term &&
          session.alive &&
          session.paneEl.style.display !== "none" &&
          !overlayOpen() &&
          !isTypingElsewhere()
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
          // The snapshot replays the full retained raw buffer; clear any previous
          // connection's screen so a reconnect never duplicates it.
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
        // The target may have been closed by the user or a worker; refresh the
        // authoritative list instead of reconnecting forever.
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

  function reconnectSession(session) {
    if (!session || !session.alive || session.exited) return;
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
  }

  function reconnectActive() {
    reconnectSession(activeSession());
  }

  function applyTermOptions(session) {
    if (!session.term) return;
    session.term.options.theme = buildXtermTheme();
    session.term.options.fontFamily = termFontFamily();
    var size = termFontSize();
    if (session.term.options.fontSize !== size) session.term.options.fontSize = size;
  }

  function createSession(info, activate) {
    var key = sessionKey(info.owner, info.id);
    if (sessionByKey(key)) return sessionByKey(key);
    var pane = node("div", "pane");
    pane.dataset.sessionId = info.id;
    pane.dataset.owner = info.owner;
    pane.setAttribute("role", "region");
    pane.style.display = "none";
    var hostEl = node("div", "host");
    var fitEl = node("div", "fit");
    var sizeNoticeEl = node("div", "size-notice");
    sizeNoticeEl.setAttribute("role", "status");
    sizeNoticeEl.hidden = true;
    hostEl.appendChild(fitEl);
    hostEl.appendChild(sizeNoticeEl);
    pane.appendChild(hostEl);
    el.panes.appendChild(pane);

    var term = new Terminal({
      cursorBlink: true,
      convertEol: false,
      fontFamily: termFontFamily(),
      fontSize: termFontSize(),
      lineHeight: 1.15,
      scrollback: 5000,
      theme: buildXtermTheme()
    });
    var fitAddon = new FitAddon.FitAddon();
    term.loadAddon(fitAddon);

    var session = {
      key: key,
      id: info.id,
      owner: info.owner,
      name: info.name || "shell",
      cwd: info.cwd || "",
      exitCode: typeof info.exitCode === "number" ? info.exitCode : null,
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
      resizeObserver: null
    };
    pane.setAttribute("aria-label", displayName(session));
    sessions.push(session);

    term.open(fitEl);
    if (typeof ResizeObserver !== "undefined") {
      session.resizeObserver = new ResizeObserver(function () {
        scheduleFit(session);
      });
      session.resizeObserver.observe(fitEl);
    }

    term.attachCustomKeyEventHandler(function (event) {
      if (event.type !== "keydown") return true;
      var action = Interaction.matchShortcut(event, isMac);
      if (!action) return true;
      // The document-level capture listener already ran the action; this hook
      // only keeps the listed combinations away from the PTY.
      return false;
    });

    term.onData(function (data) {
      if (!session.alive) return;
      sendJson(session, { type: "input", data: data });
    });

    term.onResize(function (size) {
      if (size.cols === session.lastSize.cols && size.rows === session.lastSize.rows) {
        return;
      }
      if (sendResize(session)) session.needsSizeSync = false;
    });

    if (activate !== false) selectSession(key);
    else render();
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
        { method: "DELETE", keepalive: true }
      )
        .then(function () {
          scheduleRefresh(0);
        })
        .catch(function () {
          // The app may already be stopping; the refresh shows the real state.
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
    var wasActive = activeKey === session.key;
    var neighbor = sessions[index - 1] || sessions[index + 1] || null;
    sessions.splice(index, 1);
    disposeSession(session);
    if (deleteRemote) deletePtySession(session);
    if (wasActive) {
      activeKey = null;
      if (neighbor && !neighbor.disposed) selectSession(neighbor.key, false);
      else render();
    } else {
      render();
    }
  }

  function closeSessionByUser(key) {
    var session = sessionByKey(key);
    if (!session) return;
    // Invalidate any in-flight list response so it cannot resurrect this session.
    listEpoch += 1;
    removeSession(session, true);
    if (sessions.length === 0) ensureUserTab();
  }

  // ----------------------------------------------- creating private sessions
  function failPendingUser(requestFailed) {
    creatingUser = false;
    pendingUserPostSettled = false;
    pendingSelectSessionId = null;
    var restoreKey = null;
    if (activeBeforePendingKey && sessionByKey(activeBeforePendingKey)) {
      restoreKey = activeBeforePendingKey;
    } else if (sessions.length > 0) {
      restoreKey = sessions[sessions.length - 1].key;
    }
    activeBeforePendingKey = null;
    if (restoreKey) selectSession(restoreKey, false);
    else render();
    if (requestFailed) {
      listState = sessions.length ? listState : "failed";
      announce(t('connectionFailed'));
      el.bannerText.textContent = t('connectionFailed');
      el.banner.hidden = false;
      el.btnReconnect.hidden = true;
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
    activeBeforePendingKey = activeKey && sessionByKey(activeKey) ? activeKey : null;
    render();
    fetch(
      appBasePath() +
        "/pty/sessions" +
        (ptyAccess ? "?ptyAccess=" + encodeURIComponent(ptyAccess) : ""),
      { method: "POST", cache: "no-store" }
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
          failPendingUser(true);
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

  // ------------------------------------------------------ authoritative list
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
    return fetch(appBasePath() + "/pty/sessions?view=all" + ptyAccessQuery(), {
      cache: "no-store"
    })
      .then(function (response) {
        return response.ok ? response.json() : null;
      })
      .then(function (payload) {
        if (!payload || !Array.isArray(payload.sessions)) {
          listState = sessions.length || listState === "ready" ? (listState === "ready" ? "failed" : listState) : "failed";
          render();
          return;
        }
        if (epoch !== listEpoch || seq < appliedListSeq) return;
        appliedListSeq = seq;
        listState = "ready";
        lastUpdate = Date.now();
        if (creatingUser && pendingUserPostSettled) {
          var listed = false;
          for (var i = 0; i < payload.sessions.length; i += 1) {
            var raw = payload.sessions[i];
            if (raw && raw.owner === "user" && raw.id === pendingSelectSessionId) {
              listed = true;
              break;
            }
          }
          if (listed) {
            creatingUser = false;
            pendingUserPostSettled = false;
            activeBeforePendingKey = null;
          } else {
            // A refresh started before the POST may race it; keep the pending
            // slot and poll again instead of spawning a duplicate session.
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
        if (creatingUser && pendingUserPostSettled) failPendingUser(false);
        if (listState !== "loading") listState = "failed";
        else if (!sessions.length) listState = "failed";
        render();
      });
  }

  function applySessionList(incoming) {
    var orderedKeys = [];
    var seenKeys = {};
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
      incomingByKey[key] = {
        id: raw.id,
        owner: owner,
        name: typeof raw.name === "string" && raw.name ? raw.name : "shell",
        cwd: typeof raw.cwd === "string" ? raw.cwd : "",
        exitCode: typeof raw.exitCode === "number" ? raw.exitCode : null,
        alive: raw.alive !== false,
        totalLines: typeof raw.totalLines === "number" ? raw.totalLines : 0
      };
    }

    // Update existing sessions in place (keeping xterm + WS alive) and remove
    // ones the authoritative list no longer contains.
    var existingByKey = {};
    for (var j = 0; j < sessions.length; j += 1) existingByKey[sessions[j].key] = sessions[j];
    var next = [];
    for (var k = 0; k < orderedKeys.length; k += 1) {
      var nextKey = orderedKeys[k];
      var found = existingByKey[nextKey];
      var info = incomingByKey[nextKey];
      if (found) {
        found.name = info.name;
        if (info.cwd) found.cwd = info.cwd;
        if (info.exitCode !== null) found.exitCode = info.exitCode;
        found.totalLines = info.totalLines;
        if (info.alive === false && found.alive) markExited(found, !found.exited);
        found.alive = info.alive && !found.exited;
        next.push(found);
        delete existingByKey[nextKey];
      } else {
        next.push(createSession(info, false));
      }
    }
    for (var orphanKey in existingByKey) {
      if (Object.prototype.hasOwnProperty.call(existingByKey, orphanKey)) {
        removeSession(existingByKey[orphanKey], false);
      }
    }
    // Preserve server creation order while keeping existing session objects.
    sessions.length = 0;
    for (var s = 0; s < next.length; s += 1) {
      if (!next[s].disposed) sessions.push(next[s]);
    }
    for (var p = 0; p < sessions.length; p += 1) {
      sessions[p].paneEl.setAttribute("aria-label", displayName(sessions[p]));
    }

    if (sessions.length === 0) {
      activeKey = null;
      render();
      return;
    }

    if (pendingLiveSelectKey && !sessionByKey(pendingLiveSelectKey)) pendingLiveSelectKey = null;
    if (pendingInitialTargetKey && !sessionByKey(pendingInitialTargetKey)) pendingInitialTargetKey = null;

    var desiredKey = null;
    if (pendingSelectSessionId) {
      var createdKey = sessionKey("user", pendingSelectSessionId);
      pendingSelectSessionId = null;
      if (sessionByKey(createdKey)) desiredKey = createdKey;
    }
    if (!desiredKey && pendingLiveSelectKey && sessionByKey(pendingLiveSelectKey)) {
      desiredKey = pendingLiveSelectKey;
      pendingLiveSelectKey = null;
    } else if (
      !desiredKey &&
      !userInteracted &&
      pendingInitialTargetKey &&
      sessionByKey(pendingInitialTargetKey)
    ) {
      desiredKey = pendingInitialTargetKey;
    } else if (!desiredKey && (!activeKey || !sessionByKey(activeKey))) {
      desiredKey = sessions[0].key;
    }
    if (desiredKey) {
      selectSession(desiredKey, desiredKey !== pendingLiveSelectKey);
    } else {
      render();
      var active = activeSession();
      if (active) scheduleFit(active);
    }
  }

  // ---------------------------------------------------------- activity feed
  // Worker activity arrives over the app's activity SSE. Only whitelisted
  // metadata is kept (see activity.js); terminal text and private sessions
  // never reach this path.
  function ingestActivity(event, eventId, isReplay) {
    var result = timeline.ingest(event, eventId);
    if (result.duplicate || !result.entry) return;
    var entry = result.entry;
    var sid = entry.sessionId;
    if (
      (entry.phase === "started" || entry.phase === "succeeded") &&
      (entry.tool === "create" || entry.tool === "write") &&
      sid
    ) {
      var targetKey = sessionKey("worker", sid);
      if (!isReplay) pendingLiveSelectKey = targetKey;
      else if (!pendingInitialTargetKey) pendingInitialTargetKey = targetKey;
    }
    if (entry.phase !== "started") scheduleRefresh();
    else if (sid && !workerSessionById(sid)) scheduleRefresh();
    if (result.changed && !isReplay) {
      announce(t('liveWorker', { text: Activity.describe(entry, locale()).text }));
    }
    renderTimeline();
    renderStatusbar();
    if (!isReplay && pendingLiveSelectKey && sessionByKey(pendingLiveSelectKey)) {
      userInteracted = true;
      var live = pendingLiveSelectKey;
      pendingLiveSelectKey = null;
      // Switch to the worker's session without pulling keyboard focus into it.
      selectSession(live, false);
    }
    if (
      isReplay &&
      !userInteracted &&
      initialLoadDone &&
      pendingInitialTargetKey &&
      sessionByKey(pendingInitialTargetKey)
    ) {
      selectSession(pendingInitialTargetKey, false);
    }
  }

  function handleSnapshot(data) {
    if (!data || typeof data !== "object") return;
    if (typeof data.generation === "number") {
      if (activityGeneration !== null && activityGeneration !== data.generation) {
        timeline.clear();
      }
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
      ingestActivity(item, id, true);
      var sid = item.detail && typeof item.detail.sessionId === "string" ? item.detail.sessionId : "";
      if (
        (item.phase === "succeeded" || item.phase === "started") &&
        (item.tool === "create" || item.tool === "write") &&
        sid
      ) {
        snapshotTarget = sessionKey("worker", sid);
      }
    }
    if (snapshotTarget) {
      pendingInitialTargetKey = snapshotTarget;
      if (!userInteracted && initialLoadDone && sessionByKey(snapshotTarget)) {
        selectSession(snapshotTarget, false);
      }
    }
  }

  function connectActivity() {
    if (typeof EventSource === "undefined" || !appRoot) return;
    activitySource = new EventSource(appBasePath() + "/host/activity/events");
    activitySource.onopen = function () {
      activityConnectedAt = Date.now();
      if (activityState === "reconnecting") announce(t('liveActivityUp'));
      activityState = "live";
      renderStatusbar();
    };
    activitySource.onerror = function () {
      if (activityState !== "reconnecting") announce(t('liveActivityDown'));
      activityState = "reconnecting";
      renderStatusbar();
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
      var connectedAt = activityConnectedAt || 0;
      var isReplay =
        connectedAt > 0 && typeof data.ts === "number" && data.ts < connectedAt - 250;
      ingestActivity(data, event.lastEventId || "", isReplay);
    });
  }

  // ------------------------------------------------------------- overlays
  function overlayOpen() {
    return !el.palette.hidden || !el.help.hidden;
  }

  function isTypingElsewhere() {
    var a = document.activeElement;
    if (!a) return false;
    if (a.tagName === "INPUT" || a.tagName === "SELECT") return true;
    if (a.tagName === "TEXTAREA") return !a.classList.contains("xterm-helper-textarea");
    return !!a.isContentEditable;
  }

  function typingTarget(event) {
    var a = event.target;
    if (!a || !a.tagName) return false;
    return a.tagName === "INPUT" || a.tagName === "TEXTAREA" || a.tagName === "SELECT" || !!a.isContentEditable;
  }

  function restoreFocus() {
    var back = lastFocusBeforeOverlay;
    lastFocusBeforeOverlay = null;
    if (back && document.contains(back) && typeof back.focus === "function") back.focus();
    else focusTerminal();
  }

  // --------------------------------------------------------- command palette
  var paletteAll = [];
  var paletteItems = [];
  var paletteIndex = 0;

  function showSidebar() {
    if (isNarrow()) {
      el.app.dataset.sidebar = "open";
      el.btnSwitch.setAttribute("aria-expanded", "true");
    }
  }

  function buildCommands() {
    var list = [];
    var order = visualOrder();
    for (var i = 0; i < order.length; i += 1) {
      (function (s) {
        list.push({
          label: t('cmdSwitch', { name: displayName(s) }),
          hint: s.owner === "worker" ? t('sharedBadge') : t('privateBadge'),
          run: function () {
            openSession(s.key);
          }
        });
      })(order[i]);
    }
    var current = activeSession();
    list.push({ label: t('cmdNew'), hint: newSessionKeyLabel(), run: createUserTab });
    if (current) {
      list.push({
        label: t('cmdClose'),
        hint: "Delete",
        run: function () {
          showSidebar();
          askClose(current.key);
        }
      });
      list.push({
        label: t('cmdRename'),
        hint: "F2",
        run: function () {
          showSidebar();
          startRename(current.key);
        }
      });
      if (current.alive && !current.exited) {
        list.push({ label: t('cmdReconnect'), hint: "", run: reconnectActive });
      }
      list.push({ label: t('cmdFind'), hint: modKey() + "F", run: openFind });
    }
    list.push({
      label: t('cmdTimeline'),
      hint: "",
      run: function () {
        setTimelineOpen(!timelineOpen);
        el.timelineToggle.focus();
      }
    });
    list.push({ label: t('cmdFontUp'), hint: modKey() + "+", run: function () { changeFont(1); } });
    list.push({ label: t('cmdFontDown'), hint: modKey() + "\u2212", run: function () { changeFont(-1); } });
    list.push({ label: t('cmdFontReset'), hint: modKey() + "0", run: function () { changeFont(0, true); } });
    list.push({ label: t('cmdHelp'), hint: "?", run: openHelp });
    return list;
  }

  function renderPalette() {
    el.paletteList.textContent = "";
    if (!paletteItems.length) {
      el.paletteList.appendChild(node("li", "cmd-empty", t('paletteEmpty')));
      el.paletteInput.removeAttribute("aria-activedescendant");
      return;
    }
    for (var i = 0; i < paletteItems.length; i += 1) {
      var li = node("li", "cmd");
      li.id = "cmd-" + i;
      li.dataset.index = String(i);
      li.setAttribute("role", "option");
      li.setAttribute("aria-selected", i === paletteIndex ? "true" : "false");
      li.appendChild(node("span", "cmd-label", paletteItems[i].label));
      if (paletteItems[i].hint) li.appendChild(node("kbd", "", paletteItems[i].hint));
      el.paletteList.appendChild(li);
    }
    el.paletteInput.setAttribute("aria-activedescendant", "cmd-" + paletteIndex);
    var selected = document.getElementById("cmd-" + paletteIndex);
    if (selected && selected.scrollIntoView) selected.scrollIntoView({ block: "nearest" });
  }

  function filterPalette() {
    paletteItems = Interaction.fuzzyFilter(paletteAll, el.paletteInput.value, function (c) {
      return c.label;
    });
    paletteIndex = 0;
    renderPalette();
  }

  function openPalette() {
    if (!el.help.hidden) closeHelp(false);
    if (el.palette.hidden) lastFocusBeforeOverlay = document.activeElement;
    paletteAll = buildCommands();
    el.palette.hidden = false;
    el.paletteInput.value = "";
    filterPalette();
    el.paletteInput.focus();
  }

  function closePalette(restore) {
    if (el.palette.hidden) return;
    el.palette.hidden = true;
    if (restore !== false) restoreFocus();
  }

  function runPaletteItem(index) {
    var item = paletteItems[index];
    if (!item) return;
    closePalette(true);
    item.run();
  }

  el.paletteInput.addEventListener("input", filterPalette);
  el.paletteInput.addEventListener("keydown", function (event) {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      paletteIndex = Interaction.nextMatchIndex(paletteIndex, paletteItems.length, event.key === "ArrowDown" ? 1 : -1);
      if (paletteIndex < 0) paletteIndex = 0;
      renderPalette();
    } else if (event.key === "Enter") {
      event.preventDefault();
      runPaletteItem(paletteIndex);
    }
  });
  el.paletteList.addEventListener("click", function (event) {
    var li = event.target.closest ? event.target.closest(".cmd") : null;
    if (li) runPaletteItem(parseInt(li.dataset.index, 10));
  });
  el.palette.addEventListener("mousedown", function (event) {
    if (event.target === el.palette) closePalette(true);
  });

  // ------------------------------------------------------------ shortcut sheet
  var HELP_LABEL = {
    palette: "kPalette",
    find: "kFind",
    newSession: "kNew",
    nextSession: "kNext",
    prevSession: "kPrev",
    fontUp: "kFontUp",
    fontDown: "kFontDown",
    fontReset: "kFontReset",
    help: "kHelp"
  };

  function buildHelp() {
    el.helpKeys.textContent = "";
    for (var i = 0; i < Interaction.SHORTCUTS.length; i += 1) {
      var item = Interaction.SHORTCUTS[i];
      var dt = node("dt", "", t(HELP_LABEL[item.action]));
      var dd = node("dd");
      dd.appendChild(node("kbd", "", isMac ? item.mac : item.other));
      el.helpKeys.appendChild(dt);
      el.helpKeys.appendChild(dd);
    }
    el.helpKeys.appendChild(node("dt", "", t('kRowsLabel')));
    el.helpKeys.appendChild(node("dd", "", t('kRows')));
  }

  function openHelp() {
    if (!el.palette.hidden) closePalette(false);
    if (el.help.hidden) lastFocusBeforeOverlay = document.activeElement;
    buildHelp();
    el.help.hidden = false;
    el.helpClose.focus();
  }

  function closeHelp(restore) {
    if (el.help.hidden) return;
    el.help.hidden = true;
    if (restore !== false) restoreFocus();
  }

  el.helpClose.addEventListener("click", function () {
    closeHelp(true);
  });
  el.help.addEventListener("mousedown", function (event) {
    if (event.target === el.help) closeHelp(true);
  });

  // --------------------------------------------------------- find in terminal
  var findMatches = [];
  var findIndex = -1;

  function bufferLines(term) {
    var lines = [];
    var buffer = term.buffer && term.buffer.active;
    if (!buffer) return lines;
    for (var i = 0; i < buffer.length; i += 1) {
      var line = buffer.getLine(i);
      lines.push(line ? line.translateToString(true) : "");
    }
    return lines;
  }

  function showMatch(session) {
    var term = session.term;
    if (!term) return;
    if (findIndex < 0 || !findMatches.length) {
      term.clearSelection();
      el.findCount.textContent = el.findInput.value ? t('findNone') : "";
      return;
    }
    var m = findMatches[findIndex];
    term.select(m.col, m.line, m.length);
    term.scrollToLine(Math.max(0, m.line - Math.floor(term.rows / 2)));
    el.findCount.textContent = findIndex + 1 + "/" + findMatches.length;
  }

  function runFind(direction) {
    var session = activeSession();
    if (!session || !session.term) return;
    if (!el.findInput.value) {
      findMatches = [];
      findIndex = -1;
      session.term.clearSelection();
      el.findCount.textContent = "";
      return;
    }
    findMatches = Interaction.findInLines(bufferLines(session.term), el.findInput.value);
    if (direction === 0) findIndex = findMatches.length ? 0 : -1;
    else findIndex = Interaction.nextMatchIndex(findIndex, findMatches.length, direction);
    showMatch(session);
  }

  function openFind() {
    var session = activeSession();
    if (!session || !session.term) return;
    var selected = session.term.hasSelection() ? session.term.getSelection() : "";
    if (selected && selected.length <= 80 && selected.indexOf("\n") === -1) {
      el.findInput.value = selected;
    }
    el.findbar.hidden = false;
    el.findInput.focus();
    el.findInput.select();
    runFind(0);
  }

  function closeFind(refocus) {
    if (el.findbar.hidden) return;
    el.findbar.hidden = true;
    var session = activeSession();
    if (session && session.term) session.term.clearSelection();
    el.findCount.textContent = "";
    findMatches = [];
    findIndex = -1;
    if (refocus) focusTerminal();
  }

  el.findInput.addEventListener("input", function () {
    runFind(0);
  });
  el.findInput.addEventListener("keydown", function (event) {
    if (event.key === "Enter") {
      event.preventDefault();
      runFind(event.shiftKey ? -1 : 1);
    } else if (event.key === "Escape") {
      event.preventDefault();
      closeFind(true);
    }
  });
  el.findNext.addEventListener("click", function () {
    runFind(1);
  });
  el.findPrev.addEventListener("click", function () {
    runFind(-1);
  });
  el.findClose.addEventListener("click", function () {
    closeFind(true);
  });

  // --------------------------------------------------------------- font size
  function changeFont(delta, reset) {
    if (reset) {
      fontOverride = null;
      hostRemove(PREF_FONT);
    } else {
      fontOverride = Interaction.clampFontSize(termFontSize(), delta);
      hostSet(PREF_FONT, fontOverride);
    }
    for (var i = 0; i < sessions.length; i += 1) {
      applyTermOptions(sessions[i]);
      scheduleFit(sessions[i]);
    }
    announce(t('liveFont', { size: termFontSize() }));
  }

  // ---------------------------------------------------------------- shortcuts
  function visualOrder() {
    return sessionsOf("user").concat(sessionsOf("worker"));
  }

  function runShortcut(action) {
    if (action === "palette") {
      openPalette();
    } else if (action === "find") {
      openFind();
    } else if (action === "newSession") {
      createUserTab();
    } else if (action === "nextSession" || action === "prevSession") {
      var order = visualOrder();
      if (!order.length) return;
      var index = order.indexOf(activeSession());
      var next = Interaction.nextMatchIndex(index, order.length, action === "nextSession" ? 1 : -1);
      userInteracted = true;
      openSession(order[next].key);
    } else if (action === "fontUp") {
      changeFont(1);
    } else if (action === "fontDown") {
      changeFont(-1);
    } else if (action === "fontReset") {
      changeFont(0, true);
    }
  }

  // Only the combinations listed in interaction.js are ever intercepted; every
  // other key, including Ctrl+C/D/R/W and Alt combinations, reaches the PTY.
  document.addEventListener(
    "keydown",
    function (event) {
      if (overlayOpen()) {
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          if (!el.palette.hidden) closePalette(true);
          else closeHelp(true);
        } else if (event.key === "Tab") {
          event.preventDefault();
          if (!el.palette.hidden) el.paletteInput.focus();
          else el.helpClose.focus();
        } else if (Interaction.matchShortcut(event, isMac) === "palette" && !el.palette.hidden) {
          event.preventDefault();
          closePalette(true);
        }
        return;
      }
      var action = Interaction.matchShortcut(event, isMac);
      if (action) {
        event.preventDefault();
        runShortcut(action);
        return;
      }
      if (Interaction.isHelpKey(event, typingTarget(event))) {
        event.preventDefault();
        openHelp();
      }
    },
    true
  );

  // ----------------------------------------------------------- host settings
  // `view` is the validated XgrassTheme snapshot (locale, theme, palette,
  // fontSize, colorScheme). theme.js already updated <html>; this re-themes
  // xterm and re-renders every localized string.
  function applyHostSettings(view) {
    if (!view || typeof view !== "object") return;
    hostSettings = view;
    applyStaticCopy();
    for (var i = 0; i < sessions.length; i += 1) {
      var session = sessions[i];
      applyTermOptions(session);
      session.paneEl.setAttribute("aria-label", displayName(session));
      if (session.sizeNoticeEl && !session.sizeNoticeEl.hidden) {
        session.sizeNoticeEl.textContent = t('sizeTooSmall');
      }
      scheduleFit(session);
    }
    if (!el.palette.hidden) {
      paletteAll = buildCommands();
      filterPalette();
    }
    if (!el.help.hidden) buildHelp();
    render();
  }

  function applyFontToSessions() {
    for (var i = 0; i < sessions.length; i += 1) {
      applyTermOptions(sessions[i]);
      scheduleFit(sessions[i]);
    }
  }

  // Read the host-persisted preferences into the UI. The first render uses the
  // defaults; once the host state is ready only values that differ are applied.
  function applyHostPrefs() {
    var size = Interaction.normalizeFontSize(hostGet(PREF_FONT, null));
    var open = Interaction.normalizeTimelineOpen(hostGet(PREF_TIMELINE, null));
    var fontChanged = size !== fontOverride;
    fontOverride = size;
    if (open !== timelineOpen) applyTimelineOpen(open);
    if (fontChanged) applyFontToSessions();
    render();
  }

  // Renames of sessions that no longer exist are dropped so the host key budget
  // (128) is never exhausted. Only after a successful session list.
  function pruneAliases() {
    if (!HostState || !HostState.isLoaded() || listState !== "ready" || !sessions.length) return;
    var live = {};
    for (var i = 0; i < sessions.length; i += 1) {
      var hostKey = Interaction.aliasHostKey(sessions[i].key);
      if (hostKey) live[hostKey] = true;
    }
    var stored = HostState.keys(Interaction.PREF_ALIAS_PREFIX);
    for (var j = 0; j < stored.length; j += 1) {
      if (!live[stored[j]]) HostState.remove(stored[j]);
    }
  }

  function connectHostState() {
    if (!HostState) return;
    HostState.start({ base: appRoot });
    HostState.onChange(function () { applyHostPrefs(); });
    HostState.onStatus(function (status) {
      prefsSaveFailed = status === "error";
      renderStatusbar();
    });
    // Registered before the ready handler so migrated values are already in the
    // mirror when the preferences are applied.
    HostState.migrateLegacy(Interaction.LEGACY_PREFS);
    HostState.ready.then(applyHostPrefs);
  }

  function connectHostSettings() {
    if (!Theme) return;
    applyHostSettings(Theme.get());
    Theme.onChange(function (view) {
      applyHostSettings(view);
    });
    // The terminal path helper already resolved the app root (including relay
    // node roots); theme.js fetches /host/settings and subscribes to
    // /host/settings/events from it, and follows the OS scheme for theme=system.
    if (appRoot) Theme.start({ base: appRoot });
  }

  // ------------------------------------------------------------ chrome wiring
  el.btnNew.addEventListener("click", createUserTab);
  el.btnPalette.addEventListener("click", openPalette);
  el.btnFind.addEventListener("click", openFind);
  el.btnHelp.addEventListener("click", openHelp);
  el.btnFontUp.addEventListener("click", function () {
    changeFont(1);
  });
  el.btnFontDown.addEventListener("click", function () {
    changeFont(-1);
  });
  el.btnReconnectTop.addEventListener("click", reconnectActive);
  el.btnReconnect.addEventListener("click", reconnectActive);
  el.btnSwitch.addEventListener("click", function () {
    setSidebarOpen(el.app.dataset.sidebar !== "open");
  });
  el.scrim.addEventListener("click", function () {
    setSidebarOpen(false);
  });
  el.panes.addEventListener("mousedown", function () {
    window.setTimeout(focusTerminal, 0);
  });

  var visualViewport = window.visualViewport || null;

  function onViewportResize() {
    if (!isNarrow()) {
      el.app.dataset.sidebar = "closed";
      el.btnSwitch.setAttribute("aria-expanded", "false");
    }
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
      visualViewport.removeEventListener("resize", scheduleActiveFit);
      visualViewport.removeEventListener("scroll", scheduleActiveFit);
    }
    document.removeEventListener("visibilitychange", onVisibilityChange);
  }

  window.addEventListener("resize", onViewportResize);
  window.addEventListener("orientationchange", onViewportResize);
  if (visualViewport) {
    visualViewport.addEventListener("resize", scheduleActiveFit);
    visualViewport.addEventListener("scroll", scheduleActiveFit);
  }
  document.addEventListener("visibilitychange", onVisibilityChange);
  window.addEventListener("pagehide", removeViewportListeners);

  window.addEventListener("beforeunload", function () {
    removeViewportListeners();
    if (refreshTimer) {
      window.clearTimeout(refreshTimer);
      refreshTimer = null;
    }
    if (highlightTimer) window.clearTimeout(highlightTimer);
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
    if (activitySource) {
      try {
        activitySource.close();
      } catch (error) {
        // ignore
      }
    }
  });

  // --------------------------------------------------------------------- init
  el.timeline.dataset.open = timelineOpen ? "true" : "false";
  el.timelineToggle.setAttribute("aria-expanded", timelineOpen ? "true" : "false");
  applyStaticCopy();
  render();
  if (appRoot) {
    connectHostState();
    connectActivity();
    connectHostSettings();
    refreshSessions();
  } else {
    listState = "failed";
    render();
  }
})();

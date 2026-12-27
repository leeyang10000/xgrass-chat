(function (root, factory) {
  var api = factory();
  if (typeof module === "object" && module.exports) {
    module.exports = api;
  }
  root.XgrassTerminalInteraction = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  // Pure interaction helpers for the Terminal shell: the shortcut allow-list,
  // fuzzy matching for the command palette, in-terminal find, font size, small
  // session-label helpers and ANSI contrast enforcement.

  // ---------------------------------------------------------------- shortcuts

  function isMacPlatform(platform) {
    return /mac|iphone|ipad/i.test(String(platform || ""));
  }

  // Only these combinations are ever intercepted while the terminal has focus.
  // Everything else (Ctrl+C, Ctrl+W, Ctrl+R, Alt+*, plain keys...) belongs to
  // the shell. On macOS the modifier is Cmd, so Ctrl+K/F stay readline keys.
  function matchShortcut(event, mac) {
    if (!event || typeof event.key !== "string") return null;
    if (event.altKey) return null;
    var key = event.key;
    if (event.ctrlKey && !event.metaKey && key === "Tab") {
      return event.shiftKey ? "prevSession" : "nextSession";
    }
    var mod = mac ? !!event.metaKey && !event.ctrlKey : !!event.ctrlKey && !event.metaKey;
    if (!mod) return null;
    var lower = key.toLowerCase();
    var shift = !!event.shiftKey;
    if (lower === "k" && !shift) return "palette";
    if (lower === "f" && !shift) return "find";
    if (key === "+" || key === "=") return "fontUp";
    if (key === "-" || key === "_") return "fontDown";
    if (key === "0" && !shift) return "fontReset";
    if (lower === "t" && shift) return "newSession";
    return null;
  }

  // `?` opens the shortcut sheet, but never while typing into the terminal or a
  // text field.
  function isHelpKey(event, typingTarget) {
    if (!event || typingTarget) return false;
    if (event.ctrlKey || event.metaKey || event.altKey) return false;
    return event.key === "?";
  }

  var SHORTCUTS = [
    { action: "palette", mac: "⌘K", other: "Ctrl+K" },
    { action: "find", mac: "⌘F", other: "Ctrl+F" },
    { action: "newSession", mac: "⇧⌘T", other: "Ctrl+Shift+T" },
    { action: "nextSession", mac: "Ctrl+Tab", other: "Ctrl+Tab" },
    { action: "prevSession", mac: "Ctrl+Shift+Tab", other: "Ctrl+Shift+Tab" },
    { action: "fontUp", mac: "⌘+", other: "Ctrl++" },
    { action: "fontDown", mac: "⌘−", other: "Ctrl+−" },
    { action: "fontReset", mac: "⌘0", other: "Ctrl+0" },
    { action: "help", mac: "?", other: "?" },
  ];

  // ------------------------------------------------------------------- fuzzy

  // Subsequence match. Returns -1 when `query` is not a subsequence of `text`,
  // otherwise a score where larger is better. Empty query matches everything.
  function fuzzyScore(query, text) {
    var q = String(query || "").toLowerCase().replace(/\s+/g, "");
    var t = String(text || "").toLowerCase();
    if (!q) return 0;
    var from = 0;
    var score = 0;
    var last = -2;
    for (var i = 0; i < q.length; i += 1) {
      var at = t.indexOf(q.charAt(i), from);
      if (at < 0) return -1;
      score += 1;
      if (at === last + 1) score += 3;
      if (at === 0 || /[\s\-_·\/:]/.test(t.charAt(at - 1))) score += 2;
      last = at;
      from = at + 1;
    }
    return score - Math.min(t.length - q.length, 20) * 0.01;
  }

  function fuzzyFilter(items, query, getText) {
    var text = typeof getText === "function" ? getText : String;
    var scored = [];
    for (var i = 0; i < items.length; i += 1) {
      var score = fuzzyScore(query, text(items[i]));
      if (score >= 0) scored.push({ item: items[i], score: score, index: i });
    }
    scored.sort(function (a, b) {
      return b.score - a.score || a.index - b.index;
    });
    return scored.map(function (entry) {
      return entry.item;
    });
  }

  // --------------------------------------------------------------- font size

  var FONT_MIN = 9;
  var FONT_MAX = 28;

  function clampFontSize(current, delta) {
    var base = typeof current === "number" && isFinite(current) ? current : 13;
    var step = typeof delta === "number" && isFinite(delta) ? delta : 0;
    return Math.max(FONT_MIN, Math.min(FONT_MAX, Math.round(base + step)));
  }

  // ------------------------------------------------------------ find in text

  // `lines` are plain strings (one per buffer row). Matches never span rows.
  function findInLines(lines, query, options) {
    var out = [];
    var needle = String(query || "");
    if (!needle || !Array.isArray(lines)) return out;
    var cap = options && options.max > 0 ? options.max : 1000;
    var sensitive = !!(options && options.caseSensitive);
    var wanted = sensitive ? needle : needle.toLowerCase();
    for (var row = 0; row < lines.length && out.length < cap; row += 1) {
      var line = String(lines[row] || "");
      var hay = sensitive ? line : line.toLowerCase();
      var from = 0;
      while (out.length < cap) {
        var col = hay.indexOf(wanted, from);
        if (col < 0) break;
        out.push({ line: row, col: col, length: wanted.length });
        from = col + wanted.length;
      }
    }
    return out;
  }

  // direction: 1 = next, -1 = previous. Wraps around. -1 when there are none.
  function nextMatchIndex(current, count, direction) {
    if (!(count > 0)) return -1;
    var dir = direction < 0 ? -1 : 1;
    if (typeof current !== "number" || current < 0 || current >= count) {
      return dir > 0 ? 0 : count - 1;
    }
    return (current + dir + count) % count;
  }

  // --------------------------------------------------------- session labels

  // Last path segment of a cwd for the sidebar row. Never invents a value.
  function cwdTail(cwd) {
    if (typeof cwd !== "string") return "";
    var path = cwd.trim().replace(/\\/g, "/");
    if (!path) return "";
    var stripped = path.replace(/\/+$/, "");
    if (!stripped) return "/";
    var parts = stripped.split("/");
    return parts[parts.length - 1] || "";
  }

  // Local display alias only: the gateway has no rename endpoint, so a rename
  // never reaches the PTY session or a worker.
  function normalizeAlias(value) {
    if (typeof value !== "string") return null;
    var text = value.replace(/\s+/g, " ").trim();
    if (!text) return null;
    var chars = Array.from(text);
    return chars.length > 40 ? chars.slice(0, 40).join("") : text;
  }

  // ------------------------------------------- host-persisted preferences
  // Durable preferences live in the host app state (hoststate.js), never in
  // localStorage. Host keys: terminal.fontSize (number), terminal.timelineOpen
  // (boolean) and one terminal.alias.<owner>.<sessionId> string per renamed
  // session (one key each so concurrent renames never overwrite each other and
  // no value approaches the 4 KiB limit).
  var PREF_FONT = "terminal.fontSize";
  var PREF_TIMELINE = "terminal.timelineOpen";
  var PREF_ALIAS_PREFIX = "terminal.alias.";
  var MAX_LEGACY_ALIASES = 64;

  function normalizeFontSize(value) {
    var size = typeof value === "string" ? parseInt(value, 10) : value;
    if (typeof size !== "number" || !isFinite(size) || Math.floor(size) !== size) return null;
    return size >= FONT_MIN && size <= FONT_MAX ? size : null;
  }

  // Open unless the stored value says otherwise.
  function normalizeTimelineOpen(value) {
    return !(value === false || value === "0");
  }

  // "user:abc" -> "terminal.alias.user.abc"; null when it cannot be a host key.
  function aliasHostKey(sessionKey) {
    if (typeof sessionKey !== "string") return null;
    var cut = sessionKey.indexOf(":");
    if (cut < 1) return null;
    var owner = sessionKey.slice(0, cut);
    var id = sessionKey.slice(cut + 1);
    if (!id || (owner !== "user" && owner !== "worker")) return null;
    var key = PREF_ALIAS_PREFIX + owner + "." + id;
    return /^[A-Za-z0-9._-]{1,64}$/.test(key) ? key : null;
  }

  // Legacy localStorage "xgrass.terminal.aliases" JSON ({sessionKey: alias})
  // -> { hostKey: alias }. Only the newest MAX_LEGACY_ALIASES are kept so the
  // host key budget (128) is never exhausted by stale sessions.
  function parseLegacyAliases(raw) {
    var out = {};
    var parsed;
    try {
      parsed = JSON.parse(raw);
    } catch (error) {
      return out;
    }
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return out;
    Object.keys(parsed).slice(-MAX_LEGACY_ALIASES).forEach(function (sessionKey) {
      var hostKey = aliasHostKey(sessionKey);
      var alias = normalizeAlias(parsed[sessionKey]);
      if (hostKey && alias) out[hostKey] = alias;
    });
    return out;
  }

  function parseLegacyFontSize(raw) {
    var size = normalizeFontSize(raw);
    return size === null ? undefined : size;
  }

  function parseLegacyTimelineOpen(raw) {
    return raw === "0" ? false : raw === "1" ? true : undefined;
  }

  // localKey -> how XgrassHostState.migrateLegacy moves it to the host.
  var LEGACY_PREFS = {
    "xgrass.terminal.fontSize": { key: PREF_FONT, transform: parseLegacyFontSize },
    "xgrass.terminal.timelineOpen": { key: PREF_TIMELINE, transform: parseLegacyTimelineOpen },
    "xgrass.terminal.aliases": { expand: parseLegacyAliases },
  };

  // ------------------------------------------------------------------- ANSI

  var ANSI_KEYS = [
    "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
    "brightBlack", "brightRed", "brightGreen", "brightYellow",
    "brightBlue", "brightMagenta", "brightCyan", "brightWhite",
  ];

  // Starting points only. buildAnsiPalette() nudges each colour until it
  // reaches the requested contrast against the live terminal background, so
  // every host palette in light and dark stays readable.
  var ANSI_LIGHT = {
    black: "#5c6670", red: "#c73a3a", green: "#2f8a46", yellow: "#a66a00",
    blue: "#2f6fb0", magenta: "#9b4a9f", cyan: "#1d7f8f", white: "#7a828c",
    brightBlack: "#7c8794", brightRed: "#e05a5a", brightGreen: "#47a862",
    brightYellow: "#c58a1a", brightBlue: "#4b8bd0", brightMagenta: "#b968bd",
    brightCyan: "#36a0b1", brightWhite: "#a3abb5",
  };
  var ANSI_DARK = {
    black: "#484f58", red: "#ff7b72", green: "#3fb950", yellow: "#d29922",
    blue: "#58a6ff", magenta: "#bc8cff", cyan: "#39c5cf", white: "#b1bac4",
    brightBlack: "#6e7681", brightRed: "#ffa198", brightGreen: "#56d364",
    brightYellow: "#e3b341", brightBlue: "#79c0ff", brightMagenta: "#d2a8ff",
    brightCyan: "#56d4dd", brightWhite: "#ffffff",
  };

  function parseColor(value) {
    if (typeof value !== "string") return null;
    var text = value.trim();
    var hex = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(text);
    if (hex) {
      var d = hex[1];
      if (d.length === 3) d = d.charAt(0) + d.charAt(0) + d.charAt(1) + d.charAt(1) + d.charAt(2) + d.charAt(2);
      return {
        r: parseInt(d.slice(0, 2), 16),
        g: parseInt(d.slice(2, 4), 16),
        b: parseInt(d.slice(4, 6), 16),
      };
    }
    var rgb = /^rgba?\(\s*(\d+(?:\.\d+)?)[\s,]+(\d+(?:\.\d+)?)[\s,]+(\d+(?:\.\d+)?)/i.exec(text);
    if (rgb) {
      return {
        r: Math.min(255, Math.round(Number(rgb[1]))),
        g: Math.min(255, Math.round(Number(rgb[2]))),
        b: Math.min(255, Math.round(Number(rgb[3]))),
      };
    }
    return null;
  }

  function channel(v) {
    var s = v / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  }

  function luminance(color) {
    return 0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b);
  }

  function contrastRatio(a, b) {
    var ca = typeof a === "string" ? parseColor(a) : a;
    var cb = typeof b === "string" ? parseColor(b) : b;
    if (!ca || !cb) return null;
    var la = luminance(ca);
    var lb = luminance(cb);
    return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
  }

  function toHex(color) {
    function part(n) {
      var s = Math.max(0, Math.min(255, Math.round(n))).toString(16);
      return s.length === 1 ? "0" + s : s;
    }
    return "#" + part(color.r) + part(color.g) + part(color.b);
  }

  function mix(from, to, t) {
    return {
      r: Math.round(from.r + (to.r - from.r) * t),
      g: Math.round(from.g + (to.g - from.g) * t),
      b: Math.round(from.b + (to.b - from.b) * t),
    };
  }

  // Returns `fg` unchanged when it already reaches `min` against `bg`, else the
  // nearest mix of `fg` towards black/white (whichever contrasts more with the
  // background) that does. Unparseable input is returned untouched.
  function ensureContrast(fg, bg, min) {
    var f = parseColor(fg);
    var b = parseColor(bg);
    var want = typeof min === "number" ? min : 4.5;
    if (!f || !b) return fg;
    if (contrastRatio(f, b) >= want) return toHex(f);
    var white = { r: 255, g: 255, b: 255 };
    var black = { r: 0, g: 0, b: 0 };
    var target = contrastRatio(white, b) >= contrastRatio(black, b) ? white : black;
    for (var t = 0.02; t < 1; t += 0.02) {
      var candidate = mix(f, target, t);
      var hex = toHex(candidate);
      if (contrastRatio(hex, b) >= want) return hex;
    }
    return toHex(target);
  }

  function buildAnsiPalette(dark, bg, min) {
    var base = dark ? ANSI_DARK : ANSI_LIGHT;
    var out = {};
    for (var i = 0; i < ANSI_KEYS.length; i += 1) {
      out[ANSI_KEYS[i]] = ensureContrast(base[ANSI_KEYS[i]], bg, min);
    }
    return out;
  }

  return {
    isMacPlatform: isMacPlatform,
    matchShortcut: matchShortcut,
    isHelpKey: isHelpKey,
    SHORTCUTS: SHORTCUTS,
    fuzzyScore: fuzzyScore,
    fuzzyFilter: fuzzyFilter,
    FONT_MIN: FONT_MIN,
    FONT_MAX: FONT_MAX,
    clampFontSize: clampFontSize,
    findInLines: findInLines,
    nextMatchIndex: nextMatchIndex,
    cwdTail: cwdTail,
    normalizeAlias: normalizeAlias,
    PREF_FONT: PREF_FONT,
    PREF_TIMELINE: PREF_TIMELINE,
    PREF_ALIAS_PREFIX: PREF_ALIAS_PREFIX,
    normalizeFontSize: normalizeFontSize,
    normalizeTimelineOpen: normalizeTimelineOpen,
    aliasHostKey: aliasHostKey,
    parseLegacyAliases: parseLegacyAliases,
    LEGACY_PREFS: LEGACY_PREFS,
    ANSI_KEYS: ANSI_KEYS,
    ANSI_LIGHT: ANSI_LIGHT,
    ANSI_DARK: ANSI_DARK,
    parseColor: parseColor,
    contrastRatio: contrastRatio,
    ensureContrast: ensureContrast,
    buildAnsiPalette: buildAnsiPalette,
  };
});

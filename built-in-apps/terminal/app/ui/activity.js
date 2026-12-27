(function (root, factory) {
  var api = factory();
  if (typeof module === "object" && module.exports) {
    module.exports = api;
  }
  root.XgrassTerminalActivity = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  // Pure logic for the Terminal "activity timeline": worker activity events ->
  // normalized entries -> merged per callId -> grouped per session -> bounded.
  //
  // Privacy boundary: only the whitelisted metadata fields below are ever kept
  // (the host already strips everything else). Terminal text, written input and
  // owner=user sessions never pass through here, and events that do not come
  // from a worker are dropped.

  var DEFAULT_LIMIT = 200;
  var MAX_LIMIT = 1000;
  var SEEN_LIMIT = 512;
  var PHASES = { started: 0, succeeded: 1, failed: 1, cancelled: 1 };
  var SESSION_ID_RE = /^[A-Za-z0-9_-]{1,128}$/;
  var CODE_RE = /^[A-Za-z0-9_-]{1,64}$/;

  function isCount(value) {
    return typeof value === "number" && isFinite(value) && value >= 0 && Math.floor(value) === value;
  }

  function sanitizeDetail(raw) {
    var out = {};
    if (!raw || typeof raw !== "object") return out;
    if (typeof raw.sessionId === "string" && SESSION_ID_RE.test(raw.sessionId)) {
      out.sessionId = raw.sessionId;
    }
    if (typeof raw.submitted === "boolean") out.submitted = raw.submitted;
    if (typeof raw.truncated === "boolean") out.truncated = raw.truncated;
    if (typeof raw.alive === "boolean") out.alive = raw.alive;
    if (isCount(raw.lineBegin)) out.lineBegin = raw.lineBegin;
    if (isCount(raw.lineEnd)) out.lineEnd = raw.lineEnd;
    if (isCount(raw.totalLines)) out.totalLines = raw.totalLines;
    if (typeof raw.code === "string" && CODE_RE.test(raw.code)) out.code = raw.code;
    return out;
  }

  // Returns null for anything that is not a well-formed worker event.
  function normalizeEvent(raw) {
    if (!raw || typeof raw !== "object") return null;
    if (raw.source !== undefined && raw.source !== "worker") return null;
    if (typeof raw.phase !== "string" || !Object.prototype.hasOwnProperty.call(PHASES, raw.phase)) {
      return null;
    }
    var tool = typeof raw.tool === "string" ? raw.tool.slice(0, 64) : "";
    if (!tool) return null;
    return {
      callId: typeof raw.callId === "string" && raw.callId ? raw.callId : null,
      tool: tool,
      phase: raw.phase,
      ts: typeof raw.ts === "number" && isFinite(raw.ts) ? raw.ts : 0,
      detail: sanitizeDetail(raw.detail),
    };
  }

  function rank(phase) {
    return PHASES[phase] === undefined ? 1 : PHASES[phase];
  }

  function cloneEntry(entry) {
    var detail = {};
    for (var key in entry.detail) {
      if (Object.prototype.hasOwnProperty.call(entry.detail, key)) detail[key] = entry.detail[key];
    }
    return {
      key: entry.key,
      callId: entry.callId,
      tool: entry.tool,
      phase: entry.phase,
      ts: entry.ts,
      startedTs: entry.startedTs,
      sessionId: entry.sessionId,
      detail: detail,
      serial: entry.serial,
    };
  }

  function clampLimit(value) {
    var n = Math.floor(Number(value));
    if (!isFinite(n) || n < 1) return DEFAULT_LIMIT;
    return Math.min(n, MAX_LIMIT);
  }

  function createTimeline(options) {
    var limit = clampLimit(options && options.limit !== undefined ? options.limit : DEFAULT_LIMIT);
    var list = [];
    var byKey = {};
    var seen = {};
    var seenCount = 0;
    var anon = 0;
    var serial = 0;

    function remember(id) {
      if (!id) return false;
      if (seen[id]) return true;
      seen[id] = true;
      seenCount += 1;
      if (seenCount > SEEN_LIMIT) {
        seen = {};
        seen[id] = true;
        seenCount = 1;
      }
      return false;
    }

    // Oldest finished entries go first; a still-running call is only evicted
    // when nothing else is left to drop.
    function trim() {
      while (list.length > limit) {
        var drop = -1;
        for (var i = 0; i < list.length; i += 1) {
          if (list[i].phase !== "started") {
            drop = i;
            break;
          }
        }
        if (drop === -1) drop = 0;
        delete byKey[list[drop].key];
        list.splice(drop, 1);
      }
    }

    function ingest(raw, eventId) {
      if (eventId && remember(String(eventId))) {
        return { changed: false, isNew: false, duplicate: true, entry: null };
      }
      var event = normalizeEvent(raw);
      if (!event) return { changed: false, isNew: false, duplicate: false, entry: null };
      var key = event.callId || "anon-" + (anon += 1);
      var existing = byKey[key];
      if (existing) {
        if (rank(event.phase) < rank(existing.phase)) {
          return { changed: false, isNew: false, duplicate: false, entry: cloneEntry(existing) };
        }
        if (event.phase === existing.phase && event.ts <= existing.ts) {
          return { changed: false, isNew: false, duplicate: false, entry: cloneEntry(existing) };
        }
        existing.phase = event.phase;
        existing.ts = event.ts || existing.ts;
        for (var name in event.detail) {
          if (Object.prototype.hasOwnProperty.call(event.detail, name)) {
            existing.detail[name] = event.detail[name];
          }
        }
        if (existing.detail.sessionId) existing.sessionId = existing.detail.sessionId;
        return { changed: true, isNew: false, duplicate: false, entry: cloneEntry(existing) };
      }
      var entry = {
        key: key,
        callId: event.callId,
        tool: event.tool,
        phase: event.phase,
        ts: event.ts,
        startedTs: event.phase === "started" ? event.ts : 0,
        sessionId: event.detail.sessionId || "",
        detail: event.detail,
        serial: (serial += 1),
      };
      list.push(entry);
      byKey[key] = entry;
      trim();
      return { changed: true, isNew: true, duplicate: false, entry: byKey[key] ? cloneEntry(entry) : null };
    }

    return {
      ingest: ingest,
      // Chronological (oldest first).
      entries: function () {
        return list.map(cloneEntry);
      },
      forSession: function (sessionId) {
        return list
          .filter(function (entry) {
            return entry.sessionId === sessionId;
          })
          .map(cloneEntry);
      },
      bySession: function () {
        var groups = {};
        for (var i = 0; i < list.length; i += 1) {
          var id = list[i].sessionId || "";
          if (!groups[id]) groups[id] = [];
          groups[id].push(cloneEntry(list[i]));
        }
        return groups;
      },
      counts: function () {
        var active = 0;
        var failed = 0;
        for (var i = 0; i < list.length; i += 1) {
          if (list[i].phase === "started") active += 1;
          else if (list[i].phase === "failed") failed += 1;
        }
        return { total: list.length, active: active, failed: failed };
      },
      clear: function () {
        list = [];
        byKey = {};
      },
      limit: limit,
    };
  }

  function toolLabel(tool, zh) {
    var labels = {
      create: zh ? "创建" : "create",
      write: zh ? "写入" : "write",
      read: zh ? "读取" : "read",
      close: zh ? "关闭" : "close",
      list: zh ? "列表" : "list",
    };
    return labels[tool] || tool;
  }

  function rangeText(detail, zh) {
    var d = detail || {};
    if (!isCount(d.lineBegin) || !isCount(d.lineEnd) || !isCount(d.totalLines)) {
      return zh ? "行范围未知" : "line range unknown";
    }
    var base;
    if (d.lineEnd <= d.lineBegin) {
      base = zh
        ? "无输出（共 " + d.totalLines + " 行）"
        : "no output (" + d.totalLines + " lines total)";
    } else {
      // lineBegin is a 0-based start, lineEnd an inclusive 1-based end.
      var begin = d.lineBegin + 1;
      base = zh
        ? "第 " + begin + "–" + d.lineEnd + " 行 / 共 " + d.totalLines + " 行"
        : "Lines " + begin + "–" + d.lineEnd + " of " + d.totalLines;
    }
    if (d.truncated === true) return base + (zh ? " · 已截断" : " · truncated");
    if (d.truncated === undefined) return base + (zh ? " · 截断状态未知" : " · truncation unknown");
    return base;
  }

  function describe(entry, locale) {
    var zh = locale !== "en";
    var tool = entry.tool || "tool";
    var d = entry.detail || {};
    var action = "";
    var detail = "";
    var status;
    var running = {
      create: zh ? "正在创建 Agent 会话" : "Creating Agent session",
      write: zh ? "正在写入" : "Writing",
      read: zh ? "正在读取" : "Reading",
      close: zh ? "正在关闭 Agent 会话" : "Closing Agent session",
      list: zh ? "正在查询会话列表" : "Listing sessions",
    };
    var done = {
      create: zh ? "已创建 Agent 会话" : "Created Agent session",
      write: zh ? "已写入" : "Wrote input",
      read: zh ? "已读取" : "Read output",
      close: zh ? "已关闭 Agent 会话" : "Closed Agent session",
      list: zh ? "已查询会话列表" : "Listed sessions",
    };
    if (entry.phase === "started") {
      status = "running";
      action = running[tool] || (zh ? "正在执行 " : "Running ") + tool;
    } else if (entry.phase === "succeeded") {
      status = "ok";
      action = done[tool] || (zh ? "已执行 " : "Ran ") + tool;
      if (tool === "write") {
        if (d.submitted === true) detail = zh ? "已提交（按下 Enter）" : "submitted (Enter pressed)";
        else if (d.submitted === false) detail = zh ? "未提交（仅输入）" : "not submitted (typed only)";
        else detail = zh ? "提交状态未知" : "submit state unknown";
      } else if (tool === "read") {
        detail = rangeText(d, zh);
      }
    } else if (entry.phase === "failed") {
      status = "failed";
      action = (zh ? "失败 · " : "Failed · ") + toolLabel(tool, zh);
      detail = d.code || (zh ? "未知错误" : "unknown error");
    } else {
      status = "cancelled";
      action = (zh ? "已取消 · " : "Cancelled · ") + toolLabel(tool, zh);
    }
    return {
      tool: tool,
      status: status,
      action: action,
      detail: detail,
      sessionId: entry.sessionId || "",
      text: detail ? action + " · " + detail : action,
    };
  }

  return {
    DEFAULT_LIMIT: DEFAULT_LIMIT,
    MAX_LIMIT: MAX_LIMIT,
    normalizeEvent: normalizeEvent,
    sanitizeDetail: sanitizeDetail,
    createTimeline: createTimeline,
    describe: describe,
    rangeText: rangeText,
    toolLabel: toolLabel,
  };
});

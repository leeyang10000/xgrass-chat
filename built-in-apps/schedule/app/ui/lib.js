(function (root, factory) {
  var api = factory();
  if (typeof module === "object" && module.exports) module.exports = api;
  root.ScheduleLib = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  var WEEKDAY_CODES = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];

  // ------------------------------------------------------------- transport

  function parseAccessHash(hash, key) {
    var raw = String(hash || "").replace(/^#/, "");
    if (!raw) return "";
    var parts = raw.split("&");
    for (var i = 0; i < parts.length; i += 1) {
      var part = parts[i];
      var eq = part.indexOf("=");
      var name = eq === -1 ? part : part.slice(0, eq);
      var value = eq === -1 ? "" : part.slice(eq + 1);
      try {
        name = decodeURIComponent(name);
        value = decodeURIComponent(value);
      } catch (error) {
        /* keep raw */
      }
      if (name === key) return value;
    }
    return "";
  }

  function buildQuery(params) {
    var pairs = [];
    Object.keys(params || {}).forEach(function (key) {
      var value = params[key];
      if (value === undefined || value === null || value === "") return;
      pairs.push(encodeURIComponent(key) + "=" + encodeURIComponent(String(value)));
    });
    return pairs.length ? "?" + pairs.join("&") : "";
  }

  function errorMessage(error) {
    if (!error) return "Unknown error";
    if (typeof error === "string") return error;
    if (error.code && error.message) return error.code + ": " + error.message;
    return error.message || String(error);
  }

  function appRootFromPath(pathname) {
    var path = String(pathname || "");
    var marker = path.indexOf("/ui/");
    if (marker !== -1) return path.slice(0, marker);
    var slash = path.lastIndexOf("/");
    return slash <= 0 ? "" : path.slice(0, slash);
  }

  function hostCapabilityBase(pathname, capability) {
    var root = appRootFromPath(pathname);
    var cap = String(capability || "").replace(/^\/+|\/+$/g, "");
    if (!cap) return root;
    return root + "/" + cap;
  }

  function hostFocusPath(pathname) {
    return appRootFromPath(pathname) + "/focus";
  }

  function createSseParser(onEvent) {
    var buffer = "";
    var eventName = "";
    var dataLines = [];

    function dispatch() {
      if (eventName || dataLines.length > 0) {
        onEvent({ event: eventName || "message", data: dataLines.join("\n") });
      }
      eventName = "";
      dataLines = [];
    }

    function processLine(line) {
      if (line === "") {
        dispatch();
        return;
      }
      if (line.charAt(0) === ":") return;
      var colon = line.indexOf(":");
      var field = colon === -1 ? line : line.slice(0, colon);
      var value = colon === -1 ? "" : line.slice(colon + 1);
      if (value.charAt(0) === " ") value = value.slice(1);
      if (field === "event") eventName = value;
      else if (field === "data") dataLines.push(value);
    }

    function drain(final) {
      var index = 0;
      while (index < buffer.length) {
        var cr = buffer.indexOf("\r", index);
        var lf = buffer.indexOf("\n", index);
        var end = -1;
        var skip = 0;
        if (cr !== -1 && (lf === -1 || cr < lf)) {
          if (cr === buffer.length - 1 && !final) break;
          end = cr;
          skip = buffer.charAt(cr + 1) === "\n" ? 2 : 1;
        } else if (lf !== -1) {
          end = lf;
          skip = 1;
        } else {
          break;
        }
        processLine(buffer.slice(index, end));
        index = end + skip;
      }
      buffer = buffer.slice(index);
      if (final) {
        if (buffer.length > 0) {
          processLine(buffer);
          buffer = "";
        }
        processLine("");
      }
    }

    return {
      push: function (chunk) {
        buffer += String(chunk == null ? "" : chunk);
        drain(false);
      },
      flush: function () {
        drain(true);
      }
    };
  }

  function truncateText(value, maxChars) {
    var text = String(value == null ? "" : value);
    var limit = maxChars > 0 ? maxChars : 40;
    var chars = Array.from(text);
    if (chars.length <= limit) return text;
    return chars.slice(0, Math.max(1, limit - 1)).join("") + "…";
  }

  // ------------------------------------------------------------ schedule model

  function normalizeRecords(raw) {
    var list = Array.isArray(raw) ? raw : (raw && Array.isArray(raw.schedules) ? raw.schedules : []);
    return list.filter(function (item) {
      return item && typeof item === "object" && typeof item.id === "string";
    });
  }

  /** Computed status: paused wins, then no next occurrence is ended. */
  function statusOf(record) {
    if (!record || typeof record !== "object") return "ended";
    if (record.paused === true) return "paused";
    if (record.nextAt === null || record.nextAt === undefined) return "ended";
    return "active";
  }

  /** Case-insensitive substring match over title and prompt. */
  function matchesQuery(record, query) {
    var needle = String(query == null ? "" : query).trim().toLowerCase();
    if (!needle) return true;
    if (!record || typeof record !== "object") return false;
    var title = String(record.title || "").toLowerCase();
    var prompt = String(record.prompt || "").toLowerCase();
    return title.indexOf(needle) !== -1 || prompt.indexOf(needle) !== -1;
  }

  function compareNextAt(left, right) {
    var a = left && left.nextAt != null ? Number(left.nextAt) : null;
    var b = right && right.nextAt != null ? Number(right.nextAt) : null;
    if (a === null && b === null) return 0;
    if (a === null) return 1;
    if (b === null) return -1;
    return a - b;
  }

  /** Filter by status tab + query, sorted by nextAt with nulls last. */
  function filterSchedules(records, statusFilter, query) {
    var list = Array.isArray(records) ? records : [];
    var filter = statusFilter || "active";
    var filtered = list.filter(function (record) {
      if (filter !== "all" && statusOf(record) !== filter) return false;
      return matchesQuery(record, query);
    });
    return filtered
      .map(function (record, index) { return { record: record, index: index }; })
      .sort(function (left, right) {
        return compareNextAt(left.record, right.record) || left.index - right.index;
      })
      .map(function (entry) { return entry.record; });
  }

  function countEnded(records) {
    return (Array.isArray(records) ? records : []).filter(function (record) {
      return statusOf(record) === "ended";
    }).length;
  }

  function countStatus(records) {
    var counts = { active: 0, paused: 0, ended: 0, all: 0 };
    (Array.isArray(records) ? records : []).forEach(function (record) {
      var status = statusOf(record);
      counts[status] += 1;
      counts.all += 1;
    });
    return counts;
  }

  // ------------------------------------------------------------ time helpers

  function pad2(value) {
    return String(value).padStart(2, "0");
  }

  function startInZone(timeZone, at) {
    var parts = new Intl.DateTimeFormat("en-US", {
      timeZone: timeZone || "UTC",
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      hourCycle: "h23"
    }).formatToParts(at);
    function field(type) {
      var found = "";
      for (var i = 0; i < parts.length; i += 1) {
        if (parts[i].type === type) { found = parts[i].value; break; }
      }
      return found;
    }
    return field("year").padStart(4, "0") + "-" + field("month") + "-" + field("day") +
      "T" + field("hour") + ":" + field("minute") + ":" + field("second");
  }

  function normalizeStart(value) {
    var text = String(value || "");
    if (/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/.test(text)) return text + ":00";
    if (/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}$/.test(text)) return text;
    return "1970-01-01T00:00:00";
  }

  function startWeekday(start) {
    var date = new Date(String(start).slice(0, 10) + "T00:00:00Z");
    var day = date.getUTCDay();
    return day === 0 ? 7 : day;
  }

  function defaultTiming(nowMs) {
    var now = typeof nowMs === "number" ? nowMs : Date.now();
    var date = new Date(now + 60 * 60 * 1000);
    var local = new Date(date.getTime() - date.getTimezoneOffset() * 60000);
    var start = local.toISOString().slice(0, 16) + ":00";
    var zone = "UTC";
    try { zone = Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC"; } catch (error) { zone = "UTC"; }
    return {
      frequency: "once",
      interval: "1",
      start: start,
      timeZone: zone,
      rrule: "",
      weekdays: [startWeekday(start)],
      monthDay: Number(start.slice(8, 10)),
      dailyTime: start.slice(11, 16)
    };
  }

  function ruleFields(rruleText) {
    var fields = {};
    var match = /^RRULE:(.+)$/m.exec(String(rruleText || "").replace(/\r\n/g, "\n"));
    if (!match) return fields;
    match[1].split(";").forEach(function (part) {
      var eq = part.indexOf("=");
      if (eq <= 0) return;
      fields[part.slice(0, eq).trim().toUpperCase()] = part.slice(eq + 1).trim();
    });
    return fields;
  }

  function onlyKeys(fields, allowed) {
    return Object.keys(fields).every(function (key) { return allowed.indexOf(key) !== -1; });
  }

  function parseStartLine(rruleText) {
    var text = String(rruleText || "").replace(/\r\n/g, "\n");
    var match = /^DTSTART(?:;TZID=([^:]+))?:(\d{4})(\d{2})(\d{2})T(\d{2})(\d{2})(\d{2})(Z?)/m.exec(text);
    if (!match) return null;
    return {
      zone: match[1] || (match[8] === "Z" ? "UTC" : ""),
      start: match[2] + "-" + match[3] + "-" + match[4] + "T" + match[5] + ":" + match[6] + ":" + match[7]
    };
  }

  function timingFromRecord(record) {
    var initial = defaultTiming();
    var rruleText = String(record && record.rrule || "");
    var parsedStart = parseStartLine(rruleText);
    var start = parsedStart ? parsedStart.start : initial.start;
    var timeZone = parsedStart && parsedStart.zone ? parsedStart.zone : initial.timeZone;
    var fields = ruleFields(rruleText);
    var freq = fields.FREQ || "";
    var interval = fields.INTERVAL || "1";
    var base = {
      frequency: "advanced",
      interval: interval,
      start: start,
      timeZone: timeZone,
      rrule: rruleText,
      weekdays: [startWeekday(start)],
      monthDay: Number(start.slice(8, 10)),
      dailyTime: fields.BYHOUR !== undefined
        ? pad2(Number(fields.BYHOUR)) + ":" + pad2(Number(fields.BYMINUTE !== undefined ? fields.BYMINUTE : 0))
        : start.slice(11, 16)
    };
    if (freq === "DAILY" && fields.COUNT === "1" && fields.BYDAY === undefined
      && fields.BYMONTHDAY === undefined && fields.BYSETPOS === undefined) {
      base.frequency = "once";
      return base;
    }
    if (freq === "MINUTELY" && onlyKeys(fields, ["FREQ", "INTERVAL"])) {
      base.frequency = "minutely";
      return base;
    }
    if (freq === "HOURLY" && onlyKeys(fields, ["FREQ", "INTERVAL"])) {
      base.frequency = "hourly";
      return base;
    }
    if (freq === "DAILY" && onlyKeys(fields, ["FREQ", "INTERVAL", "BYHOUR", "BYMINUTE"])) {
      base.frequency = "daily";
      base.dailyTime = fields.BYHOUR !== undefined
        ? pad2(Number(fields.BYHOUR)) + ":" + pad2(Number(fields.BYMINUTE !== undefined ? fields.BYMINUTE : 0))
        : start.slice(11, 16);
      return base;
    }
    if (freq === "WEEKLY" && fields.BYDAY && onlyKeys(fields, ["FREQ", "INTERVAL", "BYDAY"])) {
      var weekdays = fields.BYDAY.split(",").map(function (code) {
        return WEEKDAY_CODES.indexOf(code.trim().toUpperCase()) + 1;
      }).filter(function (day) { return day > 0; }).sort(function (a, b) { return a - b; });
      if (weekdays.length > 0) {
        base.frequency = "weekly";
        base.weekdays = weekdays;
        return base;
      }
    }
    if (freq === "MONTHLY" && fields.BYMONTHDAY
      && onlyKeys(fields, ["FREQ", "INTERVAL", "BYMONTHDAY", "BYSETPOS"])) {
      var parts = fields.BYMONTHDAY.split(",").map(function (value) { return Number(value.trim()); });
      var day = parts.filter(function (value) { return Number.isInteger(value) && value >= 1 && value <= 31; })[0];
      if (day !== undefined && parts.indexOf(-1) !== -1 && fields.BYSETPOS === "1") {
        base.frequency = "monthly";
        base.monthDay = day;
        return base;
      }
    }
    base.frequency = "advanced";
    base.rrule = rruleText;
    base.timeZone = timeZone;
    return base;
  }

  /** Select value: weekly with Mon-Fri renders as the weekdays preset. */
  function frequencyValue(draft) {
    if (!draft) return "once";
    if (draft.frequency === "weekly" && isWeekdays(draft.weekdays) && String(draft.interval) === "1") {
      return "weekdays";
    }
    return draft.frequency;
  }

  function isWeekdays(days) {
    var list = Array.isArray(days) ? days.slice().sort(function (a, b) { return a - b; }) : [];
    return list.length === 5 && list[0] === 1 && list[4] === 5 &&
      list[1] === 2 && list[2] === 3 && list[3] === 4;
  }

  function rruleFromDraft(draft, intervalFromNow) {
    if (draft.frequency === "advanced") return String(draft.rrule || "");
    var zone = draft.timeZone || "UTC";
    var anchor;
    if (intervalFromNow && (draft.frequency === "minutely" || draft.frequency === "hourly")) {
      anchor = startInZone(zone, Math.floor(Date.now() / 60000) * 60000);
    } else {
      anchor = normalizeStart(draft.start);
    }
    var time = draft.frequency === "daily"
      ? String(draft.dailyTime || anchor.slice(11, 16)).slice(0, 5) + ":00"
      : anchor.slice(11, 19);
    var startDigits = (anchor.slice(0, 10) + "T" + time).replace(/[-:]/g, "");
    var interval = String(Number(draft.interval) || 1);
    var rule;
    switch (draft.frequency) {
      case "once":
        rule = "FREQ=DAILY;COUNT=1";
        break;
      case "minutely":
        rule = "FREQ=MINUTELY;INTERVAL=" + interval;
        break;
      case "hourly":
        rule = "FREQ=HOURLY;INTERVAL=" + interval;
        break;
      case "daily":
        rule = "FREQ=DAILY;INTERVAL=" + interval +
          ";BYHOUR=" + Number(String(draft.dailyTime || "00:00").slice(0, 2)) +
          ";BYMINUTE=" + Number(String(draft.dailyTime || "00:00").slice(3, 5));
        break;
      case "weekdays":
        rule = "FREQ=WEEKLY;INTERVAL=1;BYDAY=MO,TU,WE,TH,FR";
        break;
      case "weekly": {
        var days = Array.isArray(draft.weekdays) ? draft.weekdays.slice().sort(function (a, b) { return a - b; }) : [];
        var codes = days.map(function (day) { return WEEKDAY_CODES[day - 1]; }).filter(Boolean);
        if (codes.length === 0) codes = [WEEKDAY_CODES[startWeekday(anchor) - 1]];
        rule = "FREQ=WEEKLY;INTERVAL=" + interval + ";BYDAY=" + codes.join(",");
        break;
      }
      case "monthly":
        rule = "FREQ=MONTHLY;INTERVAL=" + interval +
          ";BYMONTHDAY=" + Number(draft.monthDay || 1) + ",-1;BYSETPOS=1";
        break;
      default:
        rule = "FREQ=DAILY;COUNT=1";
        break;
    }
    return "DTSTART;TZID=" + zone + ":" + startDigits + "\nRRULE:" + rule;
  }

  function validateDraft(draft) {
    if (!draft || typeof draft !== "object") return "rule.incomplete";
    var title = String(draft.title || "").trim();
    var prompt = String(draft.prompt || "").trim();
    if (!title || !prompt) return "rule.incomplete";
    if (Array.from(title).length > 120) return "rule.invalidTitle";
    var frequency = draft.frequency;
    var needsInterval = ["minutely", "hourly", "daily", "weekly", "monthly"].indexOf(frequency) !== -1;
    if (needsInterval) {
      var rawInterval = String(draft.interval == null ? "" : draft.interval);
      if (!/^[1-9]\d*$/.test(rawInterval) || !Number.isSafeInteger(Number(rawInterval))) {
        return "rule.invalidInterval";
      }
    }
    if (frequency === "weekly" && (!Array.isArray(draft.weekdays) || draft.weekdays.length === 0)) {
      return "rule.requiredWeekday";
    }
    if (frequency === "monthly") {
      var day = Number(draft.monthDay);
      if (!Number.isInteger(day) || day < 1 || day > 31) return "rule.invalidMonthDay";
    }
    if (frequency === "daily" && !/^(?:[01]\d|2[0-3]):[0-5]\d$/.test(String(draft.dailyTime || ""))) {
      return "rule.invalidTime";
    }
    if (frequency === "advanced") {
      if (String(draft.rrule || "").trim() === "") return "rule.invalid";
      return "";
    }
    var start = normalizeStart(draft.start);
    if (!/^\d{4}-\d{2}-\d{2}T(?:[01]\d|2[0-3]):[0-5]\d:[0-5]\d$/.test(start)) {
      return "rule.invalidTime";
    }
    if (!String(draft.timeZone || "").trim()) return "rule.invalidTime";
    return "";
  }

  // ------------------------------------------------------------ formatting

  function zoneOffsetMinutes(zone, at) {
    try {
      var value = new Intl.DateTimeFormat("en-US", {
        timeZone: zone,
        timeZoneName: "longOffset"
      }).formatToParts(at).filter(function (part) { return part.type === "timeZoneName"; })[0];
      var text = value ? value.value : "";
      if (text === "GMT") return 0;
      var match = /^GMT([+-])(\d{2}):(\d{2})$/.exec(text);
      if (!match) return undefined;
      var minutes = Number(match[2]) * 60 + Number(match[3]);
      return match[1] === "-" ? -minutes : minutes;
    } catch (error) {
      return undefined;
    }
  }

  function zoneLabel(zone, lang, at) {
    var when = typeof at === "number" ? at : Date.now();
    var minutes = zoneOffsetMinutes(zone, when);
    var offset = "";
    if (minutes !== undefined) {
      var absolute = Math.abs(minutes);
      offset = "UTC" + (minutes < 0 ? "-" : "+") + pad2(Math.floor(absolute / 60)) + ":" + pad2(absolute % 60);
    }
    try {
      var namePart = new Intl.DateTimeFormat(lang === "zh" ? "zh-CN" : "en-US", {
        timeZone: zone,
        timeZoneName: "longGeneric"
      }).formatToParts(when).filter(function (part) { return part.type === "timeZoneName"; })[0];
      var name = namePart ? namePart.value : "";
      if (!offset) return name || zone;
      return !name || /^GMT(?:[+-]|$)/.test(name) ? offset : offset + " · " + name;
    } catch (error) {
      return offset || zone;
    }
  }

  function zoneChoices(stored, system) {
    var inventory = [];
    try { inventory = Intl.supportedValuesOf("timeZone") || []; } catch (error) { inventory = []; }
    var out = [];
    var seen = {};
    function push(zone) {
      if (!zone || seen[zone]) return;
      seen[zone] = true;
      out.push(zone);
    }
    push(system);
    push("UTC");
    inventory.forEach(push);
    push(stored);
    return out;
  }

  function formatWeekdays(days, translate) {
    var list = Array.isArray(days) ? days.slice().sort(function (a, b) { return a - b; }) : [];
    return list.map(function (day) {
      return translate("frequency.weekday." + (day >= 1 && day <= 7 ? day : 1));
    }).join(translate("frequency.weekday.join"));
  }

  function formatFrequency(record, translate, lang, systemZone, at) {
    var timing = timingFromRecord(record);
    var when = typeof at === "number" ? at : Date.now();
    function withZone(rule, zone) {
      if (!zone || zone === systemZone) return rule;
      return translate("frequency.withZone", { rule: rule, timeZone: zoneLabel(zone, lang, when) });
    }
    function unit(kind, value) {
      return translate("unit." + kind + "." + (Number(value) === 1 ? "one" : "other"), { count: Number(value) });
    }
    var time = timing.frequency === "daily" ? timing.dailyTime : timing.start.slice(11, 16);
    var interval = Number(timing.interval) || 1;
    switch (timing.frequency) {
      case "once":
        return translate("frequency.once");
      case "minutely":
        return translate("frequency.every", { value: interval, unit: unit("minute", interval) });
      case "hourly":
        return translate("frequency.every", { value: interval, unit: unit("hour", interval) });
      case "daily":
        return withZone(translate(interval === 1 ? "frequency.daily" : "frequency.dailyInterval", {
          time: time,
          interval: interval
        }), timing.timeZone);
      case "weekly": {
        if (isWeekdays(timing.weekdays) && interval === 1) {
          return withZone(translate("frequency.weekdays", { time: time }), timing.timeZone);
        }
        var text = translate(interval === 1 ? "frequency.weekly" : "frequency.weeklyInterval", {
          weekdays: formatWeekdays(timing.weekdays, translate),
          time: time,
          interval: interval
        });
        return withZone(text, timing.timeZone);
      }
      case "monthly":
        return withZone(translate(interval === 1 ? "frequency.monthly" : "frequency.monthlyInterval", {
          day: timing.monthDay,
          time: time,
          interval: interval
        }), timing.timeZone);
      default:
        return translate("frequency.custom");
    }
  }

  function formatAbsolute(ms, lang) {
    var date = new Date(Number(ms));
    if (!Number.isFinite(date.getTime())) return "";
    try {
      return new Intl.DateTimeFormat(lang === "zh" ? "zh-CN" : "en-US", {
        year: "numeric",
        month: "short",
        day: "numeric",
        hour: "2-digit",
        minute: "2-digit",
        hourCycle: "h23"
      }).format(date);
    } catch (error) {
      return date.toISOString();
    }
  }

  function formatClock(ms, lang) {
    var date = new Date(Number(ms));
    if (!Number.isFinite(date.getTime())) return "";
    try {
      return new Intl.DateTimeFormat(lang === "zh" ? "zh-CN" : "en-US", {
        hour: "2-digit",
        minute: "2-digit",
        second: "2-digit",
        hourCycle: "h23"
      }).format(date);
    } catch (error) {
      return date.toISOString();
    }
  }

  function formatRelative(ms, now, translate) {
    var target = Number(ms);
    var current = Number(now);
    if (!Number.isFinite(target) || !Number.isFinite(current)) return "";
    var diff = target - current;
    if (Math.abs(diff) < 60000) return translate("relative.now");
    if (diff > 0) {
      if (diff < 3600000) return translate("relative.inMinutes", { n: Math.max(1, Math.ceil(diff / 60000)) });
      if (diff < 86400000) return translate("relative.inHours", { n: Math.max(1, Math.ceil(diff / 3600000)) });
      var days = Math.ceil(diff / 86400000);
      if (days === 1) return translate("relative.tomorrow");
      return translate("relative.inDays", { n: days });
    }
    var past = -diff;
    if (past < 3600000) return translate("relative.minutesAgo", { n: Math.max(1, Math.floor(past / 60000)) });
    if (past < 86400000) return translate("relative.hoursAgo", { n: Math.max(1, Math.floor(past / 3600000)) });
    var pastDays = Math.floor(past / 86400000);
    if (pastDays === 1) return translate("relative.yesterday");
    return translate("relative.daysAgo", { n: pastDays });
  }

  return {
    parseAccessHash: parseAccessHash,
    buildQuery: buildQuery,
    errorMessage: errorMessage,
    appRootFromPath: appRootFromPath,
    hostCapabilityBase: hostCapabilityBase,
    hostFocusPath: hostFocusPath,
    createSseParser: createSseParser,
    truncateText: truncateText,
    normalizeRecords: normalizeRecords,
    statusOf: statusOf,
    matchesQuery: matchesQuery,
    filterSchedules: filterSchedules,
    countEnded: countEnded,
    countStatus: countStatus,
    defaultTiming: defaultTiming,
    timingFromRecord: timingFromRecord,
    frequencyValue: frequencyValue,
    isWeekdays: isWeekdays,
    rruleFromDraft: rruleFromDraft,
    validateDraft: validateDraft,
    ruleFields: ruleFields,
    parseStartLine: parseStartLine,
    startInZone: startInZone,
    zoneLabel: zoneLabel,
    zoneChoices: zoneChoices,
    formatWeekdays: formatWeekdays,
    formatFrequency: formatFrequency,
    formatAbsolute: formatAbsolute,
    formatClock: formatClock,
    formatRelative: formatRelative,
    WEEKDAY_CODES: WEEKDAY_CODES
  };
});

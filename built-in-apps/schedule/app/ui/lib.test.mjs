import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const Lib = require("./lib.js");
const I18n = require("./i18n.js");
const here = dirname(fileURLToPath(import.meta.url));

function translateFor(lang) {
  return (key, params) => I18n.t(lang, key, params);
}

test("parseAccessHash reads scheduleAccess from the fragment only", () => {
  assert.equal(Lib.parseAccessHash("#scheduleAccess=abc", "scheduleAccess"), "abc");
  assert.equal(Lib.parseAccessHash("#x=1&scheduleAccess=a%2Fb&y=2", "scheduleAccess"), "a/b");
  assert.equal(Lib.parseAccessHash("#tasksAccess=abc", "scheduleAccess"), "");
  assert.equal(Lib.parseAccessHash("", "scheduleAccess"), "");
});

test("host API paths resolve beside /ui/ for release and nested entries", () => {
  const nested = "/apps/release/schedule/ui/ui/index.html";
  assert.equal(Lib.hostCapabilityBase(nested, "schedule"), "/apps/release/schedule/schedule");
  assert.equal(Lib.hostFocusPath(nested), "/apps/release/schedule/focus");
  assert.equal(
    Lib.hostCapabilityBase("/apps/release/schedule/ui/index.html", "schedule"),
    "/apps/release/schedule/schedule",
  );
  assert.equal(
    Lib.hostCapabilityBase("/apps/dev/7/schedule/ui/ui/index.html", "schedule"),
    "/apps/dev/7/schedule/schedule",
  );
  assert.equal(Lib.buildQuery({ after: 0, wait: 500 }), "?after=0&wait=500");
  assert.equal(Lib.buildQuery({}), "");
});

test("statusOf computes paused first, then ended, else active", () => {
  const now = 1_700_000_000_000;
  assert.equal(Lib.statusOf({ paused: true, nextAt: now }), "paused");
  assert.equal(Lib.statusOf({ paused: true, nextAt: null }), "paused");
  assert.equal(Lib.statusOf({ paused: false, nextAt: null }), "ended");
  assert.equal(Lib.statusOf({ nextAt: null }), "ended");
  assert.equal(Lib.statusOf({ paused: false, nextAt: now }), "active");
  assert.equal(Lib.statusOf({ nextAt: now }), "active");
});

test("matchesQuery and filterSchedules filter by status and text, sorting by nextAt", () => {
  const now = 1_700_000_000_000;
  const records = [
    { id: "ended", title: "Old report", prompt: "done", paused: false, nextAt: null },
    { id: "paused", title: "Paused digest", prompt: "weekly notes", paused: true, nextAt: null },
    { id: "later", title: "Daily brief", prompt: "summarize inbox", paused: false, nextAt: now + 2000 },
    { id: "sooner", title: "Weather", prompt: "forecast for my city", paused: false, nextAt: now + 1000 },
  ];
  assert.equal(Lib.matchesQuery(records[2], "BRIEF"), true);
  assert.equal(Lib.matchesQuery(records[2], "inbox"), true);
  assert.equal(Lib.matchesQuery(records[2], "weather"), false);
  assert.equal(Lib.matchesQuery(records[2], "   "), true);

  assert.deepEqual(
    Lib.filterSchedules(records, "active", "").map((r) => r.id),
    ["sooner", "later"],
  );
  assert.deepEqual(
    Lib.filterSchedules(records, "paused", "").map((r) => r.id),
    ["paused"],
  );
  assert.deepEqual(
    Lib.filterSchedules(records, "ended", "").map((r) => r.id),
    ["ended"],
  );
  assert.deepEqual(
    Lib.filterSchedules(records, "all", "").map((r) => r.id),
    ["sooner", "later", "ended", "paused"],
  );
  assert.deepEqual(
    Lib.filterSchedules(records, "active", "weather").map((r) => r.id),
    ["sooner"],
  );
  assert.equal(Lib.countEnded(records), 1);
  assert.deepEqual(Lib.countStatus(records), { active: 2, paused: 1, ended: 1, all: 4 });
});

test("rruleFromDraft emits the supported two-line RFC 5545 subset", () => {
  const base = {
    frequency: "once",
    interval: "1",
    start: "2026-12-31T09:30:00",
    timeZone: "Asia/Shanghai",
    rrule: "DTSTART;TZID=UTC:20260101T090000\nRRULE:FREQ=DAILY",
    weekdays: [1, 3, 5],
    monthDay: 12,
    dailyTime: "08:05",
  };
  assert.equal(
    Lib.rruleFromDraft({ ...base, frequency: "once" }),
    "DTSTART;TZID=Asia/Shanghai:20261231T093000\nRRULE:FREQ=DAILY;COUNT=1",
  );
  assert.equal(
    Lib.rruleFromDraft({ ...base, frequency: "daily" }),
    "DTSTART;TZID=Asia/Shanghai:20261231T080500\nRRULE:FREQ=DAILY;INTERVAL=1;BYHOUR=8;BYMINUTE=5",
  );
  assert.equal(
    Lib.rruleFromDraft({ ...base, frequency: "weekly", interval: "2" }),
    "DTSTART;TZID=Asia/Shanghai:20261231T093000\nRRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE,FR",
  );
  assert.equal(
    Lib.rruleFromDraft({ ...base, frequency: "weekdays" }),
    "DTSTART;TZID=Asia/Shanghai:20261231T093000\nRRULE:FREQ=WEEKLY;INTERVAL=1;BYDAY=MO,TU,WE,TH,FR",
  );
  assert.equal(
    Lib.rruleFromDraft({ ...base, frequency: "monthly", interval: "3" }),
    "DTSTART;TZID=Asia/Shanghai:20261231T093000\nRRULE:FREQ=MONTHLY;INTERVAL=3;BYMONTHDAY=12,-1;BYSETPOS=1",
  );
  assert.equal(
    Lib.rruleFromDraft({ ...base, frequency: "minutely", interval: "15" }),
    "DTSTART;TZID=Asia/Shanghai:20261231T093000\nRRULE:FREQ=MINUTELY;INTERVAL=15",
  );
  assert.equal(
    Lib.rruleFromDraft({ ...base, frequency: "hourly", interval: "4" }),
    "DTSTART;TZID=Asia/Shanghai:20261231T093000\nRRULE:FREQ=HOURLY;INTERVAL=4",
  );
  const advanced = "DTSTART:20260101T090000Z\nRRULE:FREQ=YEARLY;BYMONTH=1;BYMONTHDAY=2";
  assert.equal(Lib.rruleFromDraft({ ...base, frequency: "advanced", rrule: advanced }), advanced);
});

test("timingFromRecord recovers guided presets and falls back to advanced", () => {
  const base = {
    frequency: "once",
    interval: "1",
    start: "2026-12-31T09:30:00",
    timeZone: "Asia/Shanghai",
    weekdays: [1, 3, 5],
    monthDay: 12,
    dailyTime: "08:05",
  };
  const cases = [
    { frequency: "once", expect: { frequency: "once" } },
    { frequency: "daily", expect: { frequency: "daily", dailyTime: "08:05", interval: "1" } },
    {
      frequency: "weekly",
      interval: "2",
      expect: { frequency: "weekly", weekdays: [1, 3, 5], interval: "2" },
    },
    {
      frequency: "weekdays",
      expect: { frequency: "weekly", weekdays: [1, 2, 3, 4, 5], interval: "1" },
    },
    {
      frequency: "monthly",
      interval: "3",
      expect: { frequency: "monthly", monthDay: 12, interval: "3" },
    },
    { frequency: "minutely", interval: "15", expect: { frequency: "minutely", interval: "15" } },
    { frequency: "hourly", interval: "4", expect: { frequency: "hourly", interval: "4" } },
  ];
  for (const item of cases) {
    const rrule = Lib.rruleFromDraft({ ...base, ...item });
    const draft = Lib.timingFromRecord({ rrule });
    for (const [key, value] of Object.entries(item.expect)) {
      assert.deepEqual(draft[key], value, `${item.frequency}.${key}: ${rrule}`);
    }
    assert.equal(draft.timeZone, "Asia/Shanghai");
  }
  const weekdaysRule = Lib.rruleFromDraft({ ...base, frequency: "weekdays" });
  assert.equal(Lib.frequencyValue(Lib.timingFromRecord({ rrule: weekdaysRule })), "weekdays");

  const custom = "DTSTART:20260101T090000Z\nRRULE:FREQ=YEARLY;BYMONTH=1;BYMONTHDAY=2";
  const advanced = Lib.timingFromRecord({ rrule: custom });
  assert.equal(advanced.frequency, "advanced");
  assert.equal(advanced.rrule, custom);
  assert.equal(advanced.timeZone, "UTC");
});

test("validateDraft reports friendly validation keys", () => {
  const good = {
    title: "Daily brief",
    prompt: "Summarize",
    frequency: "once",
    interval: "1",
    start: "2099-01-01T09:00:00",
    timeZone: "UTC",
    rrule: "",
    weekdays: [1],
    monthDay: 1,
    dailyTime: "09:00",
  };
  assert.equal(Lib.validateDraft(good), "");
  assert.equal(Lib.validateDraft({ ...good, title: " " }), "rule.incomplete");
  assert.equal(Lib.validateDraft({ ...good, prompt: "" }), "rule.incomplete");
  assert.equal(Lib.validateDraft({ ...good, title: "x".repeat(121) }), "rule.invalidTitle");
  assert.equal(Lib.validateDraft({ ...good, frequency: "daily", interval: "0" }), "rule.invalidInterval");
  assert.equal(Lib.validateDraft({ ...good, frequency: "weekly", weekdays: [] }), "rule.requiredWeekday");
  assert.equal(Lib.validateDraft({ ...good, frequency: "monthly", monthDay: 32 }), "rule.invalidMonthDay");
  assert.equal(Lib.validateDraft({ ...good, frequency: "daily", dailyTime: "25:00" }), "rule.invalidTime");
  assert.equal(Lib.validateDraft({ ...good, frequency: "advanced", rrule: "" }), "rule.invalid");
});

test("formatFrequency localizes guided rules and relative time uses simple buckets", () => {
  const tr = translateFor("en");
  const record = {
    rrule: "DTSTART;TZID=UTC:20261231T090000\nRRULE:FREQ=DAILY;INTERVAL=1;BYHOUR=9;BYMINUTE=0",
  };
  assert.equal(Lib.formatFrequency(record, tr, "en", "UTC", Date.UTC(2026, 0, 1)), "Daily at 09:00");
  const weekly = {
    rrule: "DTSTART;TZID=UTC:20261231T093000\nRRULE:FREQ=WEEKLY;INTERVAL=1;BYDAY=MO,TU,WE,TH,FR",
  };
  assert.equal(Lib.formatFrequency(weekly, tr, "en", "UTC", Date.UTC(2026, 0, 1)), "Weekdays at 09:30");
  const now = 1_700_000_000_000;
  assert.equal(Lib.formatRelative(now + 5 * 60_000, now, tr), "in 5 min");
  assert.equal(Lib.formatRelative(now + 2 * 3_600_000, now, tr), "in 2 h");
  assert.equal(Lib.formatRelative(now - 86_400_000, now, tr), "yesterday");
  assert.equal(Lib.formatRelative(now, now, tr), "now");
});

test("SSE parser handles split chunks and multiple events", () => {
  const events = [];
  const parser = Lib.createSseParser((event) => events.push(event));
  parser.push("event: ready\ndata: {}\n\nevent: cha");
  parser.push("nged\ndata: {}\n\n");
  parser.flush();
  assert.deepEqual(events, [
    { event: "ready", data: "{}" },
    { event: "changed", data: "{}" },
  ]);
});

test("index.html loads the theme before styles and app.js uses live host sync and schedule access", () => {
  const html = readFileSync(join(here, "index.html"), "utf8");
  const head = html.slice(0, html.indexOf("<body"));
  assert.ok(head.includes('href="theme.css"'));
  assert.ok(head.includes('href="style.css"'));
  assert.ok(head.indexOf('href="theme.css"') < head.indexOf('href="style.css"'));
  assert.ok(head.includes('<script src="theme.js"></script>'));
  assert.ok(html.includes('viewport-fit=cover'));

  const app = readFileSync(join(here, "app.js"), "utf8");
  assert.ok(app.includes("XgrassTheme"));
  assert.match(app, /Theme\.start\(/);
  assert.ok(app.includes("Theme.onChange"));
  assert.ok(app.includes("x-schedule-access"));
  assert.ok(app.includes("scheduleAccess"));
  assert.ok(app.includes('hostCapabilityBase(window.location.pathname, "schedule")'));
  assert.ok(!app.includes("/messages"));
  assert.ok(!app.includes("XGRASS_APP_MESSAGE_TOKEN"));
  assert.ok(app.includes('"/ask"'));
});

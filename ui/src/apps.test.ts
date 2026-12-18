import test from "node:test";
import assert from "node:assert/strict";
import {
  DEFAULT_APP_SPLIT_RATIO,
  EMPTY_APP_PLATFORM_STATE,
  MAX_APP_SPLIT_RATIO,
  MIN_APP_SPLIT_RATIO,
  appCategories,
  appEmojiIcon,
  appPlatformReducer,
  appStatusKey,
  appUninstallable,
  clampAppSplitRatio,
  devTaskIds,
  filterApps,
  isAppSourcedMcp,
  isAppSourcedSkill,
  isBuiltinApp,
  isDevApp,
  mergeAppMessages,
  normalizeAppMessages,
  normalizeAppSplitRatio,
  splitRatioForKey,
  splitRatioFromPointer,
  upsertApps,
} from "./apps.ts";
import { addAppMessage, addAppMessageEntry, newAssistant } from "./turns.ts";
import { historyToEntries } from "./history.ts";
import { zh } from "./locale/zh.ts";
import { en } from "./locale/en.ts";
import type {
  AppListPayload,
  AppMessageRecord,
  AppOpenRecord,
  AppSummary,
  HistoryPayload,
} from "./types";

function summary(
  key: string,
  overrides: Partial<AppSummary> = {},
): AppSummary {
  const dev = key.startsWith("dev:");
  const parts = key.split(":");
  return {
    key,
    id: parts[parts.length - 1],
    name: `App ${parts[parts.length - 1]}`,
    version: "0.1.0",
    description: "fixture app",
    channel: dev ? "dev" : "release",
    taskId: dev ? Number(parts[1]) : null,
    status: "stopped",
    diagnostics: [],
    uiType: "static",
    services: [],
    mcpServers: [],
    skills: [],
    path: dev ? `tasks/${parts[1]}/apps/${parts[2]}` : `apps/${parts[1]}`,
    ...overrides,
  };
}

function openRecord(app: AppSummary): AppOpenRecord {
  const task = app.channel === "dev" ? `${app.taskId}/` : "";
  return {
    app,
    url: `http://127.0.0.1:4567/apps/${app.channel}/${task}${app.id}/ui/ui/index.html`,
  };
}

function message(id: string, overrides: Partial<AppMessageRecord> = {}): AppMessageRecord {
  return {
    id,
    appKey: "release:demo",
    appId: "demo",
    appName: "Demo",
    appChannel: "release",
    text: `message ${id}`,
    timestamp: 100 + Number(id.replace(/\D/g, "") || 0),
    ...overrides,
  };
}

test("launchpad fixture lists release and dev apps with DEV badge, search and categories", () => {
  const release = summary("release:demo", {
    name: "Demo Notes",
    description: "Write notes",
    category: "productivity",
  });
  const dev = summary("dev:5:demo", {
    name: "Demo Dev",
    description: "Scaffolded in task 5",
    category: "productivity",
  });
  const other = summary("release:tools", {
    name: "Toolbox",
    description: "Utilities",
    category: "devtools",
  });
  const fixture: AppListPayload = {
    apps: [release, dev, other],
    diagnostics: [{ path: "apps/broken/app/app.json", message: "parse error" }],
  };

  assert.equal(isDevApp(release), false);
  assert.equal(isDevApp(dev), true);
  assert.deepEqual(appCategories(fixture.apps), ["devtools", "productivity"]);
  assert.deepEqual(
    filterApps(fixture.apps, "notes", "").map((app) => app.key),
    ["release:demo"],
  );
  assert.deepEqual(
    filterApps(fixture.apps, "scaffolded", "productivity").map((app) => app.key),
    ["dev:5:demo"],
  );
  assert.deepEqual(
    filterApps(fixture.apps, "demo", "productivity").map((app) => app.key),
    ["release:demo", "dev:5:demo"],
  );
  assert.deepEqual(filterApps(fixture.apps, "missing", ""), []);
  assert.equal(appStatusKey("stopped"), "apps.status.stopped");
  assert.equal(appStatusKey("running"), "apps.status.running");
  assert.equal(appStatusKey("error"), "apps.status.error");
  assert.equal(appStatusKey("uninstalled"), "apps.status.uninstalled");
  assert.deepEqual(devTaskIds(fixture.apps), [5]);
  assert.equal(appEmojiIcon("📝"), "📝");
  assert.equal(appEmojiIcon("ui/icon.png"), null);
  assert.equal(appEmojiIcon("https://example"), null);

  let state = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: fixture,
  });
  assert.equal(state.apps.length, 3);
  assert.equal(state.diagnostics.length, 1);
  assert.deepEqual(state.open, []);
  assert.equal(state.selectedKey, null);

  // Same id in release and dev are distinct keys and open independently.
  state = appPlatformReducer(state, { type: "opened", record: openRecord(dev) });
  assert.equal(state.selectedKey, "dev:5:demo");
  state = appPlatformReducer(state, { type: "closed", key: "dev:5:6000" });
  assert.equal(state.selectedKey, "dev:5:demo");
  state = appPlatformReducer(state, { type: "closed", key: "dev:5:demo" });
  assert.equal(state.selectedKey, null);
  assert.deepEqual(state.open, []);
  state = appPlatformReducer(state, { type: "opened", record: openRecord(release) });
  assert.equal(state.selectedKey, "release:demo");
  // The DEV badge condition follows the opened record's channel.
  assert.equal(isDevApp(state.open[0].app), false);
});

test("app tabs keep open order, upsert idempotently and pick a neighbor on close", () => {
  const a = summary("release:a", { status: "running", icon: "🅰️" });
  const b = summary("release:b", { status: "running" });
  const c = summary("dev:4:c", { status: "running" });
  let state = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: { apps: [a, b, c], diagnostics: [] },
  });

  state = appPlatformReducer(state, { type: "opened", record: openRecord(a) });
  state = appPlatformReducer(state, { type: "opened", record: openRecord(b) });
  state = appPlatformReducer(state, { type: "opened", record: openRecord(c) });
  assert.deepEqual(
    state.open.map((record) => record.app.key),
    ["release:a", "release:b", "dev:4:c"],
  );
  assert.equal(state.selectedKey, "dev:4:c");

  // RPC return + app-open event both dispatch opened for the same key: upsert.
  const refreshedA = openRecord({ ...a, status: "stopped" });
  state = appPlatformReducer(state, { type: "opened", record: refreshedA });
  state = appPlatformReducer(state, { type: "opened", record: refreshedA });
  assert.equal(state.open.length, 3);
  assert.deepEqual(
    state.open.map((record) => record.app.key),
    ["release:a", "release:b", "dev:4:c"],
  );
  assert.equal(state.open[0].app.status, "stopped");
  assert.equal(state.selectedKey, "release:a");

  state = appPlatformReducer(state, { type: "select", key: "release:b" });
  assert.equal(state.selectedKey, "release:b");
  state = appPlatformReducer(state, { type: "select", key: "missing" });
  assert.equal(state.selectedKey, "release:b");

  // Closing the selected middle tab selects its neighbor.
  state = appPlatformReducer(state, { type: "closed", key: "release:b" });
  assert.equal(state.selectedKey, "release:a");
  assert.deepEqual(
    state.open.map((record) => record.app.key),
    ["release:a", "dev:4:c"],
  );
  // Closing a background tab keeps the selection.
  state = appPlatformReducer(state, { type: "select", key: "dev:4:c" });
  state = appPlatformReducer(state, { type: "closed", key: "release:a" });
  assert.equal(state.selectedKey, "dev:4:c");
  // Closing the last tab empties the pane.
  state = appPlatformReducer(state, { type: "closed", key: "dev:4:c" });
  assert.deepEqual(state.open, []);
  assert.equal(state.selectedKey, null);
});

test("app platform reducer tracks list refresh, uninstall and stop/error states", () => {
  const dev = summary("dev:3:demo", { status: "running" });
  let state = appPlatformReducer(
    {
      ...EMPTY_APP_PLATFORM_STATE,
      open: [openRecord(dev)],
      selectedKey: "dev:3:demo",
    },
    { type: "list", payload: { apps: [dev], diagnostics: [] } },
  );
  assert.equal(state.open[0].app.status, "running");

  state = appPlatformReducer(state, {
    type: "summary",
    summary: { ...dev, status: "stopped" },
  });
  assert.equal(state.apps[0].status, "stopped");
  assert.equal(state.open[0].app.status, "stopped");

  state = appPlatformReducer(state, {
    type: "summary",
    summary: { ...dev, status: "error", error: "wait timed out" },
  });
  assert.equal(state.open[0].app.status, "error");
  assert.equal(state.selectedKey, "dev:3:demo");

  // List refresh also keeps stopped/error tabs and updates their summary.
  state = appPlatformReducer(state, {
    type: "list",
    payload: { apps: [{ ...dev, status: "error", error: "again" }], diagnostics: [] },
  });
  assert.equal(state.open[0].app.status, "error");

  state = appPlatformReducer(state, {
    type: "summary",
    summary: { ...dev, status: "uninstalled" },
  });
  assert.equal(state.apps.length, 0);
  assert.deepEqual(state.open, []);
  assert.equal(state.selectedKey, null);

  // A catalog event updates apps without wiping diagnostics.
  state = appPlatformReducer(
    { ...state, diagnostics: [{ path: "x", message: "bad" }] },
    { type: "catalog", apps: [summary("release:demo")] },
  );
  assert.equal(state.apps.length, 1);
  assert.equal(state.diagnostics.length, 1);

  // Catalog/list drop tabs whose app was uninstalled or vanished.
  const keep = summary("release:keep");
  const gone = summary("release:gone");
  let tabs = appPlatformReducer(
    {
      ...EMPTY_APP_PLATFORM_STATE,
      open: [openRecord(keep), openRecord(gone)],
      selectedKey: "release:gone",
    },
    {
      type: "list",
      payload: {
        apps: [keep, { ...gone, status: "uninstalled" }],
        diagnostics: [],
      },
    },
  );
  assert.deepEqual(
    tabs.open.map((record) => record.app.key),
    ["release:keep"],
  );
  assert.equal(tabs.selectedKey, "release:keep");
  tabs = appPlatformReducer(tabs, { type: "catalog", apps: [] });
  assert.deepEqual(tabs.open, []);
  assert.equal(tabs.selectedKey, null);
});

test("built-in apps are marked and hide uninstall; app-sourced settings rows are read-only", () => {
  const terminal = summary("release:terminal", { builtin: true });
  const custom = summary("release:custom");
  assert.equal(isBuiltinApp(terminal), true);
  assert.equal(appUninstallable(terminal), false);
  assert.equal(isBuiltinApp(custom), false);
  assert.equal(appUninstallable(custom), true);

  const settingsFixture = {
    mcpServers: [
      {
        name: "app-terminal-pty",
        transport: "host",
        enabled: true,
        source: "app" as const,
        appKey: "release:terminal",
        appName: "Terminal",
      },
      {
        name: "docs",
        transport: "stdio",
        enabled: true,
        source: "config" as const,
      },
    ],
    skills: [
      {
        name: "terminal",
        description: "Worker terminal sessions",
        source: "app" as const,
        appKey: "release:terminal",
        appName: "Terminal",
      },
      {
        name: "review",
        description: "Review code changes",
        source: "workspace" as const,
      },
    ],
  };
  assert.equal(isAppSourcedMcp(settingsFixture.mcpServers[0]), true);
  assert.equal(isAppSourcedMcp(settingsFixture.mcpServers[1]), false);
  assert.equal(isAppSourcedSkill(settingsFixture.skills[0]), true);
  assert.equal(isAppSourcedSkill(settingsFixture.skills[1]), false);
  assert.equal((zh as Record<string, string>)["agent.mcpFromApp"], "来自应用 {name}");
  assert.equal((en as Record<string, string>)["agent.mcpFromApp"], "From app {name}");
  assert.equal((zh as Record<string, string>)["agent.skillFromApp"], "来自应用 {name}");
  assert.equal((en as Record<string, string>)["agent.skillFromApp"], "From app {name}");
});

test("split ratio clamps to 25%-75% and persists through the reducer", () => {
  assert.equal(DEFAULT_APP_SPLIT_RATIO, 0.5);
  assert.equal(MIN_APP_SPLIT_RATIO, 0.25);
  assert.equal(MAX_APP_SPLIT_RATIO, 0.75);
  assert.equal(clampAppSplitRatio(0.1), 0.25);
  assert.equal(clampAppSplitRatio(0.9), 0.75);
  assert.equal(clampAppSplitRatio(Number.NaN), 0.5);
  assert.equal(normalizeAppSplitRatio(undefined), 0.5);
  assert.equal(normalizeAppSplitRatio("0.6"), 0.6);
  assert.equal(normalizeAppSplitRatio("bogus"), 0.5);
  assert.equal(splitRatioFromPointer(300, 100, 800), 0.25);
  assert.equal(splitRatioFromPointer(500, 100, 800), 0.5);
  assert.equal(splitRatioFromPointer(1000, 100, 800), 0.75);
  assert.equal(splitRatioFromPointer(500, 100, 0), 0.5);
  assert.equal(splitRatioForKey(0.5, "ArrowLeft"), 0.48);
  assert.equal(splitRatioForKey(0.5, "ArrowRight"), 0.52);
  assert.equal(splitRatioForKey(0.3, "Home"), 0.25);
  assert.equal(splitRatioForKey(0.4, "End"), 0.75);
  assert.equal(splitRatioForKey(0.5, "Tab"), null);

  let state = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "settings",
    ratio: 0.62,
  });
  assert.equal(state.splitRatio, 0.62);
  state = appPlatformReducer(state, { type: "ratio", ratio: 0.99 });
  assert.equal(state.splitRatio, 0.75);
  state = appPlatformReducer(state, { type: "settings", ratio: -1 });
  assert.equal(state.splitRatio, 0.25);
});

test("app messages normalize and dedupe by id", () => {
  const raw = {
    id: "m1",
    appKey: "dev:2:demo",
    appId: "demo",
    appName: "Demo",
    appChannel: "dev",
    appTaskId: 2,
    text: "hello",
    markdown: "**hello**",
    timestamp: 123,
  };
  const parsed = normalizeAppMessages([raw, raw, { bad: true }]);
  assert.equal(parsed.length, 1);
  assert.equal(parsed[0].appChannel, "dev");
  assert.equal(parsed[0].markdown, "**hello**");
  assert.equal(normalizeAppMessages(undefined).length, 0);

  const merged = mergeAppMessages(parsed, [message("m1"), message("m2")]);
  assert.deepEqual(merged.map((entry) => entry.id), ["m1", "m2"]);
});

test("live app-message events attach once to the latest assistant row", () => {
  const record = message("m1");
  let entries = [newAssistant()];
  entries = addAppMessageEntry(entries, record);
  assert.deepEqual(entries[0].kind, "assistant");
  assert.equal(
    entries[0].kind === "assistant" ? entries[0].appMessages?.length : 0,
    1,
  );
  // Replayed duplicate event does not add a second card or row.
  entries = addAppMessageEntry(entries, record);
  assert.equal(entries.length, 1);
  assert.equal(
    entries[0].kind === "assistant" ? entries[0].appMessages?.length : 0,
    1,
  );
  // An event arriving without an assistant still gets a card-only row.
  const orphan = addAppMessageEntry([], record);
  assert.equal(orphan.length, 1);
  assert.equal(orphan[0].kind, "assistant");
  if (orphan[0].kind === "assistant") {
    assert.equal(orphan[0].appMessages?.[0].id, "m1");
    assert.equal(orphan[0].finalized, true);
  }
  const assistant = newAssistant();
  const once = addAppMessage(assistant, record);
  const twice = addAppMessage(once, record);
  assert.deepEqual(twice.appMessages?.map((entry) => entry.id), ["m1"]);
});

test("history replay renders appMessages and dedupes duplicate records", () => {
  const payload: HistoryPayload = {
    schedules: [],
    messages: [
      { role: "user", text: "check app", timestamp: 1 },
      {
        role: "assistant",
        text: "Done.",
        thinking: "",
        timestamp: 2,
        tools: [],
        stopReason: "stop",
        appMessages: [
          message("m1"),
          message("m1"),
          message("m2", {
            appKey: "dev:7:demo",
            appChannel: "dev",
            appTaskId: 7,
            markdown: "**from dev**",
          }),
        ],
      },
    ],
  };
  const { entries } = historyToEntries(payload);
  assert.equal(entries.length, 2);
  const assistant = entries[1];
  assert.equal(assistant.kind, "assistant");
  if (assistant.kind !== "assistant") return;
  assert.deepEqual(
    assistant.appMessages?.map((entry) => entry.id),
    ["m1", "m2"],
  );
  assert.equal(assistant.appMessages?.[1].appChannel, "dev");

  // Old histories without appMessages stay readable and produce no cards.
  const legacy = historyToEntries({
    schedules: [],
    messages: [
      {
        role: "assistant",
        text: "Old reply",
        thinking: "",
        timestamp: 2,
        tools: [],
        stopReason: "stop",
      },
    ],
  });
  const oldAssistant = legacy.entries[0];
  assert.equal(oldAssistant.kind, "assistant");
  if (oldAssistant.kind === "assistant") {
    assert.equal(oldAssistant.appMessages, undefined);
  }
});

test("every apps locale key exists in both dictionaries with real copy", () => {
  const zhKeys = Object.keys(zh).filter((key) => key.startsWith("apps."));
  const enKeys = Object.keys(en).filter((key) => key.startsWith("apps."));
  assert.ok(zhKeys.length > 20);
  assert.deepEqual([...zhKeys].sort(), [...enKeys].sort());
  assert.equal(new Set(Object.keys(zh)).size, Object.keys(zh).length);
  assert.equal(new Set(Object.keys(en)).size, Object.keys(en).length);
  for (const key of zhKeys) {
    const zhValue = (zh as Record<string, string>)[key];
    const enValue = (en as Record<string, string>)[key];
    assert.ok(zhValue && zhValue !== key, `zh ${key}`);
    assert.ok(enValue && enValue !== key, `en ${key}`);
  }
  assert.equal(
    (en as Record<string, string>)["apps.dev"],
    "DEV",
  );
  assert.equal(
    (zh as Record<string, string>)["apps.uninstallPurge"],
    "同时永久删除 data/ 目录（不可恢复）",
  );
});

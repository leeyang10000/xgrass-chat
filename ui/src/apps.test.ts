import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  DEFAULT_APP_SPLIT_RATIO,
  EMPTY_APP_PLATFORM_STATE,
  MAX_APP_SPLIT_RATIO,
  MIN_APP_SPLIT_RATIO,
  TASKS_ACTIVE_MESSAGE,
  acceptTasksFocusSeq,
  appErrorMessage,
  appVisibilityMessage,
  appCategories,
  appCategoryText,
  appEmojiIcon,
  appExportable,
  appPlatformReducer,
  appStatusKey,
  appUninstallable,
  applyAppActivity,
  beginPendingAppOpen,
  cancelPendingAppOpens,
  clampAppSplitRatio,
  clearAppActivity,
  consumePendingAppOpenEvent,
  createAppInstanceId,
  devTaskIds,
  freezeLaunchFrameSrc,
  isChatShellOrigin,
  isNativeProxyLaunchSrc,
  resolveAppPaneLaunch,
  resolveLaunchPageUrl,
  resolveProxyLaunchPageUrl,
  withLaunchAppearance,
  resolveNodeAppUrl,
  emptyTasksFocusSeqState,
  filterApps,
  gatewayOriginFromUrl,
  hasUsableLaunchTicket,
  appOpenRecordForEvent,
  appProxyErrorReasonKey,
  isAppSourcedMcp,
  isAppSourcedSkill,
  isBuiltinApp,
  isBuiltinSkill,
  isDevApp,
  isMultiInstanceApp,
  launchIframeKey,
  localizedAppText,
  mergeAppMessages,
  normalizeAppListPayload,
  normalizeAppMessages,
  normalizeAppSplitRatio,
  parseTasksOpenPreviewPayload,
  parseTasksPreviewMessage,
  parseOpenKnowledgeImportMessage,
  parseOpenLibraryTaskMessage,
  pendingAppOpenForRpc,
  planAppOpen,
  planWorkerAppOpenTicket,
  positiveSafeTaskId,
  prunePendingAppOpens,
  redactAppErrorText,
  settlePendingAppOpenRpc,
  shouldAutoRecoverAppProxy,
  shouldAutoRefreshAppLaunch,
  shouldDeliverLaunchTicket,
  shouldUseDesktopAppProxy,
  visibleAppProxyPhase,
  splitRatioForKey,
  tasksActiveMessage,
  validateTasksPreviewMessage,
  splitRatioFromPointer,
  upsertApps,
  APP_PANE_FRAME_SANDBOX,
  type AppActivityCache,
  type AppTabRecord,
} from "./apps.ts";
import { addAppMessage, addAppMessageEntry, newAssistant } from "./turns.ts";
import { historyToEntries } from "./history.ts";
import { zh } from "./locale/zh.ts";
import { en } from "./locale/en.ts";
import { translate } from "./locale/translate.ts";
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

function openTab(app: AppSummary, instanceId = `inst:${app.key}`): AppTabRecord {
  return { ...openRecord(app), instanceId };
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

test("app pane iframe sandbox lets page window.open reach the host as a new tab", () => {
  assert.match(APP_PANE_FRAME_SANDBOX, /\ballow-popups\b/);
  assert.match(APP_PANE_FRAME_SANDBOX, /\ballow-scripts\b/);
  assert.match(APP_PANE_FRAME_SANDBOX, /\ballow-same-origin\b/);
  assert.match(APP_PANE_FRAME_SANDBOX, /\ballow-forms\b/);
  assert.match(APP_PANE_FRAME_SANDBOX, /\ballow-downloads\b/);
  assert.doesNotMatch(APP_PANE_FRAME_SANDBOX, /\ballow-popups-to-escape-sandbox\b/);
  assert.doesNotMatch(APP_PANE_FRAME_SANDBOX, /\ballow-top-navigation\b/);
  const pane = readFileSync(new URL("./components/AppPane.tsx", import.meta.url), "utf8");
  assert.match(pane, /sandbox=\{APP_PANE_FRAME_SANDBOX\}/);
  const host = readFileSync(new URL("./App.tsx", import.meta.url), "utf8");
  assert.match(host, /"desktop-open-url"/);
  assert.match(host, /transport\.openUrl\(url\)/);
});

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

  assert.deepEqual(normalizeAppListPayload(null), { apps: [], diagnostics: [] });
  assert.deepEqual(normalizeAppListPayload(undefined), {
    apps: [],
    diagnostics: [],
  });
  assert.deepEqual(normalizeAppListPayload({}), { apps: [], diagnostics: [] });
  assert.deepEqual(normalizeAppListPayload({ apps: null, diagnostics: null }), {
    apps: [],
    diagnostics: [],
  });

  let state = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: null as never,
  });
  assert.deepEqual(state.apps, []);
  assert.deepEqual(state.diagnostics, []);

  state = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: fixture,
  });
  assert.equal(state.apps.length, 3);
  assert.equal(state.diagnostics.length, 1);
  assert.deepEqual(state.open, []);
  assert.equal(state.selectedKey, null);

  // Same id in release and dev are distinct keys and open independently.
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(dev),
    instanceId: "dev-inst",
  });
  assert.equal(state.selectedKey, "dev-inst");
  assert.equal(state.open[0].instanceId, "dev-inst");
  state = appPlatformReducer(state, { type: "closed", key: "dev:5:6000" });
  assert.equal(state.selectedKey, "dev-inst");
  state = appPlatformReducer(state, { type: "closed", key: "dev-inst" });
  assert.equal(state.selectedKey, null);
  assert.deepEqual(state.open, []);
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(release),
    instanceId: "rel-inst",
  });
  assert.equal(state.selectedKey, "rel-inst");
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

  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(a),
    instanceId: "i-a",
  });
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(b),
    instanceId: "i-b",
  });
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(c),
    instanceId: "i-c",
  });
  assert.deepEqual(
    state.open.map((record) => record.app.key),
    ["release:a", "release:b", "dev:4:c"],
  );
  assert.deepEqual(
    state.open.map((record) => record.instanceId),
    ["i-a", "i-b", "i-c"],
  );
  assert.equal(state.selectedKey, "i-c");

  // RPC return + app-open event both dispatch opened for the same instance/key.
  const refreshedA = openRecord({ ...a, status: "stopped" });
  state = appPlatformReducer(state, {
    type: "opened",
    record: refreshedA,
    instanceId: "i-a",
  });
  state = appPlatformReducer(state, {
    type: "opened",
    record: refreshedA,
    instanceId: "i-a",
  });
  // Event without instanceId refreshes the existing tab in place.
  state = appPlatformReducer(state, { type: "opened", record: refreshedA });
  assert.equal(state.open.length, 3);
  assert.deepEqual(
    state.open.map((record) => record.app.key),
    ["release:a", "release:b", "dev:4:c"],
  );
  assert.equal(state.open[0].app.status, "stopped");
  assert.equal(state.selectedKey, "i-a");

  state = appPlatformReducer(state, { type: "select", key: "i-b" });
  assert.equal(state.selectedKey, "i-b");
  // Event refresh of a background multi-instance app keeps selection.
  state = appPlatformReducer(state, { type: "opened", record: refreshedA });
  assert.equal(state.selectedKey, "i-b");
  state = appPlatformReducer(state, { type: "select", key: "missing" });
  assert.equal(state.selectedKey, "i-b");

  // Closing the selected middle tab selects its neighbor.
  state = appPlatformReducer(state, { type: "closed", key: "i-b" });
  assert.equal(state.selectedKey, "i-a");
  assert.deepEqual(
    state.open.map((record) => record.app.key),
    ["release:a", "dev:4:c"],
  );
  // Closing a background tab keeps the selection.
  state = appPlatformReducer(state, { type: "select", key: "i-c" });
  state = appPlatformReducer(state, { type: "closed", key: "i-a" });
  assert.equal(state.selectedKey, "i-c");
  // Closing the last tab empties the pane.
  state = appPlatformReducer(state, { type: "closed", key: "i-c" });
  assert.deepEqual(state.open, []);
  assert.equal(state.selectedKey, null);
});

test("multi-instance apps open separate tabs; singleton apps focus the existing one", () => {
  const open = summary("release:demo", { status: "running" });
  const singleton = summary("release:terminal", {
    status: "running",
    multiInstance: false,
  });
  assert.equal(isMultiInstanceApp(open), true);
  assert.equal(isMultiInstanceApp(singleton), false);
  assert.equal(isMultiInstanceApp(undefined), true);
  assert.notEqual(createAppInstanceId(), createAppInstanceId());

  let state = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: { apps: [open, singleton], diagnostics: [] },
  });
  // Default multiInstance: opening the same app twice yields two instances.
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(open),
    instanceId: "demo-1",
  });
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(open),
    instanceId: "demo-2",
  });
  assert.equal(state.open.length, 2);
  assert.deepEqual(
    state.open.map((record) => record.instanceId),
    ["demo-1", "demo-2"],
  );
  assert.deepEqual(
    state.open.map((record) => record.app.key),
    ["release:demo", "release:demo"],
  );
  assert.equal(state.selectedKey, "demo-2");
  // Closing one instance keeps the other alive.
  state = appPlatformReducer(state, { type: "closed", key: "demo-1" });
  assert.equal(state.open.length, 1);
  assert.equal(state.open[0].instanceId, "demo-2");
  assert.equal(state.selectedKey, "demo-2");

  // Singleton: a second open request only selects the existing tab.
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(singleton),
    instanceId: "term-1",
  });
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(singleton),
    instanceId: "term-2",
  });
  assert.equal(
    state.open.filter((record) => record.app.key === "release:terminal").length,
    1,
  );
  assert.equal(state.selectedKey, "term-1");
  state = appPlatformReducer(state, { type: "select", key: "demo-2" });
  // An app-open event for the singleton focuses its existing tab again.
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(singleton),
  });
  assert.equal(state.selectedKey, "term-1");
  assert.equal(state.open.length, 2);

  // Unmatched SSE (no pending user RPC) appends one generated instance, then
  // subsequent events update it without adding duplicates.
  const eventOnly = summary("release:notes", { status: "running" });
  state = appPlatformReducer(state, {
    type: "list",
    payload: { apps: [open, singleton, eventOnly], diagnostics: [] },
  });
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(eventOnly),
  });
  const generated = state.open[state.open.length - 1].instanceId;
  assert.ok(generated);
  assert.equal(state.selectedKey, generated);
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord({ ...eventOnly, status: "stopped" }),
  });
  assert.equal(state.open.length, 3);
  assert.equal(
    state.open.filter((record) => record.app.key === "release:notes").length,
    1,
  );
  assert.equal(
    state.open.find((record) => record.instanceId === generated)?.app.status,
    "stopped",
  );
});

test("app platform reducer tracks list refresh, uninstall and stop/error states", () => {
  const dev = summary("dev:3:demo", { status: "running" });
  let state = appPlatformReducer(
    {
      ...EMPTY_APP_PLATFORM_STATE,
      open: [openTab(dev)],
      selectedKey: `inst:${dev.key}`,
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
  assert.equal(state.selectedKey, `inst:${dev.key}`);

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
      open: [openTab(keep, "keep-1"), openTab(gone, "gone-1")],
      selectedKey: "gone-1",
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
  assert.equal(tabs.selectedKey, "keep-1");
  tabs = appPlatformReducer(tabs, { type: "catalog", apps: [] });
  assert.deepEqual(tabs.open, []);
  assert.equal(tabs.selectedKey, null);

  // Uninstall (or catalog removal) drops every instance of that app key.
  const demo = summary("release:demo", { status: "running" });
  const other = summary("release:other", { status: "running" });
  let instances = appPlatformReducer(
    {
      ...EMPTY_APP_PLATFORM_STATE,
      apps: [demo, other],
      open: [
        openTab(demo, "d1"),
        openTab(other, "o1"),
        openTab(demo, "d2"),
      ],
      selectedKey: "d2",
    },
    {
      type: "summary",
      summary: { ...demo, status: "uninstalled" },
    },
  );
  assert.deepEqual(
    instances.open.map((record) => record.instanceId),
    ["o1"],
  );
  assert.equal(instances.selectedKey, "o1");
});

test("built-in apps are marked and hide uninstall; app-sourced settings rows are read-only", () => {
  const terminal = summary("release:terminal", { builtin: true });
  const custom = summary("release:custom");
  assert.equal(isBuiltinApp(terminal), true);
  assert.equal(appUninstallable(terminal), false);
  assert.equal(appExportable(terminal), false);
  assert.equal(isBuiltinApp(custom), false);
  assert.equal(appUninstallable(custom), true);
  assert.equal(appExportable(custom), true);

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
      {
        name: "app-development",
        description: "Build xgrass-chat apps",
        source: "builtin" as const,
      },
    ],
  };
  assert.equal(isAppSourcedMcp(settingsFixture.mcpServers[0]), true);
  assert.equal(isAppSourcedMcp(settingsFixture.mcpServers[1]), false);
  assert.equal(isAppSourcedSkill(settingsFixture.skills[0]), true);
  assert.equal(isAppSourcedSkill(settingsFixture.skills[1]), false);
  assert.equal(isBuiltinSkill(settingsFixture.skills[2]), true);
  assert.equal(isAppSourcedSkill(settingsFixture.skills[2]), false);
  assert.equal((zh as Record<string, string>)["agent.mcpFromApp"], "来自应用 {name}");
  assert.equal((en as Record<string, string>)["agent.mcpFromApp"], "From app {name}");
  assert.equal((zh as Record<string, string>)["agent.skillFromApp"], "来自应用 {name}");
  assert.equal((en as Record<string, string>)["agent.skillFromApp"], "From app {name}");
  assert.equal((zh as Record<string, string>)["agent.skillBuiltin"], "内置");
  assert.equal((en as Record<string, string>)["agent.skillBuiltin"], "Built-in");
  assert.equal(
    (zh as Record<string, string>)["agent.skillBuiltinReadOnly"],
    "只读（内置）",
  );
  assert.equal(
    (en as Record<string, string>)["agent.skillBuiltinReadOnly"],
    "Read-only (built-in)",
  );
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
  assert.equal(splitRatioFromPointer(300, 100, 800), 0.75);
  assert.equal(splitRatioFromPointer(500, 100, 800), 0.5);
  assert.equal(splitRatioFromPointer(1000, 100, 800), 0.25);
  assert.equal(splitRatioFromPointer(500, 100, 0), 0.5);
  assert.equal(splitRatioForKey(0.5, "ArrowLeft"), 0.52);
  assert.equal(splitRatioForKey(0.5, "ArrowRight"), 0.48);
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

test("worker app-open focuses same-key instances, creates only when absent and preserves iframe ids", () => {
  const tasks = summary("release:tasks", { status: "running" });
  const terminal = summary("release:terminal", {
    status: "running",
    multiInstance: false,
  });
  let state = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: { apps: [tasks, terminal], diagnostics: [] },
  });
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(tasks),
    instanceId: "tasks-1",
  });
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(terminal),
    instanceId: "term-1",
  });
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(tasks),
    instanceId: "tasks-2",
  });
  assert.equal(state.selectedKey, "tasks-2");

  // Worker open while another instance of the same key is current keeps it.
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord({ ...tasks, description: "refreshed" }),
    source: "worker",
  });
  assert.equal(state.selectedKey, "tasks-2");
  assert.equal(state.open.length, 3);
  assert.deepEqual(
    state.open.map((record) => record.instanceId),
    ["tasks-1", "term-1", "tasks-2"],
  );
  assert.equal(state.open[2].app.description, "refreshed");
  assert.equal(state.open[0].url, openRecord(tasks).url);

  // Worker open while another app is selected focuses the most recently
  // opened matching instance instead of creating another tab.
  state = appPlatformReducer(state, { type: "select", key: "term-1" });
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(tasks),
    source: "worker",
  });
  assert.equal(state.selectedKey, "tasks-2");
  assert.equal(state.open.length, 3);

  // Worker open with no existing same-key tab creates exactly one.
  const notes = summary("release:notes", { status: "running" });
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(notes),
    source: "worker",
  });
  const created = state.open[state.open.length - 1];
  assert.equal(created.app.key, "release:notes");
  assert.equal(state.selectedKey, created.instanceId);
  assert.equal(
    state.open.filter((record) => record.app.key === "release:notes").length,
    1,
  );
  // A second worker open for the same key reuses that instance.
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord({ ...notes, status: "running" }),
    source: "worker",
  });
  assert.equal(state.open.length, 4);
  assert.equal(
    state.open.filter((record) => record.app.key === "release:notes").length,
    1,
  );

  // A Launchpad RPC response and a worker event racing for a singleton still
  // resolve to one instance and preserve its original instanceId.
  const singletonTerminal = summary("release:terminal", {
    status: "running",
    multiInstance: false,
  });
  let race = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: { apps: [singletonTerminal], diagnostics: [] },
  });
  race = appPlatformReducer(race, {
    type: "opened",
    record: openRecord(singletonTerminal),
    source: "worker",
  });
  const workerInstance = race.selectedKey!;
  race = appPlatformReducer(race, {
    type: "opened",
    record: openRecord(singletonTerminal),
    instanceId: "rpc-instance",
  });
  assert.equal(race.open.length, 1);
  assert.equal(race.open[0].instanceId, workerInstance);
  assert.equal(race.selectedKey, workerInstance);

  // Multi-instance RPC still appends its clicked instance after a worker open.
  const multi = summary("release:tasks", { status: "running" });
  let multiState = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: { apps: [multi], diagnostics: [] },
  });
  multiState = appPlatformReducer(multiState, {
    type: "opened",
    record: openRecord(multi),
    source: "worker",
  });
  const first = multiState.open[0].instanceId;
  multiState = appPlatformReducer(multiState, {
    type: "opened",
    record: openRecord(multi),
    instanceId: "click-2",
  });
  assert.equal(multiState.open.length, 2);
  assert.equal(multiState.open[0].instanceId, first);
  assert.equal(multiState.selectedKey, "click-2");
});

test("launch tickets survive SSE merges, refresh replaces them and first-open uses SSE ticket", () => {
  const terminal = summary("release:terminal", {
    status: "running",
    multiInstance: false,
  });
  const launchUrl = "/apps/__launch";
  const future = "2099-12-24T10:00:00Z";
  const expired = "2000-01-01T00:00:00Z";
  const ticketRecord = (ticket?: string, expiresAt?: string): AppOpenRecord => ({
    ...openRecord(terminal),
    ...(ticket ? { launch_url: launchUrl, launch_ticket: ticket } : {}),
    ...(expiresAt ? { ticket_expires_at: expiresAt } : {}),
  });

  let state = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: { apps: [terminal], diagnostics: [] },
  });
  state = appPlatformReducer(state, {
    type: "opened",
    record: ticketRecord("lt_first", future),
    instanceId: "term-rpc",
  });
  assert.equal(state.open[0].launch_ticket, "lt_first");
  assert.equal(state.open[0].launch_url, launchUrl);

  // Singleton RPC return followed by an SSE app-open without a ticket keeps it.
  state = appPlatformReducer(state, {
    type: "opened",
    record: ticketRecord(),
  });
  assert.equal(state.open.length, 1);
  assert.equal(state.open[0].instanceId, "term-rpc");
  assert.equal(state.open[0].launch_ticket, "lt_first");
  assert.equal(state.open[0].launch_url, launchUrl);
  assert.equal(state.open[0].ticket_expires_at, future);

  // An event carrying launch_url but no ticket also keeps the existing ticket
  // and its launch URL.
  state = appPlatformReducer(state, {
    type: "opened",
    record: { ...openRecord(terminal), launch_url: "/apps/__launch_stale" },
  });
  assert.equal(state.open[0].launch_ticket, "lt_first");
  assert.equal(state.open[0].launch_url, launchUrl);

  // A blank ticket never clears the stored one.
  state = appPlatformReducer(state, {
    type: "opened",
    record: { ...openRecord(terminal), launch_ticket: "   " },
  });
  assert.equal(state.open[0].launch_ticket, "lt_first");

  // A later SSE app-open with a new ticket is ignored while the existing
  // ticket is still usable, for both worker and plain events.
  state = appPlatformReducer(state, {
    type: "opened",
    record: ticketRecord("lt_sse_worker", future),
    source: "worker",
  });
  assert.equal(state.open[0].launch_ticket, "lt_first");
  assert.equal(state.open[0].ticket_expires_at, future);
  state = appPlatformReducer(state, {
    type: "opened",
    record: ticketRecord("lt_sse_plain", future),
  });
  assert.equal(state.open[0].launch_ticket, "lt_first");

  // Refresh is explicit: it replaces ticket, URL and expiry.
  state = appPlatformReducer(state, {
    type: "opened",
    record: ticketRecord("lt_second", future),
    instanceId: "term-rpc",
    replaceTicket: true,
  });
  assert.equal(state.open[0].launch_ticket, "lt_second");
  assert.equal(state.open[0].launch_url, launchUrl);
  assert.equal(state.open[0].ticket_expires_at, future);

  // A new ticket without launch_url preserves the existing launch_url.
  state = appPlatformReducer(state, {
    type: "opened",
    record: {
      ...openRecord(terminal),
      launch_ticket: "lt_third",
    },
    instanceId: "term-rpc",
    replaceTicket: true,
  });
  assert.equal(state.open[0].launch_ticket, "lt_third");
  assert.equal(state.open[0].launch_url, launchUrl);

  // An expired existing ticket yields to the next SSE ticket.
  let expiring = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: { apps: [terminal], diagnostics: [] },
  });
  expiring = appPlatformReducer(expiring, {
    type: "opened",
    record: ticketRecord("lt_old", expired),
    instanceId: "term-expired",
  });
  assert.equal(hasUsableLaunchTicket(expiring.open[0]), false);
  expiring = appPlatformReducer(expiring, {
    type: "opened",
    record: ticketRecord("lt_fresh", future),
    source: "worker",
  });
  assert.equal(expiring.open[0].launch_ticket, "lt_fresh");
  assert.equal(expiring.open[0].ticket_expires_at, future);

  // Worker first open (no existing tab) uses the SSE ticket.
  let worker = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: { apps: [terminal], diagnostics: [] },
  });
  worker = appPlatformReducer(worker, {
    type: "opened",
    record: ticketRecord("lt_worker_sse", future),
    source: "worker",
  });
  assert.equal(worker.open.length, 1);
  assert.equal(worker.open[0].launch_ticket, "lt_worker_sse");
  assert.equal(worker.open[0].launch_url, launchUrl);

  // SSE tickets are always dropped so each client exchanges its own RPC ticket.
  const stripped = appOpenRecordForEvent(
    ticketRecord("lt_sse_first", future),
  );
  assert.equal(stripped.launch_ticket, undefined);
  assert.equal(stripped.launch_url, undefined);
  assert.equal(
    appOpenRecordForEvent(ticketRecord("lt_worker_keep", future), "worker")
      .launch_ticket,
    undefined,
  );

  let raced = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: { apps: [terminal], diagnostics: [] },
  });
  raced = appPlatformReducer(raced, {
    type: "opened",
    record: appOpenRecordForEvent(ticketRecord("lt_sse_first", future)),
    instanceId: "term-race",
  });
  assert.equal(hasUsableLaunchTicket(raced.open[0]), false);
  raced = appPlatformReducer(raced, {
    type: "opened",
    record: ticketRecord("lt_rpc", future),
    instanceId: "term-race",
    replaceTicket: true,
  });
  assert.equal(raced.open.length, 1);
  assert.equal(raced.open[0].launch_ticket, "lt_rpc");
});

test("AppPane launch frame key and ticket delivery ignore replacement tickets", () => {
  const frameSrc = "https://chat-nodes.example.com/n/xgrass-test/apps/__launch";
  // Ticket text is not part of the iframe key, so SSE ticket changes keep the
  // same key and do not remount the running frame.
  const firstTicketKey = launchIframeKey(frameSrc, 0);
  const afterSseTicketKey = launchIframeKey(frameSrc, 0);
  assert.equal(firstTicketKey, afterSseTicketKey);
  assert.notEqual(launchIframeKey(frameSrc, 1), firstTicketKey);
  assert.equal(launchIframeKey(frameSrc, undefined), `${frameSrc}-0`);

  const frameA = {};
  const frameB = {};
  // First successful ticket is delivered per frame; only a new frame element
  // (refresh remount) may receive a ticket again. Ready pings may repeat the
  // same frame while handshake is still pending.
  assert.equal(shouldDeliverLaunchTicket(undefined, frameA), true);
  assert.equal(shouldDeliverLaunchTicket(frameA, frameA), false);
  assert.equal(shouldDeliverLaunchTicket(frameA, frameA, { repeat: true }), true);
  assert.equal(shouldDeliverLaunchTicket(frameA, frameB), true);
  assert.equal(shouldDeliverLaunchTicket(undefined, undefined), false);
});

test("host activity cache merges concurrent calls by callId and ignores duplicates", () => {
  const first = {
    callId: "c1",
    source: "worker",
    server: "app-terminal-pty",
    tool: "write",
    phase: "started" as const,
    ts: 10,
  };
  const second = {
    callId: "c2",
    source: "worker",
    server: "app-terminal-pty",
    tool: "read",
    phase: "started" as const,
    ts: 11,
  };
  let cache: Record<string, AppActivityCache> = {};
  cache = applyAppActivity(cache, "release:terminal", first);
  cache = applyAppActivity(cache, "release:terminal", second);
  assert.deepEqual(
    cache["release:terminal"].active.map((event) => event.callId),
    ["c1", "c2"],
  );
  cache = applyAppActivity(cache, "release:terminal", {
    ...first,
    phase: "succeeded",
    ts: 20,
    detail: { sessionId: "term-1", submitted: true },
  });
  assert.deepEqual(
    cache["release:terminal"].active.map((event) => event.callId),
    ["c2"],
  );
  assert.equal(cache["release:terminal"].recent[0].phase, "succeeded");
  const same = applyAppActivity(cache, "release:terminal", {
    ...first,
    phase: "succeeded",
    ts: 20,
    detail: { sessionId: "term-1", submitted: true },
  });
  assert.equal(same, cache);
  // Another app key has its own cache entry.
  cache = applyAppActivity(cache, "dev:1:other", first);
  assert.equal(cache["dev:1:other"].active.length, 1);
  assert.equal(cache["release:terminal"].active.length, 1);
  const cleared = clearAppActivity(cache, "release:terminal");
  assert.equal(Object.hasOwn(cleared, "release:terminal"), false);
  assert.ok(cleared["dev:1:other"]);
});

test("tasks preview messages require selected builtin release:tasks, matching origin and live frame source", () => {
  const tasks = summary("release:tasks", {
    builtin: true,
    multiInstance: false,
    status: "running",
  });
  assert.equal(tasks.key, "release:tasks");
  const record = openRecord(tasks);
  assert.equal(record.url.startsWith("http://127.0.0.1:4567/"), true);
  const frameWindow = { name: "live-tasks-frame" };
  const otherWindow = { name: "other-frame" };
  const event = {
    source: frameWindow,
    origin: "http://127.0.0.1:4567",
    data: { type: "xgrass.openTaskPreview", taskId: 12 },
  };
  const baseContext = {
    selected: true,
    record,
    expectedSource: frameWindow,
  };
  assert.deepEqual(parseTasksPreviewMessage(event, baseContext), { taskId: 12 });
  assert.deepEqual(validateTasksPreviewMessage(event, baseContext), {
    taskId: 12,
  });
  assert.deepEqual(
    parseTasksPreviewMessage(
      { ...event, data: { type: "xgrass.openTaskPreview", taskId: 12, focusSeq: 7 } },
      baseContext,
    ),
    { taskId: 12, focusSeq: 7 },
  );
  // Same gateway origin but a different window (sibling iframe / old frame).
  assert.equal(
    parseTasksPreviewMessage({ ...event, source: otherWindow }, baseContext),
    null,
  );
  assert.equal(
    parseTasksPreviewMessage(event, { ...baseContext, expectedSource: otherWindow }),
    null,
  );
  assert.equal(
    parseTasksPreviewMessage(event, { ...baseContext, expectedSource: null }),
    null,
  );
  // Wrong origin.
  assert.equal(
    parseTasksPreviewMessage({ ...event, origin: "http://127.0.0.1:9999" }, baseContext),
    null,
  );
  assert.equal(
    parseTasksPreviewMessage({ ...event, origin: "https://evil.example" }, baseContext),
    null,
  );
  // Non-builtin same app key, or another builtin app key.
  assert.equal(
    parseTasksPreviewMessage(event, {
      ...baseContext,
      record: { ...record, app: { ...tasks, builtin: false } },
    }),
    null,
  );
  assert.equal(
    parseTasksPreviewMessage(event, {
      ...baseContext,
      record: { ...record, app: { ...tasks, builtin: undefined } },
    }),
    null,
  );
  const otherApp = summary("release:terminal", { builtin: true });
  assert.equal(
    parseTasksPreviewMessage(event, {
      ...baseContext,
      record: { ...openRecord(otherApp), app: { ...otherApp, builtin: true } },
    }),
    null,
  );
  // Library may also navigate back to the same task detail.
  const library = summary("release:library", { builtin: true });
  assert.deepEqual(
    parseTasksPreviewMessage(event, {
      ...baseContext,
      record: { ...openRecord(library), app: { ...library, builtin: true } },
    }),
    { taskId: 12 },
  );
  // Hidden / closed tab or missing record.
  assert.equal(
    parseTasksPreviewMessage(event, { ...baseContext, selected: false }),
    null,
  );
  assert.equal(
    parseTasksPreviewMessage(event, { ...baseContext, record: null }),
    null,
  );
  assert.equal(parseTasksPreviewMessage(event, null), null);
  // Invalid record URLs are ignored even if the source matches.
  for (const badUrl of ["", "not a url", "javascript:alert(1)", "file:///tmp/x", "null"]) {
    assert.equal(
      parseTasksPreviewMessage(event, {
        ...baseContext,
        record: { ...record, url: badUrl },
      }),
      null,
      badUrl,
    );
  }
  // Malformed payloads.
  const badPayloads = [
    null,
    undefined,
    {},
    [],
    "xgrass.openTaskPreview",
    { type: "xgrass.openTaskPreview" },
    { type: "xgrass.openTaskPreview", taskId: "12" },
    { type: "xgrass.openTaskPreview", taskId: -1 },
    { type: "xgrass.openTaskPreview", taskId: 0 },
    { type: "xgrass.openTaskPreview", taskId: 1.5 },
    { type: "xgrass.openTaskPreview", taskId: Number.NaN },
    { type: "xgrass.openTaskPreview", taskId: Number.MAX_SAFE_INTEGER + 1 },
    { type: "xgrass.openTaskPreview", taskId: 12, focusSeq: 0 },
    { type: "xgrass.openTaskPreview", taskId: 12, focusSeq: -1 },
    { type: "xgrass.openTaskPreview", taskId: 12, focusSeq: 1.5 },
    { type: "xgrass.openTaskPreview", taskId: 12, focusSeq: "2" },
    { type: "xgrass.openTaskPreview", taskId: 12, focusSeq: Number.MAX_SAFE_INTEGER + 1 },
    { type: "other", taskId: 12 },
  ];
  for (const bad of badPayloads) {
    assert.equal(parseTasksOpenPreviewPayload(bad), null, JSON.stringify(bad));
    assert.equal(
      parseTasksPreviewMessage({ ...event, data: bad }, baseContext),
      null,
      JSON.stringify(bad),
    );
  }
  assert.equal(positiveSafeTaskId(1), 1);
  assert.equal(positiveSafeTaskId("1"), null);
  assert.equal(gatewayOriginFromUrl(record.url), "http://127.0.0.1:4567");
  assert.equal(gatewayOriginFromUrl("bad"), null);
  assert.equal(gatewayOriginFromUrl("ftp://127.0.0.1/x"), null);
  assert.deepEqual(tasksActiveMessage(true), {
    type: TASKS_ACTIVE_MESSAGE,
    active: true,
  });
  assert.deepEqual(tasksActiveMessage(false), {
    type: "xgrass.tasksActive",
    active: false,
  });
  assert.deepEqual(appVisibilityMessage(true), {
    type: "xgrass.app.visibility",
    visible: true,
  });
  assert.deepEqual(appVisibilityMessage(false), {
    type: "xgrass.app.visibility",
    visible: false,
  });
});

test("tasks focusSeq dedupes within one run URL and resets on a new run URL", () => {
  assert.equal(Number.isSafeInteger(Number.MAX_SAFE_INTEGER), true);
  let state = emptyTasksFocusSeqState();
  const run1 = "http://127.0.0.1:4567/apps/release/tasks/ui/ui/index.html#tasksAccess=run1";
  const run2 = "http://127.0.0.1:4567/apps/release/tasks/ui/ui/index.html#tasksAccess=run2";
  let result = acceptTasksFocusSeq(state, run1, 5);
  assert.deepEqual(result, {
    state: { url: run1, maxSeq: 5 },
    accepted: true,
  });
  state = result.state;
  // Duplicate or older focus seq in the same run (for example iframe refresh
  // replaying the long-poll intent) is rejected.
  assert.equal(acceptTasksFocusSeq(state, run1, 5).accepted, false);
  assert.equal(acceptTasksFocusSeq(state, run1, 4).accepted, false);
  assert.equal(acceptTasksFocusSeq(state, run1, 5).state, state);
  result = acceptTasksFocusSeq(state, run1, 6);
  assert.equal(result.accepted, true);
  assert.equal(result.state.maxSeq, 6);
  // Invalid sequences never advance or reset.
  for (const bad of [0, -1, 1.5, Number.NaN, Number.MAX_SAFE_INTEGER + 1]) {
    const rejected = acceptTasksFocusSeq(
      result.state,
      run1,
      bad as unknown as number,
    );
    assert.equal(rejected.accepted, false);
    assert.equal(rejected.state, result.state);
  }
  // Stop/restart issues a new run URL; an old or new seq is accepted once.
  result = acceptTasksFocusSeq(result.state, run2, 1);
  assert.equal(result.accepted, true);
  assert.deepEqual(result.state, { url: run2, maxSeq: 1 });
  assert.equal(acceptTasksFocusSeq(result.state, run2, 1).accepted, false);
  assert.equal(acceptTasksFocusSeq(result.state, run2, 2).accepted, true);
  // Explicit run reset with the same URL isn't needed; a new URL resets.
  assert.equal(acceptTasksFocusSeq(result.state, run1, 7).accepted, true);
});

test("resolveNodeAppUrl joins apps paths onto path-prefixed node origins", () => {
  const nodesBase = "https://chat-nodes.example.com/n/4060ti";
  assert.equal(
    resolveNodeAppUrl("/apps/__launch", nodesBase),
    `${nodesBase}/apps/__launch`,
  );
  assert.equal(
    resolveNodeAppUrl("/apps/__launch", `${nodesBase}/`),
    `${nodesBase}/apps/__launch`,
  );
  assert.equal(
    resolveNodeAppUrl(
      "/apps/release/tasks/ui?ptyAccess=abc#tasksAccess=x",
      nodesBase,
    ),
    `${nodesBase}/apps/release/tasks/ui?ptyAccess=abc#tasksAccess=x`,
  );
  // Stale loopback gateway URLs are re-hosted on the selected node base.
  assert.equal(
    resolveNodeAppUrl(
      "http://127.0.0.1:9/apps/release/tasks/ui",
      nodesBase,
    ),
    `${nodesBase}/apps/release/tasks/ui`,
  );
  // A chat-SPA absolute URL must never keep its host/scheme.
  assert.equal(
    resolveNodeAppUrl(
      "http://chat.example.com/apps/release/tasks/ui/app.js",
      nodesBase,
    ),
    `${nodesBase}/apps/release/tasks/ui/app.js`,
  );
  assert.equal(
    resolveNodeAppUrl(
      "https://evil.example/apps/release/tasks/ui",
      nodesBase,
    ),
    `${nodesBase}/apps/release/tasks/ui`,
  );
  // LAN/direct node origin has no relay path prefix.
  assert.equal(
    resolveNodeAppUrl("/apps/__launch", "http://127.0.0.1:4567"),
    "http://127.0.0.1:4567/apps/__launch",
  );
  // The Vite/Tauri shell origin must never become the app iframe.
  assert.equal(
    resolveNodeAppUrl("/apps/__launch", "http://127.0.0.1:1420"),
    null,
  );
  assert.equal(
    resolveNodeAppUrl("/apps/__launch", "http://localhost:1420"),
    null,
  );
  assert.equal(
    resolveLaunchPageUrl("/apps/__launch", "http://127.0.0.1:1420"),
    null,
  );
  // Empty or non-http(s) origins reject relative paths rather than letting
  // the browser resolve `/apps/...` against the parent SPA page.
  assert.equal(resolveNodeAppUrl("/apps/__launch", ""), null);
  assert.equal(resolveNodeAppUrl("/apps/__launch", null), null);
  assert.equal(resolveNodeAppUrl("/apps/__launch", undefined), null);
  assert.equal(resolveNodeAppUrl("/apps/__launch", "ftp://node.example"), null);
  assert.equal(resolveNodeAppUrl("/apps/__launch", "not a url"), null);
  // Only controlled /apps paths are allowed.
  assert.equal(resolveNodeAppUrl("/other/path", nodesBase), null);
  assert.equal(resolveNodeAppUrl("apps/__launch", nodesBase), null);
  assert.equal(resolveNodeAppUrl("javascript:alert(1)", nodesBase), null);
  assert.equal(
    resolveNodeAppUrl("https://evil.example/other", nodesBase),
    null,
  );
  // Regression guard: a leading `/` with URL() drops the relay path prefix
  // and lands on the SPA host root instead of `/n/<label>/apps/...`.
  assert.equal(
    new URL("/apps/__launch", `${nodesBase}/`).toString(),
    "https://chat-nodes.example.com/apps/__launch",
  );
  assert.equal(
    resolveNodeAppUrl("/apps/__launch", nodesBase),
    `${nodesBase}/apps/__launch`,
  );
  // `..` segments that escape the node path prefix are rejected.
  assert.equal(resolveNodeAppUrl("/apps/../../../outside", nodesBase), null);
  // Already-resolved relay URLs stay idempotent on a second resolution.
  // AppPane re-resolves the absolute URL `resolveAppRecord` already joined.
  assert.equal(
    resolveNodeAppUrl(`${nodesBase}/apps/__launch`, nodesBase),
    `${nodesBase}/apps/__launch`,
  );
  const resolvedLaunch = resolveNodeAppUrl("/apps/__launch", nodesBase);
  assert.equal(resolvedLaunch, `${nodesBase}/apps/__launch`);
  assert.ok(resolvedLaunch);
  assert.equal(resolveNodeAppUrl(resolvedLaunch, nodesBase), resolvedLaunch);
  assert.equal(
    resolveNodeAppUrl(resolveNodeAppUrl("/apps/__launch", nodesBase)!, nodesBase),
    `${nodesBase}/apps/__launch`,
  );
  // An attacker-controlled path prefix before /apps/ is discarded.
  assert.equal(
    resolveNodeAppUrl(
      "https://evil.example/n/attacker/apps/release/x/ui",
      nodesBase,
    ),
    `${nodesBase}/apps/release/x/ui`,
  );
  assert.equal(
    resolveNodeAppUrl(
      "https://evil.example/n/first/apps/x/apps/y",
      nodesBase,
    ),
    `${nodesBase}/apps/x/apps/y`,
  );
  // Handshake postMessage target is the iframe origin, not the chat SPA host.
  const launchSrc = resolveNodeAppUrl("/apps/__launch", nodesBase);
  assert.equal(
    gatewayOriginFromUrl(launchSrc ?? ""),
    "https://chat-nodes.example.com",
  );
  assert.equal(
    gatewayOriginFromUrl(`${nodesBase}/apps/__launch`),
    gatewayOriginFromUrl(`${nodesBase}/apps/release/terminal/ui/ui/index.html`),
  );
});

test("resolveNodeAppUrl rejects mixed-content http results on https pages", () => {
  const previous = Object.getOwnPropertyDescriptor(globalThis, "location");
  Object.defineProperty(globalThis, "location", {
    configurable: true,
    value: { protocol: "https:" },
  });
  try {
    assert.equal(
      resolveNodeAppUrl("/apps/__launch", "http://127.0.0.1:4567"),
      null,
    );
    assert.equal(
      resolveNodeAppUrl(
        "/apps/__launch",
        "https://chat-nodes.example.com/n/4060ti",
      ),
      "https://chat-nodes.example.com/n/4060ti/apps/__launch",
    );
  } finally {
    if (previous) {
      Object.defineProperty(globalThis, "location", previous);
    } else {
      Reflect.deleteProperty(globalThis, "location");
    }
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

test("app category keys use host locale while app.json i18n localizes names and search", () => {
  const t = translate.bind(null, "zh") as (key: string) => string;
  assert.equal(appCategoryText("system", t), "系统");
  assert.equal(appCategoryText("other", t), "其他");
  assert.equal(appCategoryText("", t), "其他");
  assert.equal(appCategoryText("custom-key", t), "custom-key");
  assert.equal(
    (en as Record<string, string>)["apps.category.system"],
    "System",
  );

  const browser = summary("release:browser", {
    name: "Browser",
    description: "Built-in Browser",
    i18n: {
      zh: { name: "浏览器", description: "内置浏览器" },
    },
  });
  assert.deepEqual(localizedAppText(browser, "zh"), {
    name: "浏览器",
    description: "内置浏览器",
  });
  assert.deepEqual(localizedAppText(browser, "en"), {
    name: "Browser",
    description: "Built-in Browser",
  });
  assert.deepEqual(localizedAppText({ ...browser, i18n: null }, "zh"), {
    name: "Browser",
    description: "Built-in Browser",
  });
  // Search matches both the default English and localized names/descriptions.
  assert.equal(filterApps([browser], "browser", "").length, 1);
  assert.equal(filterApps([browser], "浏览器", "").length, 1);
  assert.equal(filterApps([browser], "内置", "").length, 1);
});

test("launch pane only mounts /apps/__launch and never echoes raw URLs or credentials", () => {
  const nodesBase = "https://chat-nodes.example.com/n/4060ti";
  assert.equal(
    resolveLaunchPageUrl("/apps/__launch", nodesBase),
    `${nodesBase}/apps/__launch`,
  );
  // A direct app UI entry (including the valid nested static HTML) is never
  // mounted as the launch iframe.
  assert.equal(
    resolveLaunchPageUrl("/apps/release/tasks/ui/ui/index.html", nodesBase),
    null,
  );
  assert.equal(
    resolveLaunchPageUrl("/apps/dev/7/demo/ui/ui/index.html", nodesBase),
    null,
  );
  assert.equal(
    resolveLaunchPageUrl("javascript:alert(1)", nodesBase),
    null,
  );
  assert.equal(
    resolveLaunchPageUrl("/apps/__launch?ticket=secret#frag", nodesBase),
    null,
  );

  const launchBase = "http://127.0.0.1:9/n/tok/apps/__launch";
  const themed = new URL(
    withLaunchAppearance(launchBase, {
      theme: "light",
      palette: "warm",
      locale: "zh",
      fontSize: 16,
    }),
  );
  assert.equal(themed.searchParams.get("xgTheme"), "light");
  assert.equal(themed.searchParams.get("xgPalette"), "warm");
  assert.equal(themed.searchParams.get("xgLocale"), "zh");
  assert.equal(themed.searchParams.get("xgFontSize"), "16");
  assert.equal(withLaunchAppearance(launchBase, { theme: "neon" }), launchBase);
  assert.equal(withLaunchAppearance(launchBase, null), launchBase);
  const frozen = new Map<string, string>();
  assert.equal(
    freezeLaunchFrameSrc(frozen, "tab:0", themed.toString()),
    themed.toString(),
  );
  assert.equal(
    freezeLaunchFrameSrc(
      frozen,
      "tab:0",
      withLaunchAppearance(launchBase, { theme: "dark" }),
    ),
    themed.toString(),
    "a later theme switch must not remount the launch iframe",
  );

  assert.equal(isNativeProxyLaunchSrc(launchBase), true);
  assert.equal(isNativeProxyLaunchSrc(themed.toString()), true);
  assert.equal(isNativeProxyLaunchSrc("http://127.0.0.1:1420/apps/__launch"), false);
  assert.equal(isChatShellOrigin("http://tauri.localhost"), true);
  assert.equal(isChatShellOrigin("https://tauri.localhost"), true);
  assert.equal(isChatShellOrigin("http://127.0.0.1:4567"), false);

  const upgrade = new Map<string, string>();
  const shellLaunch = "http://127.0.0.1:1420/apps/__launch?xgTheme=dark";
  assert.equal(
    freezeLaunchFrameSrc(upgrade, "tab:shell", shellLaunch),
    null,
    "the chat SPA origin must never be frozen as an app iframe",
  );
  assert.equal(
    freezeLaunchFrameSrc(upgrade, "tab:shell", themed.toString()),
    themed.toString(),
  );
  const raced = new Map<string, string>();
  assert.equal(
    freezeLaunchFrameSrc(raced, "tab:race", "http://127.0.0.1:4567/apps/__launch"),
    "http://127.0.0.1:4567/apps/__launch",
  );
  assert.equal(
    freezeLaunchFrameSrc(raced, "tab:race", launchBase),
    launchBase,
    "a later native proxy URL must replace a node/SPA launch frame",
  );
  const rebound = new Map<string, string>();
  assert.equal(
    freezeLaunchFrameSrc(rebound, "tab:rebind", "http://127.0.0.1:1/n/a/apps/__launch"),
    "http://127.0.0.1:1/n/a/apps/__launch",
  );
  assert.equal(
    freezeLaunchFrameSrc(rebound, "tab:rebind", "http://127.0.0.1:2/n/b/apps/__launch"),
    "http://127.0.0.1:2/n/b/apps/__launch",
    "a rebound native proxy (new port/token) must replace the frozen dead URL",
  );

  const loading = resolveAppPaneLaunch(
    { launch_url: undefined, launch_ticket: undefined, opening: true },
    nodesBase,
    null,
  );
  assert.equal(loading.loading, true);
  assert.equal(loading.frameSrc, null);
  assert.equal(loading.retryable, false);

  const missing = resolveAppPaneLaunch(
    {
      launch_url: "/apps/__launch",
      launch_ticket: undefined,
      opening: false,
      openError: null,
    },
    nodesBase,
    null,
  );
  assert.equal(missing.frameSrc, null);
  assert.equal(missing.reasonKey, "apps.launchMissing");
  assert.equal(missing.retryable, true);

  const invalid = resolveAppPaneLaunch(
    {
      launch_url: "/apps/release/tasks/ui/ui/index.html?ptyAccess=secret#tasksAccess=x",
      launch_ticket: "lt_valid",
      opening: false,
      openError: null,
    },
    nodesBase,
    null,
  );
  assert.equal(invalid.frameSrc, null);
  assert.equal(invalid.reasonKey, "apps.launchInvalid");
  assert.equal(JSON.stringify(invalid).includes("secret"), false);

  const ready = resolveAppPaneLaunch(
    {
      launch_url: "/apps/__launch",
      launch_ticket: "lt_valid",
      opening: false,
      openError: null,
    },
    nodesBase,
    null,
  );
  assert.equal(ready.frameSrc, `${nodesBase}/apps/__launch`);
  assert.equal(ready.reasonKey, null);

  const rawError =
    "open http://127.0.0.1:4567/apps/release/tasks/ui/ui/index.html?ptyAccess=secret123#tasksAccess=hidden456 failed?tasksAccess=zzz";
  const safe = appErrorMessage(new Error(rawError));
  assert.equal(safe.includes("secret123"), false);
  assert.equal(safe.includes("hidden456"), false);
  assert.equal(safe.includes("zzz"), false);
  assert.equal(safe.includes("127.0.0.1"), false);
  assert.equal(redactAppErrorText("plain failure").includes("plain failure"), true);
});

test("selected visible tabs without a usable launch ticket auto-refresh once", () => {
  const future = "2099-12-24T10:00:00Z";
  const expired = "2000-01-01T00:00:00Z";
  const base = { selected: true, visible: true, attempted: false };

  // Missing or expired tickets need one fresh ticket.
  assert.equal(
    shouldAutoRefreshAppLaunch(
      { launch_ticket: undefined, opening: false },
      base,
    ),
    true,
  );
  assert.equal(
    shouldAutoRefreshAppLaunch(
      { launch_ticket: "lt_old", ticket_expires_at: expired, opening: false },
      base,
    ),
    true,
  );

  // Usable tickets, in-flight opens, hidden/unselected tabs and already
  // attempted instances never trigger another automatic refresh.
  assert.equal(
    shouldAutoRefreshAppLaunch(
      { launch_ticket: "lt_ok", ticket_expires_at: future, opening: false },
      base,
    ),
    false,
  );
  assert.equal(
    shouldAutoRefreshAppLaunch(
      { launch_ticket: undefined, opening: true },
      base,
    ),
    false,
  );
  assert.equal(
    shouldAutoRefreshAppLaunch(
      { launch_ticket: undefined, opening: false },
      { ...base, selected: false },
    ),
    false,
  );
  assert.equal(
    shouldAutoRefreshAppLaunch(
      { launch_ticket: undefined, opening: false },
      { ...base, visible: false },
    ),
    false,
  );
  assert.equal(
    shouldAutoRefreshAppLaunch(
      { launch_ticket: undefined, opening: false },
      { ...base, attempted: true },
    ),
    false,
  );
  assert.equal(
    shouldAutoRefreshAppLaunch(
      { launch_ticket: undefined, opening: false },
      { ...base, refreshing: true },
    ),
    false,
  );
  assert.equal(shouldAutoRefreshAppLaunch(null, base), false);
});

test("worker app-open plans a ticket RPC because auto-refresh skips opening tabs", () => {
  const browser = summary("release:browser", { status: "running" });
  const record = openRecord(browser);

  // First worker show: a new tab always needs a client-origin ticket.
  assert.deepEqual(
    planWorkerAppOpenTicket([], null, record, "browser-new"),
    { instanceId: "browser-new", needsTicket: true, isNewTab: true },
  );

  // After dispatch with awaitingTicket, opening is true and auto-refresh
  // still refuses — the handler must POST /api/apps/open itself.
  let state = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: { apps: [browser], diagnostics: [] },
  });
  const plan = planWorkerAppOpenTicket(
    state.open,
    state.selectedKey,
    record,
    "browser-1",
  );
  assert.equal(plan.needsTicket, true);
  state = appPlatformReducer(state, {
    type: "opened",
    record,
    source: "worker",
    awaitingTicket: plan.needsTicket || undefined,
    ...(plan.isNewTab ? { instanceId: plan.instanceId } : {}),
  });
  assert.equal(state.open.length, 1);
  assert.equal(state.open[0].instanceId, "browser-1");
  assert.equal(state.open[0].opening, true);
  assert.equal(state.open[0].launch_ticket, undefined);
  assert.equal(
    shouldAutoRefreshAppLaunch(state.open[0], {
      selected: true,
      visible: true,
      attempted: false,
    }),
    false,
  );

  // Existing tab with a usable ticket: do not POST again.
  const ticketed: AppTabRecord[] = [
    {
      ...openRecord(browser),
      instanceId: "browser-1",
      launch_ticket: "lt_ok",
      ticket_expires_at: "2099-12-24T10:00:00Z",
    },
  ];
  assert.deepEqual(
    planWorkerAppOpenTicket(ticketed, "browser-1", record, "browser-new"),
    { instanceId: "browser-1", needsTicket: false, isNewTab: false },
  );

  // Existing tab missing a ticket: reuse it and request.
  const missing: AppTabRecord[] = [
    { ...openRecord(browser), instanceId: "browser-1" },
  ];
  assert.deepEqual(
    planWorkerAppOpenTicket(missing, "browser-1", record, "browser-new"),
    { instanceId: "browser-1", needsTicket: true, isNewTab: false },
  );

  // Multi-instance: worker focuses the latest matching tab, not a new one.
  const two: AppTabRecord[] = [
    { ...openRecord(browser), instanceId: "browser-1" },
    { ...openRecord(browser), instanceId: "browser-2" },
  ];
  assert.deepEqual(
    planWorkerAppOpenTicket(two, "other", record, "browser-new"),
    { instanceId: "browser-2", needsTicket: true, isNewTab: false },
  );
  assert.deepEqual(
    planWorkerAppOpenTicket(two, "browser-1", record, "browser-new"),
    { instanceId: "browser-1", needsTicket: true, isNewTab: false },
  );

  // Handler must call requestAppTicket after dispatch; auto-refresh cannot.
  const host = readFileSync(new URL("./App.tsx", import.meta.url), "utf8");
  assert.match(host, /planWorkerAppOpenTicket/);
  assert.match(
    host,
    /if \(plan\.needsTicket\) \{\s*void requestAppTicket\(\{/,
  );
  assert.match(
    host,
    /existing: true,\s*\}\);/,
  );
  assert.match(host, /commitLiveStream,\s*requestAppTicket,/);
});

test("SSE-first and RPC-first app opens reuse one preallocated instance and one ticket", () => {
  const tasks = summary("release:tasks", {
    status: "running",
    builtin: true,
    multiInstance: false,
  });
  const future = "2099-12-24T10:00:00Z";
  const rpcRecord: AppOpenRecord = {
    ...openRecord(tasks),
    launch_url: "/apps/__launch",
    launch_ticket: "lt_tasks",
    ticket_expires_at: future,
  };
  const base = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: { apps: [tasks], diagnostics: [] },
  });

  // Event first: tab appears with the preallocated instanceId in loading state,
  // then the RPC fills in the ticket without adding or remounting a tab.
  let pending = beginPendingAppOpen([], tasks.key, "tasks-1", 3, 100);
  const eventFirst = consumePendingAppOpenEvent(pending, tasks.key);
  assert.equal(eventFirst.entry?.instanceId, "tasks-1");
  assert.equal(eventFirst.awaitingRpc, true);
  assert.equal(eventFirst.discard, false);
  assert.equal(eventFirst.entries.length, 1);
  pending = eventFirst.entries;
  let state = appPlatformReducer(base, {
    type: "opened",
    record: openRecord(tasks),
    instanceId: "tasks-1",
    awaitingTicket: true,
  });
  assert.equal(state.open.length, 1);
  assert.equal(state.open[0].instanceId, "tasks-1");
  assert.equal(state.open[0].opening, true);
  assert.equal(state.open[0].launch_ticket, undefined);

  const rpc = settlePendingAppOpenRpc(pending, "tasks-1", 3, true, 3, 110);
  assert.equal(rpc.accepted, true);
  assert.equal(rpc.entries.length, 0);
  state = appPlatformReducer(state, {
    type: "opened",
    record: rpcRecord,
    instanceId: "tasks-1",
    replaceTicket: true,
  });
  assert.equal(state.open.length, 1);
  assert.equal(state.open[0].instanceId, "tasks-1");
  assert.equal(state.open[0].launch_ticket, "lt_tasks");
  assert.equal(state.open[0].opening, false);
  assert.equal(state.open[0].openError, null);

  // RPC first: tab starts immediately; the late ordinary event is matched to
  // the same instance and keeps the usable ticket instead of replacing it.
  pending = beginPendingAppOpen([], tasks.key, "tasks-2", 4, 100);
  const rpcFirst = settlePendingAppOpenRpc(pending, "tasks-2", 4, true, 4, 110);
  assert.equal(rpcFirst.accepted, true);
  assert.equal(rpcFirst.entries.length, 1);
  assert.equal(rpcFirst.entry?.sseSettled, false);
  pending = rpcFirst.entries;
  let lateState = appPlatformReducer(base, {
    type: "opened",
    record: rpcRecord,
    instanceId: "tasks-2",
    replaceTicket: true,
  });
  assert.equal(lateState.open[0].launch_ticket, "lt_tasks");
  const lateEvent = consumePendingAppOpenEvent(pending, tasks.key);
  assert.equal(lateEvent.entry?.instanceId, "tasks-2");
  assert.equal(lateEvent.awaitingRpc, false);
  assert.equal(lateEvent.entries.length, 0);
  pending = lateEvent.entries;
  lateState = appPlatformReducer(lateState, {
    type: "opened",
    record: openRecord(tasks),
    instanceId: "tasks-2",
  });
  assert.equal(lateState.open.length, 1);
  assert.equal(lateState.open[0].instanceId, "tasks-2");
  assert.equal(lateState.open[0].launch_ticket, "lt_tasks");
  assert.equal(lateState.open[0].launch_url, "/apps/__launch");
  assert.notEqual(lateState.open[0].opening, true);
});

test("singleton clicks coalesce in flight, focus running tabs and retry the original missing-ticket instance", () => {
  const terminal = summary("release:terminal", {
    status: "stopped",
    multiInstance: false,
  });
  const running = { ...terminal, status: "running" as const };
  const expired = "2000-01-01T00:00:00Z";
  const future = "2099-12-24T10:00:00Z";

  const pending = beginPendingAppOpen([], terminal.key, "term-1", 1);
  assert.deepEqual(
    planAppOpen({
      key: terminal.key,
      apps: [terminal],
      open: [],
      pending,
      newInstanceId: "new-id",
    }),
    { mode: "coalesce", instanceId: "term-1" },
  );

  // Running singleton: only focus, even when the one-time ticket expired.
  const runningOpen: AppTabRecord[] = [
    {
      ...openRecord(running),
      instanceId: "term-1",
      launch_url: "/apps/__launch",
      launch_ticket: "lt_old",
      ticket_expires_at: expired,
    },
  ];
  assert.deepEqual(
    planAppOpen({
      key: terminal.key,
      apps: [running],
      open: runningOpen,
      pending: [],
      newInstanceId: "new-id",
    }),
    { mode: "select", instanceId: "term-1" },
  );

  // Running singleton that never received a ticket is still broken; request
  // one on the existing instance instead of selecting the error pane.
  const runningMissing: AppTabRecord[] = [
    { ...openRecord(running), instanceId: "term-1" },
  ];
  assert.deepEqual(
    planAppOpen({
      key: terminal.key,
      apps: [running],
      open: runningMissing,
      pending: [],
      newInstanceId: "new-id",
    }),
    { mode: "request", instanceId: "term-1", existing: true },
  );

  // Stopped singleton missing or expired ticket: request one new ticket for
  // the existing instance instead of appending a duplicate tab.
  const missingOpen: AppTabRecord[] = [
    { ...openRecord(terminal), instanceId: "term-1" },
  ];
  assert.deepEqual(
    planAppOpen({
      key: terminal.key,
      apps: [terminal],
      open: missingOpen,
      pending: [],
      newInstanceId: "new-id",
    }),
    { mode: "request", instanceId: "term-1", existing: true },
  );
  const expiredOpen: AppTabRecord[] = [
    {
      ...openRecord(terminal),
      instanceId: "term-1",
      launch_url: "/apps/__launch",
      launch_ticket: "lt_old",
      ticket_expires_at: expired,
    },
  ];
  assert.deepEqual(
    planAppOpen({
      key: terminal.key,
      apps: [terminal],
      open: expiredOpen,
      pending: [],
      newInstanceId: "new-id",
    }),
    { mode: "request", instanceId: "term-1", existing: true },
  );
  const usableOpen: AppTabRecord[] = [
    {
      ...openRecord(terminal),
      instanceId: "term-1",
      launch_url: "/apps/__launch",
      launch_ticket: "lt_ok",
      ticket_expires_at: future,
    },
  ];
  assert.deepEqual(
    planAppOpen({
      key: terminal.key,
      apps: [terminal],
      open: usableOpen,
      pending: [],
      newInstanceId: "new-id",
    }),
    { mode: "select", instanceId: "term-1" },
  );
  assert.deepEqual(
    planAppOpen({
      key: terminal.key,
      apps: [terminal],
      open: [],
      pending: [],
      newInstanceId: "new-id",
    }),
    { mode: "request", instanceId: "new-id", existing: false },
  );
});

test("failed app open becomes retryable on the same instance and one retry clears the error", () => {
  const terminal = summary("release:terminal", {
    status: "stopped",
    multiInstance: false,
  });
  const future = "2099-12-24T10:00:00Z";
  let state = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: { apps: [terminal], diagnostics: [] },
  });
  let pending = beginPendingAppOpen([], terminal.key, "term-1", 2, 100);
  const event = consumePendingAppOpenEvent(pending, terminal.key);
  pending = event.entries;
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(terminal),
    instanceId: "term-1",
    awaitingTicket: true,
  });
  const failed = settlePendingAppOpenRpc(pending, "term-1", 2, false, 2, 120);
  assert.equal(failed.accepted, true);
  assert.equal(failed.entries.length, 0);
  pending = failed.entries;
  state = appPlatformReducer(state, {
    type: "open-failed",
    instanceId: "term-1",
    message: "打开失败：network_error",
  });
  assert.equal(state.open.length, 1);
  assert.equal(state.open[0].opening, false);
  assert.equal(state.open[0].openError, "打开失败：network_error");

  // Re-click now plans a fresh ticket on the original tab; while that request
  // is in flight duplicate retries coalesce on its single pending entry.
  const retryPlan = planAppOpen({
    key: terminal.key,
    apps: [terminal],
    open: state.open,
    pending,
    newInstanceId: "new-id",
  });
  assert.deepEqual(retryPlan, {
    mode: "request",
    instanceId: "term-1",
    existing: true,
  });
  if (retryPlan.mode !== "request") return;
  pending = beginPendingAppOpen(
    pending,
    terminal.key,
    retryPlan.instanceId,
    2,
    130,
  );
  const active = pendingAppOpenForRpc(pending, "term-1");
  assert.ok(active);
  const secondRetry = planAppOpen({
    key: terminal.key,
    apps: [terminal],
    open: state.open,
    pending,
    newInstanceId: "new-id",
  });
  assert.deepEqual(secondRetry, { mode: "coalesce", instanceId: "term-1" });

  // Successful retry replaces the ticket and clears the panel error.
  const retried = settlePendingAppOpenRpc(
    pending,
    "term-1",
    2,
    true,
    2,
    140,
  );
  assert.equal(retried.accepted, true);
  state = appPlatformReducer(state, {
    type: "opened",
    record: {
      ...openRecord(terminal),
      launch_url: "/apps/__launch",
      launch_ticket: "lt_retry",
      ticket_expires_at: future,
    },
    instanceId: "term-1",
    replaceTicket: true,
  });
  assert.equal(state.open.length, 1);
  assert.equal(state.open[0].launch_ticket, "lt_retry");
  assert.equal(state.open[0].opening, false);
  assert.equal(state.open[0].openError, null);
});

test("worker opens keep their own ticket, do not consume pending user opens and isolate multi-instance tickets", () => {
  const tasks = summary("release:tasks", { status: "running" });
  const future = "2099-12-24T10:00:00Z";
  let state = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: { apps: [tasks], diagnostics: [] },
  });
  let pending = beginPendingAppOpen([], tasks.key, "user-1", 5, 100);

  // Worker open arrives while the user RPC is pending. It uses the event's own
  // worker ticket and must not consume the user's matching SSE entry.
  state = appPlatformReducer(state, {
    type: "opened",
    source: "worker",
    record: {
      ...openRecord(tasks),
      launch_url: "/apps/__launch",
      launch_ticket: "lt_worker",
      ticket_expires_at: future,
    },
  });
  assert.equal(state.open.length, 1);
  assert.equal(state.open[0].launch_ticket, "lt_worker");
  assert.equal(pending.length, 1);
  assert.equal(pending[0].sseSettled, false);

  // The user's own event matches its pending request and opens a separate
  // multi-instance tab in loading state until its RPC ticket arrives.
  const event = consumePendingAppOpenEvent(pending, tasks.key);
  assert.equal(event.entry?.instanceId, "user-1");
  assert.equal(event.awaitingRpc, true);
  pending = event.entries;
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(tasks),
    instanceId: "user-1",
    awaitingTicket: true,
  });
  assert.equal(state.open.length, 2);
  const workerTab = state.open.find((record) => record.launch_ticket === "lt_worker");
  const userTab = state.open.find((record) => record.instanceId === "user-1");
  assert.ok(workerTab);
  assert.ok(userTab);
  assert.equal(userTab.opening, true);

  // A second parallel user open gets its own instance/ticket; applying either
  // RPC never overwrites the other user or worker ticket.
  pending = beginPendingAppOpen(pending, tasks.key, "user-2", 5, 110);
  const secondEvent = consumePendingAppOpenEvent(pending, tasks.key);
  assert.equal(secondEvent.entry?.instanceId, "user-2");
  pending = secondEvent.entries;
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(tasks),
    instanceId: "user-2",
    awaitingTicket: true,
  });
  const firstRpc = settlePendingAppOpenRpc(pending, "user-1", 5, true, 5, 120);
  assert.equal(firstRpc.accepted, true);
  pending = firstRpc.entries;
  state = appPlatformReducer(state, {
    type: "opened",
    record: {
      ...openRecord(tasks),
      launch_url: "/apps/__launch",
      launch_ticket: "lt_user_1",
      ticket_expires_at: future,
    },
    instanceId: "user-1",
    replaceTicket: true,
  });
  const secondRpc = settlePendingAppOpenRpc(pending, "user-2", 5, true, 5, 130);
  assert.equal(secondRpc.accepted, true);
  pending = secondRpc.entries;
  state = appPlatformReducer(state, {
    type: "opened",
    record: {
      ...openRecord(tasks),
      launch_url: "/apps/__launch",
      launch_ticket: "lt_user_2",
      ticket_expires_at: future,
    },
    instanceId: "user-2",
    replaceTicket: true,
  });
  assert.equal(state.open.length, 3);
  assert.equal(
    state.open.find((record) => record.launch_ticket === "lt_worker")?.launch_ticket,
    "lt_worker",
  );
  assert.equal(
    state.open.find((record) => record.instanceId === "user-1")?.launch_ticket,
    "lt_user_1",
  );
  assert.equal(
    state.open.find((record) => record.instanceId === "user-2")?.launch_ticket,
    "lt_user_2",
  );
});

test("closing a tab or switching node discards late RPC and SSE responses", () => {
  const terminal = summary("release:terminal", {
    status: "running",
    multiInstance: false,
  });
  let state = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: { apps: [terminal], diagnostics: [] },
  });

  // SSE created a loading tab, then the user closed it before the RPC settled.
  let pending = beginPendingAppOpen([], terminal.key, "term-1", 7, 100);
  const event = consumePendingAppOpenEvent(pending, terminal.key);
  pending = event.entries;
  state = appPlatformReducer(state, {
    type: "opened",
    record: openRecord(terminal),
    instanceId: "term-1",
    awaitingTicket: true,
  });
  state = appPlatformReducer(state, { type: "closed", key: "term-1" });
  pending = cancelPendingAppOpens(pending, "term-1");
  assert.equal(pending[0].cancelled, true);
  assert.equal(pending.length, 1, "tombstone waits for the in-flight RPC");
  const lateRpc = settlePendingAppOpenRpc(pending, "term-1", 7, true, 7, 120);
  assert.equal(lateRpc.accepted, false);
  pending = lateRpc.entries;
  assert.equal(pending.length, 0);
  assert.equal(state.open.length, 0, "late RPC must not reopen the closed tab");

  // RPC returned first, then the tab closed before the late SSE arrived.
  pending = beginPendingAppOpen([], terminal.key, "term-2", 8, 200);
  const earlyRpc = settlePendingAppOpenRpc(pending, "term-2", 8, true, 8, 210);
  pending = earlyRpc.entries;
  assert.equal(pending.length, 1);
  state = appPlatformReducer(state, {
    type: "opened",
    record: {
      ...openRecord(terminal),
      launch_url: "/apps/__launch",
      launch_ticket: "lt_term",
      ticket_expires_at: "2099-12-24T10:00:00Z",
    },
    instanceId: "term-2",
    replaceTicket: true,
  });
  state = appPlatformReducer(state, { type: "closed", key: "term-2" });
  pending = cancelPendingAppOpens(pending, "term-2");
  assert.equal(pending[0].cancelled, true);
  const lateEvent = consumePendingAppOpenEvent(pending, terminal.key);
  assert.equal(lateEvent.discard, true);
  assert.equal(lateEvent.entries.length, 0);
  assert.equal(state.open.length, 0, "late SSE must not recreate the closed tab");

  // Node switch: a response from the previous connection generation is ignored.
  pending = beginPendingAppOpen([], terminal.key, "term-3", 9, 300);
  const oldNode = settlePendingAppOpenRpc(pending, "term-3", 9, true, 10, 310);
  assert.equal(oldNode.accepted, false);
  assert.equal(oldNode.entries.length, 0);

  // Stale tombstones are bounded while an active RPC is retained.
  const active = beginPendingAppOpen([], terminal.key, "term-4", 11, 1000);
  const stale = cancelPendingAppOpens(
    beginPendingAppOpen([], terminal.key, "term-5", 11, 1000),
    "term-5",
  );
  const pruned = prunePendingAppOpens(
    [...active, ...stale],
    1000 + 120_001,
  );
  assert.deepEqual(
    pruned.map((entry) => entry.instanceId),
    ["term-4"],
  );
});


test("desktop app proxy is enabled for Tauri connections with an API token", () => {
  assert.equal(shouldUseDesktopAppProxy(false, { local: false, source: "lan" }), false);
  assert.equal(shouldUseDesktopAppProxy(true, null), false);
  assert.equal(shouldUseDesktopAppProxy(true, { local: true, source: "sidecar" }), true);
  assert.equal(shouldUseDesktopAppProxy(true, { local: true, source: "manual", tokenKind: "api" }), true);
  assert.equal(shouldUseDesktopAppProxy(true, { local: false, source: "relay", tokenKind: "api" }), true);
  assert.equal(shouldUseDesktopAppProxy(true, { local: false, source: "lan", tokenKind: "api" }), true);
  assert.equal(shouldUseDesktopAppProxy(true, { local: false, source: "lan", tokenKind: "bootstrap" }), false);
  assert.equal(shouldUseDesktopAppProxy(true, { local: true, source: "sidecar", tokenKind: "bootstrap" }), false);
});

test("proxy binding reducer stores session id, ignores stale status and clears on close", () => {
  const app = summary("release:demo", { status: "running", uiType: "url" });
  const origin = "http://127.0.0.1:45123";
  const launchUrl = `${origin}/n/abc123/apps/__launch`;
  const proxy = {
    handle: "apx_1",
    launchUrl,
    origin,
    nodeId: "node-1",
    generation: 3,
    launchSeq: 5,
    phase: "establishing" as const,
    sessionId: null,
    errorCode: null,
  };
  let state = appPlatformReducer(EMPTY_APP_PLATFORM_STATE, {
    type: "list",
    payload: { apps: [app], diagnostics: [] },
  });
  state = appPlatformReducer(state, {
    type: "opened",
    record: { ...openRecord(app), launch_url: "/apps/__launch", launch_ticket: "lt_1" },
    instanceId: "inst-1",
    proxy,
  });
  assert.equal(state.open[0].proxy?.handle, "apx_1");
  assert.equal(resolveProxyLaunchPageUrl(proxy), launchUrl);
  assert.equal(resolveProxyLaunchPageUrl({ ...proxy, launchUrl: "https://evil.example/n/a/apps/__launch" }), null);
  assert.equal(resolveProxyLaunchPageUrl({ ...proxy, origin: "http://127.0.0.1:9" }), null);

  state = appPlatformReducer(state, {
    type: "proxy-status",
    instanceId: "inst-1",
    handle: "apx_1",
    nodeId: "node-1",
    generation: 3,
    launchSeq: 5,
    phase: "loading",
    sessionId: "asid_1",
  });
  assert.equal(state.open[0].proxy?.phase, "loading");
  assert.equal(state.open[0].proxy?.sessionId, "asid_1");

  // Stale callbacks from an older handle/sequence never mutate the new state.
  const before = state;
  state = appPlatformReducer(state, {
    type: "proxy-status",
    instanceId: "inst-1",
    handle: "apx_old",
    nodeId: "node-1",
    generation: 3,
    launchSeq: 4,
    phase: "failed",
    errorCode: "timeout",
  });
  assert.equal(state, before);

  state = appPlatformReducer(state, {
    type: "proxy-status",
    instanceId: "inst-1",
    handle: "apx_1",
    nodeId: "node-1",
    generation: 3,
    launchSeq: 5,
    phase: "loaded",
  });
  assert.equal(state.open[0].proxy?.phase, "loaded");
  assert.equal(state.open[0].proxy?.errorCode, null);

  state = appPlatformReducer(state, { type: "closed", key: "inst-1" });
  assert.deepEqual(state.open, []);
});

test("remote desktop launch must use the native loopback proxy, not the node origin", () => {
  const app = summary("release:tasks", { status: "running" });
  const lanOrigin = "https://192.168.1.50:3443";
  const relayOrigin = "https://chat-nodes.example.com/n/debian";
  const record = {
    ...openRecord(app),
    launch_url: "/apps/__launch",
    launch_ticket: "lt_1",
  };
  const lanDirect = resolveAppPaneLaunch(record, lanOrigin, null, { requireProxy: true });
  assert.equal(lanDirect.frameSrc, null);
  assert.equal(lanDirect.loading, true);
  const relayDirect = resolveAppPaneLaunch(record, relayOrigin, null, { requireProxy: true });
  assert.equal(relayDirect.frameSrc, null);
  const proxyOrigin = "http://127.0.0.1:45501";
  const proxied = resolveAppPaneLaunch(
    {
      ...record,
      proxy: {
        handle: "apx_1",
        launchUrl: `${proxyOrigin}/n/tok/apps/__launch`,
        origin: proxyOrigin,
        nodeId: "node-1",
        generation: 1,
        launchSeq: 1,
        phase: "establishing",
      },
    },
    lanOrigin,
    null,
    { requireProxy: true },
  );
  assert.equal(proxied.frameSrc, `${proxyOrigin}/n/tok/apps/__launch`);
  assert.equal(visibleAppProxyPhase(record, { requireProxy: true, hasFrame: false, hasError: false }), "establishing");
  assert.equal(
    visibleAppProxyPhase(
      { ...record, proxy: { handle: "h", launchUrl: proxied.frameSrc!, origin: proxyOrigin, nodeId: "n", generation: 1, launchSeq: 1, phase: "loaded" } },
      { requireProxy: true, hasFrame: true, hasError: false },
    ),
    null,
  );
});

test("AppPane launch resolution prefers the native proxy and maps proxy failures", () => {
  const app = summary("release:demo", { status: "running" });
  const base = {
    ...openRecord(app),
    launch_url: "https://chat-nodes.example.com/n/label/apps/__launch",
    launch_ticket: "lt_1",
  };
  const origin = "http://127.0.0.1:45555";
  const proxy = {
    handle: "apx_1",
    launchUrl: `${origin}/n/tok/apps/__launch`,
    origin,
    nodeId: "node-1",
    generation: 1,
    launchSeq: 1,
    phase: "establishing" as const,
  };
  const withoutProxy = resolveAppPaneLaunch(base, "https://chat-nodes.example.com/n/label", null, {
    requireProxy: true,
  });
  assert.equal(withoutProxy.frameSrc, null);
  assert.equal(withoutProxy.loading, true);

  const withProxy = resolveAppPaneLaunch({ ...base, proxy }, "https://chat-nodes.example.com/n/label", null, {
    requireProxy: true,
  });
  assert.equal(withProxy.frameSrc, proxy.launchUrl);
  assert.equal(withProxy.loading, false);
  assert.equal(
    visibleAppProxyPhase(
      { proxy: { ...proxy, phase: "loading" } },
      { requireProxy: true, hasFrame: true, hasError: true },
    ),
    null,
    "a failed entry retry must not leave the loading banner above the error",
  );

  const failed = resolveAppPaneLaunch(
    { ...base, proxy: { ...proxy, phase: "failed", errorCode: "session_invalid" } },
    "https://chat-nodes.example.com/n/label",
    null,
    { requireProxy: true },
  );
  assert.equal(failed.frameSrc, null);
  assert.equal(failed.reasonKey, "apps.proxyError.sessionExpired");
  assert.equal(failed.retryable, true);
  assert.equal(appProxyErrorReasonKey("certificate_untrusted"), "apps.proxyError.certificate");
  assert.equal(appProxyErrorReasonKey("origin_mismatch"), "apps.proxyError.originMismatch");
  assert.equal(appProxyErrorReasonKey("app_not_started"), "apps.proxyError.appNotStarted");
  assert.equal(appProxyErrorReasonKey("service_unavailable"), "apps.proxyError.serviceUnavailable");
  assert.equal(appProxyErrorReasonKey("timeout"), "apps.proxyError.timeout");
});

test("loaded proxy sessions never auto-refresh after ticket expiry; failed proxies recover once", () => {
  const expired = "2000-01-01T00:00:00Z";
  const proxy = {
    handle: "apx_1",
    launchUrl: "http://127.0.0.1:45555/n/tok/apps/__launch",
    origin: "http://127.0.0.1:45555",
    nodeId: "node-1",
    generation: 1,
    launchSeq: 1,
    phase: "loaded" as const,
  };
  const record = {
    opening: false,
    launch_ticket: "lt_old",
    ticket_expires_at: expired,
    proxy,
  };
  assert.equal(
    shouldAutoRefreshAppLaunch(record, {
      selected: true,
      visible: true,
      attempted: false,
      refreshing: false,
    }),
    false,
  );
  assert.equal(
    shouldAutoRecoverAppProxy(
      { proxy: { ...proxy, phase: "failed", errorCode: "timeout" } },
      { selected: true, visible: true, attempted: false },
    ),
    true,
  );
  assert.equal(
    shouldAutoRecoverAppProxy(
      { proxy: { ...proxy, phase: "failed", errorCode: "timeout" } },
      { selected: true, visible: true, attempted: true },
    ),
    false,
  );
  assert.equal(
    shouldAutoRecoverAppProxy(
      { proxy: { ...proxy, phase: "failed", errorCode: "certificate_untrusted" } },
      { selected: true, visible: true, attempted: false },
    ),
    false,
  );
});

test("Tasks preview validation accepts the proxy iframe origin and rejects stale node origin", () => {
  const tasks = summary("release:tasks", { status: "running", builtin: true });
  const record = openRecord(tasks);
  const frame = {};
  const event = {
    source: frame,
    origin: "http://127.0.0.1:4567",
    data: { type: "xgrass.openTaskPreview", taskId: 12 },
  };
  const baseContext = {
    selected: true,
    record,
    expectedSource: frame,
  };
  assert.deepEqual(parseTasksPreviewMessage(event, baseContext), { taskId: 12 });
  assert.deepEqual(
    parseTasksPreviewMessage(
      { ...event, origin: "http://127.0.0.1:45555" },
      { ...baseContext, expectedOrigin: "http://127.0.0.1:45555" },
    ),
    { taskId: 12 },
  );
  assert.equal(
    parseTasksPreviewMessage(
      event,
      { ...baseContext, expectedOrigin: "http://127.0.0.1:45555" },
    ),
    null,
  );
});


test("library and tasks cross-app navigation messages only accept trusted apps and safe ids", () => {
  const validate = (
    app: ReturnType<typeof summary>,
    data: unknown,
  ) => {
    const record = openRecord(app);
    const frame = {};
    const context = { selected: true, record, expectedSource: frame };
    const event = { source: frame, origin: "http://127.0.0.1:4567", data };
    return {
      knowledge: parseOpenKnowledgeImportMessage(event, context),
      task: parseOpenLibraryTaskMessage(event, context),
      context,
      event,
    };
  };
  const library = summary("release:library", { builtin: true });
  const ok = validate(library, {
    type: "xgrass.openKnowledgeImport",
    artifactId: "art-abc123",
    filename: "report.md",
    taskId: 7,
  });
  assert.deepEqual(ok.knowledge, {
    artifactId: "art-abc123",
    filename: "report.md",
    taskId: 7,
  });
  assert.equal(ok.task, null);
  // Wrong app, wrong origin, hidden tab and malformed ids reject.
  const tasks = summary("release:tasks", { builtin: true });
  assert.equal(
    validate(tasks, { type: "xgrass.openKnowledgeImport", artifactId: "art-1" }).knowledge,
    null,
  );
  assert.equal(
    parseOpenKnowledgeImportMessage(
      { ...ok.event, origin: "https://evil.example" },
      ok.context,
    ),
    null,
  );
  assert.equal(
    parseOpenKnowledgeImportMessage(ok.event, { ...ok.context, selected: false }),
    null,
  );
  for (const artifactId of ["", "   ", "../x", "x".repeat(200), 12, null]) {
    assert.equal(
      validate(library, { type: "xgrass.openKnowledgeImport", artifactId }).knowledge,
      null,
    );
  }
  const taskRequest = validate(tasks, { type: "xgrass.openLibraryTask", taskId: 9 });
  assert.equal(taskRequest.task, 9);
  assert.equal(taskRequest.knowledge, null);
  assert.equal(
    validate(tasks, { type: "xgrass.openLibraryTask", taskId: "9" }).task,
    null,
  );
  assert.equal(
    validate(library, { type: "xgrass.openLibraryTask", taskId: 9 }).task,
    null,
  );
});

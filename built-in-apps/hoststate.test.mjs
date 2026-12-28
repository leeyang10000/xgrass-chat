import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, existsSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const ui = (id, file) => join(here, id, "app", "ui", file);
const read = (id, file) => readFileSync(ui(id, file), "utf8");
const HostState = require(ui("knowledge", "hoststate.js"));
const BASE = "/apps/release/demo";
const PERSISTENT_APPS = ["library", "browser", "terminal"];

// --------------------------------------------------------------- test doubles
const tick = async () => {
  for (let i = 0; i < 4; i += 1) await new Promise((resolve) => setImmediate(resolve));
};

function fakeTimers() {
  let now = 0;
  let id = 0;
  const map = new Map();
  return {
    setTimeout(fn, ms) {
      id += 1;
      map.set(id, { at: now + Math.max(0, Number(ms) || 0), fn });
      return id;
    },
    clearTimeout(handle) { map.delete(handle); },
    pending() { return map.size; },
    async advance(ms) {
      const target = now + ms;
      for (;;) {
        let next = null;
        for (const [key, timer] of map) {
          if (timer.at <= target && (!next || timer.at < next.timer.at)) next = { key, timer };
        }
        if (!next) break;
        map.delete(next.key);
        now = next.timer.at;
        next.timer.fn();
        await tick();
      }
      now = target;
      await tick();
    },
  };
}

const res = (status, body) => ({ ok: status >= 200 && status < 300, status, json: async () => body });

function makeHost({ revision = 0, state = {} } = {}) {
  const host = { revision, state: { ...state }, calls: [], script: [], down: false };
  host.put = (body) => {
    if (body.expectedRevision !== host.revision) {
      return res(409, { code: "conflict", revision: host.revision, state: { ...host.state } });
    }
    Object.assign(host.state, body.set);
    for (const key of body.remove) delete host.state[key];
    host.revision += 1;
    return res(200, { revision: host.revision, state: { ...host.state } });
  };
  host.fetch = async (url, init = {}) => {
    const call = { url, method: init.method || "GET", body: init.body ? JSON.parse(init.body) : null, init };
    host.calls.push(call);
    if (host.down) throw new TypeError("network down");
    const step = host.script.shift();
    if (step) return step(call);
    if (call.method === "GET") return res(200, { revision: host.revision, state: { ...host.state } });
    return host.put(call.body);
  };
  host.puts = () => host.calls.filter((call) => call.method === "PUT");
  host.gets = () => host.calls.filter((call) => call.method === "GET");
  return host;
}

function makeStorage(initial = {}) {
  const data = { ...initial };
  return {
    data,
    getItem: (key) => (Object.prototype.hasOwnProperty.call(data, key) ? data[key] : null),
    removeItem: (key) => { delete data[key]; },
    setItem: () => { throw new Error("localStorage must never be written by the host state module"); },
  };
}

async function boot(host, { base = BASE, storage = makeStorage() } = {}) {
  const timers = fakeTimers();
  const hs = HostState.create({
    fetch: host.fetch,
    setTimeout: timers.setTimeout,
    clearTimeout: timers.clearTimeout,
    storage,
  });
  hs.start({ base });
  await hs.ready;
  await tick();
  return { hs, timers, storage };
}

function captureWarnings() {
  const original = console.warn;
  const warnings = [];
  console.warn = (message) => { warnings.push(String(message)); };
  return { warnings, restore() { console.warn = original; } };
}

// ----------------------------------------------------------------------- core
test("the module publishes window.XgrassHostState and loads state through GET {base}/host/state", async () => {
  assert.equal(globalThis.XgrassHostState, HostState);
  for (const name of ["start", "get", "set", "remove", "onChange", "dispose", "migrateLegacy", "create"]) {
    assert.equal(typeof HostState[name], "function", name);
  }
  assert.ok(HostState.ready instanceof Promise);
  const host = makeHost({ revision: 5, state: { "library.view": "table" } });
  const { hs } = await boot(host);
  assert.equal(host.gets()[0].url, `${BASE}/host/state`);
  assert.equal(hs.get("library.view", "grid"), "table");
  assert.equal(hs.get("missing", "fallback"), "fallback");
  assert.equal(hs.isLoaded(), true);
});

test("writes are merged and sent as one debounced PUT carrying the loaded revision", async () => {
  const host = makeHost({ revision: 5, state: { gone: true } });
  const { hs, timers } = await boot(host);
  hs.set("a", 1);
  await timers.advance(100);
  hs.set("b", { x: [1, 2] });
  hs.set("a", 3);
  hs.remove("gone");
  await timers.advance(299);
  assert.equal(host.puts().length, 0, "debounce window not over yet");
  await timers.advance(1);
  assert.equal(host.puts().length, 1, "one PUT for all three writes");
  const put = host.puts()[0];
  assert.equal(put.url, `${BASE}/host/state`);
  assert.equal(put.init.headers["Content-Type"], "application/json");
  assert.deepEqual(put.body, { expectedRevision: 5, set: { a: 3, b: { x: [1, 2] } }, remove: ["gone"] });
  assert.deepEqual(host.state, { a: 3, b: { x: [1, 2] } });
  assert.equal(hs.revision(), 6);

  hs.set("a", 3); // identical and already stored: nothing to send
  await timers.advance(1000);
  assert.equal(host.puts().length, 1);
  hs.set("a", 4);
  await timers.advance(300);
  assert.equal(host.puts()[1].body.expectedRevision, 6, "the next PUT uses the revision of the last response");
});

test("get() hands out copies and a write during an in-flight PUT is sent afterwards", async () => {
  const host = makeHost();
  const { hs, timers } = await boot(host);
  hs.set("obj", { n: 1 });
  hs.get("obj").n = 99;
  assert.equal(hs.get("obj").n, 1);
  let release;
  host.script.push((call) => new Promise((resolve) => { release = () => resolve(host.put(call.body)); }));
  await timers.advance(300);
  hs.set("late", "yes");
  await timers.advance(300);
  assert.equal(host.puts().length, 1, "only one PUT in flight at a time");
  release();
  await tick();
  await timers.advance(300);
  assert.equal(host.puts().length, 2);
  assert.deepEqual(host.puts()[1].body.set, { late: "yes" });
  assert.deepEqual(host.state, { obj: { n: 1 }, late: "yes" });
});

test("a 409 merges the host state (local unsent changes win) and retries", async () => {
  const host = makeHost({ revision: 1, state: { k: "remote", other: "x" } });
  const { hs, timers } = await boot(host);
  const changes = [];
  hs.onChange((keys) => changes.push(keys));
  host.state.third = 1; // another client wrote meanwhile
  host.revision = 4;
  hs.set("k", "local");
  hs.set("mine", 1);
  await timers.advance(300);
  const puts = host.puts();
  assert.equal(puts.length, 2);
  assert.equal(puts[0].body.expectedRevision, 1);
  assert.equal(puts[1].body.expectedRevision, 4);
  assert.deepEqual(puts[1].body.set, { k: "local", mine: 1 });
  assert.deepEqual(host.state, { k: "local", other: "x", third: 1, mine: 1 });
  assert.equal(hs.get("k"), "local");
  assert.equal(hs.get("third"), 1);
  assert.deepEqual(changes, [["third"]], "only remote changes are reported, never our own writes");
});

test("conflicts retry at most 3 times, then back off and succeed later", async () => {
  const host = makeHost();
  const { hs, timers } = await boot(host);
  const statuses = [];
  hs.onStatus((status) => statuses.push(status));
  for (let i = 0; i < 4; i += 1) {
    host.script.push(() => res(409, { code: "conflict", revision: 10 + i, state: {} }));
  }
  hs.set("k", "v");
  await timers.advance(300);
  assert.deepEqual(host.puts().map((call) => call.body.expectedRevision), [0, 10, 11, 12], "1 try + 3 retries");
  assert.equal(hs.status(), "error");
  host.revision = 13;
  await timers.advance(999);
  assert.equal(host.puts().length, 4);
  await timers.advance(1);
  assert.equal(host.puts().length, 5);
  assert.equal(host.puts()[4].body.expectedRevision, 13);
  assert.deepEqual(host.state, { k: "v" });
  assert.deepEqual(statuses, ["error", "idle"]);
});

test("network failure keeps the value, never writes localStorage, and retries with backoff", async () => {
  const host = makeHost();
  const { hs, timers, storage } = await boot(host); // storage.setItem throws if touched
  const statuses = [];
  hs.onStatus((status) => statuses.push(status));
  host.down = true;
  hs.set("k", "v");
  await timers.advance(300);
  assert.equal(host.puts().length, 1);
  assert.equal(hs.status(), "error");
  assert.equal(hs.get("k"), "v", "the in-memory value survives");
  assert.deepEqual(storage.data, {});
  await timers.advance(999);
  assert.equal(host.puts().length, 1);
  await timers.advance(1);
  assert.equal(host.puts().length, 2, "first retry after 1 s");
  host.down = false;
  await timers.advance(1999);
  assert.equal(host.puts().length, 2);
  await timers.advance(1);
  assert.equal(host.puts().length, 3, "second retry after 2 s");
  assert.deepEqual(host.state, { k: "v" });
  assert.equal(hs.status(), "idle");
  assert.deepEqual(statuses, ["error", "idle"]);
  assert.equal(timers.pending(), 0);
});

test("a failed first load still resolves ready, then recovers when the host comes back", async () => {
  const host = makeHost({ revision: 2, state: { k: "host" } });
  host.down = true;
  const timers = fakeTimers();
  const hs = HostState.create({ fetch: host.fetch, setTimeout: timers.setTimeout, clearTimeout: timers.clearTimeout, storage: makeStorage() });
  const changes = [];
  hs.onChange((keys) => changes.push(keys));
  hs.start({ base: BASE });
  assert.equal(await hs.ready, false);
  assert.equal(hs.isLoaded(), false);
  assert.equal(hs.get("k", "fallback"), "fallback");
  host.down = false;
  await timers.advance(1000);
  assert.equal(hs.isLoaded(), true);
  assert.equal(hs.get("k"), "host");
  assert.deepEqual(changes, [["k"]]);
});

test("a permanent rejection drops that write, reports once and does not retry", async () => {
  const warn = captureWarnings();
  try {
    const host = makeHost();
    const { hs, timers } = await boot(host);
    host.script.push(() => res(413, { code: "payload_too_large" }));
    hs.set("k", "v");
    await timers.advance(300);
    assert.equal(hs.status(), "error");
    await timers.advance(120000);
    assert.equal(host.puts().length, 1, "no retry loop for a 4xx the host will keep refusing");
    assert.equal(timers.pending(), 0);
    assert.equal(hs.get("k"), "v");
    assert.equal(warn.warnings.length, 1);
  } finally {
    warn.restore();
  }
});

// ----------------------------------------------------------------- validation
test("invalid keys and values are dropped with a single warning per reason", async () => {
  const warn = captureWarnings();
  try {
    const host = makeHost();
    const { hs, timers } = await boot(host);
    const circular = {};
    circular.self = circular;
    assert.equal(hs.set("bad key", 1), false);
    assert.equal(hs.set("bad key", 2), false);
    assert.equal(hs.set("a/b", 1), false);
    assert.equal(hs.set("x".repeat(65), 1), false);
    assert.equal(hs.set("", 1), false);
    assert.equal(hs.set("big", "x".repeat(5000)), false);
    assert.equal(hs.set("fn", () => {}), false);
    assert.equal(hs.set("undef", undefined), false);
    assert.equal(hs.set("circular", circular), false);
    assert.equal(hs.remove("bad key"), false);
    assert.equal(hs.set("ok.key-1_2", "fine"), true);
    assert.equal(hs.set("k".repeat(64), 1), true);
    await timers.advance(300);
    assert.equal(host.puts().length, 1);
    assert.deepEqual(Object.keys(host.puts()[0].body.set).sort(), ["k".repeat(64), "ok.key-1_2"].sort());
    assert.equal(warn.warnings.filter((line) => line.includes("bad key")).length, 1, "same reason is warned once");
    assert.ok(warn.warnings.length >= 6 && warn.warnings.length <= 12, `warnings: ${warn.warnings.length}`);
  } finally {
    warn.restore();
  }
});

test("document limits: at most 128 keys and 32 KiB", async () => {
  const warn = captureWarnings();
  try {
    const host = makeHost();
    const { hs, timers } = await boot(host);
    for (let i = 0; i < 128; i += 1) assert.equal(hs.set(`k${i}`, i), true, `k${i}`);
    assert.equal(hs.set("k128", 128), false, "the 129th key is refused");
    assert.equal(hs.set("k0", 999), true, "updating an existing key is fine");
    await timers.advance(300);
    assert.equal(Object.keys(host.puts()[0].body.set).length, 128);

    const bulk = makeHost();
    const second = await boot(bulk);
    const value = "x".repeat(3990);
    let accepted = 0;
    for (let i = 0; i < 12; i += 1) if (second.hs.set(`b${i}`, value)) accepted += 1;
    assert.equal(accepted, 8, "32768 bytes fit eight 4 KiB values, not nine");
  } finally {
    warn.restore();
  }
});

// ------------------------------------------------------------------- migration
test("migrateLegacy: host has no value -> written to the host, local key removed after the PUT", async () => {
  const host = makeHost();
  const storage = makeStorage({ "xgrass.library.view": "table" });
  const { hs } = await boot(host, { storage });
  const report = await hs.migrateLegacy({ "xgrass.library.view": "library.view" });
  assert.deepEqual(host.state, { "library.view": "table" });
  assert.equal(hs.get("library.view"), "table");
  assert.deepEqual(storage.data, {});
  assert.deepEqual(report.migrated, ["xgrass.library.view"]);
  assert.deepEqual(report.removed, ["xgrass.library.view"]);
  assert.equal(host.puts().length, 1);
});

test("migrateLegacy: host already has a value -> host wins, only the local key is deleted", async () => {
  const host = makeHost({ revision: 3, state: { "library.view": "grid" } });
  const storage = makeStorage({ "xgrass.library.view": "table" });
  const { hs } = await boot(host, { storage });
  const report = await hs.migrateLegacy({ "xgrass.library.view": "library.view" });
  assert.equal(hs.get("library.view"), "grid");
  assert.deepEqual(host.state, { "library.view": "grid" });
  assert.equal(host.puts().length, 0, "nothing is written over the host value");
  assert.deepEqual(storage.data, {});
  assert.deepEqual(report.removed, ["xgrass.library.view"]);
  assert.deepEqual(report.migrated, []);
});

test("migrateLegacy: no local value -> nothing happens", async () => {
  const host = makeHost();
  const storage = makeStorage({ unrelated: "keep" });
  const { hs } = await boot(host, { storage });
  const report = await hs.migrateLegacy({ "xgrass.library.view": "library.view" });
  assert.equal(host.puts().length, 0);
  assert.deepEqual(storage.data, { unrelated: "keep" });
  assert.deepEqual(report, { migrated: [], removed: [], kept: [] });
});

test("migrateLegacy keeps the local value when the host is unreachable or rejects the write", async () => {
  const down = makeHost();
  down.down = true;
  const storageA = makeStorage({ "xgrass.library.view": "table" });
  const a = await boot(down, { storage: storageA });
  const reportA = await a.hs.migrateLegacy({ "xgrass.library.view": "library.view" });
  assert.deepEqual(storageA.data, { "xgrass.library.view": "table" });
  assert.deepEqual(reportA.kept, ["xgrass.library.view"]);
  assert.equal(down.puts().length, 0);

  const flaky = makeHost();
  const storageB = makeStorage({ "xgrass.library.view": "table" });
  const b = await boot(flaky, { storage: storageB });
  flaky.down = true; // loaded fine, then the PUT fails
  const reportB = await b.hs.migrateLegacy({ "xgrass.library.view": "library.view" });
  assert.deepEqual(storageB.data, { "xgrass.library.view": "table" }, "never delete before the host acknowledged");
  assert.deepEqual(reportB.kept, ["xgrass.library.view"]);
  assert.equal(b.hs.get("library.view"), "table", "the migrated value is still usable in memory");
});

test("migrateLegacy supports transform and expand specs and drops values the host cannot hold", async () => {
  const host = makeHost({ state: { "terminal.alias.user.b": "host wins" } });
  const storage = makeStorage({
    "old.font": "14",
    "old.badfont": "99",
    "old.aliases": JSON.stringify({ a: "A", b: "B", c: "C" }),
  });
  const { hs } = await boot(host, { storage });
  const fontOf = (raw) => {
    const n = parseInt(raw, 10);
    return n >= 9 && n <= 28 ? n : undefined;
  };
  await hs.migrateLegacy({
    "old.font": { key: "terminal.fontSize", transform: fontOf },
    "old.badfont": { key: "terminal.bad", transform: fontOf },
    "old.aliases": {
      expand: (raw) => Object.fromEntries(Object.entries(JSON.parse(raw)).map(([k, v]) => [`terminal.alias.user.${k}`, v])),
    },
  });
  assert.equal(hs.get("terminal.fontSize"), 14);
  assert.equal(hs.has("terminal.bad"), false);
  assert.equal(hs.get("terminal.alias.user.a"), "A");
  assert.equal(hs.get("terminal.alias.user.b"), "host wins");
  assert.equal(hs.get("terminal.alias.user.c"), "C");
  assert.deepEqual(storage.data, {});
});

// ---------------------------------------------------------------- base / page
test("relay base: requests keep the /n/<node> prefix and trailing slashes are trimmed", async () => {
  const host = makeHost();
  const { hs, timers } = await boot(host, { base: "/n/box/apps/release/terminal/" });
  assert.equal(host.gets()[0].url, "/n/box/apps/release/terminal/host/state");
  hs.set("k", 1);
  await timers.advance(300);
  assert.equal(host.puts()[0].url, "/n/box/apps/release/terminal/host/state");
  assert.equal(HostState.appRootFromPath("/n/box/apps/release/library/ui/index.html"), "/n/box/apps/release/library");
  assert.equal(HostState.appRootFromPath("/apps/dev/7/browser/ui/ui/index.html"), "/apps/dev/7/browser");
});

test("without an explicit base the root comes from the page path exactly like theme.js", async () => {
  const Theme = require(ui("knowledge", "theme.js"));
  for (const path of ["/apps/release/library/ui/index.html", "/n/box/apps/release/browser/ui/index.html", "/apps/dev/7/x/ui/ui/index.html"]) {
    assert.equal(HostState.appRootFromPath(path), Theme.appRootFromPath(path), path);
  }
  const previous = globalThis.location;
  globalThis.location = { pathname: "/n/box/apps/release/library/ui/index.html" };
  try {
    const host = makeHost();
    const timers = fakeTimers();
    const hs = HostState.create({ fetch: host.fetch, setTimeout: timers.setTimeout, clearTimeout: timers.clearTimeout, storage: makeStorage() });
    hs.start();
    await hs.ready;
    assert.equal(host.gets()[0].url, "/n/box/apps/release/library/host/state");
  } finally {
    if (previous === undefined) delete globalThis.location;
    else globalThis.location = previous;
  }
});

// -------------------------------------------------------------------- lifecycle
test("remove() sends a removal and remote removals reach onChange", async () => {
  const host = makeHost({ revision: 1, state: { a: 1, b: 2 } });
  const { hs, timers } = await boot(host);
  const changes = [];
  hs.onChange((keys) => changes.push(keys));
  hs.remove("a");
  assert.equal(hs.has("a"), false);
  await timers.advance(300);
  assert.deepEqual(host.puts()[0].body, { expectedRevision: 1, set: {}, remove: ["a"] });
  assert.deepEqual(host.state, { b: 2 });
  host.revision = 9;
  delete host.state.b; // another client removed it
  hs.set("c", 1);
  await timers.advance(300);
  assert.deepEqual(changes, [["b"]]);
  assert.equal(hs.has("b"), false);
});

test("flush() resolves once the host stored everything", async () => {
  const host = makeHost();
  const { hs } = await boot(host);
  hs.set("k", "v");
  assert.equal(await hs.flush(), true);
  assert.deepEqual(host.state, { k: "v" });
  assert.equal(await hs.flush(), true, "nothing pending");
});

test("dispose() clears timers, aborts the in-flight request and ignores late responses", async () => {
  const host = makeHost();
  const { hs, timers } = await boot(host);
  hs.set("queued", 1);
  assert.equal(timers.pending(), 1);
  hs.dispose();
  assert.equal(timers.pending(), 0, "the debounce timer is gone");
  await timers.advance(5000);
  assert.equal(host.puts().length, 0, "nothing is sent after dispose");
  assert.equal(hs.set("later", 1), false);

  const second = makeHost();
  const b = await boot(second);
  let signal;
  let finish;
  second.script.push((call) => new Promise((resolve) => {
    signal = call.init.signal;
    finish = () => resolve(res(500, {}));
  }));
  b.hs.set("k", "v");
  await b.timers.advance(300);
  assert.equal(second.puts().length, 1);
  assert.ok(signal && signal.aborted === false);
  b.hs.dispose();
  assert.equal(signal.aborted, true, "the pending request is aborted");
  finish();
  await tick();
  assert.equal(b.timers.pending(), 0, "a late failure must not schedule a retry");
  assert.equal(second.puts().length, 1);
});

test("dispose() before the first GET settles still resolves ready", async () => {
  const host = makeHost();
  host.script.push(() => new Promise(() => {}));
  const timers = fakeTimers();
  const hs = HostState.create({ fetch: host.fetch, setTimeout: timers.setTimeout, clearTimeout: timers.clearTimeout, storage: makeStorage() });
  hs.start({ base: BASE });
  hs.dispose();
  assert.equal(await hs.ready, false);
});

test("pagehide flushes pending writes with keepalive and then releases everything", async () => {
  const handlers = {};
  globalThis.addEventListener = (type, fn) => { handlers[type] = fn; };
  globalThis.removeEventListener = (type) => { delete handlers[type]; };
  try {
    const host = makeHost();
    const { hs, timers } = await boot(host);
    hs.set("k", "v");
    assert.equal(typeof handlers.pagehide, "function");
    handlers.pagehide();
    await tick();
    assert.equal(host.puts().length, 1);
    assert.equal(host.puts()[0].init.keepalive, true);
    assert.equal(host.puts()[0].init.signal, undefined, "a keepalive request must not be abortable");
    assert.equal(timers.pending(), 0);
    assert.equal(handlers.pagehide, undefined, "listeners removed");
    assert.equal(hs.set("after", 1), false);
  } finally {
    delete globalThis.addEventListener;
    delete globalThis.removeEventListener;
  }
});

test("two clients writing the same key: the last write wins on the host", async () => {
  const host = makeHost();
  const one = await boot(host);
  const two = await boot(host);
  one.hs.set("library.view", "table");
  await one.timers.advance(300);
  two.hs.set("library.view", "grid");
  await two.timers.advance(300);
  assert.equal(host.state["library.view"], "grid");
  assert.equal(host.puts().length, 3, "client two needed one 409 round trip");
  assert.equal(two.hs.get("library.view"), "grid");
});

// ------------------------------------------------------- shared-file bookkeeping
test("hoststate.js is byte-identical in library, browser and terminal and absent from tasks", () => {
  const canonical = read("knowledge", "hoststate.js");
  for (const id of PERSISTENT_APPS) {
    assert.equal(read(id, "hoststate.js"), canonical, `${id}/hoststate.js drifted; run node scripts/sync-builtin-theme.mjs`);
  }
  assert.equal(existsSync(ui("tasks", "hoststate.js")), false, "tasks has no persistent preferences");
});

test("the three apps load hoststate.js before app.js and their app.js uses it", () => {
  for (const id of PERSISTENT_APPS) {
    const html = read(id, "index.html");
    const tag = '<script src="hoststate.js" defer></script>';
    const host = html.indexOf(tag);
    const app = html.indexOf('<script src="app.js" defer></script>');
    assert.ok(host !== -1 && app !== -1 && host < app, `${id}: hoststate.js must load before app.js`);
    assert.equal(html.split(tag).length - 1, 1, `${id}: loaded once`);
    const js = read(id, "app.js");
    assert.ok(js.includes("window.XgrassHostState"), `${id}: app.js must use XgrassHostState`);
    assert.match(js, /HostState\.start\(/, `${id}: app.js must start host state sync`);
    assert.match(js, /migrateLegacy\(/, `${id}: app.js must run the one-time legacy migration`);
  }
});

test("persistent preferences no longer touch localStorage (only the two transient hand-off keys remain)", () => {
  const allowed = /xgrass\.libraryPendingTask|xgrass\.knowledgePendingArtifact/;
  for (const id of ["library", "browser", "terminal", "tasks", "knowledge"]) {
    const lines = read(id, "app.js").split("\n");
    lines.forEach((line, index) => {
      if (!line.includes("localStorage")) return;
      assert.ok(allowed.test(line), `${id}/app.js:${index + 1} still uses localStorage: ${line.trim()}`);
    });
  }
});

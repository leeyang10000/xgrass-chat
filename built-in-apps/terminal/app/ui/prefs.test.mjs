import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const I = require("./interaction.js");
const HostState = require("./hoststate.js");

function fakeHost(initial = {}) {
  const host = { revision: 0, state: { ...initial }, puts: 0 };
  host.fetch = async (_url, init = {}) => {
    const ok = (body) => ({ ok: true, status: 200, json: async () => body });
    if ((init.method || "GET") === "GET") return ok({ revision: host.revision, state: { ...host.state } });
    host.puts += 1;
    const body = JSON.parse(init.body);
    Object.assign(host.state, body.set);
    for (const key of body.remove) delete host.state[key];
    host.revision += 1;
    return ok({ revision: host.revision, state: { ...host.state } });
  };
  return host;
}

const storageOf = (data) => ({
  data,
  getItem: (key) => (key in data ? data[key] : null),
  removeItem: (key) => { delete data[key]; },
  setItem: () => { throw new Error("localStorage must not be written"); },
});

test("normalizeFontSize keeps whole sizes inside FONT_MIN..FONT_MAX and rejects the rest", () => {
  assert.equal(I.normalizeFontSize(14), 14);
  assert.equal(I.normalizeFontSize("16"), 16);
  assert.equal(I.normalizeFontSize(I.FONT_MIN), I.FONT_MIN);
  assert.equal(I.normalizeFontSize(I.FONT_MAX), I.FONT_MAX);
  for (const bad of [I.FONT_MIN - 1, I.FONT_MAX + 1, 13.5, "abc", "", null, undefined, NaN, {}, true]) {
    assert.equal(I.normalizeFontSize(bad), null, String(bad));
  }
});

test("normalizeTimelineOpen is open unless explicitly closed", () => {
  assert.equal(I.normalizeTimelineOpen(false), false);
  assert.equal(I.normalizeTimelineOpen("0"), false);
  for (const open of [true, "1", null, undefined, 0, "", "x"]) assert.equal(I.normalizeTimelineOpen(open), true, String(open));
});

test("aliasHostKey maps a session key to a valid, collision-free host key", () => {
  assert.equal(I.aliasHostKey("user:abc123"), "terminal.alias.user.abc123");
  assert.equal(I.aliasHostKey("worker:7f3a-91_b"), "terminal.alias.worker.7f3a-91_b");
  assert.notEqual(I.aliasHostKey("user:1"), I.aliasHostKey("worker:1"));
  for (const bad of ["abc", ":x", "other:1", "user:", "user:a/b", "user:a b", "user:" + "x".repeat(60), null, 5]) {
    assert.equal(I.aliasHostKey(bad), null, String(bad));
  }
  const key = I.aliasHostKey("worker:" + "x".repeat(42));
  assert.ok(key && HostState.KEY_RE.test(key) && key.length <= 64);
});

test("parseLegacyAliases converts the old JSON map and drops unusable entries", () => {
  const raw = JSON.stringify({
    "user:a": "  Build   server ",
    "worker:b": "x".repeat(80),
    "bogus:c": "nope",
    "user:d/e": "nope",
    "user:f": 5,
    "user:g": "   ",
  });
  const out = I.parseLegacyAliases(raw);
  assert.deepEqual(Object.keys(out).sort(), ["terminal.alias.user.a", "terminal.alias.worker.b"]);
  assert.equal(out["terminal.alias.user.a"], "Build server");
  assert.equal(Array.from(out["terminal.alias.worker.b"]).length, 40);
  assert.deepEqual(I.parseLegacyAliases("not json"), {});
  assert.deepEqual(I.parseLegacyAliases("[1,2]"), {});
  assert.deepEqual(I.parseLegacyAliases("null"), {});
  const many = {};
  for (let i = 0; i < 100; i += 1) many["user:s" + i] = "n" + i;
  const kept = Object.keys(I.parseLegacyAliases(JSON.stringify(many)));
  assert.equal(kept.length, 64);
  assert.ok(kept.includes("terminal.alias.user.s99") && !kept.includes("terminal.alias.user.s0"), "the newest 64 survive");
});

test("all three legacy terminal keys migrate to the host and are then removed", async () => {
  const host = fakeHost();
  const storage = storageOf({
    "xgrass.terminal.fontSize": "16",
    "xgrass.terminal.timelineOpen": "0",
    "xgrass.terminal.aliases": JSON.stringify({ "user:a": "Build", "worker:b": "Agent job" }),
    unrelated: "keep",
  });
  const hs = HostState.create({ fetch: host.fetch, storage });
  hs.start({ base: "/n/box/apps/release/terminal" });
  const report = await hs.migrateLegacy(I.LEGACY_PREFS);
  assert.deepEqual(host.state, {
    "terminal.fontSize": 16,
    "terminal.timelineOpen": false,
    "terminal.alias.user.a": "Build",
    "terminal.alias.worker.b": "Agent job",
  });
  assert.deepEqual(storage.data, { unrelated: "keep" });
  assert.equal(report.kept.length, 0);
  assert.equal(I.normalizeFontSize(hs.get(I.PREF_FONT, null)), 16);
  assert.equal(I.normalizeTimelineOpen(hs.get(I.PREF_TIMELINE, null)), false);
  hs.dispose();
});

test("migration never overwrites host values and drops out-of-range legacy sizes", async () => {
  const host = fakeHost({ "terminal.fontSize": 12, "terminal.alias.user.a": "Host name" });
  const storage = storageOf({
    "xgrass.terminal.fontSize": "20",
    "xgrass.terminal.aliases": JSON.stringify({ "user:a": "Old name" }),
    "xgrass.terminal.timelineOpen": "1",
  });
  const hs = HostState.create({ fetch: host.fetch, storage });
  hs.start({ base: "/apps/release/terminal" });
  await hs.migrateLegacy(I.LEGACY_PREFS);
  assert.equal(host.state["terminal.fontSize"], 12);
  assert.equal(host.state["terminal.alias.user.a"], "Host name");
  assert.equal(host.state["terminal.timelineOpen"], true);
  assert.deepEqual(storage.data, {});
  hs.dispose();

  const badHost = fakeHost();
  const badStorage = storageOf({ "xgrass.terminal.fontSize": "99", "xgrass.terminal.timelineOpen": "maybe" });
  const second = HostState.create({ fetch: badHost.fetch, storage: badStorage });
  second.start({ base: "/apps/release/terminal" });
  await second.migrateLegacy(I.LEGACY_PREFS);
  assert.deepEqual(badHost.state, {}, "invalid legacy values are discarded, not written");
  assert.deepEqual(badStorage.data, {});
  second.dispose();
});

test("aliases survive a reload through the host and removing one deletes its key", async () => {
  const host = fakeHost();
  const first = HostState.create({ fetch: host.fetch, storage: storageOf({}) });
  first.start({ base: "/apps/release/terminal" });
  await first.ready;
  const key = I.aliasHostKey("user:abc");
  first.set(key, I.normalizeAlias(" My   shell "));
  assert.equal(await first.flush(), true);
  first.dispose();

  const second = HostState.create({ fetch: host.fetch, storage: storageOf({}) });
  second.start({ base: "/apps/release/terminal" });
  await second.ready;
  assert.equal(second.get(key, ""), "My shell");
  second.remove(key);
  assert.equal(await second.flush(), true);
  assert.deepEqual(host.state, {});
  second.dispose();
});

test("app.js keeps no persistent preference in localStorage and shows the save-failed hint", () => {
  const app = readFileSync(new URL("./app.js", import.meta.url), "utf8");
  assert.equal(app.includes("localStorage"), false);
  assert.equal(app.includes("storeGet") || app.includes("storeSet"), false);
  assert.ok(app.includes("HostState.start({ base: appRoot })"), "the relay-aware app root is passed as the base");
  assert.ok(app.includes("t('prefsSaveFailed')"));
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8");
  assert.ok(html.includes("id='status-save'"));
});

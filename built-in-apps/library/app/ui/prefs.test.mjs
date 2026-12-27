import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const Lib = require("./lib.js");
const HostState = require("./hoststate.js");

function fakeHost(initial = {}) {
  const host = { revision: 0, state: { ...initial }, puts: 0 };
  host.fetch = async (_url, init = {}) => {
    const ok = (body) => ({ ok: true, status: 200, json: async () => body });
    if ((init.method || "GET") === "GET") return ok({ revision: host.revision, state: { ...host.state } });
    host.puts += 1;
    const body = JSON.parse(init.body);
    Object.assign(host.state, body.set);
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

test("normalizeView accepts only the two view modes and defaults to grid", () => {
  assert.equal(Lib.normalizeView("table"), "table");
  assert.equal(Lib.normalizeView("grid"), "grid");
  for (const bad of [undefined, null, "", "list", 1, {}, "TABLE"]) assert.equal(Lib.normalizeView(bad), "grid");
});

test("the view preference starts as grid, becomes the host value after ready, and survives a reload", async () => {
  const host = fakeHost({ "library.view": "table" });
  const first = HostState.create({ fetch: host.fetch, storage: storageOf({}) });
  assert.equal(Lib.normalizeView(first.get("library.view", "grid")), "grid", "first frame uses the default");
  first.start({ base: "/apps/release/library" });
  await first.ready;
  assert.equal(Lib.normalizeView(first.get("library.view", "grid")), "table");

  first.set("library.view", "grid");
  assert.equal(await first.flush(), true);
  assert.equal(host.state["library.view"], "grid");
  first.dispose();

  const reloaded = HostState.create({ fetch: host.fetch, storage: storageOf({}) });
  reloaded.start({ base: "/apps/release/library" });
  await reloaded.ready;
  assert.equal(Lib.normalizeView(reloaded.get("library.view", "grid")), "grid");
  reloaded.dispose();
});

test("the old localStorage view key is migrated once and then removed", async () => {
  const app = readFileSync(new URL("./app.js", import.meta.url), "utf8");
  assert.ok(app.includes('"xgrass.library.view"') && app.includes('VIEW_HOST_KEY = "library.view"'));
  const host = fakeHost();
  const storage = storageOf({ "xgrass.library.view": "table", "xgrass.libraryPendingTask": "7" });
  const hs = HostState.create({ fetch: host.fetch, storage });
  hs.start({ base: "/apps/release/library" });
  await hs.migrateLegacy({
    "xgrass.library.view": { key: "library.view", transform: (raw) => (raw === "table" || raw === "grid" ? raw : undefined) },
  });
  assert.equal(host.state["library.view"], "table");
  assert.deepEqual(storage.data, { "xgrass.libraryPendingTask": "7" }, "the transient hand-off key is untouched");
  hs.dispose();
});

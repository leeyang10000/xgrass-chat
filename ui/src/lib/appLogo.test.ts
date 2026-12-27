import assert from "node:assert/strict";
import test from "node:test";
import {
  APP_LOGO_CACHE_MAX,
  APP_LOGO_FAILURE_COOLDOWN_MS,
  APP_LOGO_MAX_BYTES,
  APP_LOGO_REV_MAX,
  appLogoCacheKey,
  appLogoPath,
  classifyLogoFailure,
  createAppLogoStore,
  isPngBytes,
  normalizeLogoRev,
  pickEvictions,
} from "./appLogoCore.ts";
import { appLogoRev, findAppLogoRev } from "../apps.ts";

const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0]).buffer;

function flush(): Promise<void> {
  return new Promise((resolve) => setImmediate(resolve));
}

interface Call {
  path: string;
  signal: AbortSignal;
  resolve: (bytes: ArrayBuffer) => void;
  reject: (error: unknown) => void;
}

function harness(maxEntries?: number) {
  const calls: Call[] = [];
  const created: string[] = [];
  const revoked: string[] = [];
  const timers: { fn: () => void; ms: number; cleared: boolean }[] = [];
  const clock = { now: 0 };
  let counter = 0;
  const store = createAppLogoStore({
    fetchLogo(path, signal) {
      return new Promise<ArrayBuffer>((resolve, reject) => {
        calls.push({ path, signal, resolve, reject });
      });
    },
    createUrl() {
      counter += 1;
      const url = `blob:${counter}`;
      created.push(url);
      return url;
    },
    revokeUrl(url) {
      revoked.push(url);
    },
    setTimer(fn, ms) {
      const timer = { fn, ms, cleared: false };
      timers.push(timer);
      return timer;
    },
    clearTimer(handle) {
      (handle as { cleared: boolean }).cleared = true;
    },
    now: () => clock.now,
    maxEntries,
  });
  return { store, calls, created, revoked, timers, clock };
}

const noop = () => {};

test("normalizeLogoRev accepts only the contract charset and length", () => {
  assert.equal(normalizeLogoRev("a1B2.c_d-3"), "a1B2.c_d-3");
  assert.equal(normalizeLogoRev("x".repeat(APP_LOGO_REV_MAX)), "x".repeat(APP_LOGO_REV_MAX));
  assert.equal(normalizeLogoRev("x".repeat(APP_LOGO_REV_MAX + 1)), null);
  for (const bad of ["", " a", "a b", "a/b", "a?b", "a&b=1", "版本", null, undefined, 3, {}]) {
    assert.equal(normalizeLogoRev(bad), null);
  }
});

test("appLogoPath url-encodes the key and only appends a valid rev", () => {
  assert.equal(
    appLogoPath("release:tasks", "abc.1"),
    "/api/apps/logo?key=release%3Atasks&rev=abc.1",
  );
  assert.equal(appLogoPath("release:tasks"), "/api/apps/logo?key=release%3Atasks");
  assert.equal(appLogoPath("a&b=c", "bad rev"), "/api/apps/logo?key=a%26b%3Dc");
});

test("appLogoCacheKey is unambiguous across key/rev splits", () => {
  assert.notEqual(appLogoCacheKey("a@b", ""), appLogoCacheKey("a", "b"));
  assert.notEqual(appLogoCacheKey("a", "r1"), appLogoCacheKey("a", "r2"));
});

test("isPngBytes checks the signature", () => {
  assert.equal(isPngBytes(PNG), true);
  assert.equal(isPngBytes(new TextEncoder().encode("<html>not a png</html>")), false);
  assert.equal(isPngBytes(new Uint8Array(3)), false);
});

test("classifyLogoFailure separates abort, permanent and transient", () => {
  assert.equal(classifyLogoFailure({ aborted: true }), "aborted");
  assert.equal(classifyLogoFailure({ name: "AbortError" }), "aborted");
  assert.equal(classifyLogoFailure({ stale: true, status: 500 }), "aborted");
  assert.equal(classifyLogoFailure({ status: 404, code: "not_found" }), "permanent");
  assert.equal(classifyLogoFailure({ status: 400 }), "permanent");
  assert.equal(classifyLogoFailure({ code: "invalid_logo" }), "permanent");
  assert.equal(classifyLogoFailure({ status: 503 }), "transient");
  assert.equal(classifyLogoFailure({ status: 429 }), "transient");
  assert.equal(classifyLogoFailure({ code: "network_error", network: true }), "transient");
  assert.equal(classifyLogoFailure("boom"), "transient");
});

test("pickEvictions drops oldest unreferenced entries only", () => {
  const map = new Map([
    ["a", { refs: 1 }],
    ["b", { refs: 0 }],
    ["c", { refs: 0 }],
    ["d", { refs: 0 }],
  ]);
  assert.deepEqual(pickEvictions(map, 4), []);
  assert.deepEqual(pickEvictions(map, 3), ["b"]);
  assert.deepEqual(pickEvictions(map, 2), ["b", "c"]);
  assert.deepEqual(pickEvictions(map, 0), ["b", "c", "d"]);
  assert.ok(APP_LOGO_CACHE_MAX > 0);
});

test("appLogoRev / findAppLogoRev only trust a valid rev from the loaded list", () => {
  assert.equal(appLogoRev({ logo: "r1" }), "r1");
  assert.equal(appLogoRev({ logo: "bad rev" }), null);
  assert.equal(appLogoRev({ logo: null }), null);
  assert.equal(appLogoRev(undefined), null);
  const apps = [
    { key: "release:tasks", logo: "r9" },
    { key: "release:notes", logo: null },
  ];
  assert.equal(findAppLogoRev(apps, "release:tasks"), "r9");
  assert.equal(findAppLogoRev(apps, "release:notes"), null);
  assert.equal(findAppLogoRev(apps, "release:missing"), null);
  assert.equal(findAppLogoRev(undefined, "release:tasks"), null);
});

test("concurrent subscribers share one request and one blob URL", async () => {
  const h = harness();
  const first = h.store.subscribe("app", "r1", noop);
  const second = h.store.subscribe("app", "r1", noop);
  assert.equal(h.calls.length, 1);
  assert.equal(h.calls[0].path, "/api/apps/logo?key=app&rev=r1");
  assert.equal(h.store.getSnapshot("app", "r1").status, "loading");
  h.calls[0].resolve(PNG);
  await flush();
  const snap = h.store.getSnapshot("app", "r1");
  assert.equal(snap.status, "ready");
  assert.equal(snap.url, "blob:1");
  assert.equal(h.created.length, 1);
  first();
  second();
});

test("a ready logo is served from cache after everyone unsubscribed", async () => {
  const h = harness();
  const off = h.store.subscribe("app", "r1", noop);
  h.calls[0].resolve(PNG);
  await flush();
  off();
  assert.equal(h.store.getSnapshot("app", "r1").url, "blob:1");
  const again = h.store.subscribe("app", "r1", noop);
  assert.equal(h.calls.length, 1);
  assert.equal(h.store.getSnapshot("app", "r1").status, "ready");
  again();
});

test("snapshot identity is stable between changes and listeners fire on change", async () => {
  const h = harness();
  let notified = 0;
  const off = h.store.subscribe("app", "r1", () => {
    notified += 1;
  });
  const loading = h.store.getSnapshot("app", "r1");
  assert.equal(h.store.getSnapshot("app", "r1"), loading);
  h.calls[0].resolve(PNG);
  await flush();
  assert.equal(notified, 1);
  assert.notEqual(h.store.getSnapshot("app", "r1"), loading);
  off();
});

test("404 is permanent: no retry, and no refetch on resubscribe", async () => {
  const h = harness();
  const off = h.store.subscribe("app", "r1", noop);
  h.calls[0].reject({ status: 404, code: "not_found" });
  await flush();
  assert.equal(h.store.getSnapshot("app", "r1").status, "failed");
  assert.equal(h.timers.length, 0);
  off();
  h.clock.now += APP_LOGO_FAILURE_COOLDOWN_MS * 10;
  const again = h.store.subscribe("app", "r1", noop);
  assert.equal(h.calls.length, 1);
  again();
});

test("transient failures back off 1s/3s/9s then stop, with a cooldown", async () => {
  const h = harness();
  const off = h.store.subscribe("app", "r1", noop);
  for (const [index, ms] of [1000, 3000, 9000].entries()) {
    h.calls[index].reject({ status: 503 });
    await flush();
    assert.equal(h.timers.length, index + 1);
    assert.equal(h.timers[index].ms, ms);
    assert.equal(h.store.getSnapshot("app", "r1").status, "loading");
    h.timers[index].fn();
    assert.equal(h.calls.length, index + 2);
  }
  h.calls[3].reject({ status: 503 });
  await flush();
  assert.equal(h.calls.length, 4);
  assert.equal(h.timers.length, 3);
  assert.equal(h.store.getSnapshot("app", "r1").status, "failed");
  off();

  const soon = h.store.subscribe("app", "r1", noop);
  assert.equal(h.calls.length, 4);
  soon();
  h.clock.now += APP_LOGO_FAILURE_COOLDOWN_MS;
  const later = h.store.subscribe("app", "r1", noop);
  assert.equal(h.calls.length, 5);
  later();
});

test("the request is aborted only when the last subscriber leaves", async () => {
  const h = harness();
  const a = h.store.subscribe("app", "r1", noop);
  const b = h.store.subscribe("app", "r1", noop);
  a();
  assert.equal(h.calls[0].signal.aborted, false);
  b();
  assert.equal(h.calls[0].signal.aborted, true);
  h.calls[0].resolve(PNG);
  await flush();
  assert.equal(h.created.length, 0);
  assert.equal(h.store.size(), 0);
});

test("unsubscribing during a retry wait cancels the timer", async () => {
  const h = harness();
  const off = h.store.subscribe("app", "r1", noop);
  h.calls[0].reject({ status: 500 });
  await flush();
  assert.equal(h.timers.length, 1);
  off();
  assert.equal(h.timers[0].cleared, true);
});

test("a new rev releases the old blob URL (immediately if unused)", async () => {
  const h = harness();
  const old = h.store.subscribe("app", "r1", noop);
  h.calls[0].resolve(PNG);
  await flush();
  old();
  assert.deepEqual(h.revoked, []);
  const next = h.store.subscribe("app", "r2", noop);
  assert.deepEqual(h.revoked, ["blob:1"]);
  next();
});

test("a new rev defers revoking an old URL that is still on screen", async () => {
  const h = harness();
  const old = h.store.subscribe("app", "r1", noop);
  h.calls[0].resolve(PNG);
  await flush();
  const next = h.store.subscribe("app", "r2", noop);
  assert.deepEqual(h.revoked, []);
  old();
  assert.deepEqual(h.revoked, ["blob:1"]);
  next();
});

test("cache is bounded, evicts oldest unused, and never evicts in-use entries", async () => {
  const h = harness(2);
  const held = h.store.subscribe("held", "r", noop);
  h.calls[0].resolve(PNG);
  await flush();
  for (const [index, key] of ["b", "c", "d"].entries()) {
    const off = h.store.subscribe(key, "r", noop);
    h.calls[index + 1].resolve(PNG);
    await flush();
    off();
  }
  assert.ok(h.store.size() <= 2);
  assert.equal(h.store.getSnapshot("held", "r").status, "ready");
  assert.ok(!h.revoked.includes("blob:1"));
  assert.equal(h.store.getSnapshot("b", "r").status, "idle");
  assert.equal(h.store.getSnapshot("d", "r").status, "ready");
  held();
});

test("non-PNG, empty and oversize payloads are rejected without a blob URL", async () => {
  const h = harness();
  const off = h.store.subscribe("app", "r1", noop);
  h.calls[0].resolve(new TextEncoder().encode("<html></html>").buffer as ArrayBuffer);
  await flush();
  assert.equal(h.store.getSnapshot("app", "r1").status, "failed");
  off();
  const big = new Uint8Array(APP_LOGO_MAX_BYTES + 1);
  big.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  const off2 = h.store.subscribe("app", "r2", noop);
  h.calls[1].resolve(big.buffer as ArrayBuffer);
  await flush();
  assert.equal(h.store.getSnapshot("app", "r2").status, "failed");
  assert.equal(h.created.length, 0);
  assert.equal(h.timers.length, 0);
  off2();
});

test("reportBroken revokes the URL and never retries", async () => {
  const h = harness();
  const off = h.store.subscribe("app", "r1", noop);
  h.calls[0].resolve(PNG);
  await flush();
  h.store.reportBroken("app", "r1");
  assert.deepEqual(h.revoked, ["blob:1"]);
  assert.equal(h.store.getSnapshot("app", "r1").status, "failed");
  off();
  h.clock.now += APP_LOGO_FAILURE_COOLDOWN_MS * 2;
  h.store.subscribe("app", "r1", noop)();
  assert.equal(h.calls.length, 1);
});

test("reset revokes everything and reloads only what is still on screen", async () => {
  const h = harness();
  const visible = h.store.subscribe("v", "r", noop);
  h.calls[0].resolve(PNG);
  await flush();
  const hidden = h.store.subscribe("h", "r", noop);
  h.calls[1].resolve(PNG);
  await flush();
  hidden();
  h.store.reset();
  assert.deepEqual(h.revoked.sort(), ["blob:1", "blob:2"]);
  assert.equal(h.store.size(), 1);
  assert.equal(h.calls.length, 3);
  assert.equal(h.calls[2].path, "/api/apps/logo?key=v&rev=r");
  assert.equal(h.store.getSnapshot("v", "r").status, "loading");
  visible();
});

test("subscribing with an invalid rev is a no-op (no request)", () => {
  const h = harness();
  h.store.subscribe("app", "bad rev", noop)();
  h.store.subscribe("", "r1", noop)();
  assert.equal(h.calls.length, 0);
  assert.equal(h.store.size(), 0);
});

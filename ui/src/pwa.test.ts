import assert from "node:assert/strict";
import test from "node:test";
import { registerWebPwa } from "./pwa.ts";

test("does not register inside the Tauri desktop shell", () => {
  let calls = 0;
  const result = registerWebPwa({
    isTauri: true,
    isProd: true,
    serviceWorker: {
      register() {
        calls += 1;
        return Promise.resolve({} as ServiceWorkerRegistration);
      },
    },
  });
  assert.equal(result, undefined);
  assert.equal(calls, 0);
});

test("does not register in development builds", () => {
  let calls = 0;
  const result = registerWebPwa({
    isTauri: false,
    isProd: false,
    serviceWorker: {
      register() {
        calls += 1;
        return Promise.resolve({} as ServiceWorkerRegistration);
      },
    },
  });
  assert.equal(result, undefined);
  assert.equal(calls, 0);
});

test("skips registration when service workers are unavailable", () => {
  assert.doesNotThrow(() => {
    const result = registerWebPwa({ isTauri: false, isProd: true });
    assert.equal(result, undefined);
  });
});

test("registers /sw.js at the root scope in production web builds", async () => {
  const calls: Array<[string, RegistrationOptions | undefined]> = [];
  const registration = {} as ServiceWorkerRegistration;
  const pending = registerWebPwa({
    isTauri: false,
    isProd: true,
    serviceWorker: {
      register(scriptURL: string, options?: RegistrationOptions) {
        calls.push([scriptURL, options]);
        return Promise.resolve(registration);
      },
    },
  });
  assert.ok(pending instanceof Promise);
  assert.equal(await pending, registration);
  assert.deepEqual(calls, [["/sw.js", { scope: "/", updateViaCache: "none" }]]);
});

test("swallows registration failures instead of throwing", async () => {
  const warnings: unknown[][] = [];
  const originalWarn = console.warn;
  console.warn = (...args: unknown[]) => {
    warnings.push(args);
  };
  try {
    const pending = registerWebPwa({
      isTauri: false,
      isProd: true,
      serviceWorker: {
        register() {
          return Promise.reject(new Error("registration blocked"));
        },
      },
    });
    assert.ok(pending instanceof Promise);
    await assert.doesNotReject(() => pending);
    assert.equal(warnings.length, 1);
  } finally {
    console.warn = originalWarn;
  }
});

import test from "node:test";
import assert from "node:assert/strict";

// Simulate a Web shell (no __TAURI_INTERNALS__) with localStorage only.
const storage = new Map<string, string>();
(globalThis as unknown as { window: unknown }).window = {
  localStorage: {
    getItem: (key: string) => storage.get(key) ?? null,
    setItem: (key: string, value: string) => {
      storage.set(key, String(value));
    },
    removeItem: (key: string) => {
      storage.delete(key);
    },
    clear: () => storage.clear(),
  },
};

const { DesktopSessionController } = await import("./desktopSession.ts");
const { clearRelayAccess } = await import("./harnessClient.ts");
const { getConnection, setNodeConnection } = await import("./connection.ts");
const { lastDeviceKey } = await import("./serverSession.ts");
type ClaimedKey = import("./serverClient.ts").ClaimedKey;

const TRUSTED_ORIGIN = "https://chat-nodes.example.com/n/xgrass-remote";

function futureIso(ms = 300_000): string {
  return new Date(Date.now() + ms).toISOString();
}

interface RecordedCall {
  url: string;
  method: string;
  headers: Record<string, string>;
  body: unknown;
  credentials?: RequestCredentials;
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

function headersRecord(init?: RequestInit): Record<string, string> {
  const out: Record<string, string> = {};
  const raw = init?.headers;
  if (!raw) return out;
  if (raw instanceof Headers) {
    raw.forEach((value, key) => (out[key.toLowerCase()] = value));
  } else if (Array.isArray(raw)) {
    for (const [key, value] of raw) out[String(key).toLowerCase()] = String(value);
  } else {
    for (const [key, value] of Object.entries(raw as Record<string, string>)) {
      out[key.toLowerCase()] = String(value);
    }
  }
  return out;
}

function meOk() {
  return jsonResponse({
    user: { id: "u1", email: "web@example.test", created_at: "2026-01-01T00:00:00Z" },
    session: {
      id: "s1",
      kind: "session",
      scopes: ["*"],
      created_at: "2026-01-01T00:00:00Z",
      expires_at: "2027-01-01T00:00:00Z",
    },
  });
}

function claimedKey(overrides: Partial<ClaimedKey> = {}): ClaimedKey {
  return {
    id: "key_remote",
    name: "Default",
    harness_id: "h_remote",
    token: "xg_remote_key",
    last_seen: null,
    local: false,
    harness_name: "Office PC",
    relay_status: "disabled",
    relay_endpoint: null,
    ...overrides,
  };
}

const originalFetch = globalThis.fetch;

async function flushTasks(): Promise<void> {
  for (let index = 0; index < 8; index += 1) {
    await new Promise<void>((resolve) => setImmediate(resolve));
  }
}

function deferredResponse() {
  let resolve!: (response: Response) => void;
  let reject!: (failure: unknown) => void;
  const promise = new Promise<Response>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function installFetch(
  getKey: () => ClaimedKey,
  calls: RecordedCall[],
  options: { health404Fallback?: boolean; healthNetworkFail?: boolean } = {},
): void {
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const call: RecordedCall = {
      url: String(input),
      method: init?.method ?? "GET",
      headers: headersRecord(init),
      body: typeof init?.body === "string" ? JSON.parse(init.body) : init?.body ?? null,
      credentials: init?.credentials,
    };
    calls.push(call);
    if (call.url === "/v1/auth/me" && call.method === "GET") {
      if ((options.health404Fallback || options.healthNetworkFail) && call.credentials === "omit") {
        return jsonResponse({ code: "unauthorized", message: "missing credential" }, 401);
      }
      return meOk();
    }
    if (call.url === "/health" && call.method === "GET") {
      if (options.healthNetworkFail) throw new TypeError("Failed to fetch");
      return options.health404Fallback
        ? jsonResponse({ code: "not_found", message: "no route" }, 404)
        : jsonResponse({ ok: true });
    }
    if (call.url === "/v1/auth/logout" && call.method === "POST") {
      return jsonResponse({ ok: true });
    }
    if (call.url === "/v1/keys" && call.method === "GET") {
      return jsonResponse({ keys: [getKey()] });
    }
    if (call.url === "/v1/relay/sessions" && call.method === "POST") {
      return jsonResponse({
        id: "rl_1",
        access_token: "xra_test",
        expires_at: futureIso(),
        renew_after: futureIso(),
      });
    }
    if (call.url === `${TRUSTED_ORIGIN}/api/meta` && call.method === "GET") {
      return jsonResponse({ harness_id: "h_remote", protocol_version: 1, capabilities: {} });
    }
    if (call.method === "DELETE" && call.url.startsWith("/v1/relay/sessions/")) {
      return jsonResponse({ ok: true });
    }
    return jsonResponse({ message: "unexpected" }, 500);
  }) as typeof fetch;
}

test.beforeEach(() => {
  storage.clear();
  setNodeConnection(null);
  clearRelayAccess(false);
});

test.afterEach(() => {
  clearRelayAccess(false);
  setNodeConnection(null);
  globalThis.fetch = originalFetch;
  storage.clear();
});

test("web restore gates non-ready last device to choose and only connects after ready", async () => {
  storage.set("xgrass.server_last_devices", JSON.stringify({ [lastDeviceKey("", "u1")]: "h_remote" }));
  let currentKey = claimedKey();
  const calls: RecordedCall[] = [];
  installFetch(() => currentKey, calls);
  const metaCalls = () => calls.filter((call) => call.url.endsWith("/api/meta")).length;
  const relaySessionCalls = () => calls.filter((call) => call.url === "/v1/relay/sessions").length;

  const controller = new DesktopSessionController();
  try {
    await controller.init();
    const chooseState = controller.getSnapshot();
    assert.equal(chooseState.status, "error");
    assert.equal(chooseState.errorKind, "choose");
    assert.equal(chooseState.error, "请选择要连接的设备");
    assert.equal(chooseState.target?.harnessId, "h_remote");
    assert.equal(chooseState.target?.label, "Office PC");
    assert.equal(chooseState.keys.length, 1);
    assert.equal(metaCalls(), 0);
    assert.equal(relaySessionCalls(), 0);

    const refused = await controller.connectKey(currentKey);
    assert.deepEqual(refused, { ok: false, error: "暂无可用地址" });
    assert.equal(metaCalls(), 0);
    assert.equal(relaySessionCalls(), 0);

    currentKey = claimedKey({ relay_status: "ready", relay_endpoint: TRUSTED_ORIGIN });
    await controller.refreshKeys();
    assert.equal(controller.getSnapshot().keys[0].relay_status, "ready");

    const connected = await controller.connectKey(currentKey);
    assert.equal(connected.ok, true);
    const readyState = controller.getSnapshot();
    assert.equal(readyState.status, "ready");
    assert.equal(readyState.errorKind, null);
    assert.equal(readyState.target?.harnessId, "h_remote");

    assert.equal(relaySessionCalls(), 1);
    const ticketCall = calls.find((call) => call.url === "/v1/relay/sessions");
    assert.deepEqual(ticketCall?.body, { harness_id: "h_remote", key_id: "key_remote" });
    assert.equal(ticketCall?.credentials, "include");

    assert.equal(metaCalls(), 1);
    const metaCall = calls.find((call) => call.url === `${TRUSTED_ORIGIN}/api/meta`);
    assert.equal(metaCall?.headers.authorization, "Bearer xg_remote_key");
    assert.equal(metaCall?.headers["x-xgrass-relay-access"], "xra_test");
    assert.equal(metaCall?.credentials, "omit");

    const connection = getConnection();
    assert.equal(connection?.id, "h_remote");
    assert.equal(connection?.source, "relay");
    assert.equal(connection?.origin, TRUSTED_ORIGIN);
    assert.equal(connection?.local, false);
    assert.equal(connection?.accountBound, true);
    assert.equal(connection?.shell, "web");
  } finally {
    controller.dispose();
  }
});

test("web restore auto-connects a ready trusted relay last device", async () => {
  storage.set("xgrass.server_last_devices", JSON.stringify({ [lastDeviceKey("", "u1")]: "h_remote" }));
  const readyKey = claimedKey({ relay_status: "ready", relay_endpoint: TRUSTED_ORIGIN });
  const calls: RecordedCall[] = [];
  installFetch(() => readyKey, calls);

  const controller = new DesktopSessionController();
  try {
    await controller.init();
    const state = controller.getSnapshot();
    assert.equal(state.status, "ready");
    assert.equal(state.errorKind, null);
    assert.equal(state.target?.harnessId, "h_remote");
    assert.equal(calls.filter((call) => call.url === "/v1/relay/sessions").length, 1);
    const metaCall = calls.find((call) => call.url === `${TRUSTED_ORIGIN}/api/meta`);
    assert.equal(metaCall?.headers["x-xgrass-relay-access"], "xra_test");
    assert.equal(getConnection()?.source, "relay");
  } finally {
    controller.dispose();
  }
});

test("web session pauses polling while hidden and catches up when visible", async () => {
  test.mock.timers.enable({ apis: ["setTimeout"] });
  const listeners = new Set<() => void>();
  const fakeDocument = {
    hidden: false,
    addEventListener(type: string, fn: () => void) {
      if (type === "visibilitychange") listeners.add(fn);
    },
    removeEventListener(type: string, fn: () => void) {
      if (type === "visibilitychange") listeners.delete(fn);
    },
  };
  (globalThis as unknown as { document: unknown }).document = fakeDocument;
  storage.set("xgrass.server_last_devices", JSON.stringify({ [lastDeviceKey("", "u1")]: "h_remote" }));
  const readyKey = claimedKey({ relay_status: "ready", relay_endpoint: TRUSTED_ORIGIN });
  const calls: RecordedCall[] = [];
  installFetch(() => readyKey, calls);
  const flush = async () => {
    for (let i = 0; i < 6; i += 1) {
      await new Promise<void>((resolve) => setImmediate(resolve));
    }
  };
  const count = (url: string) => calls.filter((call) => call.url === url).length;
  const controller = new DesktopSessionController();
  try {
    await controller.init();
    await flush();
    assert.equal(count("/health"), 1);
    assert.equal(count("/v1/keys"), 1);

    fakeDocument.hidden = true;
    for (const fn of listeners) fn();
    test.mock.timers.tick(90_000);
    await flush();
    assert.equal(count("/health"), 1);
    assert.equal(count("/v1/keys"), 1);

    fakeDocument.hidden = false;
    for (const fn of listeners) fn();
    await flush();
    assert.equal(count("/health"), 2);
    assert.equal(count("/v1/keys"), 2);
  } finally {
    controller.dispose();
    delete (globalThis as unknown as { document?: unknown }).document;
    test.mock.timers.reset();
  }
});

test("web health 404 fallback stays signed in and marks Server reachable", async () => {
  test.mock.timers.enable({ apis: ["setTimeout"] });
  storage.set("xgrass.server_last_devices", JSON.stringify({ [lastDeviceKey("", "u1")]: "h_remote" }));
  const readyKey = claimedKey({ relay_status: "ready", relay_endpoint: TRUSTED_ORIGIN });
  const calls: RecordedCall[] = [];
  installFetch(() => readyKey, calls, { health404Fallback: true });
  const flush = async () => {
    for (let i = 0; i < 6; i += 1) {
      await new Promise<void>((resolve) => setImmediate(resolve));
    }
  };
  const controller = new DesktopSessionController();
  try {
    await controller.init();
    await flush();
    const state = controller.getSnapshot();
    assert.equal(state.user?.id, "u1");
    assert.equal(state.status, "ready");
    assert.equal(state.serverReachable, true);
    assert.equal(state.serverHealthError, null);
    assert.equal(calls.filter((call) => call.url === "/v1/auth/logout").length, 0);
    const probes = calls.filter(
      (call) =>
        call.url === "/health" ||
        (call.url === "/v1/auth/me" && call.credentials === "omit"),
    );
    assert.deepEqual(probes.map((call) => call.url), ["/health", "/v1/auth/me"]);
    for (const probe of probes) {
      assert.equal(probe.credentials, "omit");
      assert.equal(probe.headers.authorization, undefined);
    }
  } finally {
    controller.dispose();
    test.mock.timers.reset();
  }
});

test("web health network/CORS failure fallback stays signed in and marks Server reachable", async () => {
  test.mock.timers.enable({ apis: ["setTimeout"] });
  storage.set("xgrass.server_last_devices", JSON.stringify({ [lastDeviceKey("", "u1")]: "h_remote" }));
  const readyKey = claimedKey({ relay_status: "ready", relay_endpoint: TRUSTED_ORIGIN });
  const calls: RecordedCall[] = [];
  installFetch(() => readyKey, calls, { healthNetworkFail: true });
  const flush = async () => {
    for (let i = 0; i < 6; i += 1) {
      await new Promise<void>((resolve) => setImmediate(resolve));
    }
  };
  const controller = new DesktopSessionController();
  try {
    await controller.init();
    await flush();
    const state = controller.getSnapshot();
    assert.equal(state.user?.id, "u1");
    assert.equal(state.status, "ready");
    assert.equal(state.devEditable, false);
    assert.equal(state.serverReachable, true);
    assert.equal(state.serverHealthError, null);
    assert.equal(calls.filter((call) => call.url === "/v1/auth/logout").length, 0);
    const probes = calls.filter(
      (call) =>
        call.url === "/health" ||
        (call.url === "/v1/auth/me" && call.credentials === "omit"),
    );
    assert.deepEqual(probes.map((call) => call.url), ["/health", "/v1/auth/me"]);
    for (const probe of probes) {
      assert.equal(probe.credentials, "omit");
      assert.equal(probe.headers.authorization, undefined);
    }
  } finally {
    controller.dispose();
    test.mock.timers.reset();
  }
});

test("web session polls health and keys every 30s and stops after logout", async () => {
  test.mock.timers.enable({ apis: ["setTimeout"] });
  storage.set("xgrass.server_last_devices", JSON.stringify({ [lastDeviceKey("", "u1")]: "h_remote" }));
  const readyKey = claimedKey({ relay_status: "ready", relay_endpoint: TRUSTED_ORIGIN });
  const calls: RecordedCall[] = [];
  installFetch(() => readyKey, calls);
  const flush = async () => {
    for (let i = 0; i < 6; i += 1) {
      await new Promise<void>((resolve) => setImmediate(resolve));
    }
  };
  const count = (url: string) => calls.filter((call) => call.url === url).length;
  const controller = new DesktopSessionController();
  try {
    await controller.init();
    await flush();
    assert.equal(count("/health"), 1);
    assert.equal(count("/v1/keys"), 1);
    const healthCall = calls.find((call) => call.url === "/health");
    assert.equal(healthCall?.credentials, "omit");
    assert.equal(healthCall?.headers.authorization, undefined);
    assert.equal(controller.getSnapshot().serverReachable, true);

    test.mock.timers.tick(30_000);
    await flush();
    assert.ok(count("/v1/keys") >= 2);
    assert.ok(count("/health") >= 2);

    await controller.logout();
    await flush();
    const keysAfterLogout = count("/v1/keys");
    const healthAfterLogout = count("/health");
    test.mock.timers.tick(90_000);
    await flush();
    assert.equal(count("/v1/keys"), keysAfterLogout);
    assert.equal(count("/health"), healthAfterLogout);
    assert.equal(controller.getSnapshot().serverReachable, null);
  } finally {
    controller.dispose();
    test.mock.timers.reset();
  }
});

test("web login keeps the real server failure and stays on the login page", async () => {
  const calls: RecordedCall[] = [];
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const call: RecordedCall = {
      url: String(input),
      method: init?.method ?? "GET",
      headers: headersRecord(init),
      body: typeof init?.body === "string" ? JSON.parse(init.body) : null,
      credentials: init?.credentials,
    };
    calls.push(call);
    if (call.url === "/v1/auth/login" && call.method === "POST") {
      return jsonResponse(
        { code: "invalid_credentials", message: "bad email or password" },
        401,
      );
    }
    if (call.url === "/v1/auth/me") {
      return jsonResponse({ code: "unauthorized", message: "missing" }, 401);
    }
    return jsonResponse({ message: "unexpected" }, 500);
  }) as typeof fetch;

  const controller = new DesktopSessionController();
  try {
    await controller.init();
    assert.equal(controller.getSnapshot().status, "login");
    const error = await controller.login("user@example.test", "wrong-password");
    assert.equal(error, "邮箱或密码不正确");
    const state = controller.getSnapshot();
    assert.equal(state.status, "login");
    assert.equal(state.busy, false);
    assert.equal(state.hasSession, false);
    assert.equal(state.user, null);
    const loginCall = calls.find((call) => call.url === "/v1/auth/login");
    assert.equal(loginCall?.credentials, "include");
    assert.equal(calls.filter((call) => call.url === "/v1/auth/login").length, 1);
  } finally {
    controller.dispose();
  }
});

test("web session check timeout, 5xx and malformed responses are retryable errors, not password errors", async () => {
  for (const failureMode of ["503", "malformed", "non-object"] as const) {
    storage.clear();
    let meCalls = 0;
    globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url === "/v1/auth/me") {
        meCalls += 1;
        if (meCalls === 1) {
          if (failureMode === "503") {
            return jsonResponse({ code: "unavailable", message: "down" }, 503);
          }
          if (failureMode === "malformed") {
            return new Response("<html>proxy error</html>", { status: 200 });
          }
          return jsonResponse([1, 2, 3]);
        }
        return jsonResponse({
          user: { id: "u1", email: "web@example.test", created_at: "2026-01-01T00:00:00Z" },
          session: {
            id: "s1",
            kind: "session",
            scopes: ["*"],
            created_at: "2026-01-01T00:00:00Z",
            expires_at: "2027-01-01T00:00:00Z",
          },
        });
      }
      if (url === "/v1/keys") return jsonResponse({ keys: [] });
      if (url === "/health") return jsonResponse({ ok: true });
      if (url === "/v1/auth/logout" && (init?.method ?? "GET") === "POST") {
        return jsonResponse({ ok: true });
      }
      return jsonResponse({ message: "unexpected" }, 500);
    }) as typeof fetch;

    const controller = new DesktopSessionController();
    try {
      await controller.init();
      const failed = controller.getSnapshot();
      assert.equal(failed.status, "error", failureMode);
      assert.equal(failed.errorKind, "server", failureMode);
      assert.equal(failed.user, null, failureMode);
      assert.equal(failed.hasSession, false, failureMode);
      assert.equal(failed.notice, null, failureMode);
      assert.match(failed.error ?? "", /无法检查登录状态/, failureMode);
      assert.equal(failed.errorCode, failureMode === "503" ? "unavailable" : "invalid_response");

      await controller.retryRestore();
      const retried = controller.getSnapshot();
      assert.equal(retried.user?.id, "u1", failureMode);
      assert.equal(retried.hasSession, true, failureMode);
      assert.notEqual(retried.status, "login", failureMode);
      assert.equal(meCalls, 2, failureMode);
    } finally {
      controller.dispose();
    }
  }

  test.mock.timers.enable({ apis: ["setTimeout"] });
  storage.clear();
  globalThis.fetch = (async () =>
    new Promise<Response>(() => {})) as typeof fetch;
  const timed = new DesktopSessionController();
  try {
    const init = timed.init();
    await flushTasks();
    test.mock.timers.tick(15_000);
    await init;
    const state = timed.getSnapshot();
    assert.equal(state.status, "error");
    assert.equal(state.errorKind, "network");
    assert.equal(state.hasSession, false);
    assert.match(state.error ?? "", /超时/);
    assert.equal(state.notice, null);
  } finally {
    timed.dispose();
    test.mock.timers.reset();
  }
});

test("web downstream 401 rechecks credentialed me and keeps the account unless me is 401", async () => {
  const cases: Array<{
    name: string;
    meRecheck: () => Response;
    expectExpired: boolean;
  }> = [
    {
      name: "me ok keeps account",
      meRecheck: () =>
        jsonResponse({
          user: {
            id: "u1",
            email: "web@example.test",
            created_at: "2026-01-01T00:00:00Z",
          },
          session: {
            id: "s1",
            kind: "session",
            scopes: ["*"],
            created_at: "2026-01-01T00:00:00Z",
            expires_at: "2027-01-01T00:00:00Z",
          },
        }),
      expectExpired: false,
    },
    {
      name: "me 401 expires",
      meRecheck: () =>
        jsonResponse({ code: "unauthorized", message: "expired" }, 401),
      expectExpired: true,
    },
    {
      name: "me 503 keeps account",
      meRecheck: () => jsonResponse({ code: "unavailable", message: "down" }, 503),
      expectExpired: false,
    },
  ];

  for (const scenario of cases) {
    storage.clear();
    const calls: RecordedCall[] = [];
    globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
      const call: RecordedCall = {
        url: String(input),
        method: init?.method ?? "GET",
        headers: headersRecord(init),
        body: typeof init?.body === "string" ? JSON.parse(init.body) : null,
        credentials: init?.credentials,
      };
      calls.push(call);
      if (call.url === "/v1/auth/login" && call.method === "POST") {
        return jsonResponse({
          user: { id: "u1", email: "web@example.test", created_at: "2026-01-01T00:00:00Z" },
          csrf_token: "csrf_test",
        });
      }
      if (call.url === "/v1/keys" && call.method === "GET") {
        return jsonResponse({ code: "unauthorized", message: "device list 401" }, 401);
      }
      if (call.url === "/v1/auth/me" && call.method === "GET") {
        assert.equal(call.credentials, "include", scenario.name);
        return scenario.meRecheck();
      }
      if (call.url === "/health") return jsonResponse({ ok: true });
      if (call.url === "/v1/auth/logout") return jsonResponse({ ok: true });
      return jsonResponse({ message: "unexpected" }, 500);
    }) as typeof fetch;

    const controller = new DesktopSessionController();
    try {
      const loginError = await controller.login("web@example.test", "password123");
      assert.equal(loginError, null, scenario.name);
      await flushTasks();
      const state = controller.getSnapshot();
      assert.equal(
        calls.filter((call) => call.url === "/v1/auth/me").length,
        1,
        scenario.name,
      );
      assert.equal(
        calls.filter((call) => call.url === "/v1/auth/logout").length,
        0,
        scenario.name,
      );
      if (scenario.expectExpired) {
        assert.equal(state.status, "login", scenario.name);
        assert.equal(state.hasSession, false, scenario.name);
        assert.equal(state.user, null, scenario.name);
        assert.match(state.notice ?? "", /登录已过期/, scenario.name);
      } else {
        assert.notEqual(state.status, "login", scenario.name);
        assert.equal(state.hasSession, true, scenario.name);
        assert.equal(state.user?.id, "u1", scenario.name);
        assert.equal(state.errorKind, "keys", scenario.name);
      }
    } finally {
      controller.dispose();
    }
  }
});

test("web listKeys malformed success keeps the account and never silently loads empty devices", async () => {
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    const method = init?.method ?? "GET";
    if (url === "/v1/auth/login" && method === "POST") {
      return jsonResponse({
        user: { id: "u1", email: "web@example.test", created_at: "2026-01-01T00:00:00Z" },
        csrf_token: "csrf_test",
      });
    }
    if (url === "/v1/keys" && method === "GET") {
      return jsonResponse({ keys: null });
    }
    if (url === "/health") return jsonResponse({ ok: true });
    return jsonResponse({ message: "unexpected" }, 500);
  }) as typeof fetch;
  const controller = new DesktopSessionController();
  try {
    assert.equal(await controller.login("web@example.test", "password123"), null);
    await flushTasks();
    const state = controller.getSnapshot();
    assert.equal(state.status, "error");
    assert.equal(state.errorKind, "keys");
    assert.equal(state.hasSession, true);
    assert.equal(state.user?.id, "u1");
    assert.deepEqual(state.keys, []);
    assert.match(state.error ?? "", /无法获取账号设备列表/);
    assert.equal(state.keysError, "Server 设备列表响应无效");
  } finally {
    controller.dispose();
  }
});

test("a late web login success after logout cannot restore the account", async () => {
  const loginResponse = deferredResponse();
  let logoutCalls = 0;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    const method = init?.method ?? "GET";
    if (url === "/v1/auth/login" && method === "POST") {
      return loginResponse.promise;
    }
    if (url === "/v1/auth/logout" && method === "POST") {
      logoutCalls += 1;
      return jsonResponse({ ok: true });
    }
    if (url === "/v1/keys") return jsonResponse({ keys: [] });
    if (url === "/health") return jsonResponse({ ok: true });
    return jsonResponse({ message: "unexpected" }, 500);
  }) as typeof fetch;

  const controller = new DesktopSessionController();
  try {
    const pending = controller.login("web@example.test", "password123");
    await flushTasks();
    await controller.logout();
    loginResponse.resolve(
      jsonResponse({
        user: { id: "u1", email: "web@example.test", created_at: "2026-01-01T00:00:00Z" },
        csrf_token: "csrf_test",
      }),
    );
    assert.equal(await pending, null);
    const state = controller.getSnapshot();
    assert.equal(state.status, "login");
    assert.equal(state.hasSession, false);
    assert.equal(state.user, null);
    assert.equal(state.busy, false);
    assert.ok(logoutCalls >= 1);
  } finally {
    controller.dispose();
  }
});

test("web anonymous health 401 and real me success in either order keep the account", async () => {
  for (const anonFirst of [true, false]) {
    storage.clear();
    setNodeConnection(null);
    clearRelayAccess(false);
    const anon = deferredResponse();
    const realSecond = deferredResponse();
    let realMeCalls = 0;
    let logoutCalls = 0;
    globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? "GET";
      if (url === "/v1/auth/me" && method === "GET") {
        if (init?.credentials === "omit") return anon.promise;
        realMeCalls += 1;
        if (realMeCalls === 1) {
          return jsonResponse({
            user: { id: "u1", email: "web@example.test", created_at: "2026-01-01T00:00:00Z" },
            session: {
              id: "s1",
              kind: "session",
              scopes: ["*"],
              created_at: "2026-01-01T00:00:00Z",
              expires_at: "2027-01-01T00:00:00Z",
            },
          });
        }
        return realSecond.promise;
      }
      if (url === "/health") {
        return jsonResponse({ code: "not_found", message: "no health route" }, 404);
      }
      if (url === "/v1/keys" && method === "GET") {
        return jsonResponse({
          keys: [claimedKey({ relay_status: "ready", relay_endpoint: TRUSTED_ORIGIN })],
        });
      }
      if (url === "/v1/relay/sessions" && method === "POST") {
        return jsonResponse({
          id: "rl_1",
          access_token: "xra_test",
          expires_at: futureIso(),
          renew_after: futureIso(),
        });
      }
      if (url === `${TRUSTED_ORIGIN}/api/meta`) {
        return jsonResponse({
          harness_id: "h_remote",
          protocol_version: 1,
          capabilities: {},
        });
      }
      if (url.startsWith("/v1/relay/sessions/") && method === "DELETE") {
        return jsonResponse({ ok: true });
      }
      if (url === "/v1/auth/logout" && method === "POST") {
        logoutCalls += 1;
        return jsonResponse({ ok: true });
      }
      return jsonResponse({ message: "unexpected" }, 500);
    }) as typeof fetch;

    storage.set("xgrass.server_last_devices", JSON.stringify({ [lastDeviceKey("", "u1")]: "h_remote" }));
    const controller = new DesktopSessionController();
    try {
      await controller.init();
      await flushTasks();
      const retry = controller.retryRestore();
      await flushTasks();
      const anon401 = jsonResponse({ code: "unauthorized", message: "missing credential" }, 401);
      const realMe = jsonResponse({
        user: { id: "u1", email: "web@example.test", created_at: "2026-01-01T00:00:00Z" },
        session: {
          id: "s1",
          kind: "session",
          scopes: ["*"],
          created_at: "2026-01-01T00:00:00Z",
          expires_at: "2027-01-01T00:00:00Z",
        },
      });
      if (anonFirst) {
        anon.resolve(anon401);
        await flushTasks();
        realSecond.resolve(realMe);
      } else {
        realSecond.resolve(realMe);
        await flushTasks();
        anon.resolve(anon401);
      }
      await retry;
      await flushTasks();
      const state = controller.getSnapshot();
      assert.equal(state.user?.id, "u1", `anonFirst=${anonFirst}`);
      assert.equal(state.hasSession, true, `anonFirst=${anonFirst}`);
      assert.notEqual(state.status, "login", `anonFirst=${anonFirst}`);
      assert.equal(logoutCalls, 0, `anonFirst=${anonFirst}`);
      assert.ok(realMeCalls >= 2);
    } finally {
      controller.dispose();
    }
  }
});

test("web node 401 keeps the signed-in account and reports a device-level error", async () => {
  const readyKey = claimedKey({ relay_status: "ready", relay_endpoint: TRUSTED_ORIGIN });
  const calls: RecordedCall[] = [];
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const call: RecordedCall = {
      url: String(input),
      method: init?.method ?? "GET",
      headers: headersRecord(init),
      body: typeof init?.body === "string" ? JSON.parse(init.body) : null,
      credentials: init?.credentials,
    };
    calls.push(call);
    if (call.url === "/v1/auth/me" && call.method === "GET") return meOk();
    if (call.url === "/health") return jsonResponse({ ok: true });
    if (call.url === "/v1/keys" && call.method === "GET") {
      return jsonResponse({ keys: [readyKey] });
    }
    if (call.url === "/v1/relay/sessions" && call.method === "POST") {
      return jsonResponse({
        id: "rl_1",
        access_token: "xra_test",
        expires_at: futureIso(),
        renew_after: futureIso(),
      });
    }
    if (call.url === `${TRUSTED_ORIGIN}/api/meta`) {
      return jsonResponse({ code: "unauthorized", message: "key rejected" }, 401);
    }
    if (call.url === "/v1/auth/logout") return jsonResponse({ ok: true });
    return jsonResponse({ message: "unexpected" }, 500);
  }) as typeof fetch;

  const controller = new DesktopSessionController();
  try {
    await controller.init();
    assert.equal(controller.getSnapshot().user?.id, "u1");
    const result = await controller.connectKey(readyKey);
    assert.equal(result.ok, false);
    const state = controller.getSnapshot();
    assert.equal(state.errorKind, "target");
    assert.equal(state.user?.id, "u1");
    assert.equal(state.hasSession, true);
    assert.notEqual(state.status, "login");
    assert.match(state.error ?? "", /401|拒绝/);
    assert.equal(calls.filter((call) => call.url === "/v1/auth/logout").length, 0);
  } finally {
    controller.dispose();
  }
});

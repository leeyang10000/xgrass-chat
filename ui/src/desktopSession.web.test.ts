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

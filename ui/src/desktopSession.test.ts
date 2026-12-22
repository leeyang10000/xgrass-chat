import test from "node:test";
import assert from "node:assert/strict";

type InvokeHandler = (cmd: string, args: Record<string, unknown>) => unknown;

let currentInvoke: InvokeHandler = () => null;

// Simulate a Tauri webview before importing modules that capture `isTauri`.
(globalThis as unknown as { window: unknown }).window = {
  __TAURI_INTERNALS__: {
    invoke: (cmd: string, args: Record<string, unknown> = {}) =>
      Promise.resolve(currentInvoke(cmd, args)),
  },
  localStorage: {
    store: new Map<string, string>(),
    getItem(key: string) {
      return (this as unknown as { store: Map<string, string> }).store.get(key) ?? null;
    },
    setItem(key: string, value: string) {
      (this as unknown as { store: Map<string, string> }).store.set(key, value);
    },
  },
};

const {
  DesktopSessionController,
  devEditableFor,
  setReleaseBuildForTests,
  showLoginServerTest,
} = await import("./desktopSession.ts");
const { loadBoundServerSession, lastDeviceKey, parseStoreError, saveBoundServerSession } = await import("./serverSession.ts");
const { refreshSidecarConnection, waitForSidecar } = await import("./sidecarConnection.ts");
const { getConnection, setNodeConnection } = await import("./connection.ts");

interface RecordedCall {
  url: string;
  method: string;
  headers: Record<string, string>;
  body: unknown;
  credentials?: RequestCredentials;
}

type FetchHandler = (call: RecordedCall) => Response | Promise<Response>;

interface FakeEnv {
  store: Map<string, string>;
  prefs: Map<string, string>;
  invokeLog: Array<{ cmd: string; args: Record<string, unknown> }>;
  serverUrlPref: {
    status: "found" | "unset" | "missing" | "read_error" | "corrupt";
    value: string | null;
    errorCode?: string | null;
  };
  secureGetHook?: (key: string, callIndex: number) => Promise<string | null> | string | null;
  secureSetHook?: (key: string, value: string, callIndex: number) => Promise<void> | void;
  secureDeleteHook?: (key: string, callIndex: number) => Promise<void> | void;
  prefSetError?: Error;
  sidecarInfo: Record<string, unknown> | null;
  fetchCalls: RecordedCall[];
  fetchHandler: FetchHandler;
  getCounts: Record<string, number>;
  setCounts: Record<string, number>;
  deleteCounts: Record<string, number>;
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

const originalFetch = globalThis.fetch;

function resetEnv(): FakeEnv {
  const env: FakeEnv = {
    store: new Map(),
    prefs: new Map(),
    invokeLog: [],
    serverUrlPref: {
      status: "found",
      value: "http://127.0.0.1:3100",
      errorCode: null,
    },
    sidecarInfo: null,
    fetchCalls: [],
    fetchHandler: () => jsonResponse({ keys: [] }),
    getCounts: {},
    setCounts: {},
    deleteCounts: {},
  };

  currentInvoke = (cmd, args) => {
    env.invokeLog.push({ cmd, args });
    switch (cmd) {
      case "desktop_server_url_pref_get":
        return env.serverUrlPref;
      case "desktop_pref_get":
        return env.prefs.get(String(args.key)) ?? null;
      case "desktop_pref_set":
        if (env.prefSetError) throw env.prefSetError;
        env.prefs.set(String(args.key), String(args.value));
        return null;
      case "secure_store_get": {
        const key = String(args.key);
        const index = (env.getCounts[key] ??= 0) + 1;
        env.getCounts[key] = index;
        if (env.secureGetHook) return env.secureGetHook(key, index);
        return env.store.get(key) ?? null;
      }
      case "secure_store_set": {
        const key = String(args.key);
        const value = String(args.value);
        const index = (env.setCounts[key] ??= 0) + 1;
        env.setCounts[key] = index;
        if (env.secureSetHook) {
          const result = env.secureSetHook(key, value, index);
          if (result && typeof (result as Promise<void>).then === "function") {
            return (result as Promise<void>).then(() => {
              env.store.set(key, value);
            });
          }
        }
        env.store.set(key, value);
        return null;
      }
      case "secure_store_delete": {
        const key = String(args.key);
        const index = (env.deleteCounts[key] ??= 0) + 1;
        env.deleteCounts[key] = index;
        if (env.secureDeleteHook) {
          const result = env.secureDeleteHook(key, index);
          if (result && typeof (result as Promise<void>).then === "function") {
            return (result as Promise<void>).then(() => {
              env.store.delete(key);
            });
          }
        }
        env.store.delete(key);
        return null;
      }
      case "sidecar_info":
        return env.sidecarInfo;
      case "session_diag_log":
        return null;
      default:
        return null;
    }
  };

  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const call: RecordedCall = {
      url: String(input),
      method: init?.method ?? "GET",
      headers: headersRecord(init),
      body: typeof init?.body === "string" ? JSON.parse(init.body) : init?.body ?? null,
      credentials: init?.credentials,
    };
    env.fetchCalls.push(call);
    return env.fetchHandler(call);
  }) as typeof fetch;

  return env;
}

function seedV2(
  env: FakeEnv,
  token = "tok-v2",
  serverUrl = "http://127.0.0.1:3100",
  userId: string | undefined = "u1",
): void {
  env.store.set(
    "server_session_v2",
    JSON.stringify({ serverUrl, token, ...(userId ? { userId } : {}) }),
  );
}

function meOk(id = "u1") {
  return jsonResponse({
    user: { id, email: "fake@example.test", created_at: "2026-01-01T00:00:00Z" },
    session: {
      id: "s1",
      kind: "session",
      scopes: ["*"],
      created_at: "2026-01-01T00:00:00Z",
      expires_at: "2027-01-01T00:00:00Z",
    },
  });
}

function defaultUserFetch(call: RecordedCall): Response {
  if (call.url.endsWith("/health") && call.method === "GET") return jsonResponse({ ok: true });
  if (call.url.endsWith("/v1/auth/me") && call.method === "GET") return meOk();
  if (call.url.endsWith("/v1/keys") && call.method === "GET") return jsonResponse({ keys: [] });
  return jsonResponse({ code: "not_found", message: "not found" }, 404);
}

test.beforeEach(() => {
  currentInvoke = () => null;
});

test.afterEach(async () => {
  globalThis.fetch = originalFetch;
  setNodeConnection(null);
  setReleaseBuildForTests(null);
  currentInvoke = () => null;
  await refreshSidecarConnection();
});

const LOCAL_SIDECAR_ORIGIN = "http://127.0.0.1:4555";

function localKeyFixture(harnessId = "h_local") {
  return {
    id: "key_local",
    name: "Default",
    harness_id: harnessId,
    token: "xg_local_key",
    last_seen: null,
    local: true,
    harness_name: "这台电脑",
    relay_status: "disabled",
    relay_endpoint: null,
  };
}

function startingSidecarInfo() {
  return {
    origin: "",
    port: 0,
    token: "",
    token_kind: "api",
    harness_id: "",
    protocol_version: 1,
    status: "starting",
  };
}

function readySidecarInfo(harnessId = "h_local") {
  return {
    origin: LOCAL_SIDECAR_ORIGIN,
    port: 4555,
    token: "sidecar-token",
    token_kind: "api",
    harness_id: harnessId,
    protocol_version: 1,
    manage_token: "sidecar-manage",
    status: "ready",
  };
}

function localAccountFetch(
  keys: unknown[],
  metaResponse: () => Response,
  onMeta?: () => void,
): FetchHandler {
  return (call) => {
    if (call.url.endsWith("/health") && call.method === "GET") return jsonResponse({ ok: true });
    if (call.url.endsWith("/v1/auth/me") && call.method === "GET") return meOk("u1");
    if (call.url.endsWith("/v1/keys") && call.method === "GET") return jsonResponse({ keys });
    if (call.url === `${LOCAL_SIDECAR_ORIGIN}/api/meta` && call.method === "GET") {
      onMeta?.();
      return metaResponse();
    }
    return jsonResponse({ message: "unexpected" }, 500);
  };
}

function localMetaOk(): Response {
  return jsonResponse({ harness_id: "h_local", protocol_version: 1, capabilities: {} });
}

async function waitForCondition(check: () => boolean, timeoutMs = 1500): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (!check()) {
    if (Date.now() > deadline) throw new Error("condition timeout");
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
}

test("normal restore reads v2 once and does not rewrite identical metadata", async () => {
  const env = resetEnv();
  seedV2(env, "tok-v2", "http://127.0.0.1:3100", "u1");
  env.fetchHandler = (call) => {
    if (call.url.endsWith("/v1/auth/me")) return meOk("u1");
    if (call.url.endsWith("/v1/keys")) return jsonResponse({ keys: [] });
    return jsonResponse({ message: "unexpected" }, 500);
  };
  const controller = new DesktopSessionController();
  await controller.init();
  const state = controller.getSnapshot();
  assert.equal(state.user?.id, "u1");
  assert.equal(state.hasSession, true);
  assert.notEqual(state.status, "login");
  assert.equal(env.getCounts.server_session_v2, 1);
  assert.equal(env.getCounts.server_session, undefined);
  assert.equal(env.setCounts.server_session_v2, undefined);
  assert.equal(env.deleteCounts.server_session_v2, undefined);
  const meCalls = env.fetchCalls.filter((call) => call.url.endsWith("/v1/auth/me"));
  assert.equal(meCalls.length, 1);
  assert.equal(meCalls[0].headers.authorization, "Bearer tok-v2");
  assert.equal(
    env.fetchCalls.every((call) => call.headers.authorization !== "Bearer undefined"),
    true,
  );
  controller.dispose();
});

test("denied keychain read shows restore error without auto-loop; manual retry succeeds", async () => {
  const env = resetEnv();
  seedV2(env);
  env.secureGetHook = (key, index) => {
    if (key === "server_session_v2" && index === 1) {
      throw new Error("store_error:cancelled:读取安全存储失败：用户取消了钥匙串访问");
    }
    return env.store.get(key) ?? null;
  };
  env.fetchHandler = defaultUserFetch;
  const controller = new DesktopSessionController();
  await controller.init();
  const failed = controller.getSnapshot();
  assert.equal(failed.status, "error");
  assert.equal(failed.errorKind, "storage");
  assert.equal(failed.errorCode, "cancelled");
  assert.equal(failed.hasSession, false);
  assert.equal(failed.user, null);
  assert.match(failed.error ?? "", /取消了钥匙串访问/);
  assert.match(failed.error ?? "", /重试读取/);
  assert.equal(env.getCounts.server_session_v2, 1);
  assert.equal(env.fetchCalls.length, 0);
  assert.equal(env.deleteCounts.server_session_v2, undefined);

  await controller.retryRestore();
  const restored = controller.getSnapshot();
  assert.equal(restored.user?.id, "u1");
  assert.equal(restored.hasSession, true);
  assert.equal(env.getCounts.server_session_v2, 2);
  assert.equal(env.fetchCalls.filter((call) => call.url.endsWith("/v1/auth/me")).length, 1);
  controller.dispose();
});

test("missing entitlement read error is classified without treating it as expiry", async () => {
  const env = resetEnv();
  seedV2(env);
  env.secureGetHook = (key, index) => {
    if (key === "server_session_v2" && index === 1) {
      throw new Error("store_error:missing_entitlement:读取安全存储失败：缺少钥匙串权限配置");
    }
    return env.store.get(key) ?? null;
  };
  env.fetchHandler = defaultUserFetch;
  const controller = new DesktopSessionController();
  await controller.init();
  const failed = controller.getSnapshot();
  assert.equal(failed.status, "error");
  assert.equal(failed.errorKind, "storage");
  assert.equal(failed.errorCode, "missing_entitlement");
  assert.equal(failed.hasSession, false);
  assert.match(failed.error ?? "", /缺少钥匙串权限配置/);
  assert.doesNotMatch(failed.error ?? "", /登录已过期/);
  assert.equal(env.fetchCalls.length, 0);
  assert.equal(env.deleteCounts.server_session_v2, undefined);
  await controller.retryRestore();
  assert.equal(controller.getSnapshot().user?.id, "u1");
  controller.dispose();
});

test("invalid server origin is a pref error, not a keychain error", async () => {
  assert.equal(parseStoreError("store_error:denied:钥匙串访问被拒绝").kind, "denied");
  const env = resetEnv();
  env.serverUrlPref = { status: "found", value: "not-a-url", errorCode: null };
  env.fetchHandler = defaultUserFetch;
  const controller = new DesktopSessionController();
  await controller.init();
  const state = controller.getSnapshot();
  assert.equal(state.errorKind, "pref");
  assert.equal(state.errorCode, "invalid");
  assert.match(state.error ?? "", /Server 地址无效/);
  assert.doesNotMatch(state.error ?? "", /钥匙串/);
  assert.equal(env.getCounts.server_session_v2, undefined);
  controller.dispose();
});

test("failed legacy migration write keeps the old legacy record; retry migrates with readback", async () => {
  const env = resetEnv();
  env.store.set("server_session", "tok-legacy");
  env.secureSetHook = (key, _value, index) => {
    if (key === "server_session_v2" && index === 1) {
      throw new Error("store_error:denied:写入安全存储失败：钥匙串访问被拒绝");
    }
  };
  env.fetchHandler = defaultUserFetch;
  const controller = new DesktopSessionController();
  await controller.init();
  const failed = controller.getSnapshot();
  assert.equal(failed.status, "error");
  assert.equal(failed.errorKind, "storage");
  assert.equal(failed.hasSession, false);
  assert.equal(env.store.get("server_session"), "tok-legacy");
  assert.equal(env.deleteCounts.server_session, undefined);
  assert.equal(env.store.has("server_session_v2"), false);
  assert.equal(env.fetchCalls.length, 0);

  await controller.retryRestore();
  const restored = controller.getSnapshot();
  assert.equal(restored.user?.id, "u1");
  assert.equal(env.store.has("server_session"), false);
  assert.equal(env.store.has("server_session_v2"), true);
  assert.equal(env.deleteCounts.server_session, 1);
  assert.ok(env.getCounts.server_session_v2 >= 3); // initial miss + write readback + restore verify
  assert.equal(env.fetchCalls.filter((call) => call.url.endsWith("/v1/auth/me")).length, 1);
  assert.equal(
    env.fetchCalls.find((call) => call.url.endsWith("/v1/auth/me"))?.headers.authorization,
    "Bearer tok-legacy",
  );
  controller.dispose();
});

test("cross-origin and corrupt v2 records send zero credentials and never fall back to legacy", async () => {
  const env = resetEnv();
  seedV2(env, "secret-token", "https://other.example", "u1");
  env.store.set("server_session", "legacy-token");
  env.fetchHandler = defaultUserFetch;
  const controller = new DesktopSessionController();
  await controller.init();
  const mismatch = controller.getSnapshot();
  assert.equal(mismatch.status, "error");
  assert.equal(mismatch.errorKind, "mismatch");
  assert.equal(mismatch.hasSession, false);
  assert.equal(mismatch.user, null);
  assert.equal(env.fetchCalls.length, 0);
  assert.equal(env.getCounts.server_session_v2, 1);
  assert.equal(env.getCounts.server_session, undefined);
  assert.equal(env.deleteCounts.server_session_v2, undefined);
  assert.equal(env.store.get("server_session_v2")?.includes("secret-token"), true);

  const env2 = resetEnv();
  env2.store.set("server_session_v2", "{broken");
  env2.store.set("server_session", "legacy-token");
  env2.fetchHandler = defaultUserFetch;
  const controller2 = new DesktopSessionController();
  await controller2.init();
  const invalid = controller2.getSnapshot();
  assert.equal(invalid.errorKind, "storage");
  assert.equal(invalid.hasSession, false);
  assert.equal(env2.fetchCalls.length, 0);
  assert.equal(env2.getCounts.server_session, undefined);
  assert.equal(env2.deleteCounts.server_session_v2, undefined);
  assert.equal(env2.store.get("server_session"), "legacy-token");
  controller.dispose();
  controller2.dispose();
});

test("network failure keeps the stored session and prompts retry without clearing", async () => {
  const env = resetEnv();
  seedV2(env);
  env.fetchHandler = () => {
    throw new TypeError("fetch failed");
  };
  const controller = new DesktopSessionController();
  await controller.init();
  const state = controller.getSnapshot();
  assert.equal(state.status, "error");
  assert.equal(state.errorKind, "network");
  assert.equal(state.hasSession, true);
  assert.equal(state.user, null);
  assert.equal(env.deleteCounts.server_session_v2, undefined);
  assert.equal(env.store.has("server_session_v2"), true);
  assert.equal(env.fetchCalls.filter((call) => call.url.endsWith("/v1/auth/me")).length, 1);
  controller.dispose();
});

test("device list 401 rechecks me once and keeps the account on device-level failure", async () => {
  const env = resetEnv();
  seedV2(env);
  let meCalls = 0;
  env.fetchHandler = (call) => {
    if (call.url.endsWith("/v1/auth/me")) {
      meCalls += 1;
      assert.equal(call.headers.authorization, "Bearer tok-v2");
      return meOk("u1");
    }
    if (call.url.endsWith("/v1/keys")) {
      return jsonResponse({ code: "unauthorized", message: "downstream 401" }, 401);
    }
    return jsonResponse({ message: "unexpected" }, 500);
  };
  const controller = new DesktopSessionController();
  await controller.init();
  const state = controller.getSnapshot();
  assert.equal(meCalls, 2);
  assert.equal(env.fetchCalls.filter((call) => call.url.endsWith("/v1/keys")).length, 1);
  assert.equal(state.user?.id, "u1");
  assert.equal(state.hasSession, true);
  assert.equal(state.status, "error");
  assert.equal(state.errorKind, "keys");
  assert.equal(env.deleteCounts.server_session_v2, undefined);
  assert.equal(env.store.has("server_session_v2"), true);
  controller.dispose();
});

test("real me() 401 expires and logout clears both entries without resurrection", async () => {
  const env = resetEnv();
  seedV2(env);
  env.fetchHandler = (call) => {
    if (call.url.endsWith("/v1/auth/me")) {
      return jsonResponse({ code: "unauthorized", message: "expired" }, 401);
    }
    return jsonResponse({ message: "unexpected" }, 500);
  };
  const expired = new DesktopSessionController();
  await expired.init();
  const expiredState = expired.getSnapshot();
  assert.equal(expiredState.status, "login");
  assert.equal(expiredState.hasSession, false);
  assert.match(expiredState.notice ?? "", /登录已过期/);
  assert.equal(env.deleteCounts.server_session_v2, 1);
  assert.equal(env.deleteCounts.server_session, 1);
  assert.equal(env.store.size, 0);
  assert.equal(env.fetchCalls.length, 1);

  const afterExpiry = new DesktopSessionController();
  await afterExpiry.init();
  assert.equal(afterExpiry.getSnapshot().status, "login");
  assert.equal(env.fetchCalls.length, 1); // no stored session, no token sent

  const env2 = resetEnv();
  seedV2(env2);
  let loggedOut = false;
  env2.fetchHandler = (call) => {
    if (call.url.endsWith("/v1/auth/logout")) {
      loggedOut = true;
      return jsonResponse({ ok: true });
    }
    if (call.url.endsWith("/v1/auth/me")) return meOk("u1");
    if (call.url.endsWith("/v1/keys")) return jsonResponse({ keys: [] });
    return jsonResponse({ message: "unexpected" }, 500);
  };
  const loggedIn = new DesktopSessionController();
  await loggedIn.init();
  assert.equal(loggedIn.getSnapshot().user?.id, "u1");
  await loggedIn.logout();
  assert.equal(loggedOut, true);
  assert.equal(loggedIn.getSnapshot().status, "login");
  assert.equal(env2.store.size, 0);
  assert.equal(env2.deleteCounts.server_session_v2, 1);
  assert.equal(env2.deleteCounts.server_session, 1);
  const meCountAfterLogout = env2.fetchCalls.filter((call) => call.url.endsWith("/v1/auth/me")).length;
  const afterLogout = new DesktopSessionController();
  await afterLogout.init();
  assert.equal(afterLogout.getSnapshot().status, "login");
  assert.equal(
    env2.fetchCalls.filter((call) => call.url.endsWith("/v1/auth/me")).length,
    meCountAfterLogout,
  );
  expired.dispose();
  afterExpiry.dispose();
  loggedIn.dispose();
  afterLogout.dispose();
});

test("late old me() 401 cannot clear a newer login", async () => {
  const env = resetEnv();
  seedV2(env, "tok-old", "http://127.0.0.1:3100", "u-old");
  let releaseOldMe: ((response: Response) => void) | null = null;
  let oldMeStarted: (() => void) | null = null;
  const oldMeStartedPromise = new Promise<void>((resolve) => {
    oldMeStarted = resolve;
  });
  const oldMeResponse = new Promise<Response>((resolve) => {
    releaseOldMe = resolve;
  });
  env.fetchHandler = (call) => {
    if (call.url.endsWith("/v1/auth/me")) {
      if (call.headers.authorization === "Bearer tok-old") {
        oldMeStarted?.();
        return oldMeResponse;
      }
      if (call.headers.authorization === "Bearer tok-new") return meOk("u-new");
      return jsonResponse({ code: "unauthorized", message: "bad token" }, 401);
    }
    if (call.url.endsWith("/v1/auth/login") && call.method === "POST") {
      return jsonResponse({
        user: { id: "u-new", email: "new@example.test", created_at: "2026-01-01T00:00:00Z" },
        token: "tok-new",
        token_kind: "session",
      });
    }
    if (call.url.endsWith("/v1/keys")) return jsonResponse({ keys: [] });
    return jsonResponse({ message: "unexpected" }, 500);
  };

  const controller = new DesktopSessionController();
  const initPromise = controller.init();
  await oldMeStartedPromise;
  const loginError = await controller.login("new@example.test", "password123");
  assert.equal(loginError, null);
  const afterLogin = controller.getSnapshot();
  assert.equal(afterLogin.user?.id, "u-new");
  assert.equal(afterLogin.hasSession, true);
  assert.equal(env.store.get("server_session_v2")?.includes("tok-new"), true);

  releaseOldMe?.(jsonResponse({ code: "unauthorized", message: "expired old" }, 401));
  await initPromise;
  const finalState = controller.getSnapshot();
  assert.equal(finalState.user?.id, "u-new");
  assert.equal(finalState.status, "error"); // device selection error, still signed in
  assert.equal(finalState.hasSession, true);
  assert.notEqual(finalState.notice, "登录已过期，请重新登录");
  assert.equal(env.deleteCounts.server_session_v2, undefined);
  assert.equal(env.store.get("server_session_v2")?.includes("tok-new"), true);
  controller.dispose();
});

test("desktop login writes server_url pref and health checks the bound origin", async () => {
  const env = resetEnv();
  const origin = "https://prod.example";
  env.serverUrlPref = { status: "found", value: origin, errorCode: null };
  env.fetchHandler = (call) => {
    if (call.url === `${origin}/v1/auth/login` && call.method === "POST") {
      return jsonResponse({
        user: { id: "u1", email: "fake@example.test", created_at: "2026-01-01T00:00:00Z" },
        token: "tok-prod",
        token_kind: "session",
      });
    }
    if (call.url === `${origin}/v1/auth/me`) return meOk("u1");
    if (call.url === `${origin}/v1/keys`) return jsonResponse({ keys: [] });
    if (call.url === `${origin}/health`) return jsonResponse({ ok: true });
    return jsonResponse({ message: "unexpected" }, 500);
  };
  const flush = async () => {
    for (let i = 0; i < 8; i += 1) {
      await new Promise<void>((resolve) => setImmediate(resolve));
    }
  };
  const controller = new DesktopSessionController();
  await controller.init();
  assert.equal(controller.getSnapshot().status, "login");
  const error = await controller.login("fake@example.test", "password123");
  assert.equal(error, null);
  assert.equal(env.prefs.get("server_url"), origin);
  await flush();
  const healthCall = env.fetchCalls.find((call) => call.url.endsWith("/health"));
  assert.equal(healthCall?.url, `${origin}/health`);
  assert.equal(
    env.fetchCalls.some((call) => call.url.includes("127.0.0.1:3100")),
    false,
  );
  controller.dispose();
});

test("corrupt strict server_url pref surfaces error without default fallback", async () => {
  const env = resetEnv();
  env.serverUrlPref = { status: "corrupt", value: null, errorCode: null };
  seedV2(env);
  env.fetchHandler = defaultUserFetch;
  const controller = new DesktopSessionController();
  await controller.init();
  const state = controller.getSnapshot();
  assert.equal(state.status, "error");
  assert.equal(state.errorKind, "pref");
  assert.equal(state.serverUrl, "");
  assert.equal(state.hasSession, false);
  assert.equal(env.getCounts.server_session_v2, undefined);
  assert.equal(env.fetchCalls.length, 0);
  controller.dispose();
});

test("changeServerUrl keeps old login when persisting the new URL fails", async () => {
  const env = resetEnv();
  seedV2(env);
  env.fetchHandler = defaultUserFetch;
  const controller = new DesktopSessionController();
  await controller.init();
  const before = controller.getSnapshot();
  assert.equal(before.user?.id, "u1");
  env.prefSetError = new Error("disk full");
  const failure = await controller.changeServerUrl("https://new.example");
  assert.match(failure ?? "", /保存 Server 地址失败/);
  const still = controller.getSnapshot();
  assert.equal(still.serverUrl, "http://127.0.0.1:3100");
  assert.equal(still.user?.id, "u1");
  assert.equal(still.hasSession, true);
  assert.equal(env.store.has("server_session_v2"), true);
  assert.equal(env.deleteCounts.server_session_v2, undefined);

  env.prefSetError = undefined;
  const ok = await controller.changeServerUrl("https://new.example");
  assert.equal(ok, null);
  assert.equal(controller.getSnapshot().serverUrl, "https://new.example");
  assert.equal(controller.getSnapshot().status, "login");
  assert.equal(env.store.size, 0);
  controller.dispose();
});

test("concurrent session reads are coalesced and failures allow a fresh manual retry", async () => {
  const env = resetEnv();
  seedV2(env);
  let release: (() => void) | null = null;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  env.secureGetHook = async (key) => {
    if (key === "server_session_v2") await gate;
    return env.store.get(key) ?? null;
  };
  const p1 = loadBoundServerSession("http://127.0.0.1:3100");
  const p2 = loadBoundServerSession("http://127.0.0.1:3100");
  release?.();
  const [r1, r2] = await Promise.all([p1, p2]);
  assert.equal(r1.status, "ok");
  assert.equal(r2.status, "ok");
  assert.equal(env.getCounts.server_session_v2, 1);

  const env2 = resetEnv();
  seedV2(env2);
  env2.secureGetHook = (key, index) => {
    if (key === "server_session_v2" && index === 1) throw new Error("denied");
    return env2.store.get(key) ?? null;
  };
  const failed = await loadBoundServerSession("http://127.0.0.1:3100");
  assert.equal(failed.status, "error");
  const retried = await loadBoundServerSession("http://127.0.0.1:3100");
  assert.equal(retried.status, "ok");
  assert.equal(env2.getCounts.server_session_v2, 2);
  await saveBoundServerSession("http://127.0.0.1:3100", "tok-next", "u1");
  assert.equal(env2.store.get("server_session_v2")?.includes("tok-next"), true);
});

test("late sidecar ready after choose auto-connects the matching local claimed key", async () => {
  const env = resetEnv();
  env.sidecarInfo = null;
  await refreshSidecarConnection();
  seedV2(env);
  let metaCalls = 0;
  let metaAuth: string | undefined;
  env.fetchHandler = (call) => {
    if (call.url === `${LOCAL_SIDECAR_ORIGIN}/api/meta`) {
      metaCalls += 1;
      metaAuth = call.headers.authorization;
    }
    return localAccountFetch([localKeyFixture()], localMetaOk)(call);
  };
  const controller = new DesktopSessionController();
  await controller.init();
  const waiting = controller.getSnapshot();
  assert.equal(waiting.status, "error");
  assert.equal(waiting.errorKind, "choose");
  assert.equal(waiting.keys.length, 1);
  assert.equal(metaCalls, 0);

  env.sidecarInfo = readySidecarInfo();
  await refreshSidecarConnection();
  await waitForCondition(() => controller.getSnapshot().status === "ready");
  const connected = controller.getSnapshot();
  assert.equal(connected.errorKind, null);
  assert.equal(connected.target?.harnessId, "h_local");
  assert.equal(connected.connectingHarnessId, null);
  assert.equal(metaCalls, 1);
  assert.equal(metaAuth, "Bearer xg_local_key");
  const connection = getConnection();
  assert.equal(connection?.id, "h_local");
  assert.equal(connection?.local, true);
  assert.equal(connection?.accountBound, true);
  assert.equal(connection?.source, "sidecar");
  controller.dispose();
});

test("sidecar ready does not steal an existing chat connection or Other-connections view", async () => {
  const env = resetEnv();
  env.sidecarInfo = null;
  await refreshSidecarConnection();
  seedV2(env);
  let metaCalls = 0;
  env.fetchHandler = localAccountFetch([localKeyFixture()], localMetaOk, () => {
    metaCalls += 1;
  });
  setNodeConnection({
    id: "h_other",
    label: "Other",
    origin: "https://other.example",
    token: "xg_other",
    tokenKind: "api",
    protocolVersion: 1,
    capabilities: {},
    local: false,
    shell: "tauri",
    source: "relay",
    accountBound: true,
  });
  const controller = new DesktopSessionController();
  await controller.init();
  assert.equal(controller.getSnapshot().errorKind, "choose");

  env.sidecarInfo = readySidecarInfo();
  await refreshSidecarConnection();
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(controller.getSnapshot().status, "error");
  assert.equal(controller.getSnapshot().errorKind, "choose");
  assert.equal(controller.getSnapshot().connectingHarnessId, null);
  assert.equal(metaCalls, 0);
  assert.equal(getConnection()?.id, "h_other");

  setNodeConnection(null);
  controller.showOtherConnections(true);
  await refreshSidecarConnection();
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(controller.getSnapshot().status, "error");
  assert.equal(controller.getSnapshot().errorKind, "choose");
  assert.equal(controller.getSnapshot().connectingHarnessId, null);
  assert.equal(metaCalls, 0);
  controller.dispose();
});

test("history-missing target error is not auto-switched when sidecar becomes ready", async () => {
  const env = resetEnv();
  env.sidecarInfo = null;
  await refreshSidecarConnection();
  seedV2(env);
  env.prefs.set(
    "server_last_devices",
    JSON.stringify({
      [lastDeviceKey("http://127.0.0.1:3100", "u1")]: "h_gone",
    }),
  );
  let metaCalls = 0;
  env.fetchHandler = localAccountFetch([localKeyFixture()], localMetaOk, () => {
    metaCalls += 1;
  });
  const controller = new DesktopSessionController();
  await controller.init();
  assert.equal(controller.getSnapshot().errorKind, "target");

  env.sidecarInfo = readySidecarInfo();
  await refreshSidecarConnection();
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(controller.getSnapshot().status, "error");
  assert.equal(controller.getSnapshot().errorKind, "target");
  assert.equal(controller.getSnapshot().connectingHarnessId, null);
  assert.equal(metaCalls, 0);
  controller.dispose();
});

test("late sidecar auto-connect attempts only once per login epoch after failure", async () => {
  const env = resetEnv();
  env.sidecarInfo = null;
  await refreshSidecarConnection();
  seedV2(env);
  let metaCalls = 0;
  env.fetchHandler = localAccountFetch(
    [localKeyFixture()],
    () => jsonResponse({ message: "boom" }, 500),
    () => {
      metaCalls += 1;
    },
  );
  const controller = new DesktopSessionController();
  await controller.init();
  assert.equal(controller.getSnapshot().errorKind, "choose");

  env.sidecarInfo = readySidecarInfo();
  await refreshSidecarConnection();
  await waitForCondition(() => controller.getSnapshot().errorKind === "target");
  assert.equal(metaCalls, 1);
  assert.equal(controller.getSnapshot().connectingHarnessId, null);

  await refreshSidecarConnection();
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(metaCalls, 1);
  assert.equal(controller.getSnapshot().errorKind, "target");
  controller.dispose();
});

test("withSidecar waits for a ready push instead of only the first snapshot", async () => {
  const env = resetEnv();
  env.sidecarInfo = startingSidecarInfo();
  await refreshSidecarConnection();
  seedV2(env);
  let metaCalls = 0;
  env.fetchHandler = localAccountFetch([localKeyFixture()], localMetaOk, () => {
    metaCalls += 1;
  });
  const controller = new DesktopSessionController();
  const startedAt = Date.now();
  const initPromise = controller.init();
  setTimeout(() => {
    env.sidecarInfo = readySidecarInfo();
    void refreshSidecarConnection();
  }, 30);
  await initPromise;
  assert.ok(Date.now() - startedAt < 2000);
  assert.equal(controller.getSnapshot().status, "ready");
  assert.equal(controller.getSnapshot().target?.harnessId, "h_local");
  assert.equal(metaCalls, 1);
  controller.dispose();
});

test("tauri session polls health and keys every 30s and stops after logout", async () => {
  const env = resetEnv();
  env.sidecarInfo = null;
  await refreshSidecarConnection();
  seedV2(env);
  env.fetchHandler = (call) => {
    if (call.url.endsWith("/v1/auth/me") && call.method === "GET") return meOk("u1");
    if (call.url.endsWith("/v1/keys") && call.method === "GET") return jsonResponse({ keys: [] });
    if (call.url.endsWith("/health") && call.method === "GET") return jsonResponse({ ok: true });
    if (call.url.endsWith("/v1/auth/logout") && call.method === "POST") {
      return jsonResponse({ ok: true });
    }
    return jsonResponse({ message: "unexpected" }, 500);
  };
  const flush = async () => {
    for (let i = 0; i < 8; i += 1) {
      await new Promise<void>((resolve) => setImmediate(resolve));
    }
  };
  const count = (suffix: string) =>
    env.fetchCalls.filter((call) => call.url.endsWith(suffix)).length;
  test.mock.timers.enable({ apis: ["setTimeout"] });
  const controller = new DesktopSessionController();
  try {
    await controller.init();
    await flush();
    assert.equal(count("/health"), 1);
    assert.equal(count("/v1/keys"), 1);
    const healthCall = env.fetchCalls.find((call) => call.url.endsWith("/health"));
    assert.equal(healthCall?.credentials, "omit");
    assert.equal(healthCall?.headers.authorization, undefined);
    assert.equal(controller.getSnapshot().serverReachable, true);
    assert.equal(controller.getSnapshot().serverHealthError, null);

    test.mock.timers.tick(30_000);
    await flush();
    assert.ok(count("/v1/keys") >= 2);
    assert.ok(count("/health") >= 2);

    await controller.logout();
    await flush();
    const keysAfter = count("/v1/keys");
    const healthAfter = count("/health");
    test.mock.timers.tick(90_000);
    await flush();
    assert.equal(count("/v1/keys"), keysAfter);
    assert.equal(count("/health"), healthAfter);
  } finally {
    controller.dispose();
    test.mock.timers.reset();
  }
});

test("desktop release path disables devEditable and login Server test; dev enables them", async () => {
  const env = resetEnv();
  env.fetchHandler = defaultUserFetch;
  setReleaseBuildForTests(true);
  try {
    const controller = new DesktopSessionController();
    await controller.init();
    const releaseState = controller.getSnapshot();
    assert.equal(releaseState.isRelease, true);
    assert.equal(releaseState.devEditable, false);
    assert.equal(showLoginServerTest(releaseState), false);
    controller.dispose();
  } finally {
    setReleaseBuildForTests(false);
  }

  resetEnv();
  const dev = new DesktopSessionController();
  await dev.init();
  const devState = dev.getSnapshot();
  assert.equal(devState.isRelease, false);
  assert.equal(devState.devEditable, true);
  assert.equal(showLoginServerTest(devState), true);
  dev.dispose();

  assert.equal(devEditableFor(false, false), false);
  assert.equal(devEditableFor(true, true), false);
  assert.equal(devEditableFor(true, false), true);
});

test("tauri ready sidecar health poll uses test-server and skips browser /health", async () => {
  const env = resetEnv();
  env.sidecarInfo = readySidecarInfo();
  await refreshSidecarConnection();
  seedV2(env);
  env.fetchHandler = (call) => {
    if (call.url === `${LOCAL_SIDECAR_ORIGIN}/api/node/test-server` && call.method === "POST") {
      return jsonResponse({ ok: true, latency_ms: 12 });
    }
    return localAccountFetch([localKeyFixture()], localMetaOk)(call);
  };
  const flush = async () => {
    for (let i = 0; i < 10; i += 1) {
      await new Promise<void>((resolve) => setImmediate(resolve));
    }
  };
  const controller = new DesktopSessionController();
  try {
    await controller.init();
    await flush();
    const state = controller.getSnapshot();
    assert.equal(state.serverReachable, true);
    assert.equal(state.serverHealthError, null);
    assert.equal(state.hasSession, true);
    assert.equal(state.user?.id, "u1");
    const sidecarCalls = env.fetchCalls.filter(
      (call) => call.url === `${LOCAL_SIDECAR_ORIGIN}/api/node/test-server`,
    );
    assert.equal(sidecarCalls.length, 1);
    assert.equal(sidecarCalls[0].method, "POST");
    assert.equal(sidecarCalls[0].headers.authorization, "Bearer sidecar-manage");
    assert.equal(env.fetchCalls.filter((call) => call.url.endsWith("/health")).length, 0);
    assert.equal(env.fetchCalls.filter((call) => call.url.endsWith("/v1/auth/logout")).length, 0);
  } finally {
    controller.dispose();
  }
});

test("tauri ready sidecar health poll surfaces test-server failure without logout", async () => {
  const env = resetEnv();
  env.sidecarInfo = readySidecarInfo();
  await refreshSidecarConnection();
  seedV2(env);
  env.fetchHandler = (call) => {
    if (call.url === `${LOCAL_SIDECAR_ORIGIN}/api/node/test-server` && call.method === "POST") {
      return jsonResponse({
        ok: false,
        latency_ms: 30,
        error: "server returned HTTP 503 for /health",
      });
    }
    return localAccountFetch([localKeyFixture()], localMetaOk)(call);
  };
  const flush = async () => {
    for (let i = 0; i < 10; i += 1) {
      await new Promise<void>((resolve) => setImmediate(resolve));
    }
  };
  const controller = new DesktopSessionController();
  try {
    await controller.init();
    await flush();
    const state = controller.getSnapshot();
    assert.equal(state.serverReachable, false);
    assert.equal(state.serverHealthError, "server returned HTTP 503 for /health");
    assert.equal(state.hasSession, true);
    assert.equal(state.user?.id, "u1");
    assert.equal(env.fetchCalls.filter((call) => call.url.endsWith("/health")).length, 0);
    assert.equal(env.fetchCalls.filter((call) => call.url.endsWith("/v1/auth/logout")).length, 0);
    assert.equal(env.deleteCounts.server_session_v2, undefined);
  } finally {
    controller.dispose();
  }
});

test("waitForSidecar returns immediately on ready/failed and times out while connecting", async () => {
  const env = resetEnv();
  env.sidecarInfo = readySidecarInfo();
  const ready = await refreshSidecarConnection();
  assert.equal(ready.phase, "ready");
  const readyWaitStarted = Date.now();
  const readyWait = await waitForSidecar(250);
  assert.equal(readyWait.phase, "ready");
  assert.ok(Date.now() - readyWaitStarted < 80);

  env.sidecarInfo = null;
  const failed = await refreshSidecarConnection();
  assert.equal(failed.phase, "failed");
  const failedWait = await waitForSidecar(250);
  assert.equal(failedWait.phase, "failed");

  env.sidecarInfo = startingSidecarInfo();
  await refreshSidecarConnection();
  const started = Date.now();
  const timedOut = await waitForSidecar(40);
  assert.equal(timedOut.phase, "connecting");
  assert.ok(Date.now() - started >= 35);
  assert.ok(Date.now() - started < 400);
});

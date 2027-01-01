import test from "node:test";
import assert from "node:assert/strict";
import {
  DEV_DEFAULT_SERVER_URL,
  RELEASE_SERVER_URL,
  ServerClient,
  ServerClientError,
  classifyServerFailure,
  normalizeServerUrl,
  resolveServerUrl,
} from "./serverClient.ts";
import {
  classifyBoundServerSession,
  confirmLegacyServerSession,
  lastDeviceKey,
  migrateLegacyServerSession,
  parseBoundServerSession,
  parseLastDeviceMap,
  resolveDesktopServerUrl,
  withLastDevice,
} from "./serverSession.ts";

test("login calls fetch with Window/globalThis as this", async () => {
  const original = globalThis.fetch;
  let thisValue: unknown;
  globalThis.fetch = function fetch(this: unknown, input: RequestInfo | URL, init?: RequestInit) {
    thisValue = this;
    if (this !== globalThis) {
      throw new TypeError("Failed to execute 'fetch' on 'Window': Illegal invocation");
    }
    assert.equal(String(input), "https://chat.example.com/v1/auth/login");
    assert.equal(init?.method, "POST");
    assert.equal(init?.credentials, "include");
    return Promise.resolve(
      new Response(
        JSON.stringify({
          user: { id: "u1", email: "a@b.c", created_at: "2026-01-01T00:00:00Z" },
          csrf_token: "csrf",
        }),
        { status: 200, headers: { "content-type": "application/json" } },
      ),
    );
  } as typeof fetch;
  try {
    const client = new ServerClient({ baseUrl: "https://chat.example.com", useCookies: true });
    const result = await client.login("a@b.c", "password12", "web");
    assert.equal(thisValue, globalThis);
    assert.equal(result.user.email, "a@b.c");
    assert.equal(result.csrf_token, "csrf");
  } finally {
    globalThis.fetch = original;
  }
});

test("health probes GET /health without credentials and rejects non-ok responses", async () => {
  const original = globalThis.fetch;
  const calls: Array<{ url: string; init?: RequestInit }> = [];
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    calls.push({ url: String(input), init });
    return new Response(JSON.stringify({ ok: true }), {
      status: 200,
      headers: { "content-type": "application/json" },
    });
  }) as typeof fetch;
  try {
    const client = new ServerClient({
      baseUrl: "https://chat.example.com",
      bearer: "should-not-be-sent",
      useCookies: true,
    });
    const result = await client.health();
    assert.equal(result.ok, true);
    assert.equal(typeof result.latencyMs, "number");
    assert.equal(calls.length, 1);
    assert.equal(calls[0].url, "https://chat.example.com/health");
    assert.equal(calls[0].init?.method, "GET");
    assert.equal(calls[0].init?.credentials, "omit");
    assert.equal(calls[0].init?.redirect, "error");
    const headers = calls[0].init?.headers as Record<string, string>;
    assert.equal(headers.Authorization, undefined);
  } finally {
    globalThis.fetch = original;
  }

  globalThis.fetch = (async () =>
    new Response(JSON.stringify({ ok: false }), { status: 503 })) as typeof fetch;
  try {
    const client = new ServerClient({ baseUrl: "https://chat.example.com" });
    await assert.rejects(
      () => client.health(),
      (error: unknown) =>
        error instanceof ServerClientError &&
        error.status === 503 &&
        error.message.includes("503") &&
        !error.message.includes("登录"),
    );
  } finally {
    globalThis.fetch = original;
  }

  globalThis.fetch = (async () =>
    new Response(JSON.stringify({ ok: false }), { status: 200 })) as typeof fetch;
  try {
    const client = new ServerClient({ baseUrl: "https://chat.example.com" });
    await assert.rejects(
      () => client.health(),
      (error: unknown) =>
        error instanceof ServerClientError && error.code === "invalid_health_response",
    );
  } finally {
    globalThis.fetch = original;
  }

  globalThis.fetch = (async () =>
    new Response("not-json", { status: 200 })) as typeof fetch;
  try {
    const client = new ServerClient({ baseUrl: "https://chat.example.com" });
    await assert.rejects(
      () => client.health(),
      (error: unknown) =>
        error instanceof ServerClientError && error.code === "invalid_health_response",
    );
  } finally {
    globalThis.fetch = original;
  }
});

test("health falls back to anonymous /v1/auth/me on 404 or network failure except timeout", async () => {
  const original = globalThis.fetch;
  const calls: Array<{ url: string; init?: RequestInit }> = [];
  const install = (
    handler: (url: string) => Response | Promise<Response>,
  ): void => {
    calls.length = 0;
    globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      calls.push({ url, init });
      return handler(url);
    }) as typeof fetch;
  };
  const json = (body: unknown, status: number) =>
    new Response(JSON.stringify(body), {
      status,
      headers: { "content-type": "application/json" },
    });
  const base = "https://chat.example.com";
  try {
    // 404 from /health + exact anonymous 401 from /v1/auth/me means reachable.
    install((url) =>
      url === `${base}/health`
        ? json({ code: "not_found" }, 404)
        : url === `${base}/v1/auth/me`
          ? json({ code: "unauthorized", message: "missing credential" }, 401)
          : json({ message: "unexpected" }, 500),
    );
    const makeClient = () =>
      new ServerClient({
        baseUrl: base,
        bearer: "secret-token",
        csrf: "secret-csrf",
        useCookies: true,
      });
    const result = await makeClient().health();
    assert.equal(result.ok, true);
    assert.deepEqual(
      calls.map((call) => call.url),
      [`${base}/health`, `${base}/v1/auth/me`],
    );
    for (const call of calls) {
      assert.equal(call.init?.method, "GET");
      assert.equal(call.init?.credentials, "omit");
      assert.equal(call.init?.redirect, "error");
      const headers = call.init?.headers as Record<string, string>;
      assert.equal(headers.Authorization, undefined);
      assert.equal(headers.Cookie, undefined);
      assert.equal(headers.cookie, undefined);
      assert.equal(headers["X-CSRF-Token"], undefined);
      assert.ok(call.init?.signal, "probe must carry the shared abort signal");
    }

    // Double 404 distinguishes missing API routes from network failure.
    install(() => json({ code: "not_found" }, 404));
    await assert.rejects(
      () => makeClient().health(),
      (error: unknown) =>
        error instanceof ServerClientError &&
        error.status === 404 &&
        error.code === "api_not_found" &&
        error.network === false &&
        error.message.includes("/health") &&
        error.message.includes("404") &&
        error.message.includes("/v1/auth/me") &&
        error.message.includes("接口不存在"),
    );
    assert.equal(calls.length, 2);

    // Unrelated 401 / invalid payload / 503 on the fallback are not reachable.
    for (const [body, status, content] of [
      [{ code: "expired" }, 401, "json"],
      ["not-json", 401, "text"],
      [{ ok: true }, 503, "json"],
    ] as const) {
      install((url) =>
        url === `${base}/health`
          ? json({ code: "not_found" }, 404)
          : content === "text"
            ? new Response(body as string, { status })
            : json(body, status),
      );
      await assert.rejects(
        () => makeClient().health(),
        (error: unknown) =>
          error instanceof ServerClientError &&
          error.status === status &&
          error.network === false &&
          error.message.includes("/v1/auth/me") &&
          error.message.includes(String(status)),
      );
      assert.equal(calls.length, 2);
    }

    // Network failure on the fallback keeps network=true and names the path.
    install((url) => {
      if (url === `${base}/health`) return json({ code: "not_found" }, 404);
      throw new TypeError("connection refused");
    });
    await assert.rejects(
      () => makeClient().health(),
      (error: unknown) =>
        error instanceof ServerClientError &&
        error.network === true &&
        error.status === null &&
        error.message.includes("/v1/auth/me") &&
        !error.message.includes("接口不存在"),
    );
  } finally {
    globalThis.fetch = original;
  }
});

test("health network/CORS failure falls back to /v1/auth/me but 503 does not", async () => {
  const original = globalThis.fetch;
  const calls: Array<{ url: string; init?: RequestInit }> = [];
  const json = (body: unknown, status: number) =>
    new Response(JSON.stringify(body), {
      status,
      headers: { "content-type": "application/json" },
    });
  const install = (handler: (url: string) => Response | Promise<Response>): void => {
    calls.length = 0;
    globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      calls.push({ url, init });
      return handler(url);
    }) as typeof fetch;
  };
  const base = "https://chat.example.com";
  const makeClient = () =>
    new ServerClient({
      baseUrl: base,
      bearer: "secret-token",
      csrf: "secret-csrf",
      useCookies: true,
    });
  try {
    install((url) => {
      if (url === `${base}/health`) throw new TypeError("Failed to fetch");
      if (url === `${base}/v1/auth/me`) {
        return json({ code: "unauthorized", message: "missing credential" }, 401);
      }
      return json({ message: "unexpected" }, 500);
    });
    const result = await makeClient().health();
    assert.equal(result.ok, true);
    assert.deepEqual(
      calls.map((call) => call.url),
      [`${base}/health`, `${base}/v1/auth/me`],
    );
    for (const call of calls) {
      assert.equal(call.init?.method, "GET");
      assert.equal(call.init?.credentials, "omit");
      assert.equal(call.init?.redirect, "error");
      const headers = call.init?.headers as Record<string, string>;
      assert.equal(headers.Authorization, undefined);
      assert.equal(headers.Cookie, undefined);
      assert.equal(headers.cookie, undefined);
      assert.equal(headers["X-CSRF-Token"], undefined);
    }

    install(() => {
      throw new TypeError("Failed to fetch");
    });
    await assert.rejects(
      () => makeClient().health(),
      (error: unknown) =>
        error instanceof ServerClientError &&
        error.network === true &&
        error.message.includes("/v1/auth/me"),
    );
    assert.equal(calls.length, 2);

    install((url) =>
      url === `${base}/health`
        ? json({ ok: false }, 503)
        : json({ code: "unauthorized", message: "unexpected fallback" }, 401),
    );
    await assert.rejects(
      () => makeClient().health(),
      (error: unknown) =>
        error instanceof ServerClientError &&
        error.status === 503 &&
        error.code === "http_503",
    );
    assert.deepEqual(
      calls.map((call) => call.url),
      [`${base}/health`],
    );
  } finally {
    globalThis.fetch = original;
  }
});

test("health timeout on /health does not fall back to /v1/auth/me", async () => {
  test.mock.timers.enable({ apis: ["setTimeout"] });
  const original = globalThis.fetch;
  const calls: string[] = [];
  globalThis.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
    calls.push(String(input));
    return new Promise<Response>((_resolve, reject) => {
      const signal = init?.signal;
      if (!signal) {
        reject(new Error("missing abort signal"));
        return;
      }
      if (signal.aborted) {
        reject(new DOMException("Aborted", "AbortError"));
        return;
      }
      signal.addEventListener(
        "abort",
        () => reject(new DOMException("Aborted", "AbortError")),
        { once: true },
      );
    });
  }) as typeof fetch;
  try {
    const client = new ServerClient({ baseUrl: "https://chat.example.com" });
    const pending = client.health();
    const rejection = assert.rejects(
      pending,
      (error: unknown) =>
        error instanceof ServerClientError &&
        error.code === "timeout" &&
        error.network === true,
    );
    for (let index = 0; index < 4; index += 1) {
      await new Promise<void>((resolve) => setImmediate(resolve));
    }
    test.mock.timers.tick(5000);
    await rejection;
    assert.deepEqual(calls, ["https://chat.example.com/health"]);
  } finally {
    globalThis.fetch = original;
    test.mock.timers.reset();
  }
});

test("health shares one timeout across /health and the 404 fallback", async () => {
  test.mock.timers.enable({ apis: ["setTimeout"] });
  const original = globalThis.fetch;
  const calls: string[] = [];
  const flush = async () => {
    for (let index = 0; index < 6; index += 1) {
      await new Promise<void>((resolve) => setImmediate(resolve));
    }
  };
  globalThis.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    calls.push(url);
    if (url.endsWith("/health")) {
      return Promise.resolve(
        new Response(JSON.stringify({ code: "not_found" }), {
          status: 404,
          headers: { "content-type": "application/json" },
        }),
      );
    }
    return new Promise<Response>((_resolve, reject) => {
      const signal = init?.signal;
      if (!signal) {
        reject(new Error("missing abort signal"));
        return;
      }
      if (signal.aborted) {
        reject(new DOMException("Aborted", "AbortError"));
        return;
      }
      signal.addEventListener(
        "abort",
        () => reject(new DOMException("Aborted", "AbortError")),
        { once: true },
      );
    });
  }) as typeof fetch;
  try {
    const client = new ServerClient({ baseUrl: "https://chat.example.com" });
    const pending = client.health();
    let settled = false;
    pending.then(
      () => {
        settled = true;
      },
      () => {
        settled = true;
      },
    );
    const rejection = assert.rejects(
      pending,
      (error: unknown) =>
        error instanceof ServerClientError &&
        error.code === "timeout" &&
        error.network === true,
    );
    await flush();
    assert.deepEqual(calls, [
      "https://chat.example.com/health",
      "https://chat.example.com/v1/auth/me",
    ]);
    test.mock.timers.tick(4999);
    await flush();
    assert.equal(settled, false);
    test.mock.timers.tick(1);
    await rejection;
    assert.equal(settled, true);
  } finally {
    globalThis.fetch = original;
    test.mock.timers.reset();
  }
});

test("register sends the required invite_code field", async () => {
  const original = globalThis.fetch;
  let seenBody: unknown = null;
  globalThis.fetch = function fetch(_input: RequestInfo | URL, init?: RequestInit) {
    seenBody = init?.body ? JSON.parse(String(init.body)) : null;
    return Promise.resolve(
      new Response(
        JSON.stringify({
          user: { id: "u2", email: "new@example.com", created_at: "2026-01-01T00:00:00Z" },
          token: "xs_desktop",
          token_kind: "session",
        }),
        { status: 200, headers: { "content-type": "application/json" } },
      ),
    );
  } as typeof fetch;
  try {
    const client = new ServerClient({
      baseUrl: RELEASE_SERVER_URL,
      useCookies: false,
    });
    const result = await client.register(
      "new@example.com",
      "password123",
      "XG-ABCDEFGH",
      "desktop",
    );
    assert.deepEqual(seenBody, {
      email: "new@example.com",
      password: "password123",
      invite_code: "XG-ABCDEFGH",
      client: "desktop",
    });
    assert.equal(result.token, "xs_desktop");
    assert.equal(RELEASE_SERVER_URL, "https://chat-server.example.com");
    assert.equal(DEV_DEFAULT_SERVER_URL, "http://127.0.0.1:3100");
  } finally {
    globalThis.fetch = original;
  }
});

test("login sends a stored client_install credential for desktop", async () => {
  const original = globalThis.fetch;
  let seenBody: unknown = null;
  globalThis.fetch = function fetch(_input: RequestInfo | URL, init?: RequestInit) {
    seenBody = init?.body ? JSON.parse(String(init.body)) : null;
    return Promise.resolve(
      new Response(
        JSON.stringify({
          user: { id: "u1", email: "a@b.c", created_at: "2026-01-01T00:00:00Z" },
          token: "xs_desktop",
          token_kind: "session",
          client_id: "cli_1",
          client_credential: "xgc_new",
        }),
        { status: 200, headers: { "content-type": "application/json" } },
      ),
    );
  } as typeof fetch;
  try {
    const client = new ServerClient({
      baseUrl: RELEASE_SERVER_URL,
      useCookies: false,
    });
    const result = await client.login("a@b.c", "password12", "desktop", "xgc_stored");
    assert.deepEqual(seenBody, {
      email: "a@b.c",
      password: "password12",
      client: "desktop",
      client_install: "xgc_stored",
    });
    assert.equal(result.client_id, "cli_1");
    assert.equal(result.client_credential, "xgc_new");
  } finally {
    globalThis.fetch = original;
  }
});

test("server URL policy keeps dev/release/web origins consistent", () => {
  assert.equal(normalizeServerUrl(" http://127.0.0.1:3100/ "), "http://127.0.0.1:3100");
  assert.equal(normalizeServerUrl("https://chat.example.com/"), "https://chat.example.com");
  assert.throws(() => normalizeServerUrl("https://chat.example.com/path"));
  assert.throws(() => normalizeServerUrl("https://user:pass@chat.example.com"));
  assert.throws(() => normalizeServerUrl("ftp://chat.example.com"));

  assert.equal(resolveServerUrl({ isDesktop: false, isRelease: false, storedPref: "http://x:1" }), "");
  assert.equal(
    resolveServerUrl({ isDesktop: true, isRelease: true, storedPref: "http://127.0.0.1:9999" }),
    RELEASE_SERVER_URL,
  );
  assert.equal(resolveServerUrl({ isDesktop: true, isRelease: false, storedPref: null }), DEV_DEFAULT_SERVER_URL);
  assert.equal(
    resolveServerUrl({ isDesktop: true, isRelease: false, storedPref: "https://dev.example.com/" }),
    "https://dev.example.com",
  );
  // Corrupt stored preference falls back without breaking startup.
  assert.equal(
    resolveServerUrl({ isDesktop: true, isRelease: false, storedPref: "not a url" }),
    DEV_DEFAULT_SERVER_URL,
  );
});

test("Server 401 is unauthorized while transport/network failures keep the session", () => {
  const unauthorized = new ServerClientError("expired", { status: 401, code: "unauthorized" });
  const network = new ServerClientError("offline", { code: "network_error", network: true });
  const timeout = new ServerClientError("timeout", { code: "timeout", network: true });
  const validation = new ServerClientError("bad invite", { status: 400, code: "invite_invalid" });
  const server = new ServerClientError("down", { status: 503 });
  assert.equal(classifyServerFailure(unauthorized), "unauthorized");
  assert.equal(classifyServerFailure(network), "network");
  assert.equal(classifyServerFailure(timeout), "network");
  assert.equal(classifyServerFailure(validation), "validation");
  assert.equal(classifyServerFailure(server), "other");
});

test("desktop session binding is isolated by normalized Server origin", () => {
  const bound = JSON.stringify({ serverUrl: "http://127.0.0.1:3100/", token: "tok", userId: "u1" });
  assert.equal(parseBoundServerSession(bound, "http://127.0.0.1:3100")?.token, "tok");
  assert.equal(parseBoundServerSession(bound, "https://chat-server.example.com"), null);
  assert.equal(parseBoundServerSession("raw-token", "http://127.0.0.1:3100"), null);
});

test("legacy raw token migrates only when its Server origin is confirmed", () => {
  const confirmed = migrateLegacyServerSession({
    legacyToken: "old",
    storedPref: "http://127.0.0.1:3100",
    expectedUrl: "http://127.0.0.1:3100",
    isDesktop: true,
    isRelease: false,
  });
  assert.equal(confirmed.session?.token, "old");
  assert.equal(confirmed.confirmed, true);

  const mismatched = migrateLegacyServerSession({
    legacyToken: "old",
    storedPref: "http://127.0.0.1:4000",
    expectedUrl: "http://127.0.0.1:3100",
    isDesktop: true,
    isRelease: false,
  });
  assert.equal(mismatched.session, null);

  const unconfirmable = migrateLegacyServerSession({
    legacyToken: "old",
    storedPref: "broken url",
    expectedUrl: "http://127.0.0.1:3100",
    isDesktop: true,
    isRelease: false,
  });
  assert.equal(unconfirmable.session, null);

  // Release builds ignore debug preferences and only confirm the release origin.
  const release = migrateLegacyServerSession({
    legacyToken: "old",
    storedPref: "http://127.0.0.1:3100",
    expectedUrl: RELEASE_SERVER_URL,
    isDesktop: true,
    isRelease: true,
  });
  assert.equal(release.session?.token, "old");
  assert.equal(
    migrateLegacyServerSession({
      legacyToken: "old",
      storedPref: "http://127.0.0.1:3100",
      expectedUrl: "http://127.0.0.1:3100",
      isDesktop: true,
      isRelease: true,
    }).session,
    null,
  );
});

test("bound v2 session classification separates invalid and cross-origin records", () => {
  const bound = JSON.stringify({ serverUrl: "http://127.0.0.1:3100/", token: "tok", userId: "u1" });
  assert.equal(classifyBoundServerSession(bound, "http://127.0.0.1:3100").status, "ok");
  const mismatch = classifyBoundServerSession(bound, "https://chat-server.example.com");
  assert.equal(mismatch.status, "mismatch");
  assert.equal(classifyBoundServerSession("raw-token", "http://127.0.0.1:3100").status, "invalid");
  assert.equal(classifyBoundServerSession("{broken", "http://127.0.0.1:3100").status, "invalid");
  assert.equal(
    classifyBoundServerSession(JSON.stringify({ serverUrl: "http://127.0.0.1:3100", token: " " }), "http://127.0.0.1:3100").status,
    "invalid",
  );
});

test("strict legacy confirmation distinguishes unset defaults from corrupt/read-error prefs", () => {
  const base = {
    legacyToken: "old",
    expectedUrl: DEV_DEFAULT_SERVER_URL,
    isDesktop: true,
    isRelease: false,
  };
  assert.equal(
    confirmLegacyServerSession({ ...base, pref: { status: "missing", value: null } }).status,
    "ok",
  );
  assert.equal(
    confirmLegacyServerSession({ ...base, pref: { status: "unset", value: null } }).status,
    "ok",
  );
  const corrupt = confirmLegacyServerSession({ ...base, pref: { status: "corrupt", value: null } });
  assert.deepEqual(corrupt, { status: "pref_error", reason: "corrupt" });
  const readError = confirmLegacyServerSession({
    ...base,
    pref: { status: "read_error", value: null, errorCode: "13" },
  });
  assert.deepEqual(readError, { status: "pref_error", reason: "read_error" });
  const invalidPref = confirmLegacyServerSession({
    ...base,
    pref: { status: "found", value: "not a url" },
  });
  assert.deepEqual(invalidPref, { status: "mismatch", reason: "invalid_pref" });
  const wrongOrigin = confirmLegacyServerSession({
    ...base,
    pref: { status: "found", value: "http://127.0.0.1:4000" },
  });
  assert.deepEqual(wrongOrigin, { status: "mismatch", reason: "origin_mismatch" });
  // Release ignores dev prefs and only confirms the release origin.
  assert.equal(
    confirmLegacyServerSession({
      ...base,
      expectedUrl: RELEASE_SERVER_URL,
      isRelease: true,
      pref: { status: "corrupt", value: null },
    }).status,
    "ok",
  );
  assert.equal(
    confirmLegacyServerSession({
      ...base,
      expectedUrl: RELEASE_SERVER_URL,
      isRelease: true,
      pref: { status: "found", value: DEV_DEFAULT_SERVER_URL },
    }).status,
    "ok",
  );
});

test("strict desktop Server URL resolution only defaults when truly unset/missing", () => {
  assert.deepEqual(
    resolveDesktopServerUrl({
      isRelease: false,
      pref: { status: "missing", value: null },
    }),
    {
      status: "ok",
      serverUrl: DEV_DEFAULT_SERVER_URL,
      source: "pref_missing",
      prefStatus: "missing",
      errorCode: null,
    },
  );
  assert.equal(
    resolveDesktopServerUrl({
      isRelease: false,
      pref: { status: "unset", value: null },
    }).status,
    "ok",
  );
  const found = resolveDesktopServerUrl({
    isRelease: false,
    pref: { status: "found", value: " https://dev.example.com/ " },
  });
  assert.equal(found.status, "ok");
  assert.equal(found.status === "ok" ? found.serverUrl : "", "https://dev.example.com");

  for (const pref of [
    { status: "read_error" as const, value: null, errorCode: "13" },
    { status: "corrupt" as const, value: null },
    { status: "found" as const, value: "not a url" },
    { status: "found" as const, value: "https://example.com/path" },
  ]) {
    const result = resolveDesktopServerUrl({ isRelease: false, pref });
    assert.equal(result.status, "error", JSON.stringify(pref));
  }
  const release = resolveDesktopServerUrl({
    isRelease: true,
    pref: { status: "corrupt", value: null },
  });
  assert.equal(release.status, "ok");
  assert.equal(release.status === "ok" ? release.serverUrl : "", RELEASE_SERVER_URL);
});

test("last device records store only harness_id and isolate Server/account", () => {
  let map = parseLastDeviceMap(null);
  map = withLastDevice(map, "https://a.example", "user-a", "h_1");
  map = withLastDevice(map, "https://a.example", "user-b", "h_2");
  map = withLastDevice(map, "https://b.example", "user-a", "h_3");
  const parsed = parseLastDeviceMap(JSON.stringify({ ...map, corrupt: { token: "xg_secret" } }));
  assert.equal(parsed[lastDeviceKey("https://a.example", "user-a")], "h_1");
  assert.equal(parsed[lastDeviceKey("https://a.example", "user-b")], "h_2");
  assert.equal(parsed[lastDeviceKey("https://b.example", "user-a")], "h_3");
  assert.equal(parsed.corrupt, undefined);
  assert.equal(JSON.stringify(parsed).includes("xg_secret"), false);
});

test("Server responses reject malformed JSON and wrong 200 shapes instead of silent null/empty", async () => {
  const original = globalThis.fetch;
  let body: unknown = null;
  let rawText: string | null = null;
  globalThis.fetch = (async () => {
    if (rawText !== null) {
      return new Response(rawText, {
        status: 200,
        headers: { "content-type": "application/json" },
      });
    }
    return new Response(JSON.stringify(body), {
      status: 200,
      headers: { "content-type": "application/json" },
    });
  }) as typeof fetch;
  const client = () =>
    new ServerClient({
      baseUrl: "https://server.example",
      bearer: "tok",
      useCookies: false,
    });
  const expectInvalid = async (operation: () => Promise<unknown>) => {
    await assert.rejects(
      operation,
      (error: unknown) =>
        error instanceof ServerClientError &&
        error.code === "invalid_response" &&
        error.status === 200,
    );
  };
  try {
    rawText = "{broken";
    await expectInvalid(() => client().me());
    rawText = null;

    for (const malformed of [
      null,
      [],
      1,
      "ok",
      {},
      { user: null, session: {} },
      {
        user: { id: "u1", email: "a@b.c", created_at: "2026-01-01T00:00:00Z" },
        session: null,
      },
      {
        user: { id: "u1", email: "a@b.c", created_at: "2026-01-01T00:00:00Z" },
        session: { id: "s1", kind: "session", scopes: [], created_at: "x" },
      },
    ]) {
      body = malformed;
      await expectInvalid(() => client().me());
    }

    body = { keys: null };
    await expectInvalid(() => client().listKeys());
    body = { keys: [{ id: "key_1" }] };
    await expectInvalid(() => client().listKeys());
    body = { keys: [{ id: "key_1", harness_id: "h_1" }] };
    assert.deepEqual(await client().listKeys(), {
      keys: [{ id: "key_1", harness_id: "h_1" }],
    });

    for (const malformed of [
      null,
      {},
      { user: { id: "u1" } },
      { user: { id: "u1", email: "a@b.c", created_at: "x" }, token: 12 },
    ]) {
      body = malformed;
      await expectInvalid(() => client().login("a@b.c", "password12", "web"));
    }

    // Non-2xx responses still expose their real HTTP/auth error codes.
    globalThis.fetch = (async () =>
      new Response(
        JSON.stringify({ code: "invalid_credentials", message: "wrong password" }),
        { status: 401, headers: { "content-type": "application/json" } },
      )) as typeof fetch;
    await assert.rejects(
      () => client().login("a@b.c", "password12", "web"),
      (error: unknown) =>
        error instanceof ServerClientError &&
        error.status === 401 &&
        error.code === "invalid_credentials" &&
        error.message === "wrong password",
    );
  } finally {
    globalThis.fetch = original;
  }
});

test("Server body read interruption is a network failure, even on an auth status", async () => {
  const original = globalThis.fetch;
  try {
    for (const status of [200, 401]) {
      globalThis.fetch = (async () =>
        ({
          ok: status >= 200 && status < 300,
          status,
          statusText: "Unauthorized",
          text: async () => {
            throw new Error("socket reset");
          },
        }) as unknown as Response) as typeof fetch;
      const client = new ServerClient({
        baseUrl: "https://server.example",
        bearer: "tok",
        useCookies: false,
      });
      await assert.rejects(
        () => client.me(),
        (error: unknown) =>
          error instanceof ServerClientError &&
          error.code === "network_error" &&
          error.network === true &&
          error.status === status &&
          /读取 Server 响应失败/.test(error.message),
      );
      assert.equal(classifyServerFailure(
        new ServerClientError("read", { code: "network_error", network: true, status }),
      ), "network");
    }
  } finally {
    globalThis.fetch = original;
  }
});

test("diagnostic response metadata classifies top-level JSON without retaining content", async () => {
  const { jsonTopType, utf8ByteLength } = await import("./sessionDiagnostics.ts");
  assert.equal(jsonTopType(""), "blank");
  assert.equal(jsonTopType("   \n"), "blank");
  assert.equal(jsonTopType("{"), "invalid");
  assert.equal(jsonTopType("<html>"), "invalid");
  assert.equal(jsonTopType("1"), "number");
  assert.equal(jsonTopType("true"), "boolean");
  assert.equal(jsonTopType("null"), "null");
  assert.equal(jsonTopType("[]"), "array");
  assert.equal(jsonTopType('{"a":1}'), "object");
  assert.equal(utf8ByteLength("你好"), 6);
});

test("first failure is tracked per operation and API category", async () => {
  const { markFirstFailure, resetRequestDiagnosticsForTests } = await import(
    "./sessionDiagnostics.ts"
  );
  resetRequestDiagnosticsForTests();
  assert.equal(markFirstFailure("web-1", "auth_me"), true);
  assert.equal(markFirstFailure("web-1", "auth_me"), false);
  assert.equal(markFirstFailure("web-1", "node_meta_probe"), true);
  assert.equal(markFirstFailure("web-2", "auth_me"), true);
  resetRequestDiagnosticsForTests();
  assert.equal(markFirstFailure("web-1", "auth_me"), true);
});

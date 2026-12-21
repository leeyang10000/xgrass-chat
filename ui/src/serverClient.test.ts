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
  lastDeviceKey,
  migrateLegacyServerSession,
  parseBoundServerSession,
  parseLastDeviceMap,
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

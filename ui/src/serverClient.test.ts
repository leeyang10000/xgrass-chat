import test from "node:test";
import assert from "node:assert/strict";
import { ServerClient } from "./serverClient.ts";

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

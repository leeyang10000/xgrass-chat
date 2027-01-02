import test from "node:test";
import assert from "node:assert/strict";
import { transport } from "./transport.ts";
import {
  encodeAttachmentQuery,
  HarnessError,
  isAuthError,
  isNetworkError,
  requestJson,
} from "./harnessClient.ts";
import { getConnectionGeneration, type NodeConnection } from "./connection.ts";
import {
  attachmentCacheSize,
  ensureAttachmentUrl,
  getAttachmentUrl,
  releaseAttachmentUrls,
} from "./attachments.ts";

interface RecordedCall {
  url: string;
  method: string;
  headers: Record<string, string>;
  credentials?: RequestCredentials;
  redirect?: RequestRedirect;
  body: unknown;
  signal?: AbortSignal | null;
}

let restoreFetch: (() => void) | null = null;
let restoreUrl: (() => void) | null = null;

function lowerHeaders(init?: RequestInit): Record<string, string> {
  const out: Record<string, string> = {};
  const headers = init?.headers;
  if (!headers) return out;
  if (headers instanceof Headers) {
    headers.forEach((value, key) => (out[key.toLowerCase()] = value));
  } else if (Array.isArray(headers)) {
    for (const [key, value] of headers) out[key.toLowerCase()] = value;
  } else {
    for (const [key, value] of Object.entries(headers)) {
      out[key.toLowerCase()] = String(value);
    }
  }
  return out;
}

function installFetch(
  handler: (call: RecordedCall) => Response | Promise<Response>,
): RecordedCall[] {
  const calls: RecordedCall[] = [];
  const original = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const call: RecordedCall = {
      url: String(input),
      method: init?.method ?? "GET",
      headers: lowerHeaders(init),
      credentials: init?.credentials,
      redirect: init?.redirect,
      body: typeof init?.body === "string" ? JSON.parse(init.body) : init?.body ?? null,
      signal: init?.signal ?? null,
    };
    calls.push(call);
    return handler(call);
  }) as typeof fetch;
  restoreFetch = () => {
    globalThis.fetch = original;
  };
  return calls;
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

function metaFor(harnessId: string, capabilities: Record<string, boolean> = {}) {
  return {
    harness_id: harnessId,
    protocol_version: 1,
    capabilities: { apps: true, apps_remote: true, ...capabilities },
    provider: "test",
    model: "test",
    workdir: "/tmp/work",
    thinking: "off",
    permission: "workspace-write",
    schedules: 0,
  };
}

async function waitFor(predicate: () => boolean, timeoutMs = 2000): Promise<void> {
  const started = Date.now();
  while (!predicate()) {
    if (Date.now() - started > timeoutMs) {
      throw new Error("waitFor timed out");
    }
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
}

test.afterEach(() => {
  restoreFetch?.();
  restoreFetch = null;
  restoreUrl?.();
  restoreUrl = null;
  releaseAttachmentUrls();
  transport.disconnectNode("test-cleanup");
});

test("configureNode verifies meta identity/protocol/auth before selecting the node", async () => {
  const calls = installFetch((call) => {
    if (call.url === "http://127.0.0.1:4555/api/meta") {
      if (call.headers.authorization !== "Bearer xg_node_key") {
        return jsonResponse({ code: "unauthorized", message: "bad key" }, 401);
      }
      return jsonResponse(metaFor("h_local", { cua: false }));
    }
    if (call.url === "http://127.0.0.1:4555/api/apps") {
      return jsonResponse({ apps: [], diagnostics: [] });
    }
    return jsonResponse({ code: "not_found", message: "no route" }, 404);
  });

  // Wrong expected identity is rejected explicitly.
  await assert.rejects(
    () =>
      transport.configureNode({
        origin: "http://127.0.0.1:4555/",
        token: "xg_node_key",
        harnessId: "h_other",
        local: true,
      }),
    (error: unknown) =>
      error instanceof HarnessError && error.code === "identity_mismatch",
  );
  assert.equal(transport.isNodeConfigured(), false);

  // 401 stays an auth error, never a network error.
  await assert.rejects(
    () =>
      transport.configureNode({
        origin: "http://127.0.0.1:4555",
        token: "xg_wrong",
      }),
    (error: unknown) =>
      error instanceof HarnessError &&
      error.status === 401 &&
      error.code === "unauthorized" &&
      !error.network &&
      isAuthError(error) &&
      !isNetworkError(error),
  );

  const generationBefore = getConnectionGeneration();
  const connection = await transport.configureNode({
    origin: "http://127.0.0.1:4555/",
    token: "xg_node_key",
    harnessId: "h_local",
    tokenKind: "api",
    label: "Office PC",
    local: true,
    manageToken: "manage_local",
    source: "sidecar",
  });
  assert.equal(connection.origin, "http://127.0.0.1:4555");
  assert.equal(connection.id, "h_local");
  assert.equal(connection.local, true);
  assert.equal(connection.protocolVersion, 1);
  assert.equal(connection.capabilities.cua, false);
  assert.ok(getConnectionGeneration() > generationBefore);
  assert.equal(transport.isNodeConfigured(), true);

  // Node requests carry only the node Bearer, never account cookies.
  await transport.appsList();
  const metaCall = calls.find((call) => call.url.endsWith("/api/meta"))!;
  assert.equal(metaCall.headers.authorization, "Bearer xg_node_key");
  assert.equal(metaCall.credentials, "omit");
  assert.equal(metaCall.redirect, "error");
  const appsCall = calls.find((call) => call.url.endsWith("/api/apps"))!;
  assert.equal(appsCall.url, "http://127.0.0.1:4555/api/apps");
  assert.equal(appsCall.headers.authorization, "Bearer xg_node_key");
  assert.equal(appsCall.credentials, "omit");
  assert.equal(appsCall.redirect, "error");
  assert.ok(!Object.keys(appsCall.headers).some((key) => key.includes("cookie")));

  await assert.rejects(
    () =>
      transport.configureNode({
        origin: "https://evil.example.com",
        token: "xg_node_key",
        harnessId: "h_remote",
        keyId: "key_remote",
        source: "relay",
      }),
    (error: unknown) =>
      error instanceof HarnessError && error.code === "untrusted_origin",
  );
  assert.equal(transport.isNodeConfigured(), true);

  // Network failures are explicit network errors.
  restoreFetch?.();
  installFetch(() => {
    throw new TypeError("connect refused");
  });
  await assert.rejects(
    () =>
      transport.configureNode({
        origin: "http://127.0.0.1:4555",
        token: "xg_node_key",
      }),
    (error: unknown) => isNetworkError(error) && error instanceof HarnessError && error.network,
  );

  // Protocol mismatch is explicit.
  installFetch(() =>
    jsonResponse({ ...metaFor("h_future"), protocol_version: 2 }),
  );
  await assert.rejects(
    () =>
      transport.configureNode({
        origin: "http://127.0.0.1:4555",
        token: "xg_node_key",
      }),
    (error: unknown) =>
      error instanceof HarnessError && error.code === "protocol_mismatch",
  );
});

test("structured and legacy errors, plus invalid JSON, surface clearly", async () => {
  installFetch((call) => {
    if (call.url === "/api/legacy-error") {
      return jsonResponse({ error: "task_required: dev apps need a task" }, 400);
    }
    if (call.url === "/api/new-error") {
      return jsonResponse({ code: "forbidden", message: "this credential cannot manage node keys" }, 403);
    }
    if (call.url === "/api/not-json") {
      return new Response("not json", { status: 200 });
    }
    return jsonResponse({ ok: true });
  });
  await assert.rejects(
    () => requestJson("/api/legacy-error", { method: "POST", body: {} }),
    (error: unknown) =>
      error instanceof HarnessError &&
      error.message === "task_required: dev apps need a task" &&
      error.code === "task_required" &&
      error.status === 400,
  );
  await assert.rejects(
    () => requestJson("/api/new-error", { method: "POST", body: {} }),
    (error: unknown) =>
      error instanceof HarnessError &&
      error.message === "this credential cannot manage node keys" &&
      error.code === "forbidden" &&
      error.status === 403 &&
      isAuthError(error),
  );
  await assert.rejects(
    () => requestJson("/api/not-json"),
    (error: unknown) =>
      error instanceof HarnessError &&
      error.code === "invalid_json" &&
      error.message === "节点返回了无效 JSON",
  );
});

test("attachment bytes are fetched with auth and Blob URLs are revoked on switch", async () => {
  const createdUrls: string[] = [];
  const revokedUrls: string[] = [];
  const originalCreate = URL.createObjectURL;
  const originalRevoke = URL.revokeObjectURL;
  URL.createObjectURL = ((_blob: Blob) => {
    const url = `blob:test-${createdUrls.length + 1}`;
    createdUrls.push(url);
    return url;
  }) as typeof URL.createObjectURL;
  URL.revokeObjectURL = ((url: string) => {
    revokedUrls.push(url);
  }) as typeof URL.revokeObjectURL;
  restoreUrl = () => {
    URL.createObjectURL = originalCreate;
    URL.revokeObjectURL = originalRevoke;
  };

  let attachmentFetches = 0;
  installFetch((call) => {
    if (call.url.endsWith("/api/meta")) {
      return jsonResponse(metaFor("h_one"));
    }
    if (call.url.includes("/api/attachment?path=")) {
      attachmentFetches += 1;
      assert.equal(call.headers.authorization, "Bearer xg_one");
      assert.equal(call.credentials, "omit");
      return new Response(new Uint8Array([1, 2, 3, 4]), {
        status: 200,
        headers: { "content-type": "image/png" },
      });
    }
    return jsonResponse({ code: "not_found", message: "no route" }, 404);
  });

  // Legacy/unconfigured remains the relative route for old tests.
  assert.match(transport.attachmentSrc("C:\\work\\a.png"), /^\/api\/attachment\?path=/);
  assert.match(
    transport.legacyAttachmentSrc("C:\\work\\notes.pdf"),
    /path=C%3A%2Fwork%2Fnotes\.pdf/,
  );
  assert.doesNotMatch(transport.legacyAttachmentSrc("C:\\work\\notes.pdf"), /%5C/);

  await transport.configureNode({
    origin: "http://127.0.0.1:4556",
    token: "xg_one",
    local: true,
  });
  assert.equal(transport.attachmentSrc("C:\\work\\a.png"), "");
  const path = "C:\\work\\a.png";
  const url = await ensureAttachmentUrl(path);
  assert.equal(url, "blob:test-1");
  assert.equal(transport.attachmentSrc(path), "blob:test-1");
  assert.equal(getAttachmentUrl(path), "blob:test-1");
  assert.equal(attachmentFetches, 1);
  assert.equal(await ensureAttachmentUrl(path), "blob:test-1");
  assert.equal(attachmentFetches, 1);
  assert.equal(attachmentCacheSize(), 1);

  const bytes = await transport.attachmentBytes(path);
  assert.equal(bytes.byteLength, 4);
  assert.equal(new Uint8Array(bytes)[0], 1);
  assert.equal(attachmentFetches, 2);

  // Switching nodes revokes generated object URLs and clears the cache.
  await transport.configureNode({
    origin: "http://127.0.0.1:4557",
    token: "xg_two",
    local: false,
  });
  assert.deepEqual(revokedUrls, ["blob:test-1"]);
  assert.equal(attachmentCacheSize(), 0);
  assert.equal(transport.attachmentSrc(path), "");
});

test("openInNewTab fetches an HTML artifact and navigates a new tab", async () => {
  const tab = {
    location: {
      href: "about:blank",
      replace(url: string) {
        this.href = url;
      },
    },
    close() {
      this.closed = true;
    },
    opener: {} as unknown,
    closed: false,
  };
  const previousWindow = globalThis.window;
  (globalThis as { window: { open: (url: string, target: string) => typeof tab } }).window = {
    open(url: string, target: string) {
      assert.equal(url, "about:blank");
      assert.equal(target, "_blank");
      return tab;
    },
  };
  const types: string[] = [];
  const originalCreate = URL.createObjectURL;
  const originalRevoke = URL.revokeObjectURL;
  URL.createObjectURL = ((blob: Blob) => {
    types.push(blob.type);
    return "blob:tab-html";
  }) as typeof URL.createObjectURL;
  URL.revokeObjectURL = (() => {}) as typeof URL.revokeObjectURL;
  restoreUrl = () => {
    URL.createObjectURL = originalCreate;
    URL.revokeObjectURL = originalRevoke;
    if (previousWindow) globalThis.window = previousWindow;
    else delete (globalThis as { window?: unknown }).window;
  };

  installFetch((call) => {
    if (call.url.endsWith("/api/meta")) return jsonResponse(metaFor("h_web"));
    if (call.url.includes("/api/attachment?path=")) {
      assert.equal(call.headers.authorization, "Bearer xg_web");
      return new Response("<html>ok</html>", {
        status: 200,
        headers: { "content-type": "text/html" },
      });
    }
    return jsonResponse({ code: "not_found", message: "no route" }, 404);
  });

  await transport.configureNode({
    origin: "http://127.0.0.1:4590",
    token: "xg_web",
    local: false,
  });
  await transport.openInNewTab({ path: "/tmp/work/page.html", name: "page.html" });
  assert.equal(tab.location.href, "blob:tab-html");
  assert.equal(tab.opener, null);
  assert.deepEqual(types, ["text/html;charset=utf-8"]);
});

test("openInNewTab reports a blocked popup before fetching", async () => {
  const previousWindow = globalThis.window;
  (globalThis as { window: { open: () => null } }).window = { open: () => null };
  restoreUrl = () => {
    if (previousWindow) globalThis.window = previousWindow;
    else delete (globalThis as { window?: unknown }).window;
  };
  await assert.rejects(
    () => transport.openInNewTab({ name: "page.html", text: "<p>hi</p>" }),
    (error: unknown) =>
      error instanceof HarnessError && error.code === "popup_blocked",
  );
});

test("Windows attachment queries use forward slashes for every previewable type", () => {
  for (const name of [
    "photo.jpg",
    "photo.png",
    "notes.pdf",
    "report.docx",
    "sheet.xlsx",
    "deck.pptx",
    "clip.mp4",
    "track.mp3",
    "readme.md",
    "archive.zip",
    "notes.tar.gz",
  ]) {
    const encoded = encodeAttachmentQuery(`C:\\Users\\Administrator\\uploads\\${name}`);
    assert.equal(encoded, `C%3A%2FUsers%2FAdministrator%2Fuploads%2F${encodeURIComponent(name)}`);
    assert.doesNotMatch(encoded, /%5C/);
  }
});

test("archiveList requests the archive route with an encoded path and never pre-fetches bytes", async () => {
  let archiveCall: RecordedCall | null = null;
  let attachmentBytesCalls = 0;
  installFetch((call) => {
    if (call.url.endsWith("/api/meta")) {
      return jsonResponse(metaFor("h_archive"));
    }
    if (call.url.includes("/api/attachment/archive?")) {
      archiveCall = call;
      return jsonResponse({
        format: "zip",
        entries: [{ name: "src/main.rs", size: 12, compressedSize: 8, directory: false, unsafe: false }],
        truncated: false,
        encrypted: false,
      });
    }
    if (call.url.includes("/api/attachment?")) {
      attachmentBytesCalls += 1;
      return jsonResponse({ code: "unsupported_media_type", message: "no" }, 415);
    }
    return jsonResponse({ code: "not_found", message: "no route" }, 404);
  });
  await transport.configureNode({
    origin: "http://127.0.0.1:4559",
    token: "xg_archive",
  });
  const path = "C:\\Users\\Administrator\\uploads\\archive.zip";
  const listing = await transport.archiveList(path);
  assert.equal(listing.format, "zip");
  assert.equal(listing.entries[0]?.name, "src/main.rs");
  assert.ok(archiveCall);
  const call = archiveCall as RecordedCall;
  assert.equal(
    call.url,
    "http://127.0.0.1:4559/api/attachment/archive?path=C%3A%2FUsers%2FAdministrator%2Fuploads%2Farchive.zip",
  );
  assert.doesNotMatch(call.url, /%5C/i);
  assert.equal(call.headers.authorization, "Bearer xg_archive");
  assert.equal(attachmentBytesCalls, 0);
});

test("SSE uses fetch with auth, reconnects on cut, stops on 401 and cancels on switch", async () => {
  let eventCalls = 0;
  let openSecond: ((chunk: string) => void) | null = null;
  let closeSecond: (() => void) | null = null;
  let currentSignal: AbortSignal | undefined;

  installFetch((call) => {
    if (call.url.endsWith("/api/meta")) {
      return jsonResponse(metaFor("h_sse"));
    }
    if (call.url.endsWith("/api/events")) {
      eventCalls += 1;
      assert.equal(call.method, "GET");
      assert.equal(call.headers.authorization, "Bearer xg_sse");
      assert.equal(call.headers.accept, "text/event-stream");
      assert.equal(call.credentials, "omit");
      currentSignal = call.signal ?? undefined;
      if (eventCalls === 1) {
        const encoder = new TextEncoder();
        const first = encoder.encode(
          'data: {"type":"text-delta","delta":"你好"}\r\n\r\n',
        );
        const stream = new ReadableStream<Uint8Array>({
          start(controller) {
            // Split inside the UTF-8 sequence to prove streaming decode.
            controller.enqueue(first.slice(0, 42));
            controller.enqueue(first.slice(42));
            controller.close();
          },
        });
        return new Response(stream, {
          status: 200,
          headers: { "content-type": "text/event-stream" },
        });
      }
      const encoder = new TextEncoder();
      const stream = new ReadableStream<Uint8Array>({
        start(controller) {
          openSecond = (chunk: string) => controller.enqueue(encoder.encode(chunk));
          closeSecond = () => controller.close();
          call.signal?.addEventListener("abort", () => {
            try {
              controller.error(new DOMException("aborted", "AbortError"));
            } catch {
              // already closed
            }
          });
        },
      });
      return new Response(stream, {
        status: 200,
        headers: { "content-type": "text/event-stream" },
      });
    }
    return jsonResponse({ code: "not_found", message: "no route" }, 404);
  });

  await transport.configureNode({
    origin: "http://127.0.0.1:4558",
    token: "xg_sse",
  });
  const events: unknown[] = [];
  const statuses: string[] = [];
  let reconnected = 0;
  const unsubscribe = await transport.subscribe(
    (event) => events.push(event),
    (status) => statuses.push(status),
    { backoffMs: [5, 5, 5], onReconnected: () => (reconnected += 1) },
  );

  await waitFor(() => events.length >= 1 && eventCalls >= 2);
  assert.deepEqual(events[0], { type: "text-delta", delta: "你好" });
  assert.ok(statuses.includes("open"));
  assert.ok(statuses.includes("reconnecting"));
  assert.equal(reconnected, 1);
  await waitFor(() => openSecond !== null);
  openSecond!('data: {"type":"done"}\n\n');
  await waitFor(() => events.length >= 2);
  assert.deepEqual(events[1], { type: "done" });

  // Switching nodes aborts the selected node's stream and stops delivery.
  await transport.configureNode({
    origin: "http://127.0.0.1:4559",
    token: "xg_next",
  });
  assert.equal(currentSignal?.aborted, true);
  const countBefore = events.length;
  void closeSecond;
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(events.length, countBefore);
  unsubscribe();
});

test("SSE reconnect awaits async onReconnected before reading the live snapshot frame", async () => {
  let eventCalls = 0;
  installFetch((call) => {
    if (call.url.endsWith("/api/meta")) return jsonResponse(metaFor("h_reconnect"));
    if (call.url.endsWith("/api/events")) {
      eventCalls += 1;
      const body =
        eventCalls === 1
          ? 'data: {"type":"turn-start","turn":1}\n\n'
          : 'data: {"type":"live-snapshot","busy":true,"turn":1,"thinking":"","text":"hi","tools":[],"approvals":[],"questions":[],"plan_reviews":[],"compaction":false}\n\n';
      return new Response(body, {
        status: 200,
        headers: { "content-type": "text/event-stream" },
      });
    }
    return jsonResponse({ code: "not_found", message: "no route" }, 404);
  });
  await transport.configureNode({
    origin: "http://127.0.0.1:4561",
    token: "xg_reconnect",
  });
  const order: string[] = [];
  let release: () => void = () => {};
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  const unsubscribe = await transport.subscribe(
    (event) => order.push(`event:${event.type}`),
    undefined,
    {
      backoffMs: [5],
      onReconnected: async () => {
        order.push("reconnect:start");
        await gate;
        order.push("reconnect:done");
      },
    },
  );
  await waitFor(() => eventCalls >= 2 && order.includes("reconnect:start"));
  await new Promise((resolve) => setTimeout(resolve, 30));
  // Snapshot stays unread until the reconnect refresh promise resolves.
  assert.deepEqual(order, ["event:turn-start", "reconnect:start"]);
  release();
  await waitFor(() => order.includes("event:live-snapshot"));
  assert.deepEqual(order, [
    "event:turn-start",
    "reconnect:start",
    "reconnect:done",
    "event:live-snapshot",
  ]);
  unsubscribe();
});

test("SSE treats 401 as unauthorized and never retries as a network failure", async () => {
  let eventCalls = 0;
  installFetch((call) => {
    if (call.url.endsWith("/api/meta")) return jsonResponse(metaFor("h_auth"));
    if (call.url.endsWith("/api/events")) {
      eventCalls += 1;
      return jsonResponse({ code: "unauthorized", message: "revoked key" }, 401);
    }
    return jsonResponse({ code: "not_found", message: "no route" }, 404);
  });
  await transport.configureNode({
    origin: "http://127.0.0.1:4560",
    token: "xg_revoked",
  });
  const statuses: string[] = [];
  const unsubscribe = await transport.subscribe(
    () => undefined,
    (status) => statuses.push(status),
    { backoffMs: [5, 5] },
  );
  await waitFor(() => statuses.includes("unauthorized"));
  await new Promise((resolve) => setTimeout(resolve, 30));
  assert.equal(eventCalls, 1);
  assert.ok(!statuses.includes("reconnecting"));
  unsubscribe();
});

test("rapid switch aborts the old in-flight request and rejects stale responses", async () => {
  let resolveSlow: ((response: Response) => void) | null = null;
  const calls = installFetch((call) => {
    if (call.url.endsWith("/api/meta")) {
      const id = call.url.includes("4601") ? "h_old" : "h_new";
      return jsonResponse(metaFor(id));
    }
    if (call.url.endsWith("/api/apps")) {
      if (call.url.includes("4601")) {
        return new Promise<Response>((resolve) => {
          resolveSlow = resolve;
        });
      }
      return jsonResponse({ apps: [], diagnostics: [] });
    }
    return jsonResponse({ code: "not_found", message: "no route" }, 404);
  });

  await transport.configureNode({
    origin: "http://127.0.0.1:4601",
    token: "xg_old_token",
  });
  const pending = transport.appsList();
  await waitFor(() => resolveSlow !== null);
  const slowCall = calls.find((call) => call.url.endsWith("4601/api/apps"))!;
  assert.equal(slowCall.signal?.aborted, false);
  const connectionPromise = transport.configureNode({
    origin: "http://127.0.0.1:4602",
    token: "xg_new_token",
  });
  await connectionPromise;
  // Old request's AbortSignal is cancelled immediately on generation change.
  assert.equal(slowCall.signal?.aborted, true);
  const late = new Response(JSON.stringify({ apps: [{ key: "release:late" }], diagnostics: [] }), {
    status: 200,
    headers: { "content-type": "application/json" },
  });
  resolveSlow!(late);
  await assert.rejects(
    () => pending,
    (error: unknown) =>
      error instanceof HarnessError && error.stale && error.code === "stale_connection",
  );
  // New node's response is unaffected.
  const current = await transport.appsList();
  assert.deepEqual(current.apps, []);
  const connection: NodeConnection | null = transport.getConnection();
  assert.equal(connection?.id, "h_new");
});

test("relay connections attach a short-lived access ticket to the exact node origin only", async () => {
  const origin = "https://chat-nodes.example.com/n/xgrass-a";
  const calls = installFetch((call) => {
    if (call.url === "/v1/relay/sessions" && call.method === "POST") {
      return jsonResponse({
        id: "rls_test",
        harness_id: "h_relay",
        key_id: "key_relay",
        access_token: "xra_test_ticket",
        expires_at: new Date(Date.now() + 300000).toISOString(),
        renew_after: new Date(Date.now() + 240000).toISOString(),
      });
    }
    if (call.url === `${origin}/api/meta`) {
      if (call.headers["x-xgrass-relay-access"] !== "xra_test_ticket") {
        return jsonResponse({ code: "unauthorized", message: "ticket required" }, 401);
      }
      return jsonResponse(metaFor("h_relay"));
    }
    if (call.url === `${origin}/api/chat`) {
      if (call.headers["x-xgrass-relay-access"] !== "xra_test_ticket") {
        return jsonResponse({ code: "unauthorized", message: "ticket required" }, 401);
      }
      return jsonResponse({ ok: true });
    }
    return jsonResponse({ code: "not_found", message: "no route" }, 404);
  });
  const connection = await transport.configureNode({
    origin,
    token: "xg_relay_key",
    harnessId: "h_relay",
    keyId: "key_relay",
    source: "relay",
    relayApiBase: "",
  });
  assert.equal(connection.source, "relay");
  assert.equal(connection.keyId, "key_relay");
  const sessionCall = calls.find((call) => call.url === "/v1/relay/sessions")!;
  assert.deepEqual(sessionCall.body, { harness_id: "h_relay", key_id: "key_relay" });
  assert.equal(sessionCall.credentials, "include");
  const metaCall = calls.find((call) => call.url === `${origin}/api/meta`)!;
  assert.equal(metaCall.headers.authorization, "Bearer xg_relay_key");
  assert.equal(metaCall.headers["x-xgrass-relay-access"], "xra_test_ticket");
  assert.equal(metaCall.credentials, "omit");
  assert.ok(!Object.keys(metaCall.headers).some((name) => name.includes("cookie")));
  // Node management paths never receive the relay access header.
  let captured: RecordedCall | null = null;
  const original = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    captured = {
      url: String(input),
      method: init?.method ?? "GET",
      headers: lowerHeaders(init),
      credentials: init?.credentials,
      redirect: init?.redirect,
      body: init?.body ?? null,
    };
    return jsonResponse({ ok: true });
  }) as typeof fetch;
  try {
    await requestJson("/api/chat", { method: "POST", body: { text: "hi" } });
  } finally {
    globalThis.fetch = original;
  }
  assert.equal(captured!.headers["x-xgrass-relay-access"], "xra_test_ticket");
  assert.equal(captured!.headers.authorization, "Bearer xg_relay_key");
});

test("delayed probe from an older connection attempt never overwrites a newer selection", async () => {
  const originalFetch = globalThis.fetch;
  let releaseFirst: ((response: Response) => void) | null = null;
  const calls: Array<{ token: string }> = [];
  globalThis.fetch = ((_input: RequestInfo | URL, init?: RequestInit) => {
    const headers = (init?.headers ?? {}) as Record<string, string>;
    const token = (headers.Authorization ?? "").replace("Bearer ", "");
    calls.push({ token });
    if (token === "xg_first") {
      return new Promise<Response>((resolve) => {
        releaseFirst = resolve;
      });
    }
    return Promise.resolve(
      jsonResponse(metaFor(token === "xg_second" ? "h_second" : "h_other")),
    );
  }) as typeof fetch;
  try {
    const first = transport.configureNode({
      origin: "http://127.0.0.1:4555",
      token: "xg_first",
      harnessId: "h_first",
      label: "First",
    });
    await waitFor(() => releaseFirst !== null);
    const second = await transport.configureNode({
      origin: "http://127.0.0.1:4555",
      token: "xg_second",
      harnessId: "h_second",
      label: "Second",
    });
    assert.equal(second.id, "h_second");
    assert.equal(transport.getConnection()?.id, "h_second");
    // Resolve the delayed first probe after the newer choice committed.
    releaseFirst!(jsonResponse(metaFor("h_first")));
    await assert.rejects(
      first,
      (error: unknown) => error instanceof HarnessError && error.code === "stale_connection",
    );
    assert.equal(transport.getConnection()?.id, "h_second");
    assert.equal(calls.filter((call) => call.token === "xg_second").length, 1);
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("identity mismatch or node key rejection keeps the previous verified connection", async () => {
  const calls = installFetch((call) => {
    if (call.headers.authorization === "Bearer xg_good") {
      return jsonResponse(metaFor("h_good"));
    }
    if (call.headers.authorization === "Bearer xg_identity") {
      // Claims to be a different node than the selected target.
      return jsonResponse(metaFor("h_other"));
    }
    return jsonResponse({ code: "unauthorized", message: "revoked" }, 401);
  });
  const good = await transport.configureNode({
    origin: "http://127.0.0.1:4555",
    token: "xg_good",
    harnessId: "h_good",
    label: "Good",
  });
  assert.equal(good.id, "h_good");

  await assert.rejects(
    () =>
      transport.configureNode({
        origin: "http://127.0.0.1:4555",
        token: "xg_identity",
        harnessId: "h_selected",
        label: "Bad identity",
      }),
    (error: unknown) => error instanceof HarnessError && error.code === "identity_mismatch",
  );
  assert.equal(transport.getConnection()?.id, "h_good");

  await assert.rejects(
    () =>
      transport.configureNode({
        origin: "http://127.0.0.1:4555",
        token: "xg_revoked",
        harnessId: "h_selected",
        label: "Revoked",
      }),
    (error: unknown) => error instanceof HarnessError && error.status === 401,
  );
  assert.equal(transport.getConnection()?.id, "h_good");
  assert.ok(calls.some((call) => call.url.endsWith("/api/meta")));
});

test("bootstrap credentials skip meta verify and cannot be treated as a chat connection", async () => {
  const { connectionAllowsChat } = await import("./connection.ts");
  const calls = installFetch(() => {
    throw new Error("bootstrap skipMetaVerify must not probe /api/meta");
  });
  const connection = await transport.configureNode({
    origin: "http://127.0.0.1:4555",
    token: "xgb_boot",
    tokenKind: "bootstrap",
    harnessId: "h_local",
    local: true,
    source: "sidecar",
    skipMetaVerify: true,
    manageToken: "xgb_boot",
    label: "这台电脑",
  });
  assert.equal(connection.tokenKind, "bootstrap");
  assert.equal(connectionAllowsChat(connection), false);
  assert.equal(calls.length, 0);
});

test("history validates its response contract and keeps valid empty lists", async () => {
  const bodies: unknown[] = [
    { messages: [], schedules: [], stats: null },
    { messages: [], schedules: [] },
  ];
  installFetch((call) => {
    if (!call.url.endsWith("/api/history")) {
      return jsonResponse({ code: "not_found", message: "no route" }, 404);
    }
    const body = bodies.shift();
    return new Response(typeof body === "string" ? body : JSON.stringify(body), {
      status: 200,
      headers: { "content-type": "application/json" },
    });
  });
  assert.deepEqual(await transport.history(), {
    messages: [],
    schedules: [],
    stats: null,
  });
  assert.deepEqual(await transport.history(), { messages: [], schedules: [] });

  const malformed: Array<{ body: unknown; code: string; message: RegExp }> = [
    { body: null, code: "empty_response", message: /为空/ },
    { body: "", code: "empty_response", message: /为空/ },
    { body: "   ", code: "empty_response", message: /为空/ },
    { body: 1, code: "invalid_response", message: /无效/ },
    { body: [], code: "invalid_response", message: /无效/ },
    { body: "{", code: "invalid_json", message: /无效 JSON/ },
    { body: "<html>oops</html>", code: "invalid_json", message: /无效 JSON/ },
    { body: {}, code: "invalid_response", message: /缺少 messages/ },
    { body: { messages: null, schedules: [] }, code: "invalid_response", message: /缺少 messages/ },
    { body: { messages: [], schedules: null }, code: "invalid_response", message: /缺少 schedules/ },
    { body: { messages: [], schedules: [], hasMore: "yes" }, code: "invalid_response", message: /hasMore/ },
    { body: { messages: [], schedules: [], beforeSeq: "7" }, code: "invalid_response", message: /beforeSeq/ },
  ];
  for (const sample of malformed) {
    bodies.push(sample.body);
    await assert.rejects(
      () => transport.history(),
      (error: unknown) =>
        error instanceof HarnessError &&
        error.code === sample.code &&
        error.status === 200 &&
        sample.message.test(error.message),
      String(sample.body),
    );
  }
});

test("history forwards AbortSignal cancellation to the node request", async () => {
  let seenSignal: AbortSignal | null = null;
  installFetch((call) => {
    seenSignal = call.signal ?? null;
    return new Promise<Response>((_resolve, reject) => {
      call.signal?.addEventListener("abort", () => {
        reject(new DOMException("aborted", "AbortError"));
      });
    });
  });
  const abort = new AbortController();
  const pending = transport.history({ signal: abort.signal });
  await waitFor(() => seenSignal !== null);
  abort.abort();
  await assert.rejects(
    () => pending,
    (error: unknown) =>
      error instanceof HarnessError &&
      error.code === "aborted" &&
      error.aborted,
  );
  assert.equal(seenSignal?.aborted, true);
});

test("probeNodeMeta distinguishes read interruption, blank, syntax, shape, protocol and identity failures", async () => {
  const origin = "http://127.0.0.1:4700";
  const probe = (
    expectedHarnessId?: string | null,
    signal?: AbortSignal,
  ) =>
    transport.probeNodeMeta(
      origin,
      "xg_meta_probe",
      signal,
      undefined,
      undefined,
      expectedHarnessId,
    );
  const raw = (body: string, status = 200) =>
    new Response(body, { status, headers: { "content-type": "application/json" } });
  const expectCode = async (
    response: Response | (() => Promise<Response>),
    code: string,
    message?: RegExp,
  ) => {
    restoreFetch?.();
    installFetch(() =>
      typeof response === "function" ? response() : response,
    );
    await assert.rejects(
      () => probe(),
      (error: unknown) =>
        error instanceof HarnessError &&
        error.code === code &&
        (!message || message.test(error.message)),
    );
  };

  // Successful status but the body stream is interrupted.
  restoreFetch?.();
  installFetch(
    () =>
      ({
        ok: true,
        status: 200,
        text: async () => {
          throw new Error("stream reset");
        },
      }) as unknown as Response,
  );
  await assert.rejects(
    () => probe(),
    (error: unknown) =>
      error instanceof HarnessError &&
      error.code === "response_read_failed" &&
      error.network === true &&
      error.status === 200 &&
      /读取节点 meta 响应失败/.test(error.message),
  );

  await expectCode(raw(""), "empty_response", /为空/);
  await expectCode(raw("  \n\t "), "empty_response", /为空/);
  await expectCode(raw("{"), "invalid_json", /不是有效 JSON/);
  await expectCode(raw("<html>gateway</html>"), "invalid_json");
  await expectCode(raw("1"), "invalid_meta", /不是 JSON 对象/);
  await expectCode(raw("[1,2]"), "invalid_meta", /不是 JSON 对象/);
  await expectCode(raw("null"), "invalid_meta", /不是 JSON 对象/);
  await expectCode(raw('"text"'), "invalid_meta", /不是 JSON 对象/);
  await expectCode(raw("{}"), "invalid_meta", /缺少 harness_id/);
  await expectCode(
    raw(JSON.stringify({ harness_id: "h_meta" })),
    "invalid_meta",
    /缺少 protocol_version/,
  );
  await expectCode(
    raw(JSON.stringify({ harness_id: "h_meta", protocol_version: 1 })),
    "invalid_meta",
    /缺少 capabilities/,
  );
  await expectCode(
    raw(
      JSON.stringify({
        harness_id: "h_meta",
        protocol_version: 1,
        capabilities: [],
      }),
    ),
    "invalid_meta",
    /缺少 capabilities/,
  );
  await expectCode(
    raw(
      JSON.stringify({
        harness_id: "h_meta",
        protocol_version: 1,
        capabilities: { apps: "yes" },
      }),
    ),
    "invalid_meta",
    /capabilities\.apps/,
  );
  await expectCode(
    raw(
      JSON.stringify({
        harness_id: "h_meta",
        protocol_version: 2,
        capabilities: { apps: true },
      }),
    ),
    "protocol_mismatch",
    /协议版本不兼容/,
  );

  // Syntax errors are described as syntax errors, never as truncation.
  restoreFetch?.();
  installFetch(() => raw('{"harness_id":"h_meta",'));
  await assert.rejects(
    () => probe(),
    (error: unknown) =>
      error instanceof HarnessError &&
      error.code === "invalid_json" &&
      !/截断|truncat/i.test(error.message),
  );

  // Expected identity is checked during the same unified validation.
  restoreFetch?.();
  installFetch(() =>
    raw(
      JSON.stringify({
        harness_id: "h_other",
        protocol_version: 1,
        capabilities: { apps: true },
      }),
    ),
  );
  await assert.rejects(
    () => probe("h_expected"),
    (error: unknown) =>
      error instanceof HarnessError &&
      error.code === "identity_mismatch" &&
      error.message.includes("身份不匹配"),
  );

  // A valid meta object succeeds and keeps its capabilities.
  restoreFetch?.();
  installFetch(() =>
    raw(
      JSON.stringify({
        harness_id: "h_meta",
        protocol_version: 1,
        capabilities: { apps: true, cua: false },
      }),
    ),
  );
  const valid = await probe("h_meta");
  assert.equal(valid.meta.harness_id, "h_meta");
  assert.equal(valid.meta.capabilities.apps, true);
  assert.equal(valid.metaUrl, `${origin}/api/meta`);

  // Non-2xx auth semantics stay auth errors, not shape/network failures.
  await expectCode(
    raw(JSON.stringify({ code: "unauthorized", message: "bad key" }), 401),
    "unauthorized",
  );
  restoreFetch?.();
  installFetch(() =>
    raw(JSON.stringify({ code: "unauthorized", message: "bad key" }), 401),
  );
  await assert.rejects(
    () => probe(),
    (error: unknown) =>
      error instanceof HarnessError &&
      error.status === 401 &&
      error.network === false,
  );
  restoreFetch?.();
  installFetch(() => raw("bad gateway", 502));
  await assert.rejects(
    () => probe(),
    (error: unknown) =>
      error instanceof HarnessError &&
      error.status === 502 &&
      error.code === "http_502",
  );

  // Abort before fetch and during body read both remain cancellation.
  restoreFetch?.();
  const abort = new AbortController();
  abort.abort();
  installFetch(() => raw("{}"));
  await assert.rejects(
    () => probe(undefined, abort.signal),
    (error: unknown) =>
      error instanceof HarnessError &&
      error.code === "aborted" &&
      error.aborted === true,
  );
  restoreFetch?.();
  const readAbort = new AbortController();
  installFetch(
    () =>
      ({
        ok: true,
        status: 200,
        text: async () => {
          readAbort.abort();
          throw new DOMException("aborted", "AbortError");
        },
      }) as unknown as Response,
  );
  await assert.rejects(
    () => probe(undefined, readAbort.signal),
    (error: unknown) =>
      error instanceof HarnessError &&
      error.code === "aborted" &&
      error.aborted === true,
  );
});

test("chat meta validates the node contract without forbidding valid payloads", async () => {
  const bodies: unknown[] = [
    {
      provider: "test",
      model: "test",
      workdir: "/tmp/work",
      thinking: "off",
      permission: "workspace-write",
      schedules: 0,
      harness_id: "h_chat_meta",
      protocol_version: 1,
      capabilities: { apps: true },
      skills: [],
    },
  ];
  let metaCalls = 0;
  installFetch(() => {
    metaCalls += 1;
    if (metaCalls === 1) return jsonResponse(metaFor("h_chat_meta"));
    const body = bodies.shift();
    return new Response(typeof body === "string" ? body : JSON.stringify(body), {
      status: 200,
      headers: { "content-type": "application/json" },
    });
  });
  await transport.configureNode({
    origin: "http://127.0.0.1:4701",
    token: "xg_chat_meta",
    harnessId: "h_chat_meta",
  });
  const meta = await transport.meta();
  assert.equal(meta.provider, "test");
  assert.equal(meta.capabilities?.apps, true);

  const malformed: Array<{ body: unknown; code: string; message: RegExp }> = [
    { body: null, code: "empty_response", message: /为空/ },
    { body: "", code: "empty_response", message: /为空/ },
    { body: "   ", code: "empty_response", message: /为空/ },
    { body: [], code: "invalid_response", message: /需要 JSON 对象/ },
    { body: 1, code: "invalid_response", message: /需要 JSON 对象/ },
    { body: "<html>oops</html>", code: "invalid_json", message: /无效 JSON/ },
    { body: "{", code: "invalid_json", message: /无效 JSON/ },
    { body: { provider: "test" }, code: "invalid_response", message: /缺少/ },
    {
      body: {
        provider: "test",
        model: "test",
        workdir: "/tmp/work",
        thinking: "off",
        permission: "workspace-write",
        schedules: "0",
      },
      code: "invalid_response",
      message: /schedules/,
    },
  ];
  for (const sample of malformed) {
    bodies.push(sample.body);
    await assert.rejects(
      () => transport.meta(),
      (error: unknown) =>
        error instanceof HarnessError &&
        error.code === sample.code &&
        error.status === 200 &&
        sample.message.test(error.message),
      String(sample.body),
    );
  }
});

test("SSE reconnect wait is bounded and aborts a late history refresh callback", async () => {
  let eventCalls = 0;
  installFetch((call) => {
    if (call.url.endsWith("/api/meta")) return jsonResponse(metaFor("h_reconnect_timeout"));
    if (call.url.endsWith("/api/events")) {
      eventCalls += 1;
      if (eventCalls === 1) {
        return new Response('data: {"type":"turn-start","turn":1}\n\n', {
          status: 200,
          headers: { "content-type": "text/event-stream" },
        });
      }
      return new Response(
        'data: {"type":"live-snapshot","busy":true,"turn":1,"thinking":"","text":"after","tools":[],"approvals":[],"questions":[],"plan_reviews":[],"compaction":false}\n\n',
        { status: 200, headers: { "content-type": "text/event-stream" } },
      );
    }
    return jsonResponse({ code: "not_found", message: "no route" }, 404);
  });
  await transport.configureNode({
    origin: "http://127.0.0.1:4562",
    token: "xg_reconnect_timeout",
  });
  const events: unknown[] = [];
  let callbackSignal: AbortSignal | undefined;
  let reconnectedCalls = 0;
  const unsubscribe = await transport.subscribe(
    (event) => events.push(event),
    undefined,
    {
      backoffMs: [5],
      reconnectRefreshTimeoutMs: 15,
      onReconnected: (signal) => {
        reconnectedCalls += 1;
        callbackSignal = signal;
        return new Promise<void>(() => {
          // Never resolves: the stream must still resume after the bound.
        });
      },
    },
  );
  assert.equal(reconnectedCalls, 0);
  await waitFor(() => events.length >= 1 && eventCalls >= 2);
  const started = Date.now();
  await waitFor(() => events.length >= 2, 1000);
  assert.ok(Date.now() - started < 500);
  assert.equal(reconnectedCalls, 1);
  assert.equal(callbackSignal?.aborted, true);
  assert.deepEqual(events[0], { type: "turn-start", turn: 1 });
  assert.equal((events[1] as { type?: string }).type, "live-snapshot");
  unsubscribe();
});

test("createTask posts a JSON object and rejects host failures", async () => {
  const task = {
    taskId: 17, sessionId: null, subAgentId: 3, subAgentName: "task",
    classId: 1, className: "worker", task: "", title: "新任务", status: "draft",
    createdAt: "2027-01-03T00:00:00Z",
  };
  const replies: Response[] = [
    jsonResponse({ ok: true, taskId: 17, reused: false, task }),
    jsonResponse({ ok: true, taskId: 17, reused: true, task }),
    jsonResponse({ ok: false, error: "no class" }, 400),
    new Response("", { status: 404 }),
    jsonResponse({ code: "forbidden", message: "no" }, 403),
    new Response("", { status: 405 }),
    new Response("", { status: 200 }),
  ];
  const calls = installFetch(() => replies.shift()!);
  const created = await transport.createTask("新任务");
  assert.equal(created.taskId, 17);
  assert.equal(created.task.status, "draft");
  assert.equal(created.task.sessionId, null);
  assert.ok(calls[0].url.endsWith("/api/tasks/new"));
  assert.equal(calls[0].method, "POST");
  assert.deepEqual(calls[0].body, { title: "新任务" });
  assert.equal((await transport.createTask()).reused, true);
  assert.deepEqual(calls[1].body, {});
  await assert.rejects(() => transport.createTask("x"), /no class/);
  for (let i = 0; i < 4; i += 1) {
    await assert.rejects(() => transport.createTask("x"));
  }
});

import test from "node:test";
import assert from "node:assert/strict";
import { transport } from "./transport.ts";

interface FetchCall {
  url: string;
  method: string;
  body: unknown;
}

function installFetchMock(
  respond: (call: FetchCall) => { status?: number; body: unknown },
): FetchCall[] {
  const calls: FetchCall[] = [];
  const original = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const call: FetchCall = {
      url: String(input),
      method: init?.method ?? "GET",
      body: typeof init?.body === "string" ? JSON.parse(init.body) : null,
    };
    calls.push(call);
    const result = respond(call);
    return new Response(JSON.stringify(result.body), {
      status: result.status ?? 200,
      headers: { "content-type": "application/json" },
    });
  }) as typeof fetch;
  cleanupFetch = () => {
    globalThis.fetch = original;
  };
  return calls;
}

let cleanupFetch: (() => void) | null = null;

test.afterEach(() => {
  cleanupFetch?.();
  cleanupFetch = null;
});

test("http transport maps every app method to its management route", async () => {
  const summary = {
    key: "dev:7:demo",
    id: "demo",
    name: "Demo",
    version: "0.1.0",
    description: "",
    channel: "dev",
    taskId: 7,
    status: "stopped",
    uiType: "static",
    path: "tasks/7/apps/demo",
  };
  const openRecord = {
    app: summary,
    url: "http://127.0.0.1:9999/apps/dev/7/demo/ui/ui/index.html",
  };
  const message = {
    id: "m1",
    appKey: "dev:7:demo",
    appId: "demo",
    appName: "Demo",
    appChannel: "dev",
    text: "hello",
    timestamp: 1,
  };
  const calls = installFetchMock((call) => {
    if (call.url === "/api/apps") {
      return { body: { apps: [summary], diagnostics: [] } };
    }
    if (call.url === "/api/apps/export-zip") {
      return { body: { fileName: "demo-0.1.0.zip", data: "UEs=" } };
    }
    if (call.url === "/api/apps/send-message") {
      return { body: message };
    }
    if (call.url === "/api/apps/close") {
      return { body: { ok: true } };
    }
    if (call.url === "/api/apps/appearance") {
      return { body: { appSplitRatio: 0.6 } };
    }
    if (call.url === "/api/apps/install-zip") {
      return { body: summary };
    }
    if (call.url === "/api/apps/open") {
      return { body: openRecord };
    }
    return { body: summary };
  });

  const list = await transport.appsList();
  assert.equal(list.apps[0].key, "dev:7:demo");
  assert.equal(calls[0].method, "GET");

  const got = await transport.appsGet("dev:7:demo");
  assert.equal(got.name, "Demo");
  assert.deepEqual(calls[1], {
    url: "/api/apps/get",
    method: "POST",
    body: { key: "dev:7:demo" },
  });

  const started = await transport.appsStart("dev:7:demo");
  assert.equal(started.key, "dev:7:demo");
  assert.equal(calls[2].url, "/api/apps/start");

  const stopped = await transport.appsStop("dev:7:demo");
  assert.equal(stopped.key, "dev:7:demo");
  assert.equal(calls[3].url, "/api/apps/stop");

  const opened = await transport.appsOpen("dev:7:demo");
  assert.equal(opened.url, openRecord.url);
  assert.deepEqual(calls[4].body, { key: "dev:7:demo" });
  assert.equal(calls[4].url, "/api/apps/open");

  await transport.appsClose("dev:7:demo");
  assert.deepEqual(calls[5].body, { key: "dev:7:demo" });
  assert.equal(calls[5].url, "/api/apps/close");
  await transport.appsClose("dev:7:demo", "asid_session");
  assert.deepEqual(calls[6].body, { key: "dev:7:demo", session_id: "asid_session" });
  assert.equal(calls[6].url, "/api/apps/close");

  const installed = await transport.appsInstallZip("UEs=", 7);
  assert.equal(installed.key, "dev:7:demo");
  assert.deepEqual(calls[7].body, { data: "UEs=", taskId: 7 });
  assert.equal(calls[7].url, "/api/apps/install-zip");

  const exported = await transport.appsExportZip("dev:7:demo");
  assert.equal(exported.fileName, "demo-0.1.0.zip");
  assert.deepEqual(calls[8].body, { key: "dev:7:demo" });
  assert.equal(calls[8].url, "/api/apps/export-zip");

  const uninstalled = await transport.appsUninstall("dev:7:demo", true);
  assert.equal(uninstalled.key, "dev:7:demo");
  assert.deepEqual(calls[9].body, { key: "dev:7:demo", purgeData: true });
  assert.equal(calls[9].url, "/api/apps/uninstall");

  const sent = await transport.appsSendMessage(
    "dev:7:demo",
    "hello",
    "**hello**",
    { job: 1 },
  );
  assert.equal(sent.id, "m1");
  assert.deepEqual(calls[10].body, {
    key: "dev:7:demo",
    text: "hello",
    markdown: "**hello**",
    metadata: { job: 1 },
  });
  assert.equal(calls[10].url, "/api/apps/send-message");

  await transport.saveAppearance({ appSplitRatio: 0.6 });
  assert.equal(calls[11].url, "/api/appearance");
  assert.deepEqual(calls[11].body, { appSplitRatio: 0.6 });
});

test("http transport surfaces structured backend error strings", async () => {
  installFetchMock(() => ({
    status: 400,
    body: { error: "task_required: dev apps need a task" },
  }));
  await assert.rejects(
    () => transport.appsInstallZip("UEs="),
    /task_required: dev apps need a task/,
  );
});

test("configured node transport sends node bearer only, omits cookies and rejects redirects", async () => {
  const original = globalThis.fetch;
  const seen: Array<{ url: string; headers: Record<string, string>; credentials?: RequestCredentials; redirect?: RequestRedirect }> = [];
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const headers: Record<string, string> = {};
    const raw = init?.headers as Record<string, string> | undefined;
    if (raw) for (const [key, value] of Object.entries(raw)) headers[key.toLowerCase()] = value;
    const call = { url: String(input), headers, credentials: init?.credentials, redirect: init?.redirect };
    seen.push(call);
    if (call.url.endsWith("/api/meta")) {
      return new Response(JSON.stringify({
        harness_id: "h_apps_node",
        protocol_version: 1,
        capabilities: { apps: true, apps_remote: true },
        provider: "test",
        model: "test",
        workdir: "/tmp/work",
        thinking: "off",
        permission: "workspace-write",
        schedules: 0,
      }), { status: 200, headers: { "content-type": "application/json" } });
    }
    return new Response(JSON.stringify({
      key: "dev:7:demo",
      id: "demo",
      name: "Demo",
      version: "0.1.0",
      description: "",
      channel: "dev",
      taskId: 7,
      status: "stopped",
      uiType: "static",
      path: "tasks/7/apps/demo",
    }), { status: 200, headers: { "content-type": "application/json" } });
  }) as typeof fetch;
  try {
    await transport.configureNode({
      origin: "http://127.0.0.1:4777",
      token: "xg_apps_node_key",
      harnessId: "h_apps_node",
      local: true,
    });
    const got = await transport.appsGet("dev:7:demo");
    assert.equal(got.name, "Demo");
    const appsCall = seen.find((call) => call.url === "http://127.0.0.1:4777/api/apps/get");
    assert.ok(appsCall);
    assert.equal(appsCall.headers.authorization, "Bearer xg_apps_node_key");
    assert.equal(appsCall.credentials, "omit");
    assert.equal(appsCall.redirect, "error");
    assert.ok(!Object.keys(appsCall.headers).some((key) => key === "cookie"));
  } finally {
    transport.disconnectNode("test-cleanup");
    globalThis.fetch = original;
  }
});

test("appsList accepts valid empty lists and rejects malformed 200 payloads", async () => {
  const original = globalThis.fetch;
  const appsBodies: unknown[] = [
    { apps: [], diagnostics: [] },
    { apps: [] },
  ];
  const malformed: Array<{ body: unknown; code: string; message: RegExp }> = [
    { body: null, code: "empty_response", message: /为空/ },
    { body: "", code: "empty_response", message: /为空/ },
    { body: {}, code: "invalid_response", message: /缺少 apps/ },
    { body: { apps: null }, code: "invalid_response", message: /缺少 apps/ },
    { body: { apps: "nope" }, code: "invalid_response", message: /缺少 apps/ },
    { body: { apps: [], diagnostics: "nope" }, code: "invalid_response", message: /diagnostics/ },
  ];
  const responseFor = (body: unknown): Response =>
    new Response(typeof body === "string" ? body : JSON.stringify(body), {
      status: 200,
      headers: { "content-type": "application/json" },
    });
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const url = String(input);
    if (url.endsWith("/api/meta")) {
      return new Response(
        JSON.stringify({
          harness_id: "h_apps_empty",
          protocol_version: 1,
          capabilities: { apps: true, apps_remote: true },
        }),
        { status: 200, headers: { "content-type": "application/json" } },
      );
    }
    return responseFor(appsBodies.shift());
  }) as typeof fetch;
  try {
    await transport.configureNode({
      origin: "http://127.0.0.1:4778",
      token: "xg_apps_empty",
      harnessId: "h_apps_empty",
      local: true,
    });
    assert.deepEqual(await transport.appsList(), { apps: [], diagnostics: [] });
    assert.deepEqual(await transport.appsList(), { apps: [], diagnostics: [] });
    for (const sample of malformed) {
      appsBodies.push(sample.body);
      await assert.rejects(
        () => transport.appsList(),
        (error: unknown) => {
          const failure = error as { code?: string; status?: number; message?: string };
          return (
            failure.code === sample.code &&
            failure.status === 200 &&
            sample.message.test(failure.message ?? "")
          );
        },
        String(sample.body),
      );
    }
  } finally {
    transport.disconnectNode("test-cleanup");
    globalThis.fetch = original;
  }
});

test("appsList forwards AbortSignal cancellation to the node request", async () => {
  const original = globalThis.fetch;
  const seenSignals: AbortSignal[] = [];
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url.endsWith("/api/meta")) {
      return new Response(
        JSON.stringify({
          harness_id: "h_apps_abort",
          protocol_version: 1,
          capabilities: { apps: true, apps_remote: true },
        }),
        { status: 200, headers: { "content-type": "application/json" } },
      );
    }
    if (init?.signal) seenSignals.push(init.signal as AbortSignal);
    return new Promise<Response>((_resolve, reject) => {
      init?.signal?.addEventListener("abort", () => {
        reject(new DOMException("aborted", "AbortError"));
      });
    });
  }) as typeof fetch;
  try {
    await transport.configureNode({
      origin: "http://127.0.0.1:4779",
      token: "xg_apps_abort",
      harnessId: "h_apps_abort",
      local: true,
    });
    const abort = new AbortController();
    const pending = transport.appsList({ signal: abort.signal });
    await new Promise((resolve) => setTimeout(resolve, 5));
    abort.abort();
    await assert.rejects(
      () => pending,
      (error: unknown) =>
        error instanceof Error && /aborted|取消/i.test(error.message),
    );
    assert.ok(seenSignals.some((signal) => signal.aborted));
  } finally {
    transport.disconnectNode("test-cleanup");
    globalThis.fetch = original;
  }
});

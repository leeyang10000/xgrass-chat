import test from "node:test";
import assert from "node:assert/strict";
import { connectAccountDevice } from "./accountConnection.ts";
import type { NodeConnection } from "./connection.ts";
import type { ConfigureNodeInput } from "./transport.ts";
import { HarnessError } from "./harnessClient.ts";
import type { ClaimedKey } from "./serverClient.ts";

const SERVER_URL = "https://server.example";
const SAVED_LAN_ORIGIN = "https://192.168.1.50:3443";
const RELAY_ORIGIN = "https://chat-nodes.example.com/n/xgrass-debian";

function debianKey(): ClaimedKey {
  return {
    id: "key_debian",
    name: "Default",
    harness_id: "h_debian",
    harness_name: "debian",
    token: "xg_claimed_server",
    frp_endpoint: null,
    last_seen: null,
    local: false,
    relay_endpoint: RELAY_ORIGIN,
    relay_status: "ready",
  };
}

function connectionFor(input: ConfigureNodeInput): NodeConnection {
  return {
    id: input.harnessId ?? input.origin,
    label: input.label ?? input.origin,
    origin: input.origin,
    token: input.token,
    tokenKind: input.tokenKind ?? "api",
    protocolVersion: input.protocolVersion ?? 1,
    capabilities: {},
    local: Boolean(input.local),
    shell: "tauri",
    source: input.source,
    trustedCa: input.trustedCa ?? null,
    keyId: input.keyId ?? null,
    relayApiBase: input.relayApiBase ?? null,
    harnessId: input.harnessId ?? null,
    accountBound: Boolean(input.accountBound),
  };
}

test("account device prefers saved IPv4 LAN origin + pinned CA with the Server claimed token", async () => {
  const configureCalls: ConfigureNodeInput[] = [];
  const verifyCalls: Array<[string, string | null]> = [];
  const result = await connectAccountDevice({
    key: debianKey(),
    displayName: "debian",
    isTauri: true,
    serverUrl: SERVER_URL,
    sidecar: null,
    lanWaitMs: 10,
    deps: {
      loadLanNodes: async () => [
        {
          harnessId: "h_debian",
          name: "debian",
          origin: SAVED_LAN_ORIGIN,
          token: "xg_stale_local_key",
        },
      ],
      loadLanTrusted: async () => ({ [SAVED_LAN_ORIGIN]: "PEM-DEBIAN" }),
      discoverLan: async () => [
        {
          id: "h_debian",
          name: "debian",
          version: "1",
          origin: "https://xgrass-debian.local:3443",
        },
      ],
      verifyLan: async (origin, caPem) => {
        verifyCalls.push([origin, caPem]);
        return { ok: true, kind: "ok", message: "" };
      },
      configureNode: async (input) => {
        configureCalls.push(input);
        return connectionFor(input);
      },
    },
  });

  assert.equal(configureCalls.length, 1);
  const call = configureCalls[0];
  assert.equal(call.origin, SAVED_LAN_ORIGIN);
  assert.equal(call.token, "xg_claimed_server");
  assert.notEqual(call.token, "xg_stale_local_key");
  assert.equal(call.trustedCa, "PEM-DEBIAN");
  assert.equal(call.source, "lan");
  assert.equal(call.harnessId, "h_debian");
  assert.equal(call.keyId, "key_debian");
  assert.equal(call.relayApiBase, SERVER_URL);
  assert.equal(call.accountBound, true);
  assert.equal(result.origin, SAVED_LAN_ORIGIN);
  assert.equal(result.source, "lan");

  // Verification uses the remembered pin and tries IPv4 before `.local`.
  assert.equal(verifyCalls[0][0], SAVED_LAN_ORIGIN);
  assert.equal(verifyCalls[0][1], "PEM-DEBIAN");
  assert.equal(
    verifyCalls.some(([origin]) => origin === "https://xgrass-debian.local:3443"),
    true,
  );
});

test("LAN 403 pin miss falls back to the same device relay with the same key and harness", async () => {
  const configureCalls: ConfigureNodeInput[] = [];
  const result = await connectAccountDevice({
    key: debianKey(),
    isTauri: true,
    serverUrl: SERVER_URL,
    sidecar: null,
    lanWaitMs: 10,
    deps: {
      loadLanNodes: async () => [
        {
          harnessId: "h_debian",
          name: "debian",
          origin: SAVED_LAN_ORIGIN,
          token: "xg_stale_local_key",
        },
      ],
      loadLanTrusted: async () => ({ [SAVED_LAN_ORIGIN]: "PEM-DEBIAN" }),
      discoverLan: async () => [],
      verifyLan: async () => ({ ok: true, kind: "ok", message: "" }),
      configureNode: async (input) => {
        configureCalls.push(input);
        if (input.origin === SAVED_LAN_ORIGIN) {
          throw new HarnessError("LAN origin is not pinned", {
            status: 403,
            code: "http_403",
          });
        }
        return connectionFor(input);
      },
    },
  });

  assert.deepEqual(
    configureCalls.map((call) => [call.source, call.origin, call.token]),
    [
      ["lan", SAVED_LAN_ORIGIN, "xg_claimed_server"],
      ["relay", RELAY_ORIGIN, "xg_claimed_server"],
    ],
  );
  assert.equal(configureCalls[1].trustedCa, null);
  assert.equal(configureCalls[1].keyId, "key_debian");
  assert.equal(configureCalls[1].harnessId, "h_debian");
  assert.equal(result.source, "relay");
  assert.equal(result.origin, RELAY_ORIGIN);
});

test("LAN forbidden_origin, TLS and network failures also continue to the relay", async () => {
  const failures = [
    new HarnessError("request origin is not allowed by this node", {
      status: 403,
      code: "forbidden_origin",
    }),
    new HarnessError("节点 TLS 证书不受信任", { code: "tls_certificate" }),
    new HarnessError("无法连接到节点：connection refused", {
      code: "network_error",
      network: true,
    }),
  ];
  for (const failure of failures) {
    const configureCalls: ConfigureNodeInput[] = [];
    const result = await connectAccountDevice({
      key: debianKey(),
      isTauri: true,
      serverUrl: SERVER_URL,
      sidecar: null,
      lanWaitMs: 10,
      deps: {
        loadLanNodes: async () => [
          {
            harnessId: "h_debian",
            name: "debian",
            origin: SAVED_LAN_ORIGIN,
            token: "xg_stale_local_key",
          },
        ],
        loadLanTrusted: async () => ({ [SAVED_LAN_ORIGIN]: "PEM-DEBIAN" }),
        discoverLan: async () => [],
        verifyLan: async () => ({ ok: true, kind: "ok", message: "" }),
        configureNode: async (input) => {
          configureCalls.push(input);
          if (input.source === "lan") throw failure;
          return connectionFor(input);
        },
      },
    });
    assert.deepEqual(
      configureCalls.map((call) => call.source),
      ["lan", "relay"],
      failure.message,
    );
    assert.equal(result.source, "relay");
    assert.equal(configureCalls.every((call) => call.token === "xg_claimed_server"), true);
  }
});

test("LAN certificate verification failure still falls back to the same device relay", async () => {
  const configureCalls: ConfigureNodeInput[] = [];
  const result = await connectAccountDevice({
    key: debianKey(),
    isTauri: true,
    serverUrl: SERVER_URL,
    sidecar: null,
    lanWaitMs: 10,
    deps: {
      loadLanNodes: async () => [
        {
          harnessId: "h_debian",
          name: "debian",
          origin: SAVED_LAN_ORIGIN,
          token: "xg_stale_local_key",
        },
      ],
      loadLanTrusted: async () => ({ [SAVED_LAN_ORIGIN]: "PEM-OLD" }),
      discoverLan: async () => [],
      verifyLan: async () => ({
        ok: false,
        kind: "certificate",
        message: "certificate pin mismatch",
      }),
      configureNode: async (input) => {
        configureCalls.push(input);
        return connectionFor(input);
      },
    },
  });
  assert.deepEqual(
    configureCalls.map((call) => [call.source, call.origin, call.trustedCa]),
    [["relay", RELAY_ORIGIN, null]],
  );
  assert.equal(configureCalls[0].token, "xg_claimed_server");
  assert.equal(result.source, "relay");
});

test("node 401 is terminal and never falls back to relay or swaps the key", async () => {
  const configureCalls: ConfigureNodeInput[] = [];
  await assert.rejects(
    () =>
      connectAccountDevice({
        key: debianKey(),
        isTauri: true,
        serverUrl: SERVER_URL,
        sidecar: null,
        lanWaitMs: 10,
        deps: {
          loadLanNodes: async () => [
            {
              harnessId: "h_debian",
              name: "debian",
              origin: SAVED_LAN_ORIGIN,
              token: "xg_stale_local_key",
            },
          ],
          loadLanTrusted: async () => ({ [SAVED_LAN_ORIGIN]: "PEM-DEBIAN" }),
          discoverLan: async () => [],
          verifyLan: async () => ({ ok: true, kind: "ok", message: "" }),
          configureNode: async (input) => {
            configureCalls.push(input);
            throw new HarnessError("missing or invalid node API key", {
              status: 401,
              code: "unauthorized",
            });
          },
        },
      }),
    (error: unknown) =>
      error instanceof HarnessError && error.status === 401 && error.code === "unauthorized",
  );
  assert.equal(configureCalls.length, 1);
  assert.equal(configureCalls[0].origin, SAVED_LAN_ORIGIN);
  assert.equal(configureCalls[0].token, "xg_claimed_server");
  assert.equal(
    configureCalls.some((call) => call.origin === RELAY_ORIGIN || call.source === "relay"),
    false,
  );
});

test("node credential-type 403 on /api/meta stays terminal and does not try relay", async () => {
  const configureCalls: ConfigureNodeInput[] = [];
  await assert.rejects(
    () =>
      connectAccountDevice({
        key: debianKey(),
        isTauri: true,
        serverUrl: SERVER_URL,
        sidecar: null,
        lanWaitMs: 10,
        deps: {
          loadLanNodes: async () => [
            {
              harnessId: "h_debian",
              name: "debian",
              origin: SAVED_LAN_ORIGIN,
              token: "xg_stale_local_key",
            },
          ],
          loadLanTrusted: async () => ({ [SAVED_LAN_ORIGIN]: "PEM-DEBIAN" }),
          discoverLan: async () => [],
          verifyLan: async () => ({ ok: true, kind: "ok", message: "" }),
          configureNode: async (input) => {
            configureCalls.push(input);
            throw new HarnessError(
              "this credential cannot be used for chat or node data",
              { status: 403, code: "forbidden" },
            );
          },
        },
      }),
    (error: unknown) =>
      error instanceof HarnessError && error.status === 403 && error.code === "forbidden",
  );
  assert.equal(configureCalls.length, 1);
  assert.equal(configureCalls[0].token, "xg_claimed_server");
  assert.equal(configureCalls.some((call) => call.source === "relay"), false);
});

test("skipLan connects the same account key through the relay only", async () => {
  const configureCalls: ConfigureNodeInput[] = [];
  const result = await connectAccountDevice({
    key: debianKey(),
    isTauri: true,
    serverUrl: SERVER_URL,
    sidecar: null,
    skipLan: true,
    lanWaitMs: 10,
    deps: {
      loadLanNodes: async () => [
        {
          harnessId: "h_debian",
          name: "debian",
          origin: SAVED_LAN_ORIGIN,
          token: "xg_stale_local_key",
        },
      ],
      loadLanTrusted: async () => ({ [SAVED_LAN_ORIGIN]: "PEM-DEBIAN" }),
      discoverLan: async () => {
        throw new Error("LAN discovery should not run when skipLan is set");
      },
      verifyLan: async () => {
        throw new Error("LAN verify should not run when skipLan is set");
      },
      configureNode: async (input) => {
        configureCalls.push(input);
        return connectionFor(input);
      },
    },
  });
  assert.equal(configureCalls.length, 1);
  assert.equal(configureCalls[0].source, "relay");
  assert.equal(configureCalls[0].origin, RELAY_ORIGIN);
  assert.equal(configureCalls[0].token, "xg_claimed_server");
  assert.equal(result.source, "relay");
});

test("skipRelay upgrades an existing relay session using LAN only", async () => {
  const configureCalls: ConfigureNodeInput[] = [];
  const result = await connectAccountDevice({
    key: debianKey(),
    isTauri: true,
    serverUrl: SERVER_URL,
    sidecar: null,
    skipRelay: true,
    lanWaitMs: 10,
    deps: {
      loadLanNodes: async () => [
        {
          harnessId: "h_debian",
          name: "debian",
          origin: SAVED_LAN_ORIGIN,
          token: "xg_stale_local_key",
        },
      ],
      loadLanTrusted: async () => ({ [SAVED_LAN_ORIGIN]: "PEM-DEBIAN" }),
      discoverLan: async () => [],
      verifyLan: async () => ({ ok: true, kind: "ok", message: "" }),
      configureNode: async (input) => {
        configureCalls.push(input);
        return connectionFor(input);
      },
    },
  });
  assert.equal(configureCalls.length, 1);
  assert.equal(configureCalls[0].source, "lan");
  assert.equal(configureCalls[0].origin, SAVED_LAN_ORIGIN);
  assert.equal(
    configureCalls.some((call) => call.source === "relay"),
    false,
  );
  assert.equal(result.source, "lan");
});

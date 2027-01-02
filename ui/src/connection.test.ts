import test from "node:test";
import assert from "node:assert/strict";
import {
  accountKeyIsConnectable,
  claimedKeyConnectionState,
  claimedKeyIsRelayReady,
  claimedKeyStatusCopy,
  connectionAllowsChat,
  connectionChromeIdentity,
  connectionSourceCopy,
  connectionIdentityEqual,
  dedupeAccountKeys,
  deriveCapabilities,
  deviceConnectErrorCopy,
  orderAccountKeys,
  planAccountDeviceSelection,
  deviceDisplayName,
  isTrustedNodeOrigin,
  normalizeTrustedNodeOrigin,
  findLanNode,
  forgetLanNode,
  getConnectionGeneration,
  isLoopbackOrigin,
  managementTokenForActive,
  lanCandidateFromConnection,
  mergeLanScan,
  normalizeNodeOrigin,
  visibleLanRows,
  visibleServerRows,
  parseLanNodes,
  parseLanTrusted,
  planCandidates,
  setNodeConnection,
  upsertLanNode,
  withLanTrusted,
  type NodeConnection,
  type SavedLanNode,
} from "./connection.ts";
import { startLanListScanner } from "./lanScanScheduler.ts";
import {
  describeConnectError,
  isLanRelayFallbackError,
} from "./connectionErrors.ts";
import { HarnessError } from "./harnessClient.ts";

test("node origins normalize to http(s) origins and reject paths/credentials", () => {
  assert.equal(normalizeNodeOrigin(" http://127.0.0.1:3000/ "), "http://127.0.0.1:3000");
  assert.equal(normalizeNodeOrigin("https://node.example.com"), "https://node.example.com");
  assert.equal(isLoopbackOrigin("http://127.0.0.1:3000"), true);
  assert.equal(isLoopbackOrigin("http://localhost:3000"), true);
  assert.equal(isLoopbackOrigin("https://node.example.com"), false);
  assert.throws(() => normalizeNodeOrigin("ftp://example.com"));
  assert.throws(() => normalizeNodeOrigin("https://user:pass@example.com"));
  assert.throws(() => normalizeNodeOrigin("https://example.com/path"));
  assert.throws(() => normalizeNodeOrigin("https://example.com/?a=1"));
  assert.throws(() => normalizeNodeOrigin("not a url"));
});

test("trusted node base accepts only exact shared host with /n/<label> on HTTPS", () => {
  assert.equal(isTrustedNodeOrigin("https://chat-nodes.example.com/n/xgrass-abc"), true);
  assert.equal(
    normalizeTrustedNodeOrigin("https://chat-nodes.example.com/n/xgrass-abc/"),
    "https://chat-nodes.example.com/n/xgrass-abc",
  );
  for (const bad of [
    "https://xgrass-abc.chat-nodes.example.com",
    "https://nodes.example.com/n/xgrass-abc",
    "http://chat-nodes.example.com/n/xgrass-abc",
    "https://chat-nodes.example.com:8443/n/xgrass-abc",
    "https://chat-nodes.example.com",
    "https://chat-nodes.example.com/",
    "https://chat-nodes.example.com/n/xgrass-abc/api",
    "https://chat-nodes.example.com/n/xgrass-abc?x=1",
    "https://chat-nodes.example.com/n/../x",
    "https://chat-nodes.example.com/n/x/../y",
    "https://chat-nodes.example.com/n/%2e%2e/y",
    "https://chat-nodes.example.com/path",
    "https://chat-nodes.example.com/n/",
    "https://chat-nodes.example.com/n/a.b",
    "https://chat-nodes.example.com/n/Bad",
    "https://user:pass@chat-nodes.example.com/n/xgrass-abc",
    "https://chat-nodes.example.com.evil.com/n/xgrass-abc",
    "https://evil.example.com",
    "https://127.0.0.1",
    "not-a-url",
  ]) {
    assert.equal(isTrustedNodeOrigin(bad), false, bad);
  }
  assert.equal(
    normalizeTrustedNodeOrigin("https://test.example/n/node1", "test.example"),
    "https://test.example/n/node1",
  );
  assert.equal(isTrustedNodeOrigin("https://chat-nodes.example.com/n/node1", "test.example"), false);
  assert.equal(isTrustedNodeOrigin("https://node1.test.example", "test.example"), false);
});

test("claimed key relay states stay honest without server status", () => {
  assert.equal(
    claimedKeyConnectionState({
      relay_endpoint: "https://chat-nodes.example.com/n/xgrass-a",
      relay_status: "ready",
    }),
    "ready",
  );
  assert.equal(claimedKeyConnectionState({ relay_endpoint: null, relay_status: null }), "unknown");
  assert.equal(claimedKeyConnectionState({ relay_endpoint: null, relay_status: "disabled" }), "disabled");
  assert.equal(claimedKeyConnectionState({ relay_endpoint: null, relay_status: "connecting" }), "connecting");
  assert.equal(claimedKeyConnectionState({ relay_endpoint: null, relay_status: "offline" }), "offline");
  assert.equal(claimedKeyConnectionState({ relay_endpoint: null, relay_status: "revoked" }), "offline");
  assert.equal(claimedKeyConnectionState({ relay_endpoint: null, relay_status: "unsupported" }), "disabled");
  // Untrusted origins are never treated as connectable, even if status says ready.
  assert.equal(
    claimedKeyConnectionState({ relay_endpoint: "https://evil.example.com", relay_status: "ready" }),
    "unknown",
  );
  assert.equal(
    claimedKeyConnectionState({ relay_endpoint: "https://evil.example.com", relay_status: null }),
    "unknown",
  );
  // Legacy FRP fields never become relay candidates.
  assert.equal(
    claimedKeyConnectionState({
      frp_endpoint: "https://xgrass-old.chat-nodes.example.com",
      frp_status: "ready",
    }),
    "unknown",
  );
  const keys = [
    { harness_id: "h_office_abcdef", harness_name: "Office", name: "Default" },
    { harness_id: "h_home_123456", harness_name: "Home", name: "Default" },
    { harness_id: "h_dup_111111", harness_name: "Office", name: "Default" },
  ];
  assert.equal(deviceDisplayName(keys[0], keys), "Office · abcdef");
  assert.equal(deviceDisplayName(keys[1], keys), "Home");
  assert.equal(deviceDisplayName({ harness_id: "h_old_999999", name: "Default" }, []), "Default");
  assert.equal(claimedKeyConnectionState({ relay_endpoint: null, relay_status: "ready" }), "connecting");
  assert.equal(claimedKeyStatusCopy("disabled").zh, "不在线");
  assert.equal(claimedKeyStatusCopy("disabled").en, "Offline");
  assert.equal(claimedKeyStatusCopy("ready").zh, "可连接");
  assert.equal(claimedKeyStatusCopy("connecting").zh, "连接中");
  assert.equal(claimedKeyStatusCopy("offline").zh, "不在线");
  assert.equal(claimedKeyStatusCopy("unknown").zh, "暂无可用地址");
  assert.equal(deviceConnectErrorCopy("ok", false), null);
  assert.match(deviceConnectErrorCopy("暂无可用地址", true)?.zh ?? "", /本机请点带本机标记/);
  assert.match(deviceConnectErrorCopy("暂无可用地址", false)?.zh ?? "", /Web 只能走公网中继/);
  assert.match(deviceConnectErrorCopy("暂无可用地址", false)?.zh ?? "", /允许远程访问/);
  assert.match(deviceConnectErrorCopy("暂无可用地址", false)?.zh ?? "", /服务器未授权/);
  assert.doesNotMatch(deviceConnectErrorCopy("暂无可用地址", false)?.zh ?? "", /本机标记/);
  assert.deepEqual(
    connectionChromeIdentity({
      email: "you@example.com",
      deviceLabel: "macos",
      sourceText: "本机",
      disconnectedLabel: "未连接",
      connected: true,
    }),
    { primary: "macos", secondary: "本机", secondaryIsStatus: true },
  );
  assert.deepEqual(
    connectionChromeIdentity({
      email: "you@example.com",
      deviceLabel: "macos",
      sourceText: "本机",
      disconnectedLabel: "未连接",
      connected: false,
    }),
    { primary: "macos", secondary: "本机", secondaryIsStatus: true },
  );
  assert.deepEqual(
    connectionChromeIdentity({
      email: "you@example.com",
      deviceLabel: "",
      sourceText: "局域网",
      disconnectedLabel: "未连接",
      connected: true,
    }),
    { primary: "you@example.com", secondary: "局域网", secondaryIsStatus: true },
  );
  assert.deepEqual(
    connectionChromeIdentity({
      email: null,
      deviceLabel: "macos",
      sourceText: "本机",
      disconnectedLabel: "未连接",
      connected: true,
    }),
    { primary: "macos", secondary: "本机", secondaryIsStatus: true },
  );
  assert.deepEqual(
    connectionChromeIdentity({
      email: null,
      deviceLabel: null,
      sourceText: "本机",
      unsignedLabel: "未登录",
      disconnectedLabel: "未连接",
      connected: true,
    }),
    { primary: "未登录", secondary: "本机", secondaryIsStatus: true },
  );
  assert.deepEqual(
    connectionChromeIdentity({
      email: null,
      sourceText: "本机",
      unsignedLabel: "未登录",
      disconnectedLabel: "未连接",
      connected: false,
    }),
    { primary: "未登录", secondary: "本机", secondaryIsStatus: true },
  );
  assert.deepEqual(
    connectionChromeIdentity({
      email: null,
      unsignedLabel: "未登录",
      disconnectedLabel: "未连接",
      connected: false,
    }),
    { primary: "未登录", secondary: "未连接", secondaryIsStatus: true },
  );
  assert.equal(connectionSourceCopy(null), null);
  assert.deepEqual(connectionSourceCopy({ source: "sidecar", local: true }), {
    zh: "本机",
    en: "Local",
  });
  assert.deepEqual(connectionSourceCopy({ source: "lan", local: false }), {
    zh: "局域网",
    en: "LAN",
  });
  assert.deepEqual(connectionSourceCopy({ source: "relay", local: false }), {
    zh: "中继",
    en: "Relay",
  });
  assert.deepEqual(connectionSourceCopy({ source: "manual", local: false }), {
    zh: "直连",
    en: "Direct",
  });
  assert.deepEqual(connectionSourceCopy({ source: undefined, local: true }), {
    zh: "本机",
    en: "Local",
  });
  assert.deepEqual(connectionSourceCopy({ source: undefined, local: false }), {
    zh: "远程",
    en: "Remote",
  });
});

test("claimedKeyIsRelayReady is true only for a trusted ready relay endpoint", () => {
  assert.equal(
    claimedKeyIsRelayReady({
      relay_endpoint: "https://chat-nodes.example.com/n/xgrass-a",
      relay_status: "ready",
    }),
    true,
  );
  assert.equal(
    claimedKeyIsRelayReady({
      relay_endpoint: "https://chat-nodes.example.com/n/xgrass-a",
      relay_status: null,
    }),
    true,
  );
  for (const status of ["disabled", "connecting", "offline", "revoked", "unsupported"]) {
    assert.equal(
      claimedKeyIsRelayReady({
        relay_endpoint: "https://chat-nodes.example.com/n/xgrass-a",
        relay_status: status,
      }),
      false,
      status,
    );
  }
  assert.equal(
    claimedKeyIsRelayReady({
      relay_endpoint: "https://evil.example.com",
      relay_status: "ready",
    }),
    false,
  );
  assert.equal(
    claimedKeyIsRelayReady({
      relay_endpoint: "http://chat-nodes.example.com/n/xgrass-a",
      relay_status: "ready",
    }),
    false,
  );
  assert.equal(claimedKeyIsRelayReady({ relay_endpoint: null, relay_status: "ready" }), false);
  assert.equal(claimedKeyIsRelayReady({ relay_endpoint: null, relay_status: "offline" }), false);
});

test("account device rows dedupe by full harness id and keep distinct devices", () => {
  const officeKeys = [
    {
      id: "key_default",
      harness_id: "h_office_abcdef",
      harness_name: "Office",
      name: "Default",
      relay_endpoint: null,
      relay_status: "offline",
      added_at: "2026-02-01T00:00:00Z",
    },
    {
      id: "key_test",
      harness_id: "h_office_abcdef",
      harness_name: "Office",
      name: "test",
      relay_endpoint: "https://chat-nodes.example.com/n/xgrass-office",
      relay_status: "ready",
      added_at: "2026-02-01T00:00:00Z",
    },
  ];
  const deduped = dedupeAccountKeys(officeKeys);
  assert.equal(deduped.length, 1);
  assert.equal(deduped[0].id, "key_test");
  // Raw key management rows remain separate; only the device view dedupes.
  assert.equal(officeKeys.length, 2);
  assert.equal(deviceDisplayName(deduped[0], deduped), "Office");

  // Same display name but strictly different full IDs both stay, with suffixes.
  const distinct = dedupeAccountKeys([
    {
      id: "a",
      harness_id: "h_prefix_a_123456",
      harness_name: "Office",
      name: "Default",
      relay_status: "offline",
    },
    {
      id: "b",
      harness_id: "h_prefix_b_123456",
      harness_name: "Office",
      name: "Default",
      relay_status: "offline",
    },
  ]);
  assert.equal(distinct.length, 2);
  assert.deepEqual(
    distinct.map((key) => deviceDisplayName(key, distinct)).sort(),
    ["Office · 123456", "Office · 123456"],
  );
  const distinctTails = dedupeAccountKeys([
    { id: "a", harness_id: "h_a_111111", harness_name: "Office" },
    { id: "b", harness_id: "h_b_222222", harness_name: "Office" },
  ]);
  assert.deepEqual(
    distinctTails.map((key) => deviceDisplayName(key, distinctTails)).sort(),
    ["Office · 111111", "Office · 222222"],
  );
});

test("account device order groups connectable first and sorts newest added_at", () => {
  const ready = (id: string, added_at?: string) => ({
    harness_id: id,
    added_at,
    relay_endpoint: "https://chat-nodes.example.com/n/xgrass-node",
    relay_status: "ready",
  });
  const offline = (id: string, added_at?: string) => ({
    harness_id: id,
    added_at,
    relay_endpoint: null,
    relay_status: "offline",
  });
  const keys = [
    offline("h_offline_new", "2026-03-01T00:00:00Z"),
    // Old connectable device must stay ahead of a newer offline one.
    ready("h_ready_old", "2026-01-01T00:00:00Z"),
    ready("h_ready_new", "2026-03-15T00:00:00Z"),
    offline("h_offline_old", "2025-12-01T00:00:00Z"),
    offline("h_offline_none"),
    ready("h_tie_b", "2026-02-01T00:00:00Z"),
    ready("h_tie_a", "2026-02-01T00:00:00Z"),
    ready("h_ready_none"),
  ];
  const expected = [
    "h_ready_new",
    "h_tie_a",
    "h_tie_b",
    "h_ready_old",
    "h_ready_none",
    "h_offline_new",
    "h_offline_old",
    "h_offline_none",
  ];
  const original = keys.map((key) => key.harness_id);
  assert.deepEqual(orderAccountKeys(keys).map((key) => key.harness_id), expected);
  // Only the display copy is sorted; raw refresh order stays untouched.
  assert.deepEqual(keys.map((key) => key.harness_id), original);
  const refreshed = [...keys].reverse();
  assert.deepEqual(orderAccountKeys(refreshed).map((key) => key.harness_id), expected);
});

test("account connectability uses relay readiness plus desktop local/LAN reach", () => {
  const readyKey = {
    harness_id: "h_ready",
    relay_endpoint: "https://chat-nodes.example.com/n/xgrass-node",
    relay_status: "ready",
  };
  const offlineKey = { harness_id: "h_other", relay_endpoint: null, relay_status: "offline" };
  assert.equal(accountKeyIsConnectable(readyKey), true);
  assert.equal(accountKeyIsConnectable(offlineKey), false);
  // Web has no sidecar/LAN fallback even for local rows.
  assert.equal(
    accountKeyIsConnectable(offlineKey, {
      isTauri: false,
      localHarnessId: "h_other",
      sidecarReady: true,
    }),
    false,
  );
  assert.equal(
    accountKeyIsConnectable(offlineKey, {
      isTauri: true,
      localHarnessId: "h_other",
      sidecarReady: true,
    }),
    true,
  );
  assert.equal(
    accountKeyIsConnectable(offlineKey, {
      isTauri: true,
      localHarnessId: "h_different",
      sidecarReady: true,
      lanHarnessIds: ["h_other"],
    }),
    true,
  );
});

test("candidate planning prefers own sidecar, then verified LAN, then trusted relay on Tauri", () => {
  const selected = {
    id: "h_local",
    name: "Desk",
    relayEndpoint: "https://chat-nodes.example.com/n/xgrass-node",
    localHint: true,
  };
  const tauri = planCandidates({
    shell: "tauri",
    selectedNode: selected,
    sidecar: { harnessId: "h_local", origin: "http://127.0.0.1:4000" },
    lanCandidates: [
      { kind: "lan", origin: "https://lan1.local:4000", verified: true },
      { kind: "lan", origin: "https://fake.local:4000", verified: false },
      { kind: "lan", origin: "https://lan1.local:4000", verified: true },
    ],
  });
  assert.deepEqual(
    tauri.map((candidate) => [candidate.kind, candidate.origin]),
    [
      ["sidecar", "http://127.0.0.1:4000"],
      ["lan", "https://lan1.local:4000"],
      ["relay", "https://chat-nodes.example.com/n/xgrass-node"],
    ],
  );

  // A sidecar for another node is never used for the selected node.
  const remote = planCandidates({
    shell: "tauri",
    selectedNode: { ...selected, id: "h_other", localHint: false },
    sidecar: { harnessId: "h_local", origin: "http://127.0.0.1:4000" },
    lanCandidates: [{ kind: "lan", origin: "https://lan1.local:4000", verified: true }],
  });
  assert.deepEqual(
    remote.map((candidate) => candidate.kind),
    ["lan", "relay"],
  );

  // Untrusted LAN candidates are never sent credentials.
  assert.deepEqual(
    planCandidates({
      shell: "tauri",
      selectedNode: { ...selected, relayEndpoint: null },
      sidecar: null,
      lanCandidates: [{ kind: "lan", origin: "https://unverified.local", verified: false }],
    }),
    [],
  );

  // Web never scans LAN or touches a desktop sidecar; manual overrides FRP.
  const web = planCandidates({
    shell: "web",
    selectedNode: selected,
    sidecar: { harnessId: "h_local", origin: "http://127.0.0.1:4000" },
    lanCandidates: [{ kind: "lan", origin: "https://lan1.local:4000", verified: true }],
  });
  assert.deepEqual(
    web.map((candidate) => [candidate.kind, candidate.origin]),
    [["relay", "https://chat-nodes.example.com/n/xgrass-node"]],
  );
  // Untrusted relay origins and wrong paths are ignored for Web too.
  assert.deepEqual(
    planCandidates({
      shell: "web",
      selectedNode: { ...selected, relayEndpoint: "https://evil.example.com" },
      sidecar: null,
      lanCandidates: [],
    }),
    [],
  );
  assert.deepEqual(
    planCandidates({
      shell: "web",
      selectedNode: { ...selected, relayEndpoint: "http://chat-nodes.example.com/n/xgrass-node" },
      sidecar: null,
      lanCandidates: [],
    }),
    [],
  );
  const manual = planCandidates({
    shell: "web",
    selectedNode: selected,
    sidecar: null,
    lanCandidates: [],
    manualOrigin: "https://manual.example.com",
  });
  assert.deepEqual(
    manual.map((candidate) => [candidate.kind, candidate.origin]),
    [["manual", "https://manual.example.com"]],
  );
  // Invalid endpoint is ignored instead of guessed.
  assert.deepEqual(
    planCandidates({
      shell: "web",
      selectedNode: { ...selected, relayEndpoint: "node.example.com" },
      sidecar: null,
      lanCandidates: [],
    }),
    [],
  );
});

test("capabilities hide desktop/local-only actions for web and remote Tauri nodes", () => {
  const remote: NodeConnection = {
    id: "h_remote",
    label: "Remote",
    origin: "https://chat-nodes.example.com/n/xgrass-node",
    token: "xg_test",
    tokenKind: "api",
    protocolVersion: 1,
    capabilities: {
      apps: true,
      apps_remote: true,
      pty: true,
      browser: true,
      cua: false,
    },
    local: false,
    shell: "tauri",
    manageToken: "manage_should_not_enable_remote",
  };
  const web = deriveCapabilities("web", remote);
  assert.equal(web.windowControls, false);
  assert.equal(web.autostart, false);
  assert.equal(web.screenshotHotkey, false);
  assert.equal(web.nativeDictation, false);
  assert.equal(web.scanLan, false);
  assert.equal(web.sidecar, false);
  assert.equal(web.openLocalPath, false);
  assert.equal(web.openExternalUrl, false);
  assert.equal(web.revealLocalPath, false);
  assert.equal(web.canManageKeys, false);
  assert.equal(web.apps, true);
  assert.equal(web.cua, false);

  const remoteTauri = deriveCapabilities("tauri", remote);
  assert.equal(remoteTauri.windowControls, true);
  assert.equal(remoteTauri.screenshotHotkey, true);
  assert.equal(remoteTauri.nativeDictation, true);
  assert.equal(remoteTauri.scanLan, true);
  // A remote node's paths are never handed to the local shell.
  assert.equal(remoteTauri.openLocalPath, false);
  assert.equal(remoteTauri.revealLocalPath, false);
  assert.equal(remoteTauri.canManageKeys, false);
  assert.equal(remoteTauri.browser, true);

  const local: NodeConnection = {
    ...remote,
    id: "h_local",
    origin: "http://127.0.0.1:4000",
    local: true,
    manageToken: "manage_local",
  };
  const localTauri = deriveCapabilities("tauri", local);
  assert.equal(localTauri.openLocalPath, true);
  assert.equal(localTauri.openExternalUrl, true);
  assert.equal(localTauri.revealLocalPath, true);
  assert.equal(localTauri.canManageKeys, true);
  assert.equal(managementTokenForActive(), null, "no module-level connection set");

  // No node selected: apps/node config are disabled but shell features remain.
  const offline = deriveCapabilities("tauri", null);
  assert.equal(offline.apps, false);
  assert.equal(offline.nodeConfig, false);
  assert.equal(offline.scanLan, true);
});

test("LAN keys are remembered by harness_id, survive origin changes and are forgotten on 401", () => {
  const initial: SavedLanNode[] = [];
  const remembered = upsertLanNode(initial, {
    harnessId: "h_lan",
    name: "Living room",
    origin: "https://xgrass-abc.local:4000",
    token: "xg_first",
  });
  assert.equal(remembered.length, 1);
  assert.equal(typeof remembered[0].addedAt, "string");
  assert.equal(Number.isFinite(Date.parse(remembered[0].addedAt ?? "")), true);
  const originalAddedAt = remembered[0].addedAt;
  assert.deepEqual({ ...findLanNode(remembered, "h_lan"), addedAt: undefined }, {
    harnessId: "h_lan",
    name: "Living room",
    origin: "https://xgrass-abc.local:4000",
    token: "xg_first",
    addedAt: undefined,
  });

  // The node restarts on a new port: same harness_id updates origin instead of
  // adding a second entry, keeping the remembered key and original addedAt.
  const moved = upsertLanNode(remembered, {
    harnessId: "h_lan",
    name: "Living room",
    origin: "https://xgrass-abc.local:4123",
    token: "xg_first",
  });
  assert.equal(moved.length, 1);
  assert.equal(moved[0].origin, "https://xgrass-abc.local:4123");
  assert.equal(moved[0].token, "xg_first");
  assert.equal(moved[0].addedAt, originalAddedAt);

  // A successful key change replaces the token for the same node, keeping addedAt.
  const rotated = upsertLanNode(moved, {
    harnessId: "h_lan",
    name: "Living room",
    origin: "https://xgrass-abc.local:4123",
    token: "xg_second",
  });
  assert.equal(rotated.length, 1);
  assert.equal(rotated[0].token, "xg_second");
  assert.equal(rotated[0].addedAt, originalAddedAt);

  // Another node with a different id is kept separately even on another origin.
  const both = upsertLanNode(rotated, {
    harnessId: "h_other",
    name: "Studio",
    origin: "https://xgrass-def.local:4000",
    token: "xg_other",
  });
  assert.equal(both.length, 2);

  // A 401 forgets only the matching harness_id (not other LAN nodes).
  const forgotten = forgetLanNode(both, "h_lan");
  assert.deepEqual(forgotten.map((node) => node.harnessId), ["h_other"]);
  assert.equal(forgetLanNode(forgotten, "h_other").length, 0);

  // Persisted payload shapes round-trip and reject malformed entries.
  const parsed = parseLanNodes(
    JSON.stringify([
      ...both,
      { harness_id: "h_legacy", name: "", origin: "https://x.local:1", token: "xg_legacy" },
      { harnessId: "bad", origin: "https://x.local:1", token: "" },
      {
        harnessId: "h_old_with_time",
        name: "Old",
        origin: "https://y.local:1",
        token: "xg_old",
        addedAt: "2025-05-06T07:08:09Z",
      },
    ]),
  );
  assert.equal(parsed.length, 4);
  assert.equal(findLanNode(parsed, "h_legacy")?.name, "https://x.local:1");
  assert.equal(findLanNode(parsed, "h_legacy")?.addedAt, undefined);
  assert.equal(findLanNode(parsed, "h_old_with_time")?.addedAt, "2025-05-06T07:08:09Z");
  assert.deepEqual(parseLanNodes("not json"), []);

  // Pinned per-origin certificates are independent from keys.
  const trusted = withLanTrusted(
    parseLanTrusted(JSON.stringify({ "https://xgrass-abc.local:4000": "PEM-1" })),
    "https://xgrass-abc.local:4123",
    "PEM-2",
  );
  assert.deepEqual(parseLanTrusted(JSON.stringify(trusted)), {
    "https://xgrass-abc.local:4000": "PEM-1",
    "https://xgrass-abc.local:4123": "PEM-2",
  });
  assert.deepEqual(parseLanTrusted("broken"), {});
});

test("LAN scan merge refreshes origins, tolerates one miss and keeps preserved rows", () => {
  const round1 = mergeLanScan(
    [],
    [
      { id: "h_a", name: "A", version: "1", origin: "https://a.local:4000" },
      { id: "h_b", name: "B", version: "1", origin: "https://b.local:4000" },
    ],
  );
  assert.deepEqual(round1.map((row) => row.id), ["h_a", "h_b"]);

  // One missed round keeps rows; existing origin/name updates are applied.
  const round2 = mergeLanScan(round1, [
    { id: "h_a", name: "A2", version: "2", origin: "https://a.local:4123" },
  ]);
  assert.equal(round2.length, 2);
  assert.equal(round2[0].origin, "https://a.local:4123");
  assert.equal(round2[0].name, "A2");
  assert.equal(round2[0].misses, 0);
  assert.equal(round2[1].misses, 1);

  // Second consecutive miss drops the row, unless it is preserved.
  const round3 = mergeLanScan(round2, [
    { id: "h_a", name: "A2", version: "2", origin: "https://a.local:4123" },
  ]);
  assert.deepEqual(round3.map((row) => row.id), ["h_a"]);
  const preserved = mergeLanScan(round2, [], { preserveIds: ["h_b"] });
  assert.deepEqual(preserved.map((row) => row.id).sort(), ["h_a", "h_b"]);
  assert.equal(preserved.find((row) => row.id === "h_b")?.misses, 2);
});

test("LAN group keeps the connected node and saved nodes when mDNS is empty", () => {
  const connection: NodeConnection = {
    id: "h_lan",
    label: "Xgrass Node",
    origin: "https://192.168.1.2:3443",
    token: "xg_remembered",
    tokenKind: "api",
    protocolVersion: 1,
    capabilities: {},
    local: false,
    shell: "tauri",
    manageToken: null,
    source: "lan",
  };
  assert.equal(lanCandidateFromConnection(connection)?.id, "h_lan");
  assert.equal(lanCandidateFromConnection({ ...connection, source: "sidecar" }), null);

  const rows = visibleLanRows({
    candidates: [],
    connection,
    saved: [
      {
        harnessId: "h_lan",
        name: "Xgrass Node",
        origin: "https://192.168.1.2:3443",
        token: "xg_remembered",
      },
      {
        harnessId: "h_other",
        name: "Other",
        origin: "https://192.168.1.9:3443",
        token: "xg_other",
      },
    ],
  });
  assert.deepEqual(
    rows.map((row) => row.id),
    ["h_lan", "h_other"],
  );
  assert.equal(rows[0].origin, "https://192.168.1.2:3443");
});

test("LAN group orders discovered/connected rows first and preserves saved addedAt", () => {
  const connection: NodeConnection = {
    id: "h_connected",
    label: "Connected",
    origin: "https://192.168.1.2:3443",
    token: "xg_connected",
    tokenKind: "api",
    protocolVersion: 1,
    capabilities: {},
    local: false,
    shell: "tauri",
    manageToken: null,
    source: "lan",
  };
  const saved: SavedLanNode[] = [
    {
      harnessId: "h_fresh_old",
      name: "Fresh old",
      origin: "https://192.168.1.3:3443",
      token: "xg_1",
      addedAt: "2026-01-01T00:00:00Z",
    },
    {
      harnessId: "h_fresh_new",
      name: "Fresh new",
      origin: "https://192.168.1.4:3443",
      token: "xg_2",
      addedAt: "2026-03-01T00:00:00Z",
    },
    {
      harnessId: "h_connected",
      name: "Connected",
      origin: "https://192.168.1.2:3443",
      token: "xg_connected",
      addedAt: "2026-02-01T00:00:00Z",
    },
    {
      harnessId: "h_online_missing_time",
      name: "Online missing time",
      origin: "https://192.168.1.5:3443",
      token: "xg_3",
    },
    {
      harnessId: "h_stale",
      name: "Stale",
      origin: "https://192.168.1.6:3443",
      token: "xg_4",
      addedAt: "2026-04-01T00:00:00Z",
    },
    {
      harnessId: "h_saved_offline",
      name: "Saved offline",
      origin: "https://192.168.1.7:3443",
      token: "xg_5",
      addedAt: "2026-05-01T00:00:00Z",
    },
    {
      harnessId: "h_legacy_offline",
      name: "Legacy",
      origin: "https://192.168.1.8:3443",
      token: "xg_6",
    },
  ];
  const rows = visibleLanRows({
    candidates: [
      { id: "h_fresh_old", name: "Fresh old", version: "1", origin: "https://192.168.1.3:3443", misses: 0 },
      { id: "h_fresh_new", name: "Fresh new", version: "1", origin: "https://192.168.1.4:3443", misses: 0 },
      { id: "h_online_missing_time", name: "Online missing time", version: "1", origin: "https://192.168.1.5:3443", misses: 0 },
      { id: "h_stale", name: "Stale", version: "1", origin: "https://192.168.1.6:3443", misses: 1 },
    ],
    connection,
    saved,
  });
  assert.deepEqual(
    rows.map((row) => row.id),
    [
      "h_fresh_new",
      "h_connected",
      "h_fresh_old",
      "h_online_missing_time",
      "h_saved_offline",
      "h_stale",
      "h_legacy_offline",
    ],
  );
  assert.equal(rows.find((row) => row.id === "h_fresh_new")?.addedAt, "2026-03-01T00:00:00Z");
  assert.equal(rows.find((row) => row.id === "h_legacy_offline")?.addedAt, undefined);
});

test("re-applying the same connection identity keeps the generation", () => {
  const first: NodeConnection = {
    id: "h_local",
    label: "这台电脑",
    origin: "http://127.0.0.1:4000",
    token: "xg_same",
    tokenKind: "api",
    protocolVersion: 1,
    capabilities: { apps: true },
    local: true,
    shell: "web",
    manageToken: null,
    source: "sidecar",
  };
  const initial = setNodeConnection(first, "connect");
  assert.equal(getConnectionGeneration(), initial.generation);

  // Same identity with refreshed surface fields must not cancel in-flight work.
  const refreshed = setNodeConnection(
    { ...first, label: "这台电脑（新）", manageToken: "manage_new", capabilities: { apps: false } },
    "connect",
  );
  assert.equal(refreshed.generation, initial.generation);
  assert.equal(getConnectionGeneration(), initial.generation);
  assert.equal(refreshed.connection?.label, "这台电脑（新）");
  assert.equal(refreshed.connection?.manageToken, "manage_new");
  assert.equal(connectionIdentityEqual(first, refreshed.connection), true);

  // A different token, origin, id or kind is a real switch and bumps.
  const switched = setNodeConnection({ ...first, token: "xg_other" }, "connect");
  assert.equal(switched.generation, initial.generation + 1);
  assert.equal(getConnectionGeneration(), switched.generation);
  assert.equal(connectionIdentityEqual(first, switched.connection), false);

  setNodeConnection(null, "disconnect");
});

test("Server group hides this computer even when it is the only claimed device", () => {
  const keys = [
    { harness_id: "h_local", name: "这台电脑" },
    { harness_id: "h_local", name: "duplicate" },
    { harness_id: "", name: "missing" },
    { harness_id: "h_office", name: "办公室" },
  ];
  const onlyLocal = visibleServerRows(keys.slice(0, 3), ["h_local", ""]);
  assert.deepEqual(onlyLocal, []);
  const rows = visibleServerRows(keys, ["h_local", ""]);
  assert.deepEqual(
    rows.map((row) => ({ id: row.key.harness_id, name: row.key.name })),
    [{ id: "h_office", name: "办公室" }],
  );
});

test("account restore chooses local first, honors last device, and never swaps away from missing authorization", () => {
  const keys = [
    { harness_id: "h_other" },
    { harness_id: "h_local" },
  ];
  assert.deepEqual(
    planAccountDeviceSelection({ keys, lastDeviceId: null, localHarnessId: "h_local", isDesktop: true }),
    { kind: "connect", harnessId: "h_local", source: "local" },
  );
  assert.deepEqual(
    planAccountDeviceSelection({ keys, lastDeviceId: "h_other", localHarnessId: "h_local", isDesktop: true }),
    { kind: "connect", harnessId: "h_other", source: "history" },
  );
  // History authorization disappeared: even with one remaining device, ask
  // the user instead of silently switching.
  const single = [{ harness_id: "h_other" }];
  assert.deepEqual(
    planAccountDeviceSelection({ keys: single, lastDeviceId: "h_gone", localHarnessId: "h_local", isDesktop: true }),
    { kind: "choose", reason: "history-missing", targetHarnessId: "h_gone" },
  );
  // First-time unregistered local computer may enroll once.
  assert.deepEqual(
    planAccountDeviceSelection({
      keys: [{ harness_id: "h_remote" }],
      lastDeviceId: null,
      localHarnessId: "h_local",
      localEnrolled: false,
      canManageLocal: true,
      isDesktop: true,
    }),
    { kind: "enroll-local", harnessId: "h_local" },
  );
  // Already enrolled local computer without a matching key never enrolls again.
  assert.deepEqual(
    planAccountDeviceSelection({
      keys: [{ harness_id: "h_remote" }],
      lastDeviceId: null,
      localHarnessId: "h_local",
      localEnrolled: true,
      canManageLocal: true,
      isDesktop: true,
    }),
    { kind: "choose", reason: "no-local-match", targetHarnessId: "h_local" },
  );
  assert.deepEqual(
    planAccountDeviceSelection({ keys: [], lastDeviceId: null, localHarnessId: null, isDesktop: true }),
    { kind: "no-device" },
  );
});

test("only verified API credentials allow chat; bootstrap is management-only", () => {
  const base: NodeConnection = {
    id: "h_local",
    label: "这台电脑",
    origin: "http://127.0.0.1:3000",
    token: "xgb_boot",
    tokenKind: "bootstrap",
    protocolVersion: 1,
    capabilities: {},
    local: true,
    shell: "tauri",
    manageToken: "xgb_boot",
  };
  assert.equal(connectionAllowsChat(base), false);
  assert.equal(connectionAllowsChat({ ...base, token: null }), false);
  assert.equal(connectionAllowsChat({ ...base, tokenKind: "api", token: "xg_key" }), true);
  assert.equal(connectionAllowsChat({ ...base, tokenKind: "open", token: null }), true);
  assert.equal(connectionAllowsChat(null), false);
});

test("LAN list scanner scans immediately, every 30s, manually without overlap, and stops cleanly", async () => {
  const timers = new Map<number, () => void>();
  let nextId = 1;
  let intervals: number[] = [];
  const runs: Array<{ active: () => boolean; resolve: () => void }> = [];
  const scanner = startLanListScanner({
    intervalMs: 30_000,
    schedule: (task, ms) => {
      intervals.push(ms);
      const id = nextId++;
      timers.set(id, task);
      return id;
    },
    cancel: (handle) => {
      timers.delete(handle as number);
    },
    run: (isActive) =>
      new Promise<void>((resolve) => {
        runs.push({ active: isActive, resolve });
      }),
  });
  // Immediate scan at t=0; interval is 30s.
  assert.deepEqual(intervals, [30_000]);
  assert.equal(runs.length, 1);
  assert.equal(scanner.isScanning(), true);
  // Manual refresh and a 30s tick while a scan is in flight do not overlap.
  scanner.refresh();
  timers.forEach((task) => task());
  assert.equal(runs.length, 1);
  runs[0].resolve();
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(scanner.isScanning(), false);
  // 30s tick starts the next round.
  timers.forEach((task) => task());
  assert.equal(runs.length, 2);
  // Manual refresh after completion starts immediately without waiting.
  runs[1].resolve();
  await Promise.resolve();
  await Promise.resolve();
  scanner.refresh();
  assert.equal(runs.length, 3);
  assert.equal(runs[2].active(), true);
  // Leaving the list clears the timer and invalidates late results.
  scanner.stop();
  assert.equal(runs[2].active(), false);
  assert.equal(timers.size, 0);
  // A stale interval callback cannot start another scan after stop.
  scanner.refresh();
  assert.equal(runs.length, 3);
});

test("403 copy distinguishes origin, LAN certificate pin, missing client install and generic permission", () => {
  const forbiddenOrigin = new HarnessError("request origin is not allowed by this node", {
    status: 403,
    code: "forbidden_origin",
  });
  assert.match(describeConnectError(forbiddenOrigin), /Origin/);
  assert.match(describeConnectError(forbiddenOrigin), /不被节点或中继允许/);
  assert.doesNotMatch(describeConnectError(forbiddenOrigin), /权限不足/);

  const pinMiss = new HarnessError("LAN origin is not pinned", {
    status: 403,
    code: "http_403",
  });
  assert.match(describeConnectError(pinMiss), /证书未信任/);
  assert.doesNotMatch(describeConnectError(pinMiss), /权限不足/);

  const remoteDenied = new HarnessError(
    "trusted client installation is required before issuing relay access",
    { status: 403, code: "remote_denied" },
  );
  assert.match(describeConnectError(remoteDenied), /重新登录/);
  assert.match(describeConnectError(remoteDenied), /客户端安装/);
  assert.doesNotMatch(describeConnectError(remoteDenied), /权限不足/);

  const policyDenied = new HarnessError("remote access is not allowed for this account", {
    status: 403,
    code: "remote_denied",
  });
  assert.match(describeConnectError(policyDenied), /未被允许远程访问/);
  assert.doesNotMatch(describeConnectError(policyDenied), /重新登录/);

  const missingClientId = new HarnessError("session has no client_id", {
    status: 403,
    code: "forbidden",
  });
  assert.match(describeConnectError(missingClientId), /重新登录/);
  assert.match(describeConnectError(missingClientId), /客户端安装/);

  const generic = new HarnessError("this credential cannot be used for chat or node data", {
    status: 403,
    code: "forbidden",
  });
  assert.match(describeConnectError(generic), /权限不足/);
});

test("LAN relay fallback allows pin/origin/TLS/network 403s but not 401 or credential-type 403", () => {
  assert.equal(
    isLanRelayFallbackError(
      new HarnessError("LAN origin is not pinned", { status: 403, code: "http_403" }),
    ),
    true,
  );
  assert.equal(
    isLanRelayFallbackError(
      new HarnessError("request origin is not allowed", {
        status: 403,
        code: "forbidden_origin",
      }),
    ),
    true,
  );
  assert.equal(
    isLanRelayFallbackError(new HarnessError("tls", { code: "tls_certificate" })),
    true,
  );
  assert.equal(
    isLanRelayFallbackError(
      new HarnessError("offline", { code: "network_error", network: true }),
    ),
    true,
  );
  assert.equal(
    isLanRelayFallbackError(
      new HarnessError("missing or invalid node API key", {
        status: 401,
        code: "unauthorized",
      }),
    ),
    false,
  );
  assert.equal(
    isLanRelayFallbackError(
      new HarnessError("this credential cannot be used for chat or node data", {
        status: 403,
        code: "forbidden",
      }),
    ),
    false,
  );
  assert.equal(
    isLanRelayFallbackError(
      new HarnessError("remote access is not allowed", {
        status: 403,
        code: "remote_denied",
      }),
    ),
    false,
  );
});

test("relay Failed to fetch is described as a public-host reachability problem", () => {
  const fetchError = new HarnessError("无法连接到节点：Failed to fetch", {
    code: "network_error",
    network: true,
  });
  assert.match(describeConnectError(fetchError), /公网域名未解析|证书未签发|跨域/);
  assert.doesNotMatch(describeConnectError(fetchError), /TLS 证书不受信任/);
  const other = new HarnessError("无法连接到节点：ECONNREFUSED", {
    code: "network_error",
    network: true,
  });
  assert.match(describeConnectError(other), /地址不可达或网络被拦截/);
});

import test from "node:test";
import assert from "node:assert/strict";
import {
  connectionIdentityEqual,
  deriveCapabilities,
  getConnectionGeneration,
  isLoopbackOrigin,
  managementTokenForActive,
  normalizeNodeOrigin,
  planCandidates,
  setNodeConnection,
  type NodeConnection,
} from "./connection.ts";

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

test("candidate planning prefers own sidecar, then verified LAN, then FRP on Tauri", () => {
  const selected = {
    id: "h_local",
    name: "Desk",
    frpEndpoint: "https://node.example.com",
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
      ["frp", "https://node.example.com"],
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
    ["lan", "frp"],
  );

  // Untrusted LAN candidates are never sent credentials.
  assert.deepEqual(
    planCandidates({
      shell: "tauri",
      selectedNode: { ...selected, frpEndpoint: null },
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
    [["frp", "https://node.example.com"]],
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
      selectedNode: { ...selected, frpEndpoint: "node.example.com" },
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
    origin: "https://node.example.com",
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
  assert.equal(web.scanLan, false);
  assert.equal(web.sidecar, false);
  assert.equal(web.openLocalPath, false);
  assert.equal(web.revealLocalPath, false);
  assert.equal(web.canManageKeys, false);
  assert.equal(web.apps, true);
  assert.equal(web.cua, false);

  const remoteTauri = deriveCapabilities("tauri", remote);
  assert.equal(remoteTauri.windowControls, true);
  assert.equal(remoteTauri.screenshotHotkey, true);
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
  assert.equal(localTauri.revealLocalPath, true);
  assert.equal(localTauri.canManageKeys, true);
  assert.equal(managementTokenForActive(), null, "no module-level connection set");

  // No node selected: apps/node config are disabled but shell features remain.
  const offline = deriveCapabilities("tauri", null);
  assert.equal(offline.apps, false);
  assert.equal(offline.nodeConfig, false);
  assert.equal(offline.scanLan, true);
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

import test from "node:test";
import assert from "node:assert/strict";
import { nodeLanSummary, nodeLanSummaryLabel } from "./nodeLan.ts";
import { connectionLayerState } from "./connectionLayer.ts";

const baseLan = {
  enabled: false,
  listening: false,
  port: null,
  error: null,
  managed_by_cli: false,
  tls_ready: true,
};

test("LAN summary reflects off, listening, missing TLS and CLI-managed states", () => {
  assert.equal(nodeLanSummary(null), "unavailable");
  assert.equal(nodeLanSummary(baseLan), "off");
  assert.equal(nodeLanSummaryLabel("off", true), "未开启");
  assert.equal(
    nodeLanSummary({ ...baseLan, enabled: true, listening: true, port: 3443 }),
    "listening",
  );
  assert.equal(nodeLanSummaryLabel("listening", true), "已在局域网可发现");
  assert.equal(
    nodeLanSummary({ ...baseLan, tls_ready: false }),
    "tls_missing",
  );
  assert.equal(nodeLanSummaryLabel("tls_missing", true), "缺少证书无法开启");
  assert.equal(
    nodeLanSummary({ ...baseLan, enabled: true, listening: true, managed_by_cli: true }),
    "managed_by_cli",
  );
  assert.equal(nodeLanSummaryLabel("managed_by_cli", true), "启动参数管理中");
});

test("logout or disconnect leaves only the full-screen login gate, no overlay", () => {
  // Connected with overlay open behaves as before.
  assert.deepEqual(connectionLayerState(true, true), {
    connectionsOpen: true,
    gate: false,
    overlay: true,
  });
  // After logout/disconnect the previous overlay flag is cleared and only
  // the blocking gate remains.
  assert.deepEqual(connectionLayerState(false, true), {
    connectionsOpen: false,
    gate: true,
    overlay: false,
  });
  assert.deepEqual(connectionLayerState(false, false), {
    connectionsOpen: false,
    gate: true,
    overlay: false,
  });
});

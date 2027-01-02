import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { mkdtemp, readFile, rm, utimes, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { canReuseStagedSidecar, stageSidecar } from "./prepare-sidecar.mjs";

const root = join(import.meta.dirname, "..");
const read = (path) => readFileSync(join(root, path), "utf8");

test("reuse-existing skips a staged sidecar older than harness sources", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "xgrass-reuse-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const dest = join(dir, "sidecar.exe");
  const source = join(dir, "chat.rs");
  await writeFile(dest, "old-bin");
  await utimes(dest, 1_000_000_000, 1_000_000_000);
  await writeFile(source, "fn persist() {}");
  await utimes(source, 1_000_000_100, 1_000_000_100);
  assert.equal(
    await canReuseStagedSidecar(dest, { reuseExisting: true, sourceRoots: [source] }),
    false,
  );
  await utimes(dest, 1_000_000_200, 1_000_000_200);
  assert.equal(
    await canReuseStagedSidecar(dest, { reuseExisting: true, sourceRoots: [source] }),
    true,
  );
  assert.equal(await canReuseStagedSidecar(dest, { reuseExisting: false, sourceRoots: [source] }), false);
});

test("only unchanged Windows debug sidecars skip copying", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "xgrass-stage-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const built = join(dir, "built.exe");
  const dest = join(dir, "staged.exe");
  await writeFile(built, "first");
  await utimes(built, 1000000000, 1000000000);
  assert.equal(await stageSidecar(built, dest, "debug"), true);
  assert.equal(await stageSidecar(built, dest, "debug"), process.platform !== "win32");
  assert.equal(await stageSidecar(built, dest, "release"), true);

  await writeFile(built, "other");
  await utimes(built, 1000000002, 1000000002);
  assert.equal(await stageSidecar(built, dest, "debug"), true);
  assert.equal(await readFile(dest, "utf8"), "other");
  await writeFile(dest, "shorter file");
  await utimes(dest, 1000000002, 1000000002);
  assert.equal(await stageSidecar(built, dest, "debug"), true);
  assert.equal(await readFile(dest, "utf8"), "other");
});

test("packaging config and build scripts contain no FRP download/distribution chain", () => {
  const tauri = JSON.parse(read("src-tauri/tauri.conf.json"));
  assert.deepEqual(tauri.bundle.externalBin, ["binaries/xgrass-harness"]);
  assert.equal(existsSync(join(root, "scripts/fetch-cua-driver.mjs")), false);
  assert.ok(!/cua-driver-rs|cua-driver mcp/i.test(read("THIRD_PARTY_NOTICES.md")));
  const prepare = read("scripts/prepare-sidecar.mjs");
  assert.ok(prepare.includes("xgrass-onnx"), "sidecar rebuilds when the ONNX crate changes");
  assert.ok(prepare.includes("xgrass-tts"), "sidecar rebuilds when the TTS crate changes");
  assert.ok(prepare.includes("stageOnnxRuntimeLibs"), "sidecar stages ONNX Runtime dylibs");
  assert.ok(!/frpc|frps|fetch-frp/i.test(prepare), "prepare-sidecar must not fetch/package legacy FRP");
  const dockerfile = read("deploy/docker/Dockerfile.harness");
  assert.ok(!/frpc|frps|fetch-frp/i.test(dockerfile), "harness image must not download/copy FRP");
  assert.match(
    dockerfile,
    /libatomic1/,
    "harness image must ship libatomic for the managed nodejs.org binary",
  );
  const sidecar = read("src-tauri/src/sidecar.rs");
  assert.ok(sidecar.includes("ORT_DYLIB_PATH"), "desktop must point the sidecar at libonnxruntime");
  assert.ok(!/resolve_frpc_binary|XGRASS_FRPC_PATH/.test(sidecar), "desktop must not inject legacy FRP path");
  assert.equal(existsSync(join(root, "scripts/fetch-frp.mjs")), false);
  assert.equal(existsSync(join(root, "scripts/fetch-frp.test.mjs")), false);
  assert.equal(existsSync(join(root, "deploy/docker/Dockerfile.frps")), false);
  assert.equal(existsSync(join(root, "deploy/docker/frps.toml")), false);
  assert.equal(existsSync(join(root, "deploy/docker/compose.frp.yaml")), false);
  const notices = read("THIRD_PARTY_NOTICES.md");
  assert.ok(!/fatedier\/frp/i.test(notices), "third-party notices must reflect actual shipped artifacts");
});

test("harness sidecar verifies embedded dictionaries and ships license resources", () => {
  const prepare = read("scripts/prepare-sidecar.mjs");
  assert.match(prepare, /--reuse-existing/, "dev can skip cargo when a staged sidecar already exists");
  assert.ok(prepare.includes('"check-kb-synonyms"'), "prepare-sidecar must run embedded self-check");
  assert.ok(/cross target/.test(prepare), "cross builds must skip native self-check");
  assert.ok(prepare.includes("verifyEmbeddedSidecar(dest)"), "host builds must verify copied sidecar");
  const tauri = JSON.parse(read("src-tauri/tauri.conf.json"));
  assert.equal(tauri.bundle.resources["../LICENSE"], "LICENSE");
  assert.equal(tauri.bundle.resources["../NOTICE"], "NOTICE");
  assert.equal(tauri.bundle.resources["../THIRD_PARTY_NOTICES.md"], "THIRD_PARTY_NOTICES.md");
  assert.equal(
    tauri.bundle.resources["../crates/xgrass-core/assets/synonyms/licenses"],
    "licenses/synonyms",
  );
  assert.equal(tauri.bundle.resources.onnxruntime, "onnxruntime");
  assert.ok(!JSON.stringify(tauri.bundle.resources).includes(".zst"), "must not duplicate embedded .zst assets");
  const notices = read("THIRD_PARTY_NOTICES.md");
  assert.ok(notices.includes("OpenHowNet HowNet core data (MIT)"));
  assert.ok(notices.includes("Princeton WordNet 3.0 (WordNet 3.0 License)"));
  assert.ok(existsSync(join(root, "scripts/verify-kb-synonyms.mjs")));
  for (const file of [
    "crates/xgrass-core/assets/synonyms/hownet.zst",
    "crates/xgrass-core/assets/synonyms/wordnet.zst",
    "crates/xgrass-core/assets/synonyms/manifest.json",
    "crates/xgrass-core/assets/synonyms/licenses/OpenHowNet-MIT.txt",
    "crates/xgrass-core/assets/synonyms/licenses/WordNet-3.0-LICENSE.txt",
  ]) {
    assert.ok(existsSync(join(root, file)), `missing dictionary asset ${file}`);
  }
});

test("compose control defaults relay on and only maps private loopback ingress", () => {
  const control = read("deploy/docker/compose.control.yaml");
  assert.ok(!/frps|frp/i.test(control), "compose must not define legacy FRP services or ports");
  assert.ok(control.includes("XGRASS_RELAY_ENABLED: ${XGRASS_RELAY_ENABLED:-1}"));
  assert.ok(control.includes('127.0.0.1:3101:3101'));
  assert.ok(control.includes('127.0.0.1:3100:3100'));
  const node = read("deploy/docker/compose.node.yaml");
  assert.ok(!/FRP|frpc/i.test(node));
  assert.ok(node.includes("XGRASS_RELAY_ENABLED: ${XGRASS_RELAY_ENABLED:-0}"));
  const ci = read("deploy/docker/compose.ci.yaml");
  assert.ok(ci.includes("CI_CONTROL_HTTP_PORT:-18090"), "smoke Caddy uses a fresh high port");
  assert.ok(!/7000|18080/.test(ci), "old FRP ports must not reappear in CI compose");
});

test("relay-edge workflow transfers fragments from the commit and splits enable/disable/rollback", () => {
  const wf = read(".github/workflows/relay-edge.yml");
  assert.ok(wf.includes("Package edge fragments from this commit"));
  assert.ok(wf.includes("SITE_B64<<XGRASS_B64_EOF"));
  assert.ok(wf.includes("digest mismatch"));
  assert.ok(wf.includes('if [ "$ACTION" = "enable" ]'));
  assert.ok(wf.includes('elif [ "$ACTION" = "disable" ]'));
  assert.ok(wf.includes('rm -f "$host_sites/nodes.caddy"'));
  assert.ok(wf.includes("CRITICAL"));
  assert.ok(wf.includes("rolled_back"));
  assert.ok(!wf.includes("Caddyfile.nodes must be staged by an operator"));
  assert.ok(!/rm -rf "\$stage" && mkdir -p "\$stage"/.test(wf));
  assert.equal(existsSync(join(root, "scripts/test-relay-edge.sh")), true);
});

test("Caddy site allows relay WSS only on API domain and nodes use private ingress", () => {
  const site = read("deploy/docker/Caddyfile.site");
  assert.ok(site.includes("path /v1/relay/control /v1/relay/data"));
  assert.ok(site.includes("header Upgrade websocket"));
  assert.ok(site.includes("{$CHAT_API_SITE:chat-server.example.com}"));
  const nodes = read("deploy/docker/Caddyfile.nodes");
  assert.ok(nodes.includes("{$CHAT_NODES_SITE:chat-nodes.example.com}"));
  assert.ok(nodes.includes("{$CHAT_RELAY_UPSTREAM:127.0.0.1:3101}"));
  assert.ok(nodes.includes("X-Xgrass-Relay-Sni {http.request.tls.server_name}"));
  assert.ok(nodes.includes("X-Xgrass-Relay-Label {re.api.1}"));
  assert.ok(nodes.includes("X-Xgrass-Relay-Label {re.apps.1}"));
  assert.ok(!/on_demand/i.test(nodes), "nodes site must use an ordinary certificate");
  assert.ok(!/\*\.chat-nodes/.test(nodes), "nodes site must not use wildcard hosts");
  assert.ok(!/forward_auth|CHAT_FRP/i.test(nodes));
});

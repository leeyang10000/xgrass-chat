import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  CUA_TOOLS,
  NODE_REQUIREMENT,
  UPSTREAM,
  animatorRuntimePath,
  previewHelperRuntimePath,
  hostPlatformKey,
  nativeHelperPaths,
  parseArgs,
  prepareCuaRuntime,
  readLockPackages,
  reusableRuntime,
  refreshableRuntime,
  validateVendorInputs,
} from "./prepare-cua.mjs";
import { runSmoke } from "./cua-runtime-smoke.mjs";

const root = join(import.meta.dirname, "..");
const read = (path) => readFileSync(join(root, path), "utf8");

test("vendored DeepSeek CUA pins exact upstream version and license provenance", () => {
  assert.doesNotThrow(() => validateVendorInputs());
  assert.equal(UPSTREAM.commit, "361c7c02f1cd");
  assert.equal(UPSTREAM.version, "0.4.1-alpha.2");
  assert.deepEqual(CUA_TOOLS, ["cua_get_api_reference", "cua_run_code", "cua_reset"]);
  for (const dir of [
    "cua-mcp",
    "cua",
    "computer-use",
    "tool-cua",
    "cua-windows",
    "cua-macos",
    "app-cast",
    "cua-animations",
  ]) {
    assert.ok(
      existsSync(join(root, "vendor", "deepseek-cua", "upstream", "computer-use", dir, "package.json")),
      `missing vendored upstream package ${dir}`,
    );
  }
  assert.match(read("vendor/deepseek-cua/licenses/deepseek-harness-LICENSE.txt"), /MIT License/);
  const lock = readLockPackages();
  assert.equal(lock["node_modules/@deepseek-ai/dsh-cua-mcp"].version, UPSTREAM.version);
  assert.match(lock["node_modules/@deepseek-ai/dsh-cua-mcp"].integrity, /^sha512-/);
  assert.equal(lock["node_modules/@deepseek-ai/dsh-cua-animations"].version, UPSTREAM.version);
  assert.match(lock["node_modules/@deepseek-ai/dsh-cua-animations"].integrity, /^sha512-/);
  const pkg = JSON.parse(read("vendor/deepseek-cua/package.json"));
  assert.ok(!pkg.dependencies["@deepseek-ai/dsh"], "runtime must not depend on the full dsh CLI package");
  assert.ok(!/"electron"|cua-driver|XGRASS_CUA_DRIVER/.test(JSON.stringify(pkg)));
  const launcher = read("vendor/deepseek-cua/adapter/launch.mjs");
  assert.match(launcher, /cua-mcp/);
  assert.match(launcher, /dsh-cua-animations/);
  assert.ok(!/[A-Za-z]:[\\/]Projects[\\/]/.test(launcher), "launcher must not reference local checkouts");
  assert.ok(!launcher.includes("fetch-cua-driver"));
});

test("runtime fidelity: launcher boots only cua-mcp and exposes only the three tools", () => {
  const launcher = read("vendor/deepseek-cua/adapter/launch.mjs");
  assert.ok(launcher.includes("loadProfile(NAME, PROFILE"));
  assert.ok(launcher.includes("const PROFILE = 'cua-mcp'"));
  assert.ok(launcher.includes("DSH_LAUNCH_ENVIRONMENT_KEY"));
  assert.ok(!launcher.includes("dsh-official-bundles"));
  const manifest = {
    schemaVersion: 1,
    platform: process.platform,
    arch: process.arch,
    upstream: { commit: UPSTREAM.commit, version: UPSTREAM.version },
  };
  assert.equal(manifest.upstream.commit, "361c7c02f1cd");
  assert.equal(typeof NODE_REQUIREMENT, "string");
});

test("native helper layout follows platform and architecture", () => {
  const windows = nativeHelperPaths("win32", "x64");
  assert.deepEqual(windows.map((item) => item.id), ["cua-windows", "app-cast-windows"]);
  assert.ok(windows.every((item) => item.path.includes("/win-x64/")));
  const mac = nativeHelperPaths("darwin", "arm64");
  assert.equal(mac[0].id, "cua-macos");
  assert.match(mac[0].path, /dsh-cua-macos\/native\/bin$/);
  assert.deepEqual(nativeHelperPaths("linux", "x64"), []);
  assert.equal(hostPlatformKey("win32", "x64"), "win32-x64");
  assert.match(animatorRuntimePath("win32", "x64"), /win32-x64\/dsh-cua-animator\.exe$/);
  assert.match(animatorRuntimePath("darwin", "arm64"), /darwin-arm64\/dsh-cua-animator$/);
  assert.equal(animatorRuntimePath("linux", "x64"), null);
  assert.equal(previewHelperRuntimePath("win32", "x64"), "native/xgrass-preview-helper.exe");
  assert.equal(previewHelperRuntimePath("darwin", "arm64"), "native/xgrass-preview-helper");
  assert.equal(previewHelperRuntimePath("darwin", "x64"), "native/xgrass-preview-helper");
  assert.equal(previewHelperRuntimePath("linux", "x64"), null);
});

test("prepare-cua parses build flags and skips Linux without installing", async () => {
  const parsed = parseArgs(["--platform", "win32", "--arch", "x64", "--out", "tmp-out", "--verify", "--force"]);
  assert.equal(parsed.verify, true);
  assert.equal(parsed.force, true);
  assert.equal(parsed.platform, "win32");
  const tmp = mkdtempSync(join(tmpdir(), "xgrass-cua-skip-"));
  const linux = await prepareCuaRuntime({ platform: "linux", arch: "x64", out: join(tmp, "out") });
  assert.equal(linux.skipped, true);
  assert.ok(existsSync(join(tmp, "out")));
  assert.equal(existsSync(join(tmp, "out", "manifest.json")), false);
  await assert.rejects(
    () =>
      prepareCuaRuntime({
        platform: "win32",
        arch: "arm64",
        out: join(tmp, "arm64"),
      }),
    /not shipped|host runtime/,
  );
  rmSync(tmp, { recursive: true, force: true });
});

test("manifest reuse rejects stale lock or adapter digests", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "xgrass-cua-reuse-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const expected = {
    schemaVersion: 1,
    platform: "win32",
    arch: "x64",
    lockDigest: "a".repeat(64),
    vendorTreeDigest: "b".repeat(64),
  };
  assert.equal(reusableRuntime(dir, expected), false);
  mkdirSync(join(dir, "licenses"), { recursive: true });
  writeFileSync(
    join(dir, "manifest.json"),
    JSON.stringify({
      schemaVersion: 1,
      platform: "win32",
      arch: "x64",
      upstream: { commit: UPSTREAM.commit, version: UPSTREAM.version },
      lockDigest: "a".repeat(64),
      vendorTreeDigest: "b".repeat(64),
    }),
  );
  for (const rel of [
    "launch.mjs",
    "package.json",
    "package-lock.json",
    "node_modules/@deepseek-ai/dsh-cua-mcp/lib/index.js",
    "node_modules/@deepseek-ai/dsh-cua/lib/index.js",
    "node_modules/@deepseek-ai/dsh-ptc-runtime-node/lib/index.js",
    "node_modules/@deepseek-ai/dsh-sandbox-local/lib/index.js",
    "node_modules/@deepseek-ai/dsh-cua-windows/native/bin/win-x64/dsh-cua-windows.exe",
    "node_modules/@deepseek-ai/dsh-cua-windows/native/bin/win-x64/dsh-app-cast-helper.exe",
    "node_modules/@deepseek-ai/dsh-cua-animations/native/bin/win32-x64/dsh-cua-animator.exe",
    "native/xgrass-preview-helper.exe",
    "licenses/deepseek-harness-LICENSE.txt",
    "licenses/THIRD_PARTY_NOTICES.md",
  ]) {
    const path = join(dir, rel);
    mkdirSync(join(path, ".."), { recursive: true });
    writeFileSync(path, "x");
  }
  assert.ok(reusableRuntime(dir, expected));
  assert.equal(reusableRuntime(dir, { ...expected, lockDigest: "c".repeat(64) }), false);
  assert.equal(reusableRuntime(dir, { ...expected, platform: "darwin" }), false);
  assert.equal(
    refreshableRuntime(dir, expected),
    false,
    "an exact digest match is reuse, not a patch refresh",
  );
  assert.ok(
    refreshableRuntime(dir, { ...expected, vendorTreeDigest: "c".repeat(64) }),
    "adapter/JS digest changes should refresh patches without rebuilding natives",
  );
  assert.equal(
    refreshableRuntime(dir, { ...expected, lockDigest: "c".repeat(64), vendorTreeDigest: "c".repeat(64) }),
    false,
  );
});

test("desktop packaging carries the CUA runtime resource and sidecar env", () => {
  const tauri = JSON.parse(read("src-tauri/tauri.conf.json"));
  assert.equal(tauri.bundle.resources["../cua-runtime"], "cua-runtime");
  assert.match(tauri.build.beforeDevCommand, /prepare-cua\.mjs/);
  assert.match(tauri.build.beforeBuildCommand, /prepare-cua\.mjs/);
  const sidecar = read("src-tauri/src/sidecar.rs");
  assert.ok(sidecar.includes('("XGRASS_CUA_RUNTIME", "cua-runtime")'));
  const pkg = JSON.parse(read("package.json"));
  assert.match(pkg.scripts["cua:prepare"], /prepare-cua\.mjs/);
});

test(
  "assembled runtime passes the three-tool protocol smoke test",
  { skip: !existsSync(join(root, "cua-runtime", "manifest.json")), timeout: 180000 },
  async () => {
    const result = await runSmoke(join(root, "cua-runtime"));
    assert.deepEqual([...result.tools].sort(), [...CUA_TOOLS].sort());
    assert.ok(result.referenceLength > 4000);
    const manifest = JSON.parse(read("cua-runtime/manifest.json"));
    assert.equal(manifest.profile, "cua-mcp");
    assert.equal(manifest.entry, "launch.mjs");
    assert.equal(manifest.upstream.commit, UPSTREAM.commit);
    assert.equal(manifest.platform, process.platform);
    assert.ok(manifest.components["cua-mcp"].sha256);
    assert.ok(manifest.components.launcher.sha256);
    assert.ok(manifest.licenses.length >= 2);
    const patchedMcp = read(
      "cua-runtime/node_modules/@deepseek-ai/dsh-cua-mcp/lib/index.js",
    );
    const patchedCua = read(
      "cua-runtime/node_modules/@deepseek-ai/dsh-cua/lib/index.js",
    );
    const patchedAnimations = read(
      "cua-runtime/node_modules/@deepseek-ai/dsh-cua-animations/lib/index.js",
    );
    assert.ok(patchedMcp.includes("xgrass-consent-metadata-v1"));
    assert.ok(patchedMcp.includes("question?.intent?.subject?.id"));
    assert.ok(patchedCua.includes("id: identity.id"));
    assert.ok(patchedCua.includes('if (method === "activate" || method === "show")'));
    assert.ok(
      patchedCua.includes(
        'false && route?.prepare && backend.capabilities.methods.includes("activate")',
      ),
    );
    assert.ok(patchedCua.includes("Do not call app.activate()"));
    const patchedGuidance = read(
      "cua-runtime/node_modules/@deepseek-ai/dsh-cua/lib/guidance.js",
    );
    assert.ok(patchedGuidance.includes("Do not call app.activate() or take the user's window"));
    assert.ok(patchedAnimations.includes("XGRASS_CUA_BLOCK_ANIMATIONS"));
    assert.ok(patchedAnimations.includes("XGRASS_CUA_LOCALE"));
    assert.ok(patchedAnimations.includes("XGRASS_CUA_PREFS_FILE"));
    assert.ok(patchedAnimations.includes("XGRASS_CUA_PREVIEW_FILE"));
    assert.ok(patchedAnimations.includes("event: \"pointer\""));
    assert.ok(patchedAnimations.includes("animator.watch"));
    assert.ok(manifest.components["cua-animator"].sha256);
    assert.ok(manifest.components["cua-preview-helper"].sha256);
  },
);

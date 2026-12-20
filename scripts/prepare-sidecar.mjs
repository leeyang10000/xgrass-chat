#!/usr/bin/env node
// Build the xgrass-harness sidecar for this host/target and place it where
// Tauri `externalBin` expects it: src-tauri/binaries/xgrass-harness-<triple>[.exe].
// Also fetch/verify the pinned FRP v0.72.1 `frpc` sidecar for the platform and
// place it at src-tauri/binaries/frpc-<triple>[.exe] for packaging. A missing
// frpc only disables remote FRP; local desktop/LAN chat still works at runtime.

import { spawnSync } from "node:child_process";
import { chmod, copyFile, mkdir, stat } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const OUT_DIR = join(ROOT, "src-tauri", "binaries");
const isWindows = process.platform === "win32";
const EXE = isWindows ? "xgrass-harness.exe" : "xgrass-harness";

function hostTriple() {
  const result = spawnSync("rustc", ["-vV"], { encoding: "utf8" });
  if (result.status !== 0) {
    throw new Error(`rustc -vV failed: ${result.stderr || result.stdout}`);
  }
  const match = /^host:\s*(\S+)/m.exec(result.stdout);
  if (!match) throw new Error("cannot determine host target triple from rustc -vV");
  return match[1];
}

function parseArgs(argv) {
  const out = { release: false, profile: null, target: null, skipFrpc: false };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--release") out.release = true;
    else if (arg === "--debug") out.release = false;
    else if (arg === "--skip-frpc") out.skipFrpc = true;
    else if (arg === "--profile") out.profile = argv[++i];
    else if (arg === "--target") out.target = argv[++i];
  }
  return out;
}

async function prepareFrpc(host, target) {
  if (target !== host) {
    // fetch-frp.mjs only downloads the running host platform asset. Cross
    // builds must prepare the target-specific binary in a matching runner.
    const ext = isWindows ? ".exe" : "";
    const existing = join(OUT_DIR, `frpc-${target}${ext}`);
    try {
      await stat(existing);
      return;
    } catch {
      throw new Error(
        `missing target frpc binary ${existing}; run prepare-sidecar for ${target} on a compatible host`,
      );
    }
  }
  console.log("[prepare-sidecar] fetching/verifying pinned frpc");
  const fetched = spawnSync(
    process.execPath,
    [join(ROOT, "scripts", "fetch-frp.mjs"), "--only", "frpc"],
    { cwd: ROOT, stdio: "inherit" },
  );
  if (fetched.status !== 0) {
    throw new Error("fetch-frp.mjs failed; frpc is required for packaging");
  }
  const ext = isWindows ? ".exe" : "";
  const dest = join(OUT_DIR, `frpc-${target}${ext}`);
  const info = await stat(dest);
  if (!info.isFile() || info.size === 0) {
    throw new Error(`frpc binary is missing or empty: ${dest}`);
  }
  if (!isWindows) await chmod(dest, 0o755);
  console.log(`[prepare-sidecar] verified ${dest}`);
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const host = hostTriple();
  const target =
    args.target || process.env.TAURI_ENV_TARGET_TRIPLE || process.env.CARGO_BUILD_TARGET || host;
  let release = args.release;
  if (!args.release && args.profile === null && process.env.TAURI_ENV_DEBUG) {
    // Tauri sets this for dev/debug invocations.
    release = process.env.TAURI_ENV_DEBUG === "false";
  }
  const profile = args.profile || (release ? "release" : "debug");
  const cross = target !== host;

  const cargoArgs = ["build", "-p", "xgrass-host", "--bin", "xgrass-harness"];
  if (profile === "release") cargoArgs.push("--release");
  else if (profile !== "debug") cargoArgs.push("--profile", profile);
  if (cross) cargoArgs.push("--target", target);

  console.log(`[prepare-sidecar] cargo ${cargoArgs.join(" ")}`);
  const result = spawnSync("cargo", cargoArgs, {
    cwd: ROOT,
    stdio: "inherit",
  });
  if (result.status !== 0) {
    process.exit(result.status ?? 1);
  }

  const buildDir = cross
    ? join(ROOT, "target", target, profile)
    : join(ROOT, "target", profile);
  const built = join(buildDir, EXE);
  await stat(built);
  await mkdir(OUT_DIR, { recursive: true });
  const ext = isWindows ? ".exe" : "";
  const dest = join(OUT_DIR, `xgrass-harness-${target}${ext}`);
  await copyFile(built, dest);
  if (!isWindows) await chmod(dest, 0o755);
  console.log(`[prepare-sidecar] wrote ${dest}`);

  if (!args.skipFrpc) {
    await prepareFrpc(host, target);
  }
}

main().catch((error) => {
  console.error(`[prepare-sidecar] ${error.message || error}`);
  process.exit(1);
});

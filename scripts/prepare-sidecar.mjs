#!/usr/bin/env node
// Build the xgrass-harness sidecar for this host/target and place it where
// Tauri `externalBin` expects it: src-tauri/binaries/xgrass-harness-<triple>[.exe].
//
// The dev/build scripts run this before Tauri compiles the desktop shell so
// `tauri dev`, `tauri build`, and cross-target builds all have a matching
// sidecar (Windows .exe suffix and debug/release profile handled explicitly).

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
  const out = { release: false, profile: null, target: null };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--release") out.release = true;
    else if (arg === "--debug") out.release = false;
    else if (arg === "--profile") out.profile = argv[++i];
    else if (arg === "--target") out.target = argv[++i];
  }
  return out;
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
}

main().catch((error) => {
  console.error(`[prepare-sidecar] ${error.message || error}`);
  process.exit(1);
});

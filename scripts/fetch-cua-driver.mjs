#!/usr/bin/env node
// Build-time helper: fetch the pinned Cua Driver binary for this host.
//
// This is a developer/release script, never an installer hook. It downloads a
// pinned GitHub release asset, verifies its SHA-256, extracts it, and copies the
// binary to `src-tauri/binaries/cua-driver-<rust-target-triple>[.exe]` so a
// release build can bundle it as a Tauri sidecar / resource.
//
// Usage:
//   node scripts/fetch-cua-driver.mjs            # current host
//   node scripts/fetch-cua-driver.mjs --force    # re-download
//
// Upgrade: bump CUA_DRIVER_VERSION and the per-asset hashes together with
// `crates/xgrass-core/src/cua.rs`.

import { createHash } from "node:crypto";
import { createWriteStream } from "node:fs";
import {
  copyFile,
  mkdir,
  mkdtemp,
  readFile,
  readdir,
  rm,
  stat,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { pipeline } from "node:stream/promises";
import { execFile, spawnSync } from "node:child_process";
import { promisify } from "node:util";

const run = promisify(execFile);
const VERSION = "0.73.7";
const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const OUT_DIR = join(ROOT, "src-tauri", "binaries");

const ASSETS = {
  "win32-x64": {
    asset: `cua-driver-rs-${VERSION}-windows-x86_64-binary.zip`,
    sha256: "6c631eabe1504c613d16567a2df245c441a7f37f11ca7818416e5085f9b2d8c3",
    triple: "x86_64-pc-windows-msvc",
    ext: ".exe",
  },
  "win32-arm64": {
    asset: `cua-driver-rs-${VERSION}-windows-arm64-binary.zip`,
    sha256: "61699be20963de8b535d60717da7c5205e416656da2d4e112dd13ccf46590190",
    triple: "aarch64-pc-windows-msvc",
    ext: ".exe",
  },
  "darwin-x64": {
    asset: `cua-driver-rs-${VERSION}-darwin-universal-binary.tar.gz`,
    sha256: "5a20e20d1decb87a411edbc9bacc5da3496761abd09033a50fba56fe5876c9b9",
    triple: "x86_64-apple-darwin",
    ext: "",
  },
  "darwin-arm64": {
    asset: `cua-driver-rs-${VERSION}-darwin-universal-binary.tar.gz`,
    sha256: "5a20e20d1decb87a411edbc9bacc5da3496761abd09033a50fba56fe5876c9b9",
    triple: "aarch64-apple-darwin",
    ext: "",
  },
  "linux-x64": {
    asset: `cua-driver-rs-${VERSION}-linux-x86_64-binary.tar.gz`,
    sha256: "dd1fe766084961b7b13117b87321d7fc501ace870eb2d50330ef94921ba1081e",
    triple: "x86_64-unknown-linux-gnu",
    ext: "",
  },
  "linux-arm64": {
    asset: `cua-driver-rs-${VERSION}-linux-arm64-binary.tar.gz`,
    sha256: "78fb9aa5808d9957a5d2fa1f6d65bd490ca1a724806760a71d38c51afd26d680",
    triple: "aarch64-unknown-linux-gnu",
    ext: "",
  },
};

function platformKey() {
  return `${process.platform}-${process.arch}`;
}

function sha256(path) {
  return readFile(path).then((bytes) =>
    createHash("sha256").update(bytes).digest("hex"),
  );
}

async function findBinary(dir) {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) {
      const nested = await findBinary(path);
      if (nested) return nested;
    } else if (entry.name === "cua-driver" || entry.name === "cua-driver.exe") {
      return path;
    }
  }
  return null;
}

function useEnvProxy() {
  return Boolean(
    process.env.HTTPS_PROXY ||
      process.env.https_proxy ||
      process.env.HTTP_PROXY ||
      process.env.http_proxy,
  );
}

async function main() {
  const key = platformKey();
  const spec = ASSETS[key];
  if (!spec) throw new Error(`no pinned cua-driver asset for ${key}`);
  const force = process.argv.includes("--force");
  const target = join(OUT_DIR, `cua-driver-${spec.triple}${spec.ext}`);
  if (!force && (await stat(target).catch(() => null))) {
    console.log(`cua-driver already present at ${target}`);
    return;
  }
  // Node's fetch ignores HTTP(S)_PROXY unless NODE_USE_ENV_PROXY is set
  // before startup. Re-exec so `tauri dev` behind a local proxy can pull
  // the sidecar without extra flags.
  if (useEnvProxy() && process.env.NODE_USE_ENV_PROXY !== "1") {
    const result = spawnSync(process.execPath, process.argv.slice(1), {
      stdio: "inherit",
      env: { ...process.env, NODE_USE_ENV_PROXY: "1" },
    });
    process.exit(result.status ?? 1);
  }
  const url = `https://github.com/trycua/cua/releases/download/cua-driver-rs-v${VERSION}/${spec.asset}`;
  const temp = await mkdtemp(join(tmpdir(), "xgrass-cua-"));
  const archive = join(temp, spec.asset);
  console.log(`downloading ${url}`);
  const response = await fetch(url, { redirect: "follow" });
  if (!response.ok) throw new Error(`download failed: ${response.status}`);
  await pipeline(response.body, createWriteStream(archive));
  const actual = await sha256(archive);
  if (actual !== spec.sha256) {
    throw new Error(`sha256 mismatch: expected ${spec.sha256}, got ${actual}`);
  }
  const extractDir = join(temp, "extract");
  await mkdir(extractDir, { recursive: true });
  const tarArgs =
    process.platform === "win32" ? ["-xf", archive, "-C", extractDir] : ["-xzf", archive, "-C", extractDir];
  await run("tar", tarArgs);
  const binary = await findBinary(extractDir);
  if (!binary) throw new Error("cua-driver binary missing after extraction");
  await mkdir(OUT_DIR, { recursive: true });
  await copyFile(binary, target);
  await rm(temp, { recursive: true, force: true });
  console.log(`wrote ${target}`);
}

main().catch((error) => {
  console.error(error.message || error);
  process.exit(1);
});

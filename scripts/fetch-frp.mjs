#!/usr/bin/env node
// Build/deploy helper: fetch pinned official FRP v0.72.1 binaries, verify the
// published SHA-256 checksums, and copy frpc/frps into src-tauri/binaries with
// the target-triple suffix. FRP is optional: without these binaries the Host
// simply reports frp=null / no tunnel and local/offline features still work.
//
// FRP is licensed under Apache-2.0 (https://github.com/fatedier/frp).
// Usage: node scripts/fetch-frp.mjs [--force]

import { createHash } from "node:crypto";
import { createWriteStream } from "node:fs";
import { copyFile, mkdir, mkdtemp, readFile, readdir, rm, stat } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { pipeline } from "node:stream/promises";
import { execFile } from "node:child_process";
import { promisify } from "node:util";

const run = promisify(execFile);
const VERSION = "0.72.1";
const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const OUT_DIR = join(ROOT, "src-tauri", "binaries");

// Platform list is pinned with both asset name and published SHA-256.
const ASSETS = {
  "win32-x64": {
    asset: `frp_${VERSION}_windows_amd64.zip`,
    sha256: "a84999c49c57a6a984b294b569b4432529a526d3772e213da21eb8a2802f4e25",
    triple: "x86_64-pc-windows-msvc",
    ext: ".exe",
  },
  "win32-arm64": {
    asset: `frp_${VERSION}_windows_arm64.zip`,
    sha256: "3f32faa3c893a044372fd028f4fd52458d5b048337692d92bad812525e41a758",
    triple: "aarch64-pc-windows-msvc",
    ext: ".exe",
  },
  "darwin-x64": {
    asset: `frp_${VERSION}_darwin_amd64.tar.gz`,
    sha256: "01fd607f73775a79dc7dd4288413b5e0f8efcf790182f05b6ea979e7d88ae039",
    triple: "x86_64-apple-darwin",
    ext: "",
  },
  "darwin-arm64": {
    asset: `frp_${VERSION}_darwin_arm64.tar.gz`,
    sha256: "05b04f1b23ada78c1bd683f510914e4631e8726a3c069a2ab0327600b0aea6cc",
    triple: "aarch64-apple-darwin",
    ext: "",
  },
  "linux-x64": {
    asset: `frp_${VERSION}_linux_amd64.tar.gz`,
    sha256: "2cd1ea94ad059d457d52a74a5346fa7807ed196187405e834f5547df20ee4394",
    triple: "x86_64-unknown-linux-gnu",
    ext: "",
  },
  "linux-arm64": {
    asset: `frp_${VERSION}_linux_arm64.tar.gz`,
    sha256: "3e871c34999cc25a20078fe3ccd3e58c6bdd339abe7a07320c5431cb08f0ce2d",
    triple: "aarch64-unknown-linux-gnu",
    ext: "",
  },
};

function platformKey() {
  return `${process.platform}-${process.arch}`;
}

async function sha256(path) {
  const bytes = await readFile(path);
  return createHash("sha256").update(bytes).digest("hex");
}

async function findBinary(dir, name) {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) {
      const nested = await findBinary(path, name);
      if (nested) return nested;
    } else if (entry.name === name || entry.name === `${name}.exe`) {
      return path;
    }
  }
  return null;
}

async function main() {
  const key = platformKey();
  const spec = ASSETS[key];
  if (!spec) throw new Error(`no pinned FRP asset for ${key}`);
  const force = process.argv.includes("--force");
  const frpcDest = join(OUT_DIR, `frpc-${spec.triple}${spec.ext}`);
  const frpsDest = join(OUT_DIR, `frps-${spec.triple}${spec.ext}`);
  const bothPresent =
    (await stat(frpcDest).catch(() => null)) && (await stat(frpsDest).catch(() => null));
  if (!force && bothPresent) {
    console.log(`FRP ${VERSION} binaries already present under ${OUT_DIR}`);
    return;
  }
  const url = `https://github.com/fatedier/frp/releases/download/v${VERSION}/${spec.asset}`;
  const temp = await mkdtemp(join(tmpdir(), "xgrass-frp-"));
  try {
    const archive = join(temp, spec.asset);
    let downloaded = false;
    let lastError = null;
    for (let attempt = 1; attempt <= 3 && !downloaded; attempt += 1) {
      console.log(`downloading ${url} (attempt ${attempt}/3)`);
      try {
        const response = await fetch(url, {
          redirect: "follow",
          signal: AbortSignal.timeout(120000),
        });
        if (!response.ok) throw new Error(`download failed: ${response.status}`);
        await pipeline(response.body, createWriteStream(archive));
        downloaded = true;
      } catch (error) {
        lastError = error;
        console.warn(`download attempt ${attempt} failed: ${error.message || error}`);
      }
    }
    if (!downloaded) throw lastError || new Error("download failed");
    const actual = await sha256(archive);
    if (actual !== spec.sha256) {
      throw new Error(`sha256 mismatch: expected ${spec.sha256}, got ${actual}`);
    }
    const extractDir = join(temp, "extract");
    await mkdir(extractDir, { recursive: true });
    const tarArgs =
      process.platform === "win32"
        ? ["-xf", archive, "-C", extractDir]
        : ["-xzf", archive, "-C", extractDir];
    await run("tar", tarArgs);
    const frpc = await findBinary(extractDir, "frpc");
    const frps = await findBinary(extractDir, "frps");
    if (!frpc || !frps) throw new Error("frpc/frps missing after extraction");
    await mkdir(OUT_DIR, { recursive: true });
    await copyFile(frpc, frpcDest);
    await copyFile(frps, frpsDest);
    console.log(`wrote ${frpcDest}`);
    console.log(`wrote ${frpsDest} (deploy with Server only; never bundle with node)`);
  } finally {
    await rm(temp, { recursive: true, force: true });
  }
}

main().catch((error) => {
  console.error(error.message || error);
  process.exit(1);
});

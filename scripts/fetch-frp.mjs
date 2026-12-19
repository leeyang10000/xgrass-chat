#!/usr/bin/env node
// Build/deploy helper: fetch pinned official FRP v0.72.1 binaries, verify the
// published SHA-256 checksums, and copy frpc/frps into src-tauri/binaries with
// the target-triple suffix, or into --dest DIR without the triple for Docker
// images. FRP is optional: without these binaries the Host simply reports
// frp=null / no tunnel and local/offline features still work.
//
// FRP is licensed under Apache-2.0 (https://github.com/fatedier/frp).
// Usage: node scripts/fetch-frp.mjs [--force] [--dest DIR] [--only frpc|frps]

import { createHash } from "node:crypto";
import { createWriteStream } from "node:fs";
import { chmod, copyFile, mkdir, mkdtemp, readFile, readdir, rm, stat } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { pipeline } from "node:stream/promises";
import { execFile } from "node:child_process";
import { promisify } from "node:util";

const run = promisify(execFile);
const VERSION = "0.72.1";
const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const OUT_DIR = join(ROOT, "src-tauri", "binaries");
const RELEASE_BASE_URL = `https://github.com/fatedier/frp/releases/download/v${VERSION}`;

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

export function parseArgs(argv) {
  const parsed = { force: false, dest: null, only: null };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === "--force") {
      parsed.force = true;
    } else if (arg === "--dest") {
      const value = argv[index + 1];
      if (value === undefined || value === "" || value.startsWith("--")) {
        throw new Error("missing value for --dest");
      }
      parsed.dest = value;
      index += 1;
    } else if (arg === "--only") {
      const value = argv[index + 1];
      if (value === undefined || value === "" || value.startsWith("--")) {
        throw new Error("missing value for --only");
      }
      if (value !== "frpc" && value !== "frps") {
        throw new Error(`invalid --only value: ${value} (expected frpc or frps)`);
      }
      parsed.only = value;
      index += 1;
    } else {
      throw new Error(`unknown argument: ${arg}`);
    }
  }
  return parsed;
}

export function selectedBinaries(only) {
  if (only === null || only === undefined) return ["frpc", "frps"];
  return [only];
}

export function destinationPath({ destDir, customDest, name, spec }) {
  const filename = customDest ? `${name}${spec.ext}` : `${name}-${spec.triple}${spec.ext}`;
  return join(destDir, filename);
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

export async function runFetch(options = {}) {
  const argv = options.argv ?? process.argv.slice(2);
  const parsed = parseArgs(argv);
  const platform = options.platform ?? process.platform;
  const arch = options.arch ?? process.arch;
  const key = `${platform}-${arch}`;
  const assets = options.assets ?? ASSETS;
  const spec = assets[key];
  if (!spec) throw new Error(`no pinned FRP asset for ${key}`);
  const version = options.version ?? VERSION;
  const rootDir = options.rootDir ?? ROOT;
  const destDir =
    parsed.dest !== null
      ? resolve(options.cwd ?? process.cwd(), parsed.dest)
      : (options.outDir ?? join(rootDir, "src-tauri", "binaries"));
  const customDest = parsed.dest !== null;
  const selected = selectedBinaries(parsed.only);
  const targets = selected.map((name) => ({
    name,
    path: destinationPath({ destDir, customDest, name, spec }),
  }));
  const logger = options.logger ?? console;
  const allPresent = !parsed.force
    ? (await Promise.all(targets.map((target) => stat(target.path).catch(() => null)))).every(
        (found) => found !== null
      )
    : false;
  if (allPresent) {
    logger.log(`FRP ${version} binaries already present under ${destDir}`);
    return { skipped: true, written: [] };
  }
  const releaseBaseUrl = options.releaseBaseUrl ?? RELEASE_BASE_URL;
  const url = `${releaseBaseUrl}/${spec.asset}`;
  const fetchImpl = options.fetchImpl ?? fetch;
  const runImpl = options.runImpl ?? run;
  const tempRoot = options.tempRoot ?? tmpdir();
  const temp = await mkdtemp(join(tempRoot, "xgrass-frp-"));
  try {
    const archive = join(temp, spec.asset);
    let downloaded = false;
    let lastError = null;
    for (let attempt = 1; attempt <= 3 && !downloaded; attempt += 1) {
      logger.log(`downloading ${url} (attempt ${attempt}/3)`);
      try {
        const response = await fetchImpl(url, {
          redirect: "follow",
          signal: AbortSignal.timeout(120000),
        });
        if (!response || !response.ok) {
          throw new Error(`download failed: ${response ? response.status : "no response"}`);
        }
        await pipeline(response.body, createWriteStream(archive));
        downloaded = true;
      } catch (error) {
        lastError = error;
        logger.warn(`download attempt ${attempt} failed: ${error.message || error}`);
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
      platform === "win32" ? ["-xf", archive, "-C", extractDir] : ["-xzf", archive, "-C", extractDir];
    await runImpl("tar", tarArgs);
    const found = [];
    for (const target of targets) {
      const source = await findBinary(extractDir, target.name);
      if (!source) throw new Error(`${target.name} missing after extraction`);
      found.push({ ...target, source });
    }
    await mkdir(destDir, { recursive: true });
    for (const item of found) {
      await copyFile(item.source, item.path);
      if (platform !== "win32") await chmod(item.path, 0o755);
      logger.log(`wrote ${item.path}`);
    }
    const written = found.map((item) => item.path);
    return { skipped: false, written };
  } finally {
    await rm(temp, { recursive: true, force: true });
  }
}

const invokedPath = process.argv[1] ? pathToFileURL(resolve(process.argv[1])).href : "";
if (invokedPath === import.meta.url) {
  runFetch().catch((error) => {
    console.error(error.message || error);
    process.exit(1);
  });
}

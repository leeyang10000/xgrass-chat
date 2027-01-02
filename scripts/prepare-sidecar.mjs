#!/usr/bin/env node
// Build the xgrass-harness sidecar for this host/target and place it where
// Tauri `externalBin` expects it: src-tauri/binaries/xgrass-harness-<triple>[.exe].
// Remote access uses the native Rust application-layer relay (no external
// tunnel binary is fetched, verified, copied or packaged).

import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, statSync } from "node:fs";
import { chmod, copyFile, mkdir, stat, unlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const OUT_DIR = join(ROOT, "src-tauri", "binaries");
const isWindows = process.platform === "win32";
const EXE = isWindows ? "xgrass-harness.exe" : "xgrass-harness";
export const SIDECAR_BUILD_LOCK = join(OUT_DIR, ".sidecar-build.lock");
export const HARNESS_SOURCE_ROOTS = [
  join(ROOT, "Cargo.lock"),
  join(ROOT, "crates", "xgrass-core"),
  join(ROOT, "crates", "xgrass-host"),
  join(ROOT, "crates", "xgrass-harness"),
  join(ROOT, "crates", "xgrass-app"),
  join(ROOT, "crates", "xgrass-onnx"),
  join(ROOT, "crates", "xgrass-tts"),
  join(ROOT, "crates", "xgrass-sandbox"),
  join(ROOT, "crates", "xgrass-relay-protocol"),
];

/** Shared library names shipped by `ort` next to the harness binary. */
export const ONNXRUNTIME_DYLIB_NAMES = isWindows
  ? ["onnxruntime.dll"]
  : process.platform === "darwin"
    ? ["libonnxruntime.dylib", "onnxruntime.dylib"]
    : ["libonnxruntime.so", "libonnxruntime.so.1"];

export function onnxRuntimeStageDirs(dest) {
  const destDir = dirname(dest);
  return [destDir, join(destDir, "onnxruntime"), join(ROOT, "src-tauri", "onnxruntime")];
}

export async function stageOnnxRuntimeLibs(searchDirs, dest) {
  const targets = onnxRuntimeStageDirs(dest);
  for (const dir of targets) await mkdir(dir, { recursive: true });
  let copied = 0;
  const seen = new Set();
  for (const dir of searchDirs) {
    if (!dir || !existsSync(dir)) continue;
    for (const name of ONNXRUNTIME_DYLIB_NAMES) {
      if (seen.has(name)) continue;
      const source = join(dir, name);
      if (!existsSync(source)) continue;
      seen.add(name);
      for (const targetDir of targets) {
        await copyFile(source, join(targetDir, name));
      }
      copied += 1;
    }
  }
  return copied;
}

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
  const out = { release: false, profile: null, target: null, reuseExisting: false };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--release") out.release = true;
    else if (arg === "--debug") out.release = false;
    else if (arg === "--profile") out.profile = argv[++i];
    else if (arg === "--target") out.target = argv[++i];
    else if (arg === "--reuse-existing") out.reuseExisting = true;
  }
  return out;
}

async function existingSidecar(dest) {
  const staged = await stat(dest).catch((error) => {
    if (error.code !== "ENOENT") throw error;
  });
  return Boolean(staged?.isFile() && staged.size > 0);
}

export function sidecarDestPath(target = hostTriple()) {
  const ext = isWindows ? ".exe" : "";
  return join(OUT_DIR, `xgrass-harness-${target}${ext}`);
}

export function sidecarBuildLockPath() {
  return SIDECAR_BUILD_LOCK;
}

/** Newest mtime among harness crates so `--reuse-existing` does not keep a stale sidecar. */
export function newestSourceMtimeMs(roots = HARNESS_SOURCE_ROOTS) {
  let newest = 0;
  const walk = (path) => {
    let info;
    try {
      info = statSync(path);
    } catch {
      return;
    }
    if (info.isDirectory()) {
      const name = basename(path);
      if (name === "target" || name === "node_modules") return;
      for (const child of readdirSync(path)) walk(join(path, child));
      return;
    }
    if (
      info.isFile() &&
      (/\.(rs|toml)$/.test(path) || path.endsWith("Cargo.lock"))
    ) {
      newest = Math.max(newest, info.mtimeMs);
    }
  };
  for (const root of roots) walk(root);
  return newest;
}

export async function canReuseStagedSidecar(
  dest,
  { reuseExisting = false, sourceRoots = HARNESS_SOURCE_ROOTS } = {},
) {
  if (!reuseExisting) return false;
  if (!(await existingSidecar(dest))) return false;
  const staged = await stat(dest);
  return staged.mtimeMs >= newestSourceMtimeMs(sourceRoots);
}

export async function stageSidecar(built, dest, profile) {
  // Windows CopyFile preserves the write time. Tauri watches the staged file
  // and copies it back into target/debug when its build script runs.
  if (isWindows && profile === "debug") {
    const source = await stat(built, { bigint: true });
    const staged = await stat(dest, { bigint: true }).catch((error) => {
      if (error.code !== "ENOENT") throw error;
    });
    if (staged?.isFile() && staged.size === source.size && staged.mtimeNs === source.mtimeNs) {
      return false;
    }
  }
  await copyFile(built, dest);
  if (!isWindows) await chmod(dest, 0o755);
  return true;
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
  const ext = isWindows ? ".exe" : "";
  const dest = join(OUT_DIR, `xgrass-harness-${target}${ext}`);
  if (await canReuseStagedSidecar(dest, { reuseExisting: args.reuseExisting })) {
    const reusedBuildDir = join(ROOT, "target", profile);
    const staged = await stageOnnxRuntimeLibs(
      [dirname(dest), join(dirname(dest), "onnxruntime"), reusedBuildDir],
      dest,
    );
    console.log(
      `[prepare-sidecar] reused existing ${dest}` +
        (staged ? `; staged ${staged} ONNX Runtime dylib(s)` : ""),
    );
    return;
  }

  await mkdir(OUT_DIR, { recursive: true });
  await writeFile(SIDECAR_BUILD_LOCK, String(process.pid));
  try {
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
      throw new Error(`cargo failed with status ${result.status ?? 1}`);
    }

    const buildDir = cross
      ? join(ROOT, "target", target, profile)
      : join(ROOT, "target", profile);
    const built = join(buildDir, EXE);
    const copied = await stageSidecar(built, dest, profile);
    const onnxCopied = await stageOnnxRuntimeLibs(
      [buildDir, join(buildDir, "deps"), dirname(dest)],
      dest,
    );
    if (onnxCopied) {
      console.log(`[prepare-sidecar] staged ${onnxCopied} ONNX Runtime dylib(s) beside sidecar`);
    }
    if (cross) {
      console.log(
        `[prepare-sidecar] cross target ${target}; skipping embedded self-check (a native ${target} runner must verify it)`,
      );
    } else {
      verifyEmbeddedSidecar(dest);
    }
    console.log(`[prepare-sidecar] ${copied ? "wrote" : "reused"} ${dest}`);
  } finally {
    await unlink(SIDECAR_BUILD_LOCK).catch(() => {});
  }
}

function verifyEmbeddedSidecar(binary) {
  const env = {
    ...process.env,
    XGRASS_HOME: join(tmpdir(), `xgrass-sidecar-check-${process.pid}`),
  };
  for (const key of ["XGRASS_SERVER_URL", "XGRASS_LOGIN_EMAIL", "XGRASS_LOGIN_PASSWORD"]) {
    delete env[key];
  }
  console.log(`[prepare-sidecar] verify ${binary} check-kb-synonyms`);
  const result = spawnSync(binary, ["check-kb-synonyms"], {
    cwd: ROOT,
    encoding: "utf8",
    env,
    maxBuffer: 8 * 1024 * 1024,
  });
  if (result.error) throw new Error(`sidecar self-check could not run: ${result.error.message}`);
  if (result.status !== 0) {
    throw new Error(
      `sidecar self-check failed (exit ${result.status}): ${result.stderr || result.stdout}`,
    );
  }
  let report;
  try {
    report = JSON.parse(result.stdout);
  } catch (error) {
    throw new Error(`sidecar self-check did not print valid JSON: ${error.message}`);
  }
  if (
    report.ok !== true ||
    report.sources?.hownet?.origin !== "embedded" ||
    report.sources?.wordnet?.origin !== "embedded"
  ) {
    throw new Error("sidecar self-check did not confirm embedded HowNet and WordNet");
  }
  const hownet = report.sources.hownet;
  const wordnet = report.sources.wordnet;
  console.log(
    `[prepare-sidecar] self-check ok: HowNet zh=${hownet.zh_groups}/${hownet.zh_words} en=${hownet.en_groups}/${hownet.en_words}; ` +
      `WordNet ${["noun", "verb", "adj", "adv"]
        .map((pos) => `${pos}=${wordnet.pos?.[pos]?.groups}/${wordnet.pos?.[pos]?.words}`)
        .join(", ")}`,
  );
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((error) => {
    console.error(`[prepare-sidecar] ${error.message || error}`);
    process.exit(1);
  });
}

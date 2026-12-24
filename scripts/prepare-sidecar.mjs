#!/usr/bin/env node
// Build the xgrass-harness sidecar for this host/target and place it where
// Tauri `externalBin` expects it: src-tauri/binaries/xgrass-harness-<triple>[.exe].
// Remote access uses the native Rust application-layer relay (no external
// tunnel binary is fetched, verified, copied or packaged).

import { spawnSync } from "node:child_process";
import { chmod, copyFile, mkdir, stat } from "node:fs/promises";
import { tmpdir } from "node:os";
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
  if (cross) {
    console.log(
      `[prepare-sidecar] cross target ${target}; skipping embedded self-check (a native ${target} runner must verify it)`,
    );
  } else {
    verifyEmbeddedSidecar(dest);
  }
  console.log(`[prepare-sidecar] wrote ${dest}`);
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

main().catch((error) => {
  console.error(`[prepare-sidecar] ${error.message || error}`);
  process.exit(1);
});

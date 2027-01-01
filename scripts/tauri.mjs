#!/usr/bin/env node
// Lightweight launch wrapper for the local `tauri` script.
// Preserves original arguments/exit code. Injects the macOS dev signing Cargo
// runner for `tauri dev` on macOS, and on Windows desktop `dev` marks the GUI
// app so it can attach to this console for Ctrl+C. Global Cargo config is never
// modified.

import { spawn, spawnSync } from "node:child_process";
import {
  chmodSync,
  existsSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  symlinkSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(SCRIPT_DIR, "..");
const DEFAULT_RUNNER = join(SCRIPT_DIR, "macos-dev-runner.sh");

export const WINDOWS_DEV_CONSOLE_ENV = "XGRASS_WINDOWS_DEV_CONSOLE";

const VALUE_OPTIONS = new Set([
  "--config",
  "-c",
  "--target",
  "--profile",
  "--package-manager",
  "--log-level",
]);

export function parseTauriCommand(args) {
  let index = 0;
  while (index < args.length) {
    const arg = args[index];
    if (arg === "--") return args[index + 1] ?? null;
    if (arg.startsWith("-")) {
      if (!arg.includes("=") && VALUE_OPTIONS.has(arg)) index += 2;
      else index += 1;
      continue;
    }
    return arg;
  }
  return null;
}

export function parseOptionValue(args, name) {
  for (let index = 0; index < args.length; index += 1) {
    const arg = args[index];
    if (arg === name) {
      const next = args[index + 1];
      return typeof next === "string" && !next.startsWith("-") ? next : null;
    }
    if (arg.startsWith(`${name}=`)) {
      const value = arg.slice(name.length + 1);
      return value || null;
    }
  }
  return null;
}

/**
 * Pure planning helper for the Windows desktop dev console bridge.
 * The GUI-subsystem desktop app cannot receive console Ctrl+C events unless
 * it knows to attach to the launching terminal's console. On Windows desktop
 * `dev`, the launcher kills the Tauri CLI process tree on Ctrl+C instead of
 * forwarding SIGINT (which is a no-op to grandchildren on Windows).
 */
export function planWindowsDevConsole({ platform, args, env = process.env }) {
  const nextEnv = { ...env };
  if (platform !== "win32" || parseTauriCommand(args) !== "dev") {
    return { env: nextEnv, enabled: false, forwardInterrupt: true };
  }
  nextEnv[WINDOWS_DEV_CONSOLE_ENV] = "1";
  return { env: nextEnv, enabled: true, forwardInterrupt: false };
}

/** Windows desktop `tauri dev`: Ctrl+C must kill the CLI tree immediately. */
export function shouldKillTreeOnInterrupt({ platform, forwardInterrupt }) {
  return platform === "win32" && !forwardInterrupt;
}

/**
 * How the launcher should finish after the Tauri CLI exits.
 * Re-raising SIGINT on Windows makes npm.cmd print `Terminate batch job (Y/N)?`
 * and leave the terminal stuck; exit with a code instead.
 */
export function launcherChildExit({
  platform,
  code,
  signal,
  interrupted = false,
}) {
  if (platform === "win32") {
    return { kind: "exit", code: interrupted ? 0 : (code ?? 0) };
  }
  if (signal) return { kind: "resignal", signal };
  return { kind: "exit", code: code ?? 1 };
}

function killProcessTree(pid) {
  if (!pid) return;
  if (process.platform === "win32") {
    spawnSync("taskkill", ["/PID", String(pid), "/T", "/F"], { stdio: "ignore" });
    return;
  }
  try {
    process.kill(pid, "SIGTERM");
  } catch {
    // already gone
  }
}

export function runnerEnvName(triple) {
  return `CARGO_TARGET_${triple.toUpperCase().replace(/-/g, "_")}_RUNNER`;
}

export function hostAppleTriple(arch) {
  if (arch === "arm64") return "aarch64-apple-darwin";
  if (arch === "x64") return "x86_64-apple-darwin";
  return null;
}

function unquoteTargetSpec(spec) {
  const trimmed = String(spec ?? "").trim();
  if (
    (trimmed.startsWith("'") && trimmed.endsWith("'")) ||
    (trimmed.startsWith('"') && trimmed.endsWith('"'))
  ) {
    return trimmed.slice(1, -1);
  }
  return trimmed;
}

export function cfgAppliesToTriple(expr, triple) {
  const lower = String(expr ?? "")
    .toLowerCase()
    .replace(/\s+/g, "");
  const apple = String(triple).endsWith("-apple-darwin");
  const arch = String(triple).split("-")[0] ?? "";
  const mentionsMac = /macos|darwin/.test(lower);
  const mentionsWin = /windows/.test(lower);
  const mentionsLinux = /linux/.test(lower);
  if ((mentionsWin || mentionsLinux) && apple && !mentionsMac) return "none";
  if (mentionsMac && apple) {
    if (lower.includes("aarch64") || lower.includes("arm64")) {
      return arch === "aarch64" ? "match" : "none";
    }
    if (lower.includes("x86_64")) {
      return arch === "x86_64" ? "match" : "none";
    }
    return "match";
  }
  if (/(?:^|[^a-z])unix(?:$|[^a-z])/.test(lower) && apple) return "match";
  if (lower.includes("apple") && apple) return "match";
  if (!mentionsMac && !mentionsWin && !mentionsLinux && !/target_os|target_arch/.test(lower)) {
    return "ambiguous";
  }
  return "ambiguous";
}

export function sectionRunnerConflict(section, triple) {
  const name = String(section ?? "").trim();
  if (!name.startsWith("target.")) return "none";
  const rest = unquoteTargetSpec(name.slice("target.".length));
  if (rest === triple) return "match";
  const cfg = /^cfg\((.*)\)$/.exec(rest);
  if (!cfg) return "none";
  return cfgAppliesToTriple(cfg[1], triple);
}

/** Whether `text` configures a Cargo runner that applies to `triple`. */
export function configuredRunnerConflict(text, triple) {
  let section = "";
  let result = "none";
  for (const rawLine of String(text ?? "").split(/\r?\n/)) {
    const line = rawLine.replace(/#.*$/, "").trim();
    if (!line) continue;
    const header = /^\[([^\]]+)\]$/.exec(line);
    if (header) {
      section = header[1].trim();
      continue;
    }
    if (!/^runner\s*=/.test(line)) continue;
    const conflict = sectionRunnerConflict(section, triple);
    if (conflict === "match") return "match";
    if (conflict === "ambiguous" && result === "none") result = "ambiguous";
  }
  return result;
}

function defaultCargoConfigTexts(env) {
  const candidates = [
    join(ROOT, ".cargo", "config.toml"),
    join(ROOT, ".cargo", "config"),
  ];
  const cargoHome = env.CARGO_HOME || (env.HOME ? join(env.HOME, ".cargo") : "");
  if (cargoHome) {
    candidates.push(join(cargoHome, "config.toml"), join(cargoHome, "config"));
  }
  return candidates
    .filter((path) => existsSync(path))
    .map((path) => {
      try {
        return readFileSync(path, "utf8");
      } catch {
        return "";
      }
    });
}

/**
 * Pure planning helper for tests and the launcher.
 * Returns the child environment plus which runner variables were applied.
 */
export function planMacDevRunner({
  platform,
  arch,
  args,
  env = process.env,
  runnerPath = DEFAULT_RUNNER,
  configTexts,
}) {
  const nextEnv = { ...env };
  if (platform !== "darwin") {
    return { env: nextEnv, enabled: false, applied: [], skippedExistingRunner: false, skippedAmbiguous: false };
  }
  if (parseTauriCommand(args) !== "dev") {
    return { env: nextEnv, enabled: false, applied: [], skippedExistingRunner: false, skippedAmbiguous: false };
  }
  const hostTriple = hostAppleTriple(arch);
  if (!hostTriple) {
    return { env: nextEnv, enabled: false, applied: [], skippedExistingRunner: false, skippedAmbiguous: false };
  }
  const explicitTarget = parseOptionValue(args, "--target");
  const triples = new Set([hostTriple]);
  if (explicitTarget && explicitTarget.endsWith("-apple-darwin")) {
    triples.add(explicitTarget);
  }
  const texts = configTexts ?? defaultCargoConfigTexts(env);
  const applied = [];
  let skippedExistingRunner = false;
  let skippedAmbiguous = false;
  for (const triple of triples) {
    const name = runnerEnvName(triple);
    if ((nextEnv[name] ?? "").trim()) {
      skippedExistingRunner = true;
      continue;
    }
    const conflicts = texts.map((text) => configuredRunnerConflict(text, triple));
    if (conflicts.includes("match")) {
      skippedExistingRunner = true;
      continue;
    }
    if (conflicts.includes("ambiguous")) {
      skippedAmbiguous = true;
      skippedExistingRunner = true;
      continue;
    }
    nextEnv[name] = runnerPath;
    applied.push(name);
  }
  if (applied.length > 0) {
    nextEnv.XGRASS_MACOS_DEV_SIGN = "1";
  }
  return {
    env: nextEnv,
    enabled: applied.length > 0,
    applied,
    skippedExistingRunner,
    skippedAmbiguous,
  };
}

/**
 * Cargo's runner env value does not accept paths containing whitespace. When
 * the workspace lives under such a path, point the env at a space-free symlink
 * in a short-lived temp dir.
 */
export function prepareRunnerCommand(runnerPath) {
  if (!/\s/.test(runnerPath)) {
    return { command: runnerPath, cleanup: () => {} };
  }
  let base = tmpdir();
  if (/\s/.test(base) || !existsSync(base)) base = "/tmp";
  const dir = mkdtempSync(join(base, "xgrass-dev-runner-"));
  const link = join(dir, "macos-dev-runner.sh");
  symlinkSync(resolve(runnerPath), link);
  try {
    // Keep executable bit in case the source script was checked out oddly.
    chmodSync(link, chmodMode(runnerPath));
  } catch {
    // ignore
  }
  return {
    command: link,
    cleanup: () => {
      try {
        rmSync(dir, { recursive: true, force: true });
      } catch {
        // ignore
      }
    },
  };
}

function chmodMode(path) {
  // 0o755 is sufficient for the runner script; symlinks share the target mode.
  return 0o755;
}

function resolveTauriCli() {
  const candidates = [
    join(ROOT, "node_modules", "@tauri-apps", "cli", "tauri.js"),
    join(ROOT, "ui", "node_modules", "@tauri-apps", "cli", "tauri.js"),
    join(ROOT, "node_modules", ".bin", "tauri"),
  ];
  for (const candidate of candidates) {
    if (existsSync(candidate)) return candidate;
  }
  throw new Error("找不到 @tauri-apps/cli，请先安装依赖");
}

async function main() {
  const args = process.argv.slice(2);
  const plan = planMacDevRunner({
    platform: process.platform,
    arch: process.arch,
    args,
    env: process.env,
    runnerPath: DEFAULT_RUNNER,
  });
  const windowsPlan = planWindowsDevConsole({
    platform: process.platform,
    args,
    env: plan.env,
  });
  plan.env = windowsPlan.env;

  let cleanup = () => {};
  if (plan.enabled && /\s/.test(DEFAULT_RUNNER)) {
    const prepared = prepareRunnerCommand(DEFAULT_RUNNER);
    cleanup = prepared.cleanup;
    for (const key of plan.applied) plan.env[key] = prepared.command;
  }
  if (plan.enabled) {
    console.error("[tauri-dev] 已为当前 macOS 目标注入开发签名 runner；实际签名结果以 macos-dev-runner 输出为准。");
  }
  if (plan.skippedAmbiguous) {
    console.error("[tauri-dev] Cargo 配置含无法判断的 target cfg runner，本次不覆盖当前目标。");
  } else if (plan.skippedExistingRunner) {
    console.error("[tauri-dev] 当前 macOS 目标已有自定义 Cargo runner，本次不覆盖。");
  }

  let cliPath;
  try {
    cliPath = resolveTauriCli();
  } catch (error) {
    cleanup();
    console.error(`[tauri] ${error instanceof Error ? error.message : String(error)}`);
    process.exit(1);
  }

  const child = spawn(process.execPath, [cliPath, ...args], {
    stdio: "inherit",
    env: plan.env,
  });

  let interrupted = false;
  let exiting = false;
  const forward = (signal) => {
    try {
      child.kill(signal);
    } catch {
      // child already gone
    }
  };
  const finish = (code, signal) => {
    if (exiting) return;
    exiting = true;
    cleanup();
    const exitPlan = launcherChildExit({
      platform: process.platform,
      code,
      signal,
      interrupted,
    });
    if (exitPlan.kind === "resignal") {
      process.removeAllListeners(exitPlan.signal);
      process.kill(process.pid, exitPlan.signal);
      return;
    }
    process.exit(exitPlan.code);
  };
  const onInterrupt = () => {
    interrupted = true;
    if (shouldKillTreeOnInterrupt({
      platform: process.platform,
      forwardInterrupt: windowsPlan.forwardInterrupt,
    })) {
      killProcessTree(child.pid);
      finish(0, "SIGINT");
      return;
    }
    forward("SIGINT");
  };
  process.on("SIGINT", onInterrupt);
  process.on("SIGBREAK", onInterrupt);
  process.on("SIGTERM", () => forward("SIGTERM"));
  process.on("SIGHUP", () => forward("SIGHUP"));

  child.on("error", (error) => {
    cleanup();
    console.error(`[tauri] 启动失败：${error.message}`);
    process.exit(1);
  });
  child.on("exit", (code, signal) => {
    finish(code, signal);
  });
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  await main();
}

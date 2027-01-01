#!/usr/bin/env node
// Tauri `beforeDevCommand` for `tauri dev`.
// Vite must bind :1420 immediately: prepare-sidecar's cargo build can exceed
// Tauri's 180s wait, and it also contends with `cargo run` for target/.
// Reuse a staged sidecar when present; rebuild in the background otherwise.

import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  canReuseStagedSidecar,
  sidecarBuildLockPath,
  sidecarDestPath,
} from "./prepare-sidecar.mjs";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const UI = join(ROOT, "ui");
const DEV_PORT = 1420;

function spawnInherit(command, args, extra = {}) {
  return spawn(command, args, {
    cwd: ROOT,
    stdio: "inherit",
    windowsHide: true,
    ...extra,
  });
}

function listenerPid(port) {
  try {
    if (process.platform === "win32") {
      const out = execFileSync("netstat", ["-ano"], { encoding: "utf8" });
      const match = out.match(
        new RegExp(`127\\.0\\.0\\.1:${port}\\s+\\S+\\s+LISTENING\\s+(\\d+)`, "i"),
      );
      return match?.[1] ?? null;
    }
    const out = execFileSync("lsof", ["-t", `-iTCP:${port}`, "-sTCP:LISTEN"], {
      encoding: "utf8",
    });
    return out.trim().split(/\s+/)[0] || null;
  } catch {
    return null;
  }
}

function freeDevPort(port) {
  const pid = listenerPid(port);
  if (!pid || pid === String(process.pid)) return;
  console.log(`[tauri-dev-frontend] :${port} still held by pid ${pid}; stopping leftover Vite`);
  try {
    if (process.platform === "win32") {
      execFileSync("taskkill", ["/PID", pid, "/T", "/F"], { stdio: "ignore" });
    } else {
      process.kill(Number(pid), "SIGTERM");
    }
  } catch {
    // listener may have exited between netstat and kill
  }
}

async function main() {
  freeDevPort(DEV_PORT);

  const dest = sidecarDestPath();
  const reuse = await canReuseStagedSidecar(dest, { reuseExisting: true });
  if (!reuse) {
    console.log("[tauri-dev-frontend] sidecar stale; rebuilding xgrass-harness");
    mkdirSync(join(ROOT, "src-tauri", "binaries"), { recursive: true });
    writeFileSync(sidecarBuildLockPath(), String(process.pid));
  }
  const sidecarArgs = [join(ROOT, "scripts", "prepare-sidecar.mjs")];
  if (reuse) sidecarArgs.push("--reuse-existing");
  const sidecar = spawnInherit(process.execPath, sidecarArgs);
  sidecar.on("error", (error) => {
    console.error(`[prepare-sidecar] ${error.message}`);
  });

  const viteJs = join(UI, "node_modules", "vite", "bin", "vite.js");
  const ui = spawnInherit(process.execPath, [viteJs, "--port", String(DEV_PORT), "--strictPort"], {
    cwd: UI,
  });
  ui.on("error", (error) => {
    console.error(`[tauri-dev-frontend] ${error.message}`);
    process.exit(1);
  });

  const stop = (signal) => {
    if (process.platform === "win32") {
      for (const pid of [sidecar.pid, ui.pid]) {
        if (!pid) continue;
        try {
          execFileSync("taskkill", ["/PID", String(pid), "/T", "/F"], { stdio: "ignore" });
        } catch {
          // already gone
        }
      }
      return;
    }
    try {
      sidecar.kill(signal);
    } catch {
      // already gone
    }
    try {
      ui.kill(signal);
    } catch {
      // already gone
    }
  };
  process.on("SIGINT", () => stop("SIGINT"));
  process.on("SIGBREAK", () => stop("SIGINT"));
  process.on("SIGTERM", () => stop("SIGTERM"));

  ui.on("exit", (code, signal) => {
    stop("SIGTERM");
    if (signal) process.exit(1);
    process.exit(code ?? 1);
  });
}

main().catch((error) => {
  console.error(`[tauri-dev-frontend] ${error.message || error}`);
  process.exit(1);
});

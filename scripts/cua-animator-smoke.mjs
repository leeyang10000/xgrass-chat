#!/usr/bin/env node
// Protocol smoke test for the native CUA border/pointer animator.
// It only checks configure/settle/clear replies and EOF shutdown; it does not
// require an interactive desktop or alter any window.

import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { join, resolve } from "node:path";

function animatorPath(runtimeDir) {
  if (process.platform === "win32") {
    return join(
      runtimeDir,
      "node_modules",
      "@deepseek-ai",
      "dsh-cua-animations",
      "native",
      "bin",
      `win32-${process.arch}`,
      "dsh-cua-animator.exe",
    );
  }
  if (process.platform === "darwin") {
    return join(
      runtimeDir,
      "node_modules",
      "@deepseek-ai",
      "dsh-cua-animations",
      "native",
      "bin",
      `darwin-${process.arch}`,
      "dsh-cua-animator",
    );
  }
  return null;
}

export async function runAnimatorSmoke(runtimeDir) {
  const executable = animatorPath(runtimeDir);
  if (!executable) return { skipped: true };
  if (!existsSync(executable)) throw new Error(`animator missing: ${executable}`);
  return await new Promise((resolvePromise, reject) => {
    const child = spawn(executable, [], { stdio: ["pipe", "pipe", "pipe"] });
    let stdout = "";
    let stderr = "";
    let settled = false;
    let verified = false;
    const finish = (error, result) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      try {
        child.kill();
      } catch {
        // already exited
      }
      if (error) reject(error);
      else resolvePromise(result);
    };
    const timer = setTimeout(() => {
      finish(new Error(`animator did not answer in time; stderr: ${stderr.slice(0, 512)}`));
    }, 8000);
    child.stdout.setEncoding("utf8").on("data", (chunk) => {
      stdout += chunk;
      const lines = stdout.split("\n").filter(Boolean);
      if (lines.length >= 3) {
        try {
          const replies = lines.slice(0, 3).map((line) => JSON.parse(line));
          for (const id of [1, 2, 3]) {
            if (!replies.some((reply) => reply.id === id && reply.error === undefined)) {
              throw new Error(`missing success reply for instruction ${id}: ${stdout}`);
            }
          }
          verified = true;
          child.stdin.end();
        } catch (error) {
          finish(error);
        }
      }
    });
    child.stderr.setEncoding("utf8").on("data", (chunk) => {
      stderr += chunk.slice(0, 2048);
    });
    child.on("error", (error) => finish(error));
    child.on("exit", (code, signal) => {
      if (!settled) {
        if (verified && code === 0) {
          finish(null, { skipped: false });
        } else {
          finish(
            new Error(
              `animator exited early (${String(code)}, ${String(signal)}): ${stderr.slice(0, 512)}`,
            ),
          );
        }
      }
    });
    const write = (message) => child.stdin.write(`${JSON.stringify(message)}\n`);
    write({
      id: 1,
      method: "configure",
      reducedMotion: true,
      defaultHint: "操作中",
      defaultShortHint: "操作",
    });
    write({ id: 2, method: "settle", owner: "xgrass-smoke", window: "999999" });
    write({ id: 3, method: "clear", owner: "xgrass-smoke" });
    // Keep stdin open briefly so the WinExe input thread's queued accepts run
    // before EOF requests shutdown.
    setTimeout(() => {
      if (!settled) child.stdin.end();
    }, 1000);
  });
}

if (import.meta.main || process.argv[1] === new URL(import.meta.url).pathname) {
  const runtimeDir = resolve(process.argv[2] ?? join(import.meta.dirname, "..", "cua-runtime"));
  try {
    const result = await runAnimatorSmoke(runtimeDir);
    if (result.skipped) console.log("[cua-animator-smoke] skipped on this platform");
    else console.log("[cua-animator-smoke] ok: configure, settle, clear replies and EOF shutdown");
  } catch (error) {
    console.error(`[cua-animator-smoke] ${error instanceof Error ? error.message : String(error)}`);
    process.exit(1);
  }
}

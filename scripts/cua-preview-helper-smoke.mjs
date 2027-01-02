#!/usr/bin/env node
// Smoke test for the Windows/macOS preview helper binary. It invokes the helper
// with no window handle (must fail closed with a JSON error) and, when a real
// test window handle is supplied via XGRASS_PREVIEW_SMOKE_HWND, verifies one
// JPEG frame can be captured. It never sends input.

import { spawn, spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join, resolve } from "node:path";

function helperPath(runtimeDir) {
  if (process.platform === "win32" && process.arch === "x64") {
    return join(runtimeDir, "native", "xgrass-preview-helper.exe");
  }
  if (process.platform === "darwin" && (process.arch === "arm64" || process.arch === "x64")) {
    return join(runtimeDir, "native", "xgrass-preview-helper");
  }
  return null;
}

export async function runPreviewHelperSmoke(runtimeDir) {
  const executable = helperPath(runtimeDir);
  if (!executable) return { skipped: true };
  if (!existsSync(executable)) throw new Error(`preview helper missing: ${executable}`);
  const failClosed = spawnSync(executable, [], { timeout: 5000 });
  if (failClosed.status === 0) {
    throw new Error("preview helper must refuse a missing window handle");
  }
  const raw = Buffer.isBuffer(failClosed.stdout) ? failClosed.stdout : Buffer.from(failClosed.stdout ?? []);
  let parsed = null;
  try {
    if (raw.length < 5 || raw[0] !== 1) throw new Error("expected a type-1 JSON message");
    const length = raw.readUInt32LE(1);
    parsed = JSON.parse(raw.subarray(5, 5 + length).toString("utf8"));
  } catch {
    throw new Error("preview helper did not emit a binary JSON failure message");
  }
  if (parsed?.event !== "error") {
    throw new Error("preview helper failure shape is wrong");
  }
  const hwnd = process.env.XGRASS_PREVIEW_SMOKE_HWND?.trim();
  if (!hwnd) return { skipped: false, capturedFrames: 0 };
  return await new Promise((resolvePromise, reject) => {
    const child = spawn(executable, [hwnd, "15", "360"], {
      stdio: ["pipe", "pipe", "pipe"],
    });
    let buffer = Buffer.alloc(0);
    let frames = 0;
    let settled = false;
    const finish = (error, result) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      try {
        child.kill();
      } catch {
        // exited
      }
      if (error) reject(error);
      else resolvePromise(result);
    };
    const timer = setTimeout(() => {
      finish(new Error(`preview helper did not produce a frame: ${frames}`));
    }, 6000);
    child.stdout.on("data", (chunk) => {
      buffer = Buffer.concat([buffer, chunk]);
      while (buffer.length >= 5) {
        const type = buffer[0];
        const length = buffer.readUInt32LE(1);
        if (buffer.length < 5 + length) break;
        const payload = buffer.subarray(5, 5 + length);
        buffer = buffer.subarray(5 + length);
        if (type === 2 && payload.length > 10 && payload[8] === 0xff && payload[9] === 0xd8) {
          frames += 1;
          child.stdin.write(`${JSON.stringify({ method: "quit" })}\n`);
          finish(null, { skipped: false, capturedFrames: frames });
          return;
        }
      }
    });
    child.on("error", (error) => finish(error));
    child.on("exit", (code) => {
      if (!settled) finish(new Error(`preview helper exited before a frame (${String(code)})`));
    });
  });
}

if (import.meta.main || process.argv[1] === new URL(import.meta.url).pathname) {
  const runtimeDir = resolve(process.argv[2] ?? join(import.meta.dirname, "..", "cua-runtime"));
  try {
    const result = await runPreviewHelperSmoke(runtimeDir);
    if (result.skipped) console.log("[cua-preview-helper-smoke] skipped on this platform");
    else if (result.capturedFrames > 0)
      console.log(`[cua-preview-helper-smoke] ok: ${result.capturedFrames} JPEG frame(s)`);
    else console.log("[cua-preview-helper-smoke] ok: missing-handle refusal");
  } catch (error) {
    console.error(
      `[cua-preview-helper-smoke] ${error instanceof Error ? error.message : String(error)}`,
    );
    process.exit(1);
  }
}

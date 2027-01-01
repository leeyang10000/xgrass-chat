import test from "node:test";
import assert from "node:assert/strict";
import {
  WINDOWS_DEV_CONSOLE_ENV,
  launcherChildExit,
  planWindowsDevConsole,
  shouldKillTreeOnInterrupt,
} from "./tauri.mjs";

test("windows desktop dev injects the console marker and does not forward SIGINT", () => {
  const baseEnv = { PATH: "C:\\Windows", EXISTING: "keep" };
  for (const args of [
    ["dev", "--no-watch"],
    ["--config", "tauri.demo.json", "dev"],
    ["--", "dev"],
    ["-c", "src-tauri/tauri.conf.json", "dev"],
  ]) {
    const planned = planWindowsDevConsole({
      platform: "win32",
      args,
      env: baseEnv,
    });
    assert.equal(planned.enabled, true, args.join(" "));
    assert.equal(planned.env[WINDOWS_DEV_CONSOLE_ENV], "1", args.join(" "));
    assert.equal(planned.env.EXISTING, "keep");
    assert.equal(planned.forwardInterrupt, false, args.join(" "));
  }
  assert.equal(baseEnv[WINDOWS_DEV_CONSOLE_ENV], undefined);
});

test("windows build and non-desktop commands keep the original env and forward interrupts", () => {
  for (const args of [["build"], ["build", "--debug"], [], ["android", "dev"], ["info"]]) {
    const planned = planWindowsDevConsole({
      platform: "win32",
      args,
      env: { PATH: "C:\\Windows" },
    });
    assert.equal(planned.enabled, false, args.join(" ") || "(none)");
    assert.equal(planned.env[WINDOWS_DEV_CONSOLE_ENV], undefined, args.join(" ") || "(none)");
    assert.equal(planned.forwardInterrupt, true, args.join(" ") || "(none)");
  }
});

test("non-windows dev does not inject the windows console marker", () => {
  for (const platform of ["darwin", "linux"]) {
    const planned = planWindowsDevConsole({
      platform,
      args: ["dev"],
      env: { PATH: "/usr/bin" },
    });
    assert.equal(planned.enabled, false);
    assert.equal(planned.env[WINDOWS_DEV_CONSOLE_ENV], undefined);
    assert.equal(planned.forwardInterrupt, true);
  }
});

test("windows launcher exits instead of re-raising SIGINT", () => {
  assert.deepEqual(
    launcherChildExit({
      platform: "win32",
      code: 1,
      signal: "SIGINT",
      interrupted: true,
    }),
    { kind: "exit", code: 0 },
  );
  assert.deepEqual(
    launcherChildExit({ platform: "win32", code: 0, signal: null }),
    { kind: "exit", code: 0 },
  );
});

test("windows desktop dev kills the CLI tree on Ctrl+C instead of waiting", () => {
  assert.equal(
    shouldKillTreeOnInterrupt({ platform: "win32", forwardInterrupt: false }),
    true,
  );
  assert.equal(
    shouldKillTreeOnInterrupt({ platform: "win32", forwardInterrupt: true }),
    false,
  );
  assert.equal(
    shouldKillTreeOnInterrupt({ platform: "linux", forwardInterrupt: false }),
    false,
  );
});

test("unix launcher re-raises SIGINT so the shell keeps the interrupt", () => {
  assert.deepEqual(
    launcherChildExit({ platform: "linux", code: null, signal: "SIGINT" }),
    { kind: "resignal", signal: "SIGINT" },
  );
  assert.deepEqual(
    launcherChildExit({ platform: "darwin", code: 1, signal: null }),
    { kind: "exit", code: 1 },
  );
});

import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readlinkSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  configuredRunnerConflict,
  parseTauriCommand,
  planMacDevRunner,
  prepareRunnerCommand,
  runnerEnvName,
} from "./tauri.mjs";

const ROOT = join(fileURLToPath(new URL(".", import.meta.url)), "..");
const RUNNER_SOURCE = join(ROOT, "scripts/macos-dev-runner.sh");

const SINGLE_IDENTITY = [
  '  1) AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA "Apple Development: Dev One (TEAM123456)"',
  "     1 valid identities found",
].join("\n");

const MULTIPLE_IDENTITIES = [
  '  1) AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA "Apple Development: Dev One (TEAM123456)"',
  '  2) BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB "Apple Development: Dev Two (TEAM654321)"',
  "     2 valid identities found",
].join("\n");

function writeExecutable(path, body) {
  writeFileSync(path, body);
  chmodSync(path, 0o755);
}

function createFixture({ workspaceName = "workspace" } = {}) {
  const base = mkdtempSync(join(tmpdir(), "xgrass-runner-test-"));
  const workspace = join(base, workspaceName);
  mkdirSync(join(workspace, "scripts"), { recursive: true });
  mkdirSync(join(workspace, "target", "debug"), { recursive: true });
  const runner = join(workspace, "scripts", "macos-dev-runner.sh");
  writeFileSync(runner, readFileSync(RUNNER_SOURCE));
  chmodSync(runner, 0o755);

  const binary = join(workspace, "target", "debug", "xgrass-chat");
  writeExecutable(
    binary,
    `#!/bin/sh
printf 'APP_ARGS:%s\\n' "$*"
exit "\${APP_EXIT:-0}"
`,
  );
  const otherBinary = join(workspace, "target", "debug", "xgrass-other");
  writeExecutable(
    otherBinary,
    `#!/bin/sh
printf 'OTHER_ARGS:%s\\n' "$*"
`,
  );

  const binDir = join(base, "fake-bin");
  mkdirSync(binDir, { recursive: true });
  writeExecutable(
    join(binDir, "uname"),
    `#!/bin/sh
if [ "$1" = "-s" ]; then
  printf '%s\\n' "\${FAKE_UNAME:-Darwin}"
  exit 0
fi
/usr/bin/uname "$@"
`,
  );
  writeExecutable(
    join(binDir, "security"),
    `#!/bin/sh
if [ -n "\${FAKE_SECURITY_LOG:-}" ]; then
  printf '%s\\n' "$*" >> "$FAKE_SECURITY_LOG"
fi
if [ -n "\${FAKE_SECURITY_FILE:-}" ]; then
  cat "$FAKE_SECURITY_FILE"
else
  printf '%s\\n' "\${FAKE_SECURITY_OUTPUT:-}"
fi
exit "\${FAKE_SECURITY_EXIT:-0}"
`,
  );
  writeExecutable(
    join(binDir, "codesign"),
    `#!/bin/sh
if [ -n "\${FAKE_CODESIGN_LOG:-}" ]; then
  printf '%s\\n' "$*" >> "$FAKE_CODESIGN_LOG"
fi
case " $* " in
  *" --verify "*) exit "\${FAKE_CODESIGN_VERIFY_EXIT:-0}" ;;
  *" --sign "*) exit "\${FAKE_CODESIGN_SIGN_EXIT:-0}" ;;
esac
exit 0
`,
  );

  const env = {
    ...process.env,
    PATH: `${binDir}:${process.env.PATH}`,
    XGRASS_MACOS_DEV_SIGN: "1",
    FAKE_SECURITY_OUTPUT: SINGLE_IDENTITY,
    FAKE_CODESIGN_LOG: join(base, "codesign.log"),
  };
  return { base, workspace, runner, binary, otherBinary, binDir, env };
}

function runRunner(fixture, args, envUpdates = {}) {
  const result = spawnSync(fixture.runner, args, {
    env: { ...fixture.env, ...envUpdates },
    encoding: "utf8",
  });
  const codesignLog = existsSync(fixture.env.FAKE_CODESIGN_LOG)
    ? readFileSync(fixture.env.FAKE_CODESIGN_LOG, "utf8")
    : "";
  return { ...result, codesignLog };
}

test("macOS dev runner starts unsigned when no development identity exists", () => {
  const fixture = createFixture();
  try {
    const result = runRunner(fixture, [fixture.binary, "--flag"], {
      FAKE_SECURITY_OUTPUT: "     0 valid identities found",
    });
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stderr, /临时签名启动/);
    assert.match(result.stdout, /APP_ARGS:--flag/);
    assert.equal(result.codesignLog, "");
  } finally {
    rmSync(fixture.base, { recursive: true, force: true });
  }
});

test("macOS dev runner requires an explicit identity when multiple exist", () => {
  const fixture = createFixture();
  try {
    const ambiguous = runRunner(fixture, [fixture.binary], {
      FAKE_SECURITY_OUTPUT: MULTIPLE_IDENTITIES,
    });
    assert.notEqual(ambiguous.status, 0);
    assert.match(ambiguous.stderr, /XGRASS_DEV_SIGN_IDENTITY/);
    assert.equal(ambiguous.stdout.includes("APP_ARGS"), false);

    const selected = runRunner(fixture, [fixture.binary, "one", "two words"], {
      FAKE_SECURITY_OUTPUT: MULTIPLE_IDENTITIES,
      XGRASS_DEV_SIGN_IDENTITY: "Apple Development: Dev Two (TEAM654321)",
    });
    assert.equal(selected.status, 0, selected.stderr);
    assert.match(selected.stdout, /APP_ARGS:one two words/);
    assert.match(selected.codesignLog, /--sign BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB/);
    assert.match(selected.codesignLog, /--identifier com\.xgrass\.chat/);
    assert.match(selected.codesignLog, /--verify --strict/);
  } finally {
    rmSync(fixture.base, { recursive: true, force: true });
  }
});

test("macOS dev runner auto-selects a unique Apple Development identity and ignores other certs", () => {
  const fixture = createFixture();
  try {
    const output = [
      '  1) CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC "Developer ID Application: Other (TEAM000000)"',
      '  2) AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA "Apple Development: Dev One (TEAM123456)"',
      "     2 valid identities found",
    ].join("\n");
    const result = runRunner(fixture, [fixture.binary, "arg"], {
      FAKE_SECURITY_OUTPUT: output,
    });
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, /APP_ARGS:arg/);
    assert.match(result.stderr, /\[macos-dev-runner\] signed xgrass-chat identifier=com\.xgrass\.chat/);
    assert.match(result.codesignLog, /--sign AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA/);
  } finally {
    rmSync(fixture.base, { recursive: true, force: true });
  }
});

test("macOS dev runner fails on signing or verification failure without executing app", () => {
  const fixture = createFixture();
  try {
    const signFailure = runRunner(fixture, [fixture.binary], {
      FAKE_CODESIGN_SIGN_EXIT: "1",
    });
    assert.notEqual(signFailure.status, 0);
    assert.match(signFailure.stderr, /不会回退到临时签名/);
    assert.equal(signFailure.stdout.includes("APP_ARGS"), false);

    const verifyFailure = runRunner(fixture, [fixture.binary], {
      FAKE_CODESIGN_VERIFY_EXIT: "1",
    });
    assert.notEqual(verifyFailure.status, 0);
    assert.match(verifyFailure.stderr, /codesign --verify --strict/);
    assert.equal(verifyFailure.stdout.includes("APP_ARGS"), false);
  } finally {
    rmSync(fixture.base, { recursive: true, force: true });
  }
});

test("macOS dev runner handles workspace paths containing spaces", () => {
  const fixture = createFixture({ workspaceName: "workspace with spaces" });
  try {
    assert.match(fixture.binary, / /);
    const result = runRunner(fixture, [fixture.binary, "arg with space"]);
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, /APP_ARGS:arg with space/);
    assert.match(result.codesignLog, /--identifier com\.xgrass\.chat/);
  } finally {
    rmSync(fixture.base, { recursive: true, force: true });
  }
});

test("macOS dev runner passes through non-desktop binaries, non-macOS and disabled runs", () => {
  const fixture = createFixture();
  try {
    const other = runRunner(fixture, [fixture.otherBinary, "x"]);
    assert.equal(other.status, 0, other.stderr);
    assert.match(other.stdout, /OTHER_ARGS:x/);
    assert.equal(other.codesignLog, "");

    const nonMac = runRunner(fixture, [fixture.binary, "n"], { FAKE_UNAME: "Linux" });
    assert.equal(nonMac.status, 0, nonMac.stderr);
    assert.match(nonMac.stdout, /APP_ARGS:n/);
    assert.equal(nonMac.codesignLog, "");

    const disabled = runRunner(fixture, [fixture.binary, "d"], {
      XGRASS_MACOS_DEV_SIGN: "",
    });
    assert.equal(disabled.status, 0, disabled.stderr);
    assert.match(disabled.stdout, /APP_ARGS:d/);
    assert.equal(disabled.codesignLog, "");
  } finally {
    rmSync(fixture.base, { recursive: true, force: true });
  }
});

test("macOS dev runner preserves app exit code and rejects unmatched identity override", () => {
  const fixture = createFixture();
  try {
    const unmatched = runRunner(fixture, [fixture.binary], {
      XGRASS_DEV_SIGN_IDENTITY: "Apple Development: Missing (NOPE)",
    });
    assert.notEqual(unmatched.status, 0);
    assert.match(unmatched.stderr, /XGRASS_DEV_SIGN_IDENTITY/);

    const exited = runRunner(fixture, [fixture.binary], { APP_EXIT: "7" });
    assert.equal(exited.status, 7);
    assert.match(exited.stdout, /APP_ARGS:/);
  } finally {
    rmSync(fixture.base, { recursive: true, force: true });
  }
});

test("tauri wrapper only enables the runner for macOS tauri dev", () => {
  assert.equal(parseTauriCommand(["dev", "--no-watch"]), "dev");
  assert.equal(parseTauriCommand(["--config", "a.json", "dev"]), "dev");
  assert.equal(parseTauriCommand(["build", "--debug"]), "build");

  const baseEnv = { PATH: "/usr/bin", EXISTING: "keep" };
  const nonMac = planMacDevRunner({
    platform: "linux",
    arch: "arm64",
    args: ["dev"],
    env: baseEnv,
    configTexts: [],
  });
  assert.equal(nonMac.enabled, false);
  assert.equal(nonMac.env[runnerEnvName("aarch64-apple-darwin")], undefined);
  assert.equal(nonMac.env.EXISTING, "keep");

  const build = planMacDevRunner({
    platform: "darwin",
    arch: "arm64",
    args: ["build", "--bundles", "dmg"],
    env: baseEnv,
    configTexts: [],
  });
  assert.equal(build.enabled, false);
  assert.equal(build.env.XGRASS_MACOS_DEV_SIGN, undefined);

  const arm = planMacDevRunner({
    platform: "darwin",
    arch: "arm64",
    args: ["dev", "--no-watch"],
    env: baseEnv,
    runnerPath: "/workspace/scripts/macos-dev-runner.sh",
    configTexts: [],
  });
  assert.equal(arm.enabled, true);
  assert.equal(
    arm.env.CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER,
    "/workspace/scripts/macos-dev-runner.sh",
  );
  assert.equal(arm.env.XGRASS_MACOS_DEV_SIGN, "1");
  assert.equal(arm.env.EXISTING, "keep");

  const x64 = planMacDevRunner({
    platform: "darwin",
    arch: "x64",
    args: ["dev"],
    env: baseEnv,
    runnerPath: "/workspace/scripts/macos-dev-runner.sh",
    configTexts: [],
  });
  assert.equal(x64.env.CARGO_TARGET_X86_64_APPLE_DARWIN_RUNNER, "/workspace/scripts/macos-dev-runner.sh");

  const targeted = planMacDevRunner({
    platform: "darwin",
    arch: "arm64",
    args: ["dev", "--target", "x86_64-apple-darwin"],
    env: baseEnv,
    runnerPath: "/workspace/scripts/macos-dev-runner.sh",
    configTexts: [],
  });
  assert.equal(targeted.enabled, true);
  assert.ok(targeted.applied.includes("CARGO_TARGET_X86_64_APPLE_DARWIN_RUNNER"));
});

test("windows cargo runner config does not block the current macOS target", () => {
  const windowsConfig = readFileSync(join(ROOT, ".cargo", "config.toml"), "utf8");
  assert.match(windowsConfig, /x86_64-pc-windows-msvc/);
  assert.equal(
    configuredRunnerConflict(windowsConfig, "aarch64-apple-darwin"),
    "none",
  );
  const planned = planMacDevRunner({
    platform: "darwin",
    arch: "arm64",
    args: ["dev"],
    env: { PATH: "/usr/bin" },
    runnerPath: "/workspace/scripts/macos-dev-runner.sh",
    configTexts: [windowsConfig],
  });
  assert.equal(planned.enabled, true);
  assert.equal(planned.skippedExistingRunner, false);
  assert.equal(
    planned.env.CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER,
    "/workspace/scripts/macos-dev-runner.sh",
  );
});

test("same-target macOS runner is a conflict; other apple arch is not", () => {
  const armConfig = '[target.aarch64-apple-darwin]\nrunner = "custom"\n';
  const x64Config = '[target.x86_64-apple-darwin]\nrunner = "custom"\n';
  assert.equal(configuredRunnerConflict(armConfig, "aarch64-apple-darwin"), "match");
  assert.equal(configuredRunnerConflict(x64Config, "aarch64-apple-darwin"), "none");
  const same = planMacDevRunner({
    platform: "darwin",
    arch: "arm64",
    args: ["dev"],
    env: { PATH: "/usr/bin" },
    runnerPath: "/workspace/scripts/macos-dev-runner.sh",
    configTexts: [armConfig],
  });
  assert.equal(same.enabled, false);
  assert.equal(same.skippedExistingRunner, true);
  const other = planMacDevRunner({
    platform: "darwin",
    arch: "arm64",
    args: ["dev"],
    env: { PATH: "/usr/bin" },
    runnerPath: "/workspace/scripts/macos-dev-runner.sh",
    configTexts: [x64Config],
  });
  assert.equal(other.enabled, true);
});

test("unparseable cfg runner is an explicit skip, windows cfg is not", () => {
  const macosCfg = `[target.'cfg(target_os = "macos")']\nrunner = "custom"\n`;
  const windowsCfg = `[target.'cfg(windows)']\nrunner = "custom"\n`;
  const unknownCfg = `[target.'cfg(all())']\nrunner = "custom"\n`;
  assert.equal(configuredRunnerConflict(macosCfg, "aarch64-apple-darwin"), "match");
  assert.equal(configuredRunnerConflict(windowsCfg, "aarch64-apple-darwin"), "none");
  assert.equal(configuredRunnerConflict(unknownCfg, "aarch64-apple-darwin"), "ambiguous");
  const ambiguous = planMacDevRunner({
    platform: "darwin",
    arch: "arm64",
    args: ["dev"],
    env: { PATH: "/usr/bin" },
    runnerPath: "/workspace/scripts/macos-dev-runner.sh",
    configTexts: [unknownCfg],
  });
  assert.equal(ambiguous.enabled, false);
  assert.equal(ambiguous.skippedAmbiguous, true);
  const windows = planMacDevRunner({
    platform: "darwin",
    arch: "arm64",
    args: ["dev"],
    env: { PATH: "/usr/bin" },
    runnerPath: "/workspace/scripts/macos-dev-runner.sh",
    configTexts: [windowsCfg],
  });
  assert.equal(windows.enabled, true);
});

test("tauri wrapper does not overwrite an existing cargo runner", () => {
  const existingEnv = {
    PATH: "/usr/bin",
    CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER: "/custom/runner",
  };
  const fromEnv = planMacDevRunner({
    platform: "darwin",
    arch: "arm64",
    args: ["dev"],
    env: existingEnv,
    runnerPath: "/workspace/scripts/macos-dev-runner.sh",
    configTexts: [],
  });
  assert.equal(fromEnv.enabled, false);
  assert.equal(fromEnv.skippedExistingRunner, true);
  assert.equal(fromEnv.env.CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER, "/custom/runner");
  assert.equal(fromEnv.env.XGRASS_MACOS_DEV_SIGN, undefined);

  const fromConfig = planMacDevRunner({
    platform: "darwin",
    arch: "arm64",
    args: ["dev"],
    env: { PATH: "/usr/bin" },
    runnerPath: "/workspace/scripts/macos-dev-runner.sh",
    configTexts: ['[target.aarch64-apple-darwin]\nrunner = "custom"\n'],
  });
  assert.equal(fromConfig.enabled, false);
  assert.equal(fromConfig.skippedExistingRunner, true);
  assert.equal(fromConfig.env.XGRASS_MACOS_DEV_SIGN, undefined);
});

test("tauri wrapper gives cargo a space-free runner path when workspace has spaces", () => {
  const fixture = createFixture({ workspaceName: "space work" });
  try {
    const prepared = prepareRunnerCommand(fixture.runner);
    assert.doesNotMatch(prepared.command, /\s/);
    assert.equal(readlinkSync(prepared.command), fixture.runner);
    assert.ok(existsSync(prepared.command));
    const result = spawnSync(prepared.command, [fixture.binary, "p"], {
      env: fixture.env,
      encoding: "utf8",
    });
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, /APP_ARGS:p/);
    prepared.cleanup();
    assert.equal(existsSync(prepared.command), false);
  } finally {
    rmSync(fixture.base, { recursive: true, force: true });
  }
});

test("package script delegates through the wrapper and prepares the new CUA runtime", () => {
  const pkg = JSON.parse(readFileSync(join(ROOT, "package.json"), "utf8"));
  assert.equal(pkg.scripts.pretauri, undefined);
  assert.equal(pkg.scripts.tauri, "node scripts/tauri.mjs");
  const tauriConf = JSON.parse(readFileSync(join(ROOT, "src-tauri", "tauri.conf.json"), "utf8"));
  assert.match(tauriConf.build.beforeDevCommand, /prepare-cua\.mjs/);
  assert.doesNotMatch(tauriConf.build.beforeDevCommand, /fetch-cua-driver/);
  assert.match(tauriConf.build.beforeDevCommand, /tauri-dev-frontend\.mjs/);
  const frontend = readFileSync(join(ROOT, "scripts", "tauri-dev-frontend.mjs"), "utf8");
  assert.match(frontend, /prepare-sidecar\.mjs/);
  assert.match(frontend, /--reuse-existing/);
  assert.match(frontend, /vite\.js/);
  assert.match(frontend, /freeDevPort/);

  const version = spawnSync(process.execPath, [join(ROOT, "scripts", "tauri.mjs"), "--version"], {
    encoding: "utf8",
  });
  assert.equal(version.status, 0, version.stderr);
  assert.match(version.stdout, /tauri-cli/);
  const failure = spawnSync(
    process.execPath,
    [join(ROOT, "scripts", "tauri.mjs"), "definitely-not-a-command"],
    { encoding: "utf8" },
  );
  assert.notEqual(failure.status, 0);
});

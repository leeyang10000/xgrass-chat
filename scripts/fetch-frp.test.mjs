import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { mkdir, mkdtemp, readFile, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import assert from "node:assert/strict";

import { destinationPath, parseArgs, runFetch, selectedBinaries } from "./fetch-frp.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const SCRIPT = join(HERE, "fetch-frp.mjs");
const ARCHIVE_BYTES = Buffer.from("xgrass-frp-fixture-archive");
const ARCHIVE_SHA = createHash("sha256").update(ARCHIVE_BYTES).digest("hex");

function fixtureAssets() {
  return {
    "linux-x64": {
      asset: "frp_0.72.1_linux_amd64.tar.gz",
      sha256: ARCHIVE_SHA,
      triple: "x86_64-unknown-linux-gnu",
      ext: "",
    },
    "win32-x64": {
      asset: "frp_0.72.1_windows_amd64.zip",
      sha256: ARCHIVE_SHA,
      triple: "x86_64-pc-windows-msvc",
      ext: ".exe",
    },
  };
}

function fakeFetch(counter, options = {}) {
  return async (url) => {
    counter.count += 1;
    counter.urls.push(url);
    if (options.failFirst && counter.count <= options.failFirst) {
      throw new Error("temporary network failure");
    }
    return new Response(options.bytes ?? ARCHIVE_BYTES, { status: 200 });
  };
}

function fakeTar({ platform = "linux", missing = [] } = {}) {
  return async (_command, args) => {
    const extractDir = args[args.length - 1];
    const suffix = platform === "win32" ? ".exe" : "";
    const inner = join(extractDir, "frp_0.72.1_fixture");
    await mkdir(inner, { recursive: true });
    for (const name of ["frpc", "frps"]) {
      if (missing.includes(name)) continue;
      await writeFile(join(inner, `${name}${suffix}`), `${name}-binary`);
    }
  };
}

function silentLogger() {
  const logs = [];
  return {
    logs,
    log: (message) => logs.push(String(message)),
    warn: (message) => logs.push(String(message)),
  };
}

async function withTemp(fn) {
  const dir = await mkdtemp(join(tmpdir(), "xgrass-fetch-test-"));
  try {
    return await fn(dir);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}

test("parseArgs accepts defaults and all supported flags", () => {
  assert.deepEqual(parseArgs([]), { force: false, dest: null, only: null });
  assert.deepEqual(parseArgs(["--force", "--dest", "/out", "--only", "frpc"]), {
    force: true,
    dest: "/out",
    only: "frpc",
  });
  assert.deepEqual(parseArgs(["--only", "frps"]), {
    force: false,
    dest: null,
    only: "frps",
  });
  assert.deepEqual(selectedBinaries(null), ["frpc", "frps"]);
  assert.deepEqual(selectedBinaries("frpc"), ["frpc"]);
  assert.deepEqual(selectedBinaries("frps"), ["frps"]);
});

test("parseArgs rejects missing values, invalid values and unknown arguments", () => {
  for (const argv of [
    ["--dest"],
    ["--dest", ""],
    ["--dest", "--only"],
    ["--only"],
    ["--only", ""],
    ["--only", "both"],
    ["--only", "frpc", "--only", "bad"],
    ["--bogus"],
    ["positional"],
  ]) {
    assert.throws(() => parseArgs(argv), /missing value|invalid --only|unknown argument/, argv.join(" "));
  }
});

test("CLI exits non-zero for bad arguments without touching the network", () => {
  for (const args of [["--bogus"], ["--dest"], ["--only"], ["--only", "nope"]]) {
    const result = spawnSync(process.execPath, [SCRIPT, ...args], { encoding: "utf8" });
    assert.notEqual(result.status, 0, args.join(" "));
    assert.ok(result.stderr.length > 0, args.join(" "));
  }
});

test("destinationPath keeps the triple for default output and drops it for --dest", () => {
  const spec = { triple: "x86_64-unknown-linux-gnu", ext: "" };
  assert.equal(
    destinationPath({ destDir: "/tmp/bin", customDest: false, name: "frpc", spec }),
    join("/tmp/bin", "frpc-x86_64-unknown-linux-gnu")
  );
  assert.equal(
    destinationPath({ destDir: "/tmp/bin", customDest: true, name: "frpc", spec }),
    join("/tmp/bin", "frpc")
  );
  const winSpec = { triple: "x86_64-pc-windows-msvc", ext: ".exe" };
  assert.equal(
    destinationPath({ destDir: "C:/tmp/bin", customDest: true, name: "frps", spec: winSpec }),
    join("C:/tmp/bin", "frps.exe")
  );
});

test("default invocation writes triple-suffixed binaries and verifies the pin", async () => {
  await withTemp(async (temp) => {
    const outDir = join(temp, "binaries");
    const counter = { count: 0, urls: [] };
    const logger = silentLogger();
    const result = await runFetch({
      argv: [],
      platform: "linux",
      arch: "x64",
      assets: fixtureAssets(),
      outDir,
      fetchImpl: fakeFetch(counter),
      runImpl: fakeTar(),
      tempRoot: temp,
      logger,
    });
    assert.equal(result.skipped, false);
    assert.deepEqual(result.written, [
      join(outDir, "frpc-x86_64-unknown-linux-gnu"),
      join(outDir, "frps-x86_64-unknown-linux-gnu"),
    ]);
    assert.equal(await readFile(result.written[0], "utf8"), "frpc-binary");
    assert.equal(await readFile(result.written[1], "utf8"), "frps-binary");
    assert.equal(counter.count, 1);
    assert.match(counter.urls[0], /\/frp_0\.72\.1_linux_amd64\.tar\.gz$/);
  });
});

test("--dest writes plain names and keeps .exe on Windows", async () => {
  await withTemp(async (temp) => {
    const destDir = join(temp, "out");
    const result = await runFetch({
      argv: ["--dest", destDir],
      platform: "win32",
      arch: "x64",
      assets: fixtureAssets(),
      fetchImpl: fakeFetch({ count: 0, urls: [] }),
      runImpl: fakeTar({ platform: "win32" }),
      tempRoot: temp,
      logger: silentLogger(),
    });
    assert.deepEqual(result.written, [join(destDir, "frpc.exe"), join(destDir, "frps.exe")]);
    assert.equal(await readFile(join(destDir, "frpc.exe"), "utf8"), "frpc-binary");
    await assert.rejects(stat(join(destDir, "frpc-x86_64-pc-windows-msvc.exe")));
  });
});

test("--only copies, logs, caches and extracts only the selected binary", async () => {
  await withTemp(async (temp) => {
    const destDir = join(temp, "out");
    const assets = fixtureAssets();
    const firstLogger = silentLogger();
    const first = await runFetch({
      argv: ["--dest", destDir, "--only", "frpc"],
      platform: "linux",
      arch: "x64",
      assets,
      fetchImpl: fakeFetch({ count: 0, urls: [] }),
      runImpl: fakeTar(),
      tempRoot: temp,
      logger: firstLogger,
    });
    assert.deepEqual(first.written, [join(destDir, "frpc")]);
    assert.equal(await readFile(join(destDir, "frpc"), "utf8"), "frpc-binary");
    await assert.rejects(stat(join(destDir, "frps")));
    const writeLogs = firstLogger.logs.filter((line) => line.startsWith("wrote "));
    assert.deepEqual(writeLogs, [`wrote ${join(destDir, "frpc")}`]);
    if (process.platform !== "win32") {
      const mode = (await stat(join(destDir, "frpc"))).mode;
      assert.ok((mode & 0o111) !== 0, "non-Windows binary must be executable");
    }

    // Cache hit for the same selection never downloads.
    const cachedLogger = silentLogger();
    const cached = await runFetch({
      argv: ["--dest", destDir, "--only", "frpc"],
      platform: "linux",
      arch: "x64",
      assets,
      fetchImpl: async () => {
        throw new Error("cache hit must not download");
      },
      runImpl: async () => {
        throw new Error("cache hit must not extract");
      },
      tempRoot: temp,
      logger: cachedLogger,
    });
    assert.equal(cached.skipped, true);
    assert.deepEqual(cached.written, []);
    assert.match(cachedLogger.logs.join("\n"), /already present/);

    // Missing frps still triggers a download even though frpc is cached.
    await writeFile(join(destDir, "frpc"), "keep-frpc");
    const secondCounter = { count: 0, urls: [] };
    const second = await runFetch({
      argv: ["--dest", destDir, "--only", "frps"],
      platform: "linux",
      arch: "x64",
      assets,
      fetchImpl: fakeFetch(secondCounter),
      runImpl: fakeTar(),
      tempRoot: temp,
      logger: silentLogger(),
    });
    assert.equal(secondCounter.count, 1);
    assert.deepEqual(second.written, [join(destDir, "frps")]);
    assert.equal(await readFile(join(destDir, "frps"), "utf8"), "frps-binary");
    assert.equal(await readFile(join(destDir, "frpc"), "utf8"), "keep-frpc");

    // A missing selected binary in the archive fails before installing anything.
    const missingDir = join(temp, "missing");
    await assert.rejects(
      runFetch({
        argv: ["--dest", missingDir, "--only", "frps"],
        platform: "linux",
        arch: "x64",
        assets,
        fetchImpl: fakeFetch({ count: 0, urls: [] }),
        runImpl: fakeTar({ missing: ["frps"] }),
        tempRoot: temp,
        logger: silentLogger(),
      }),
      /frps missing after extraction/
    );
    await assert.rejects(stat(join(missingDir, "frps")));
  });
});

test("--force redownloads despite a cache hit and replaces the file", async () => {
  await withTemp(async (temp) => {
    const destDir = join(temp, "out");
    await mkdir(destDir, { recursive: true });
    const target = join(destDir, "frpc");
    await writeFile(target, "stale");
    const counter = { count: 0, urls: [] };
    const result = await runFetch({
      argv: ["--force", "--dest", destDir, "--only", "frpc"],
      platform: "linux",
      arch: "x64",
      assets: fixtureAssets(),
      fetchImpl: fakeFetch(counter),
      runImpl: fakeTar(),
      tempRoot: temp,
      logger: silentLogger(),
    });
    assert.equal(counter.count, 1);
    assert.equal(result.skipped, false);
    assert.deepEqual(result.written, [target]);
    assert.equal(await readFile(target, "utf8"), "frpc-binary");
  });
});

test("checksum mismatch fails without installing or overwriting files", async () => {
  await withTemp(async (temp) => {
    const destDir = join(temp, "out");
    await mkdir(destDir, { recursive: true });
    const existing = join(destDir, "frpc");
    await writeFile(existing, "existing-good");
    await assert.rejects(
      runFetch({
        argv: ["--force", "--dest", destDir, "--only", "frpc"],
        platform: "linux",
        arch: "x64",
        assets: fixtureAssets(),
        fetchImpl: fakeFetch({ count: 0, urls: [] }, { bytes: Buffer.from("tampered") }),
        runImpl: fakeTar(),
        tempRoot: temp,
        logger: silentLogger(),
      }),
      /sha256 mismatch/
    );
    assert.equal(await readFile(existing, "utf8"), "existing-good");

    const freshDir = join(temp, "fresh");
    await assert.rejects(
      runFetch({
        argv: ["--dest", freshDir],
        platform: "linux",
        arch: "x64",
        assets: fixtureAssets(),
        fetchImpl: fakeFetch({ count: 0, urls: [] }, { bytes: Buffer.from("tampered") }),
        runImpl: fakeTar(),
        tempRoot: temp,
        logger: silentLogger(),
      }),
      /sha256 mismatch/
    );
    await assert.rejects(stat(freshDir));
  });
});

test("download retries transient failures before verifying", async () => {
  await withTemp(async (temp) => {
    const destDir = join(temp, "out");
    const counter = { count: 0, urls: [] };
    const logger = silentLogger();
    const result = await runFetch({
      argv: ["--dest", destDir, "--only", "frps"],
      platform: "linux",
      arch: "x64",
      assets: fixtureAssets(),
      fetchImpl: fakeFetch(counter, { failFirst: 2 }),
      runImpl: fakeTar(),
      tempRoot: temp,
      logger,
    });
    assert.equal(counter.count, 3);
    assert.deepEqual(result.written, [join(destDir, "frps")]);
    assert.match(logger.logs.join("\n"), /attempt 1\/3/);
    assert.match(logger.logs.join("\n"), /attempt 3\/3/);
  });
});

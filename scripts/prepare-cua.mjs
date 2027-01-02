#!/usr/bin/env node
// Assemble the offline DeepSeek CUA runtime for this host.
//
// The runtime is the pinned `@deepseek-ai/dsh-cua-mcp` profile plus the
// minimal xgrass launcher in `vendor/deepseek-cua/adapter/launch.mjs`. The
// installed app never fetches Node packages: this build-time script installs
// the exact lockfile closure into `cua-runtime/`, verifies native helpers and
// licenses, and writes a manifest with SHA-256 checksums.

import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { applyRuntimePatches } from "../vendor/deepseek-cua/adapter/patch-runtime.mjs";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const VENDOR_DIR = join(ROOT, "vendor", "deepseek-cua");
const DEFAULT_OUT = join(ROOT, "cua-runtime");

export const UPSTREAM = Object.freeze({
  repository: "https://github.com/deepseek-ai/deepseek-harness",
  commit: "361c7c02f1cd",
  version: "0.4.1-alpha.2",
});

export const CUA_TOOLS = Object.freeze([
  "cua_get_api_reference",
  "cua_run_code",
  "cua_reset",
]);

export const NODE_REQUIREMENT = "^24.22.3 || >=26.13.1";

const SUPPORTED_PLATFORMS = new Set(["win32", "darwin", "linux"]);

export function hostPlatformKey(platform = process.platform, arch = process.arch) {
  return `${platform}-${arch}`;
}

export function sha256File(path) {
  return createHash("sha256").update(readFileSync(path)).digest("hex");
}

function listFiles(dir) {
  const out = [];
  const walk = (current) => {
    for (const entry of readdirSync(current, { withFileTypes: true })) {
      const path = join(current, entry.name);
      if (entry.isDirectory()) walk(path);
      else if (entry.isFile()) out.push(path);
    }
  };
  walk(dir);
  return out.sort();
}

export function treeDigest(dir) {
  const hash = createHash("sha256");
  for (const file of listFiles(dir)) {
    const rel = relative(dir, file).split(sep).join("/");
    hash.update(rel);
    hash.update("\0");
    hash.update(sha256File(file));
    hash.update("\n");
  }
  return hash.digest("hex");
}

export function nativeHelperPaths(platform, arch) {
  if (platform === "win32") {
    const base = `node_modules/@deepseek-ai/dsh-cua-windows/native/bin/win-${arch}`;
    return [
      { id: "cua-windows", path: `${base}/dsh-cua-windows.exe` },
      { id: "app-cast-windows", path: `${base}/dsh-app-cast-helper.exe` },
    ];
  }
  if (platform === "darwin") {
    return [
      { id: "cua-macos", path: "node_modules/@deepseek-ai/dsh-cua-macos/native/bin" },
    ];
  }
  return [];
}

export function animatorRuntimePath(platform, arch) {
  if (platform === "win32") {
    return `node_modules/@deepseek-ai/dsh-cua-animations/native/bin/win32-${arch}/dsh-cua-animator.exe`;
  }
  if (platform === "darwin") {
    return `node_modules/@deepseek-ai/dsh-cua-animations/native/bin/darwin-${arch}/dsh-cua-animator`;
  }
  return null;
}

export function previewHelperRuntimePath(platform, arch) {
  if (platform === "win32" && arch === "x64") return "native/xgrass-preview-helper.exe";
  if (platform === "darwin" && (arch === "arm64" || arch === "x64")) {
    return "native/xgrass-preview-helper";
  }
  return null;
}

export function runtimeComponents(platform, arch) {
  const components = [
    { id: "launcher", path: "vendor/deepseek-cua/adapter/launch.mjs", runtimePath: "launch.mjs" },
    { id: "package-manifest", path: "vendor/deepseek-cua/package.json", runtimePath: "package.json" },
    { id: "package-lock", path: "vendor/deepseek-cua/package-lock.json", runtimePath: "package-lock.json" },
    {
      id: "cua-mcp",
      path: "vendor/deepseek-cua/package-lock.json",
      runtimePath: "node_modules/@deepseek-ai/dsh-cua-mcp/lib/index.js",
    },
    {
      id: "cua",
      path: "vendor/deepseek-cua/package-lock.json",
      runtimePath: "node_modules/@deepseek-ai/dsh-cua/lib/index.js",
    },
    {
      id: "ptc-runtime-node",
      path: "vendor/deepseek-cua/package-lock.json",
      runtimePath: "node_modules/@deepseek-ai/dsh-ptc-runtime-node/lib/index.js",
    },
    {
      id: "sandbox-local",
      path: "vendor/deepseek-cua/package-lock.json",
      runtimePath: "node_modules/@deepseek-ai/dsh-sandbox-local/lib/index.js",
    },
  ];
  for (const helper of nativeHelperPaths(platform, arch)) {
    components.push({
      id: helper.id,
      path: "vendor/deepseek-cua/package-lock.json",
      runtimePath: helper.path,
    });
  }
  const animator = animatorRuntimePath(platform, arch);
  if (animator) {
    components.push({
      id: "cua-animator",
      path: "vendor/deepseek-cua/upstream/computer-use/cua-animations/native/build.mjs",
      runtimePath: animator,
    });
  }
  const preview = previewHelperRuntimePath(platform, arch);
  if (preview) {
    components.push({
      id: "cua-preview-helper",
      path:
        platform === "darwin"
          ? "vendor/deepseek-cua/native/xgrass-preview-helper/PreviewHelper.swift"
          : "vendor/deepseek-cua/native/xgrass-preview-helper/PreviewHelper.cpp",
      runtimePath: preview,
    });
  }
  return components;
}

export function licenseEntries() {
  return [
    {
      name: "DeepSeek Harness (MIT)",
      runtimePath: "licenses/deepseek-harness-LICENSE.txt",
      sourcePath: "vendor/deepseek-cua/licenses/deepseek-harness-LICENSE.txt",
    },
    {
      name: "DeepSeek Harness third-party notices",
      runtimePath: "licenses/THIRD_PARTY_NOTICES.md",
      sourcePath: "vendor/deepseek-cua/upstream/THIRD_PARTY_NOTICES.md",
    },
  ];
}

export function parseArgs(argv) {
  const args = {
    platform: process.platform,
    arch: process.arch,
    out: DEFAULT_OUT,
    verify: false,
    force: false,
    reuseExisting: false,
    offline: false,
    skipInstall: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--platform") args.platform = argv[++i];
    else if (arg === "--arch") args.arch = argv[++i];
    else if (arg === "--out") args.out = resolve(argv[++i]);
    else if (arg === "--verify") args.verify = true;
    else if (arg === "--force") args.force = true;
    else if (arg === "--reuse-existing") args.reuseExisting = true;
    else if (arg === "--offline") args.offline = true;
    else if (arg === "--skip-install") args.skipInstall = true;
    else throw new Error(`unknown argument: ${arg}`);
  }
  return args;
}

export function readLockPackages() {
  const lock = JSON.parse(readFileSync(join(VENDOR_DIR, "package-lock.json"), "utf8"));
  return lock.packages ?? {};
}

export function validateVendorInputs() {
  for (const file of [
    "package.json",
    "package-lock.json",
    "adapter/launch.mjs",
    "adapter/patch-runtime.mjs",
    "UPSTREAM.md",
    "licenses/deepseek-harness-LICENSE.txt",
    "upstream/THIRD_PARTY_NOTICES.md",
  ]) {
    const path = join(VENDOR_DIR, file);
    if (!existsSync(path)) throw new Error(`missing vendored CUA file: ${file}`);
  }
  const pkg = JSON.parse(readFileSync(join(VENDOR_DIR, "package.json"), "utf8"));
  const deps = pkg.dependencies ?? {};
  if (deps["@deepseek-ai/dsh-cua-mcp"] !== UPSTREAM.version) {
    throw new Error(
      `vendored cua-mcp must stay pinned to ${UPSTREAM.version}, got ${deps["@deepseek-ai/dsh-cua-mcp"]}`,
    );
  }
  if (deps["@deepseek-ai/dsh-cua-animations"] !== UPSTREAM.version) {
    throw new Error(
      `vendored cua-animations must stay pinned to ${UPSTREAM.version}, got ${deps["@deepseek-ai/dsh-cua-animations"]}`,
    );
  }
  for (const [name, version] of Object.entries(deps)) {
    if (/^[~^*<>]|latest|workspace:/.test(String(version))) {
      throw new Error(`dependency ${name} must use an exact pinned version, got ${version}`);
    }
  }
  const lock = readLockPackages();
  const mcp = lock["node_modules/@deepseek-ai/dsh-cua-mcp"];
  if (!mcp || mcp.version !== UPSTREAM.version || !mcp.integrity) {
    throw new Error("package-lock.json does not pin @deepseek-ai/dsh-cua-mcp with integrity");
  }
  const animations = lock["node_modules/@deepseek-ai/dsh-cua-animations"];
  if (!animations || animations.version !== UPSTREAM.version || !animations.integrity) {
    throw new Error(
      "package-lock.json does not pin @deepseek-ai/dsh-cua-animations with integrity",
    );
  }
  const adapter = readFileSync(join(VENDOR_DIR, "adapter/launch.mjs"), "utf8");
  if (/[A-Za-z]:[\\/]Projects[\\/]/.test(adapter) || adapter.includes("deepseek-harness/apps/cli")) {
    throw new Error("launcher must not reference local reference checkouts");
  }
}

export function buildManifest({ platform, arch, outDir, lockDigest, vendorTreeDigest }) {
  const components = {};
  for (const component of runtimeComponents(platform, arch)) {
    const target = join(outDir, component.runtimePath);
    if (!existsSync(target)) {
      throw new Error(`runtime component missing: ${component.runtimePath}`);
    }
    const info = statSync(target);
    const entry = {
      path: component.runtimePath,
      sha256: info.isDirectory() ? treeDigest(target) : sha256File(target),
      size: info.isDirectory() ? null : info.size,
    };
    components[component.id] = entry;
  }
  const licenses = [];
  for (const license of licenseEntries()) {
    const target = join(outDir, license.runtimePath);
    if (!existsSync(target)) throw new Error(`runtime license missing: ${license.runtimePath}`);
    licenses.push({
      name: license.name,
      path: license.runtimePath,
      sha256: sha256File(target),
    });
  }
  const lock = readLockPackages();
  const dependencyNames = Object.entries(lock)
    .filter(
      ([key]) =>
        key.startsWith("node_modules/") && existsSync(join(outDir, key, "package.json")),
    )
    .map(([key, value]) => ({
      name: key.slice("node_modules/".length),
      version: value.version ?? null,
    }));
  return {
    schemaVersion: 1,
    upstream: { ...UPSTREAM },
    platform,
    arch,
    profile: "cua-mcp",
    entry: "launch.mjs",
    node: {
      required: NODE_REQUIREMENT,
      buildHost: process.version,
    },
    protocol: {
      transport: "stdio",
      mcpRevision: "2025-06-18",
      tools: [...CUA_TOOLS],
    },
    isolation: {
      homeEnv: "DSH_HOME",
      workspaceEnv: "DSH_CUA_WORKSPACE",
      consentEnv: "DSH_CUA_CONSENT",
      consent: "elicit",
    },
    components,
    licenses,
    lockDigest,
    vendorTreeDigest,
    dependencyCount: dependencyNames.length,
  };
}

export function reusableRuntime(outDir, expected) {
  const manifestPath = join(outDir, "manifest.json");
  if (!existsSync(manifestPath)) return false;
  try {
    const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
    if (manifest.schemaVersion !== expected.schemaVersion) return false;
    if (manifest.platform !== expected.platform || manifest.arch !== expected.arch) return false;
    if (manifest.upstream?.commit !== UPSTREAM.commit || manifest.upstream?.version !== UPSTREAM.version) {
      return false;
    }
    if (manifest.lockDigest !== expected.lockDigest) return false;
    if (manifest.vendorTreeDigest !== expected.vendorTreeDigest) return false;
    for (const component of runtimeComponents(expected.platform, expected.arch)) {
      if (!existsSync(join(outDir, component.runtimePath))) return false;
    }
    for (const license of licenseEntries()) {
      if (!existsSync(join(outDir, license.runtimePath))) return false;
    }
    return manifest;
  } catch {
    return false;
  }
}

function nativeRuntimePaths(platform, arch) {
  const paths = [];
  const animator = animatorRuntimePath(platform, arch);
  if (animator) paths.push(animator);
  const preview = previewHelperRuntimePath(platform, arch);
  if (preview) paths.push(preview);
  return paths;
}

/**
 * An existing runtime can be patched in place when npm lock and native
 * helpers still match. Adapter/JS digest changes must not force a .NET/Swift
 * rebuild of helpers that are already on disk.
 */
export function refreshableRuntime(outDir, expected) {
  const manifest = reusableRuntime(outDir, {
    ...expected,
    vendorTreeDigest: expected.vendorTreeDigest,
  });
  if (manifest) return false;
  const manifestPath = join(outDir, "manifest.json");
  if (!existsSync(manifestPath)) return false;
  try {
    const stored = JSON.parse(readFileSync(manifestPath, "utf8"));
    if (stored.schemaVersion !== expected.schemaVersion) return false;
    if (stored.platform !== expected.platform || stored.arch !== expected.arch) return false;
    if (stored.upstream?.commit !== UPSTREAM.commit || stored.upstream?.version !== UPSTREAM.version) {
      return false;
    }
    if (stored.lockDigest !== expected.lockDigest) return false;
    for (const component of runtimeComponents(expected.platform, expected.arch)) {
      if (!existsSync(join(outDir, component.runtimePath))) return false;
    }
    for (const license of licenseEntries()) {
      if (!existsSync(join(outDir, license.runtimePath))) return false;
    }
    return stored;
  } catch {
    return false;
  }
}

function copyNativeHelpers(fromDir, toDir, platform, arch) {
  if (!fromDir || fromDir === toDir || !existsSync(fromDir)) return 0;
  let copied = 0;
  for (const rel of nativeRuntimePaths(platform, arch)) {
    const src = join(fromDir, rel);
    const dest = join(toDir, rel);
    if (!existsSync(src) || existsSync(dest)) continue;
    mkdirSync(dirname(dest), { recursive: true });
    copyFileSync(src, dest);
    copied += 1;
    const srcDir = dirname(src);
    const destDir = dirname(dest);
    for (const name of readdirSync(srcDir)) {
      const from = join(srcDir, name);
      const to = join(destDir, name);
      if (statSync(from).isFile() && !existsSync(to)) copyFileSync(from, to);
    }
  }
  return copied;
}

function refreshExistingRuntime(outDir, { platform, arch, lockDigest, vendorTreeDigest }) {
  copyFileSync(join(VENDOR_DIR, "adapter", "launch.mjs"), join(outDir, "launch.mjs"));
  copyFileSync(join(VENDOR_DIR, "package.json"), join(outDir, "package.json"));
  for (const license of licenseEntries()) {
    copyFileSync(
      join(VENDOR_DIR, license.sourcePath.replace(/^vendor\/deepseek-cua\//, "")),
      join(outDir, license.runtimePath),
    );
  }
  applyRuntimePatches(outDir);
  const manifest = buildManifest({
    platform,
    arch,
    outDir,
    lockDigest,
    vendorTreeDigest,
  });
  writeFileSync(join(outDir, "manifest.json"), `${JSON.stringify(manifest, null, 2)}\n`);
  return manifest;
}

function vendorDigest() {
  const files = [
    "package.json",
    "package-lock.json",
    "adapter/launch.mjs",
    "adapter/patch-runtime.mjs",
    "UPSTREAM.md",
    "native/xgrass-preview-helper/PreviewHelper.cpp",
    "native/xgrass-preview-helper/PreviewHelper.swift",
  ];
  const hash = createHash("sha256");
  for (const file of files) {
    hash.update(file);
    hash.update("\0");
    hash.update(readFileSync(join(VENDOR_DIR, file)));
    hash.update("\n");
  }
  return hash.digest("hex");
}

function runNpmCi(dir, offline) {
  const args = ["ci", "--omit=dev", "--ignore-scripts", "--no-audit", "--no-fund"];
  if (offline) args.push("--offline");
  const bundledNpmCli = join(
    dirname(process.execPath),
    "node_modules",
    "npm",
    "bin",
    "npm-cli.js",
  );
  const useBundledCli = existsSync(bundledNpmCli);
  const result = useBundledCli
    ? spawnSync(process.execPath, [bundledNpmCli, ...args], {
        cwd: dir,
        stdio: "inherit",
      })
    : spawnSync("npm", args, {
        cwd: dir,
        stdio: "inherit",
        shell: process.platform === "win32",
      });
  if (result.error || result.status !== 0) {
    throw new Error(
      `npm ci failed for CUA runtime with status ${result.status ?? 1}` +
        (result.error ? `: ${result.error.message}` : ""),
    );
  }
}

export function smokeTest(runtimeDir) {
  const script = join(ROOT, "scripts", "cua-runtime-smoke.mjs");
  const result = spawnSync(process.execPath, [script, runtimeDir], { stdio: "inherit" });
  if (result.status !== 0) {
    throw new Error(`CUA runtime smoke test failed with status ${result.status ?? 1}`);
  }
  const animatorScript = join(ROOT, "scripts", "cua-animator-smoke.mjs");
  const animator = spawnSync(process.execPath, [animatorScript, runtimeDir], {
    stdio: "inherit",
  });
  if (animator.status !== 0) {
    throw new Error(`CUA animator smoke test failed with status ${animator.status ?? 1}`);
  }
  const previewScript = join(ROOT, "scripts", "cua-preview-helper-smoke.mjs");
  const preview = spawnSync(process.execPath, [previewScript, runtimeDir], {
    stdio: "inherit",
  });
  if (preview.status !== 0) {
    throw new Error(`CUA preview helper smoke test failed with status ${preview.status ?? 1}`);
  }
}

/**
 * Build the pinned native animator from the vendored/npm-shipped sources.
 * Windows needs a .NET SDK on PATH or via DOTNET=<dotnet.exe>; macOS needs
 * the Swift toolchain. The build writes only into the staged runtime.
 */
export function buildAnimator(runtimeDir, platform, arch) {
  const packageDir = join(
    runtimeDir,
    "node_modules",
    "@deepseek-ai",
    "dsh-cua-animations",
  );
  const buildScript = join(packageDir, "native", "build.mjs");
  if (!existsSync(buildScript)) {
    throw new Error(`cua-animations native build script missing: ${buildScript}`);
  }
  const output = join(packageDir, "native", "bin", `${platform}-${arch}`);
  const env = { ...process.env };
  const dotnet = env.DOTNET?.trim();
  if (dotnet) {
    const delimiter = platform === "win32" ? ";" : ":";
    env.PATH = `${dirname(dotnet)}${delimiter}${env.PATH ?? ""}`;
  }
  const result = spawnSync(
    process.execPath,
    [buildScript, "--arch", arch, "--output-directory", output],
    { cwd: packageDir, env, stdio: "inherit" },
  );
  if (result.error || result.status !== 0) {
    throw new Error(
      `cua-animations native build failed (${platform}-${arch}); install the ` +
        `${platform === "win32" ? ".NET SDK (or set DOTNET)" : "Swift toolchain"}` +
        (result.error ? `: ${result.error.message}` : ""),
    );
  }
  const binary = join(
    output,
    platform === "win32" ? "dsh-cua-animator.exe" : "dsh-cua-animator",
  );
  if (!existsSync(binary)) {
    throw new Error(`cua-animations build did not produce ${binary}`);
  }
}

function fillMissingNativeHelpers(outDir, platform, arch) {
  if (!existsSync(outDir)) return 0;
  let built = 0;
  const previewRel = previewHelperRuntimePath(platform, arch);
  if (previewRel && !existsSync(join(outDir, previewRel))) {
    buildPreviewHelper(outDir, platform, arch);
    built += 1;
  }
  return built;
}

/** Build the Windows WGC or macOS ScreenCaptureKit preview helper. */
export function buildPreviewHelper(runtimeDir, platform, arch) {
  const relative = previewHelperRuntimePath(platform, arch);
  if (!relative) return;
  const sourceName = platform === "darwin" ? "PreviewHelper.swift" : "PreviewHelper.cpp";
  const source = join(VENDOR_DIR, "native", "xgrass-preview-helper", sourceName);
  if (!existsSync(source)) throw new Error(`preview helper source missing: ${source}`);
  const output = join(runtimeDir, relative);
  mkdirSync(dirname(output), { recursive: true });
  if (platform === "darwin") {
    const tripleArch = arch === "x64" ? "x86_64" : "arm64";
    const result = spawnSync(
      "/usr/bin/xcrun",
      [
        "swiftc",
        "-O",
        "-target",
        `${tripleArch}-apple-macos14.0`,
        "-framework",
        "ScreenCaptureKit",
        "-framework",
        "CoreGraphics",
        "-framework",
        "ImageIO",
        "-framework",
        "UniformTypeIdentifiers",
        "-framework",
        "Foundation",
        "-o",
        output,
        source,
      ],
      { stdio: "inherit" },
    );
    if (result.error || result.status !== 0) {
      throw new Error(
        "xgrass preview helper build failed; install Xcode Command Line Tools and the Swift toolchain" +
          (result.error ? `: ${result.error.message}` : ""),
      );
    }
    if (!existsSync(output)) {
      throw new Error(`xgrass preview helper build did not produce ${output}`);
    }
    return;
  }
  const vswhere = join(
    process.env["ProgramFiles(x86)"] ?? "C:\\Program Files (x86)",
    "Microsoft Visual Studio",
    "Installer",
    "vswhere.exe",
  );
  let install = "";
  if (existsSync(vswhere)) {
    const found = spawnSync(
      vswhere,
      [
        "-latest",
        "-products",
        "*",
        "-requires",
        "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
        "-property",
        "installationPath",
      ],
      { encoding: "utf8" },
    );
    install = (found.stdout ?? "").trim().split(/\r?\n/)[0] ?? "";
  }
  const vcvars = install
    ? join(install, "VC", "Auxiliary", "Build", "vcvars64.bat")
    : "";
  if (!vcvars || !existsSync(vcvars)) {
    throw new Error(
      "xgrass preview helper build requires Visual Studio MSVC C++ tools (vcvars64.bat not found); install the Desktop development with C++ workload",
    );
  }
  const scratch = mkdtempSync(join(tmpdir(), "xgrass-preview-helper-"));
  try {
    const batch = join(scratch, "build-preview-helper.cmd");
    writeFileSync(
      batch,
      [
        "@echo off",
        `call "${vcvars}" >nul`,
        `cl /nologo /std:c++17 /EHsc /MD /O2 /utf-8 /D_WIN32_WINNT=0x0A00 "${source}" /Fo"${join(scratch, "PreviewHelper.obj")}" /Fe"${output}" /link windowsapp.lib d3d11.lib d3dcompiler.lib dxgi.lib user32.lib ole32.lib windowscodecs.lib`,
        "exit /b %ERRORLEVEL%",
        "",
      ].join("\r\n"),
    );
    const result = spawnSync("cmd", ["/d", "/c", batch], {
      cwd: scratch,
      stdio: "inherit",
    });
    if (result.error || result.status !== 0) {
      throw new Error(
        "xgrass preview helper build failed" +
          (result.error ? `: ${result.error.message}` : ""),
      );
    }
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
  if (!existsSync(output)) {
    throw new Error(`xgrass preview helper build did not produce ${output}`);
  }
}

export async function prepareCuaRuntime(options = {}) {
  const platform = options.platform ?? process.platform;
  const arch = options.arch ?? process.arch;
  const outDir = resolve(options.out ?? DEFAULT_OUT);
  validateVendorInputs();
  if (!SUPPORTED_PLATFORMS.has(platform)) {
    throw new Error(`unsupported CUA platform: ${platform}`);
  }
  if (platform === "linux") {
    // Tauri resource mapping still needs the directory at build time. Keep it
    // empty so Linux packages contain no CUA runtime or helpers.
    rmSync(outDir, { recursive: true, force: true });
    mkdirSync(outDir, { recursive: true });
    return {
      skipped: true,
      reason: "desktop CUA is unavailable on Linux; no runtime is built or packaged",
    };
  }
  if (platform !== process.platform || arch !== process.arch) {
    throw new Error(
      `prepare-cua builds the host runtime only (host ${process.platform}-${process.arch}, requested ${platform}-${arch})`,
    );
  }
  // Windows npm packages only include win-x64 helpers. macOS ships both
  // darwin-arm64 and darwin-x64 under native/bin.
  if (platform === "win32" && arch !== "x64") {
    throw new Error(
      `pinned CUA native helper for ${platform}-${arch} is not shipped by the npm package; ` +
        "build it from vendor/deepseek-cua/upstream/computer-use with the platform SDK first",
    );
  }
  const lockDigest = sha256File(join(VENDOR_DIR, "package-lock.json"));
  const vDigest = vendorDigest();
  const expected = {
    schemaVersion: 1,
    platform,
    arch,
    lockDigest,
    vendorTreeDigest: vDigest,
  };
  if (options.reuseExisting || !options.force) {
    fillMissingNativeHelpers(outDir, platform, arch);
    const existing = reusableRuntime(outDir, expected);
    if (existing) {
      if (options.verify) smokeTest(outDir);
      return { skipped: false, reused: true, outDir, manifest: existing };
    }
    const refreshable = refreshableRuntime(outDir, expected);
    if (refreshable) {
      const manifest = refreshExistingRuntime(outDir, {
        platform,
        arch,
        lockDigest,
        vendorTreeDigest: vDigest,
      });
      if (options.verify) smokeTest(outDir);
      return { skipped: false, reused: true, refreshed: true, outDir, manifest };
    }
  }

  mkdirSync(dirname(outDir), { recursive: true });
  const staging = `${outDir}.staging-${process.pid}`;
  rmSync(staging, { recursive: true, force: true });
  mkdirSync(join(staging, "licenses"), { recursive: true });
  try {
    copyFileSync(join(VENDOR_DIR, "package.json"), join(staging, "package.json"));
    copyFileSync(join(VENDOR_DIR, "package-lock.json"), join(staging, "package-lock.json"));
    copyFileSync(join(VENDOR_DIR, "adapter", "launch.mjs"), join(staging, "launch.mjs"));
    for (const license of licenseEntries()) {
      copyFileSync(join(VENDOR_DIR, license.sourcePath.replace(/^vendor\/deepseek-cua\//, "")), join(staging, license.runtimePath));
    }
    if (!options.skipInstall) {
      runNpmCi(staging, options.offline);
    }
    applyRuntimePatches(staging);
    copyNativeHelpers(outDir, staging, platform, arch);
    const animatorRel = animatorRuntimePath(platform, arch);
    if (animatorRel && !existsSync(join(staging, animatorRel))) {
      buildAnimator(staging, platform, arch);
    }
    const previewRel = previewHelperRuntimePath(platform, arch);
    if (previewRel && !existsSync(join(staging, previewRel))) {
      buildPreviewHelper(staging, platform, arch);
    }
    const manifest = buildManifest({
      platform,
      arch,
      outDir: staging,
      lockDigest,
      vendorTreeDigest: vDigest,
    });
    writeFileSync(join(staging, "manifest.json"), `${JSON.stringify(manifest, null, 2)}\n`);
    rmSync(outDir, { recursive: true, force: true });
    renameSync(staging, outDir);
    if (options.verify) smokeTest(outDir);
    return { skipped: false, reused: false, outDir, manifest };
  } catch (error) {
    rmSync(staging, { recursive: true, force: true });
    throw error;
  }
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const result = await prepareCuaRuntime(args);
  if (result.skipped) {
    console.log(`[prepare-cua] skipped: ${result.reason}`);
    return;
  }
  const { manifest, outDir, reused, refreshed } = result;
  console.log(
    `[prepare-cua] ${refreshed ? "refreshed" : reused ? "reused" : "prepared"} ${relative(ROOT, outDir) || outDir} ` +
      `(${manifest.platform}-${manifest.arch}, ${manifest.dependencyCount} packages, upstream ${manifest.upstream.commit})`,
  );
  if (args.verify) console.log("[prepare-cua] three-tool smoke test passed");
}

if (import.meta.main || process.argv[1] === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    console.error(`[prepare-cua] ${error instanceof Error ? error.message : String(error)}`);
    process.exit(1);
  });
}

# DeepSeek CUA upstream provenance

- Repository: `https://github.com/deepseek-ai/deepseek-harness`
- Upstream commit: `361c7c02f1cd` (DeepSeek Harness 0.4.1-alpha.2)
- Upstream entry: `packages/computer-use/cua-mcp` (`dsh --profile cua-mcp`)
- License: MIT (`licenses/deepseek-harness-LICENSE.txt`)

## Layout

- `upstream/computer-use/` — verbatim copy of the upstream
  `packages/computer-use` tree at the pinned commit: `cua-mcp`, `cua`,
  `computer-use`, `tool-cua`, `cua-windows`, `cua-macos`, `app-cast`, and
  `cua-animations`, including native sources, tests, docs, and licenses.
- `upstream/apps-cli/` — the upstream launcher sources (`bin.ts`, `args.ts`,
  `profile-boot.ts`, `process-shutdown.ts`) that `adapter/launch.mjs` was
  reduced from.
- `upstream/THIRD_PARTY_NOTICES.md` — upstream third-party notices at the
  pinned commit.
- `adapter/launch.mjs` — xgrass's minimal profile launcher. It boots only the
  `cua-mcp` profile from the pinned `@deepseek-ai/dsh-cua-mcp` package with
  `@deepseek-ai/dsh-app-boot`; it does not import the upstream CLI package
  (whose dependency tree contains unrelated model/UI/Electron profiles).
- `package.json` + `package-lock.json` — exact runtime dependency closure and
  integrity hashes. The runtime installs these published packages at build
  time; the installed app never performs network installation.
- `licenses/` — upstream license texts shipped with the runtime.

## Runtime behavior

The runtime executes `launch.mjs` with Node (`^24.22.3 || >=26.13.1`
recommended by upstream). The server speaks MCP 2025 over stdio and exposes
only `cua_get_api_reference`, `cua_run_code`, and `cua_reset`. The launcher
keeps all state under the caller-provided `DSH_HOME` and starts programs in
`DSH_CUA_WORKSPACE`; xgrass passes per-task isolated directories.

`scripts/prepare-cua.mjs` assembles the offline `cua-runtime/` directory,
writes `manifest.json` with upstream commit, entry point, Node requirement,
native helper paths, license entries, and SHA-256 checksums.

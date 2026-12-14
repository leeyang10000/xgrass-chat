# Third-party notices

## Cua Driver (MIT)

The desktop-control sidecar is an unmodified build of
[trycua/cua](https://github.com/trycua/cua)'s `cua-driver-rs` release,
pinned to `v0.73.7`. It is MIT licensed; the upstream `LICENSE` applies.

Only the MIT-licensed driver is bundled. The separate `cua-perception`
extension is **not** included: its OmniParser component is AGPL-3.0-only.

## DeepSeek Harness (MIT)

Browser/CUA policy, ownership rules and tool-result shaping were informed by
`D:/Projects/deepseek-harness` (MIT, Copyright 2026 DeepSeek). No Cordis plugin
system, marketplace or `cua_run_code` REPL was copied.

## Playwright MCP (Apache-2.0)

The worker browser runs the unmodified `@playwright/mcp` package, pinned to
`0.0.87`, installed at runtime under the user's data directory. Playwright and
Chromium carry their own Apache-2.0 / BSD-style notices from their packages.

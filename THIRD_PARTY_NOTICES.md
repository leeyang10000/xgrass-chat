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

## xterm.js and addon-fit (MIT)

The built-in Terminal app vendors the unmodified `@xterm/xterm@5.5.0` and
`@xterm/addon-fit@0.10.0` browser bundles under
`built-in-apps/terminal/app/ui/vendor/` (MIT, Copyright 2014-2025 The xterm.js
authors). Their upstream license files are kept beside the vendored files.

# xgrass-web

Compatibility CLI for `pnpm dev:web` / `cargo run -p xgrass-web`. It calls `xgrass_host::cli::run()`. This is the **same authenticated Host** as `xgrass-harness`, not a second unauthenticated service and not the browser frontend.

- **License:** Apache-2.0
- **Kind:** binary only (no library API)

## When to use it

- Keep using the old `xgrass-web` / `pnpm dev:web` command.
- **New projects should not depend on this crate.** Start a node with:

```bash
cargo run -p xgrass-host --bin xgrass-harness
# or
pnpm dev
```

The browser UI lives in [`ui/`](../../ui/package.json): `pnpm --dir ui dev` (Vite `:1420`, proxies `/api` → 3000 and `/v1` → 3100). Production static files are built by `deploy/docker/Dockerfile.web`, not by this binary.

## How to run

```bash
cargo run -p xgrass-web
# equivalent to: cargo run -p xgrass-host --bin xgrass-harness
```

Flags, auth, and key commands match [`xgrass-host`](../xgrass-host/README.md). Success is the same: `GET /api/meta` requires a valid Bearer token.

## Limits

- No separate implementation, default port, or route table.
- To embed the HTTP data plane, depend on `xgrass-host` and call `start_host`.

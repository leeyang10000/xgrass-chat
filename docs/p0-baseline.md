# P0 · Baseline, contract and security defaults

Baseline commit: `main@84ccd5b` (`Add built-in Tasks app with host.tasks capability`).

## Environment checked

| Tool | Version |
|---|---|
| Rust / Cargo | `rustc 1.99.1` / `cargo 1.99.1` (workspace `rust-version = 1.89`) |
| Node | `v24.14.0` |
| pnpm | `11.9.0` |
| Platform | Windows (x86_64) |

`cargo metadata --no-deps --format-version 1` lists these workspace packages
before this work: `xgrass-app` (lib/tests), `xgrass-core` (lib/tests),
`xgrass-harness` (lib), `xgrass-sandbox` (lib), `xgrass-web` (bin), and
`xgrass-chat` (bin/build script).

## Existing baseline tests (before changes)

Commands were run against `main@84ccd5b` with isolated `XGRASS_HOME`,
`XGRASS_DATA_DIR` and `XGRASS_WORKDIR` when any runtime test needed data.

| Command | Result |
|---|---|
| `pnpm --dir ui test` | 249 passed / 0 failed |
| `pnpm run test:builtin-apps` | 20 passed / 0 failed |
| `pnpm --dir ui build` | passed (checked later in P2/P8) |
| `cargo test -p xgrass-web -p xgrass-app -p xgrass-core` | `xgrass-app` 33 unit + 17 platform passed; `xgrass-core` 321 passed / 1 ignored (plus 4 ignored runtime/browser/CUA tests); `xgrass-web` 2 passed; pre-existing warnings only |

Existing failures at baseline: none in the UI / builtin-app suite. Any later
failure is listed with the stage that introduced it.

## Frozen contract v1

Shared JSON fixtures live in `contracts/v1/` and are checked by executable tests
in `xgrass-host`, `xgrass-server` and `ui` (`transport-contract.test.ts`).

- Protocol major version: `1`.
- New fields: `snake_case`; legacy business fields keep their existing
  serialization (`beforeSeq`, `app.multiInstance`, `appKey`, ...).
- Time: UTC RFC3339. IDs: opaque strings.
- New error envelope: `{ "code": "...", "message": "..." }`. Clients also accept
  legacy `{ "error": "..." }` during migration.
- `401` invalid/revoked credential, `403` insufficient permission, `409`
  conflict; unknown API route returns JSON `404`, never the SPA.
- Authentication failure is never reported as a network failure.

## Security defaults adopted from the plan (not relaxed)

1. Harness binds loopback (`127.0.0.1`) by default. LAN is explicit and requires
   TLS (`XGRASS_LAN_BIND` + `XGRASS_TLS_CERT`/`XGRASS_TLS_KEY`). mDNS is only
   published after TLS is ready, and TXT records contain only `id/name/ver`.
2. Node API keys are retrieved as plaintext by the owner after login. At rest
   the Server and Harness store `token_ciphertext` using reversible AEAD
   encryption with a key file kept outside the SQLite database; token digests
   are SHA-256 of high-entropy random tokens.
3. Credential domains are independent: business API keys (`xg_...`), local
   management (`--ensure-key` bootstrap token or local CLI), device enrollment
   credentials (`xgd_...`), account sessions / PATs, login-client
   installations, remote access sessions/tickets and one-time grants are
   separate. Business keys cannot manage other keys. Local management
   permission is never synced to an account.
4. Apps reuse the Harness outward listener only through an allow-listed proxy;
   the private `127.0.0.1:0` AppGateway is never exposed directly. App HTML is
   never mounted on the control-plane SPA origin.
5. CORS is exact-origin allow-list (`XGRASS_ALLOWED_ORIGINS`, default only the
   Tauri and local Vite origins); credentials are not broad-trusted to LAN.
6. No long-lived node key is placed in a URL query string or an app iframe URL;
   Apps use a one-time launch ticket and a path-scoped HttpOnly app session.

## Deployment parameters to provide before remote/LAN acceptance

| Parameter | Variable / file | Missing means |
|---|---|---|
| Control-plane origin | `XGRASS_SERVER_URL` (Harness), Server listen host/port | Server login/sync disabled, offline still works |
| Node HTTPS certificate/key | `XGRASS_TLS_CERT`, `XGRASS_TLS_KEY` (PEM) | LAN discovery and HTTPS bind disabled |
| Trusted CA for LAN clients | `XGRASS_TRUSTED_CA` or OS trust store | LAN candidates cannot be verified; no key sent |
| Allowed Web/Tauri origins | `XGRASS_ALLOWED_ORIGINS` | Only built-in Tauri/Vite loopback origins |
| `XGRASS_SERVER_DATA_DIR` / `XGRASS_SERVER_MASTER_KEY_FILE` | `<data>/server` / `<data>/server-master.key` | Server data directory and file master key; missing key with existing ciphertext refuses to start |
| Master key files | `<harness data>/harness-master.key`, `<server data>/server-master.key` | Created on first initialization with owner-only permissions |
| Native relay | `XGRASS_RELAY_ENABLED=1` default seed; Admin live switch + optional `XGRASS_RELAY_PILOT_NODES` allow-list (empty allows all eligible nodes when enabled); node-side local/env authorization | Remote relay not advertised while the Admin/server switch is off; advertising still requires global enable, node local authorization, bound owner and a live session. Local/offline/LAN still work (see `docs/deploy-relay.md`) |

These gaps block real remote-relay and LAN acceptance on machines without certificates,
domains or a second host; offline desktop, local HTTP and Server integration
are tested without them.

## P0 mapping status

Every existing route and Tauri command is classified in
`docs/architecture-mapping.md`. No legacy unauthenticated entry remains after
P1/P4: `xgrass-web` becomes a thin wrapper over the same authenticated Host
implementation, and the Tauri app no longer embeds `ChatService`.

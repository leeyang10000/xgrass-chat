# Xgrass protocol fixtures (v1)

These JSON fixtures are the shared, versioned cross-endpoint contract for the
Harness data plane (`xgrass-host` / `xgrass-harness`), the Server control plane
(`xgrass-server`) and the shared UI (`ui/`).

- `protocol_version` is the integer major version `1`.
- New protocol fields are `snake_case`; legacy business fields keep their
  existing serialization (for example history `beforeSeq`, app `open` record
  fields such as `app.multiInstance`).
- Timestamps are UTC RFC3339 (`YYYY-MM-DDTHH:MM:SSZ`).
- IDs are opaque strings.
- New errors are `{ "code": "...", "message": "..." }`. During migration the
  client also accepts legacy `{ "error": "..." }` responses.
- Status mapping: `401` invalid/revoked credential (never treat as a network
  failure), `403` authenticated but insufficient permission, `409` conflict,
  unknown API route returns a JSON `404` (never the SPA index.html).
- Credentials in these fixtures are obvious placeholders and are not real.

## Fixture map

| File | Producer / consumer | Purpose |
|---|---|---|
| `ready.json` | Harness stdout -> desktop parent | One-line `--ensure-key` sidecar handshake |
| `meta.json` | `GET /api/meta` | Existing meta plus `harness_id`, `protocol_version`, `capabilities` |
| `node_keys_list.json` | `GET /api/node/keys` | Key metadata only (never token values) |
| `node_key_create_request.json` / `node_key_create_response.json` | `POST /api/node/keys` | Raw token returned exactly once |
| `node_key_patch_request.json` / `node_key_response.json` | `PATCH /api/node/keys/{id}` | Rename only |
| `claim_request.json` / `claim_response.json` | `POST /v1/keys/claim` | Account claims a node key |
| `claim_conflict.json` | `POST /v1/keys/claim` 409 | Other account already owns the key (no owner leak) |
| `sync_request.json` / `sync_response.json` | `POST /v1/harness/sync` | Full key snapshot, tombstone without token |
| `error_unauthorized.json` / `error_forbidden.json` | Any API | New `{code,message}` error envelope |
| `sse.json` | `GET /api/events` | Byte chunks split inside UTF-8 code points, CRLF, heartbeat, multi-line data |
| `app_open_request.json` / `app_open.json` | `POST /api/apps/open` | Relative controlled app URL plus one-time launch ticket |

## Executable checks

- `cargo test -p xgrass-host contract`
- `cargo test -p xgrass-server contract`
- `pnpm --dir ui test` (includes `src/transport-contract.test.ts`)
- `pnpm run test:builtin-apps`

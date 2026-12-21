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
- Optional fields are additive: old Servers omit `harness_name`/`frp_status`
  and old Hosts omit the sync `frp` negotiation object. Clients must not infer
  FRP enablement from missing fields.

## Fixture map

| File | Producer / consumer | Purpose |
|---|---|---|
| `ready.json` | Harness stdout -> desktop parent | One-line `--ensure-key` sidecar handshake |
| `meta.json` | `GET /api/meta` | Existing meta plus `harness_id`, `protocol_version`, `capabilities` (including `frp_http_v1`) |
| `node_keys_list.json` | `GET /api/node/keys` | Key metadata only (never token values) |
| `node_key_create_request.json` / `node_key_create_response.json` | `POST /api/node/keys` | Raw token returned exactly once |
| `node_key_patch_request.json` / `node_key_response.json` | `PATCH /api/node/keys/{id}` | Rename only |
| `claim_request.json` / `claim_response.json` | `POST /v1/keys/claim` | Account claims a node key; optional device name/FRP status fields |
| `claim_conflict.json` | `POST /v1/keys/claim` 409 | Other account already owns the key (no owner leak) |
| `sync_request.json` / `sync_response.json` | `POST /v1/harness/sync` | Full key snapshot, optional `frp` protocol/local opt-in, `frp` config or null |
| `harness_notify_request.json` / `harness_notify_response.json` | `POST /v1/harness/notify` | Closed `{kind, harness_id, event_id}` envelope (no chat content); `xgd_` credential only |
| `harness_notify_duplicate_response.json` | `POST /v1/harness/notify` | Idempotent duplicate `(harness_id, event_id, kind)` delivery: `accepted:false`, `duplicate:true` |
| `task_preview.json` | `GET /api/tasks/{id}/preview` | Sanitized task preview sample consumed by Android `TaskPreviewTest`; class prompt/skill content redacted, real producer shape covered by core `task_preview_returns_metadata_and_child_messages` |
| `settings_patch.json` | `POST /api/settings` / `POST /api/appearance` | Sanitized partial settings/appearance patch samples consumed by Android tests (only changed fields) |
| `devices_register_request.json` / `devices_register_response.json` | `POST /v1/devices` | Android device registration/upsert; response is metadata only (never the push token) |
| `devices_list_response.json` | `GET /v1/devices` | Account-isolated device metadata list; never returns push tokens |
| `devices_delete_response.json` | `DELETE /v1/devices/{id}` | Account-isolated removal result |
| `error_device_conflict.json` | `POST /v1/devices` 409 | Device id already registered to another account |
| `error_invalid_input.json` | Any API 400 | Malformed, oversized or unknown-field request body |
| `frp_control.json` | `POST /v1/harness/sync` / `POST /v1/harness/frp/refresh` | `frp_http_v1` node control config: assigned domain, per-node `xfrp_` credential, probe challenge, renewal time |
| `frp_status_response.json` | `POST /v1/harness/frp/refresh` | Lightweight renewal/revocation poll and Server readiness state |
| `frp_plugin_login_request.json` / `frp_plugin_login_response.json` | frps v0.72.1 HTTP plugin `Login` | Full login content with `unchange:false` and authenticated `user`/`run_id` |
| `frp_plugin_new_proxy_request.json` | frps v0.72.1 HTTP plugin `NewProxy` | `content.user` is a `UserInfo` object; exact `http` type and one assigned domain |
| `frp_plugin_new_work_conn_request.json` | frps v0.72.1 HTTP plugin `NewWorkConn` | `UserInfo` plus `run_id` must match the active Login session |
| `frp_plugin_close_proxy_request.json` | frps v0.72.1 HTTP plugin `CloseProxy` | Notification that clears readiness for the matching session |
| `frp_probe_response.json` | Harness dedicated tunnel listener probe | Authenticated readiness response (`ok`, `harness_id`, `probe` challenge echo) |
| `error_unauthorized.json` / `error_forbidden.json` | Any API | New `{code,message}` error envelope |
| `sse.json` | `GET /api/events` | Byte chunks split inside UTF-8 code points, CRLF, heartbeat, multi-line data |
| `app_open_request.json` / `app_open.json` | `POST /api/apps/open` | Relative controlled app URL plus one-time launch ticket |

## `frp_http_v1` frozen contract

- **Capability**: `capabilities.frp_http_v1 === true` in `/api/meta`; sync sends
  `frp: { protocol: "frp_http_v1", local_enabled: boolean }`. Unknown/missing
  protocol is old behaviour: keys still sync, `frp` is null, no address is
  published.
- **Authorisation gates**: Server global switch (`XGRASS_FRP_ENABLED`), explicit
  pilot allow-list (`XGRASS_FRP_PILOT_NODES`), node local opt-in
  (`local_enabled` / `XGRASS_FRP_ENABLED` / local management toggle) and active
  per-node Server issuance must all hold. Existing registrations never enable
  automatically.
- **Separate secrets**: `auth.token` sent to frps is a local deployment secret
  configured out of band (env/file/secret mount) and never returned by sync or
  `/v1/keys`. The per-node `xfrp_...` credential is only sent in `frpc`
  `[metadatas] xgrass_credential` for the frps HTTP plugin.
- **Assigned domain**: only Server derives a lowercase single DNS label from the
  stable `harness_id` and `XGRASS_FRP_NODE_DOMAIN_SUFFIX`
  (`https://<label>.<suffix>`). Node input can never choose a host, port or URL.
  Collisions after sanitising/truncating get a deterministic hash suffix.
- **Plugin wire shapes (v0.72.1)**:
  - `Login`: request `content` is full `LoginContent`; invalid/expired/revoked/
    non-pilot credentials reject. Success returns
    `{reject:false, unchange:false, content:{...original, user:<proxy>, run_id:<new>}}`.
  - `NewProxy`: `content.user = {user, metas, run_id}` (object, never string),
    `proxy_type` must be `http`, `custom_domains` exactly the single assigned
    domain, and no subdomain/locations/group/header overrides/remote port or
    extra routing fields. Cross-node proxy names and extra domains reject. A
    valid `NewProxy` only triggers a readiness check, never readiness itself.
  - `NewWorkConn`: the `UserInfo` and `run_id` must match the active
    authenticated session; old sessions reject.
  - `CloseProxy`: notification; clears readiness only for the matching session.
  - Unknown operations, malformed JSON/content, disabled/invalid config or
    database errors reject.
- **Readiness/offline**: Server sweeps and probes assigned routes against the
  fixed internal vhost address with `Host: <assigned domain>` and the sync
  `probe_challenge` (no redirects, no user URLs, no keys). Only a matching
  `{ok:true,harness_id,probe}` grants a short lease (default 60s, check every
  20s, independent of the 5-minute full sync). Only then may `/v1/keys` return
  `frp_endpoint`; otherwise it is `null` with optional `frp_status`
  (`disabled`/`connecting`/`offline`/`ready`/`revoked`). Control-plane restart,
  disable, local opt-out, pilot removal, expiry, credential rotation or
  revocation clears publication by default.
- **Revocation**: `revoke_frp` / local opt-out / pilot removal stop `/v1/keys`
  publication immediately, block the known domain at edge authorisation
  (`/internal/edge/authorize`) and cause Host refresh/stop to close the tunnel
  (controlled stream disconnect). Credentials renew before expiry (24h TTL,
  rotate with <=6h remaining) via sync/refresh.
- **Edge**: shared Caddy approves certificate issuance only through
  `/internal/caddy/ask?domain=` (exact assigned/authorised single-label node
  domains) and separately authorises every request through
  `/internal/edge/authorize` (SNI==Host, `/api/*` or `/apps/*` only, never
  `/api/node*`, `/internal`, `/health`, `/v1`; active ready lease required).
- **Tunnel allow-list**: Harness dedicated loopback listener accepts only
  business `/api/*` (never `/api/node*`, bootstrap/manage credentials or IPC),
  protected `/apps/*` with exact Web/node Origin checks, and the internal probe
  route. Unknown paths return JSON 404.

## Mobile notification protocol

- **Android session shape**: `POST /v1/auth/login` and `/v1/auth/register`
  accept body `client: "android"` or header `X-Xgrass-Client: android` and
  return the same Bearer session JSON as the desktop client (`token`,
  `token_kind: "session"`, no HttpOnly cookies). The regular web login keeps
  issuing cookies plus CSRF.
- **Devices**: all `/v1/devices*` routes require a user session Bearer (PATs are
  rejected with `403 insufficient_scope`). `POST /v1/devices` accepts exactly
  `{platform:"android", device_id, push_provider:"fcm"|"none", push_token?}`;
  unknown fields, wrong platform/provider, missing FCM token, a token with
  `none`, and oversized values return `400 invalid_input`. `device_id` is
  unique across accounts; re-registering the same id for the owning account
  rotates the provider/token and refreshes `last_seen` (409 `device_conflict`
  for another account). Lists are account-isolated and never include push
  tokens. `DELETE /v1/devices/{id}` is scoped to the current account.
- **Harness notify**: `POST /v1/harness/notify` is authenticated only by the
  node device credential (`xgd_`, same as sync). Body is exactly
  `{kind, harness_id, event_id}`; `kind` is closed to `chat_done`,
  `schedule_reminder`, `approval_ask`; unknown fields (including any chat
  content, title, command or attachment), a `harness_id` mismatch (403),
  empty/oversized/invalid `event_id` are rejected. Duplicate deliveries for the
  same `(harness_id, event_id, kind)` return `accepted:false, duplicate:true`
  without re-fanning out.
- **Fan-out authorization**: recipients are Android devices of accounts that
  own an active (unrevoked) claimed API key for the informing `harness_id`.
  `provider:"none"` devices count as recipients but receive no network push.
  FCM HTTP v1 is an optional replaceable transport configured only from runtime
  environment (`XGRASS_FCM_PROJECT_ID` + `XGRASS_FCM_ACCESS_TOKEN` or
  `XGRASS_FCM_ACCESS_TOKEN_FILE`, optional `XGRASS_FCM_ENDPOINT`); with no
  credentials it is disabled by default and the request still succeeds with
  `pushed:0`. Push failures/timeouts are counted in `failed` and never fail the
  response; permanent invalid tokens (`404`/`UNREGISTERED`) remove that stored
  registration if its ciphertext still matches. Google credentials/private keys
  are never stored in MySQL.
- **Host reporting**: an enrolled node whose runtime `XGRASS_SERVER_URL` matches
  its enrolled server best-effort POSTs `done -> chat_done`,
  `schedule-trigger -> schedule_reminder`, `approval-ask -> approval_ask`
  asynchronously through a bounded queue with a 5s timeout. Unconfigured nodes
  make no outbound requests; failures are only logged.

## Executable checks

- `cargo test -p xgrass-host contract`
- `cargo test -p xgrass-server contract`
- `pnpm --dir ui test` (includes `src/transport-contract.test.ts`)
- `pnpm run test:builtin-apps`
- `cd android && ./gradlew :app:testDebugUnitTest` (SSE, meta/error, devices, LAN bindings, settings, task preview)

# Xgrass protocol fixtures (v1)

These JSON fixtures are the shared, versioned cross-endpoint contract for the
Harness data plane (`xgrass-host` / `xgrass-harness`), the Server control plane
(`xgrass-server`), the shared UI (`ui/`), the Android native client
(`android/`, Kotlin + Jetpack Compose, `com.xgrass.chat`), and the iOS native
client (`ios/`, SwiftUI, `com.xgrass.chat.ios`). The React Native client
(`mobile/`, Android/iOS) is paused and kept for source/history only.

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
  `429` resource rate limit, unknown API route returns a JSON `404` (never the
  SPA index.html).
- Credentials in these fixtures are obvious placeholders and are not real.
- Optional fields are additive: old Servers omit `relay_status`/`relay_endpoint`
  and old Hosts omit the sync `relay` negotiation object. Clients must not infer
  relay enablement from missing fields.
- Legacy `frp_endpoint` is always `null` and legacy `frp_status` is
  omitted/`disabled`; old FRP endpoints are never connection candidates and old
  FRP binaries/configuration are never executed.

## Fixture map

| File | Producer / consumer | Purpose |
|---|---|---|
| `ready.json` | Harness stdout -> desktop parent | One-line `--ensure-key` sidecar handshake |
| `meta.json` | `GET /api/meta` | Existing meta plus `harness_id`, `protocol_version`, `capabilities` (including `xgrass_relay_v1: true`; legacy `relay` remains `false`) |
| `node_keys_list.json` | `GET /api/node/keys` | Key metadata only (never token values) |
| `node_key_create_request.json` / `node_key_create_response.json` | `POST /api/node/keys` | Raw token returned exactly once |
| `node_key_patch_request.json` / `node_key_response.json` | `PATCH /api/node/keys/{id}` | Rename only |
| `claim_request.json` / `claim_response.json` | `POST /v1/keys/claim` | Account claims a node key; `ClaimedKey` adds `harness_name`, optional `added_at` (first device join time), `relay_status`/`relay_endpoint`/`relay_policy_epoch`; legacy `frp_*` fields are null/`disabled` |
| `claim_conflict.json` | `POST /v1/keys/claim` 409 | Other account already owns the key (no owner leak) |
| `sync_request.json` / `sync_response.json` | `POST /v1/harness/sync` | Full key snapshot plus optional `relay: {protocol, local_enabled}`; response adds `relay: {protocol, status, public_origin, policy_epoch}` (never a forwarding target) |
| `harness_notify_request.json` / `harness_notify_response.json` | `POST /v1/harness/notify` | Closed `{kind, harness_id, event_id}` envelope (no chat content); `xgd_` credential only |
| `harness_notify_duplicate_response.json` | `POST /v1/harness/notify` | Idempotent duplicate `(harness_id, event_id, kind)` delivery: `accepted:false, duplicate:true` |
| `task_preview.json` | `GET /api/tasks/{id}/preview` | Sanitized task preview sample consumed by Android `TaskPreviewTest`; class prompt/skill content redacted |
| `settings_patch.json` | `POST /api/settings` / `POST /api/appearance` | Sanitized partial settings/appearance patch samples consumed by Android tests |
| `devices_register_request.json` / `devices_register_response.json` | `POST /v1/devices` | Android device registration/upsert; response is metadata only (never the push token) |
| `devices_register_ios_request.json` / `devices_register_ios_response.json` | `POST /v1/devices` | iOS device registration/upsert (`platform:"ios"`); same response metadata rules |
| `devices_list_response.json` | `GET /v1/devices` | Account-isolated device metadata list; never returns push tokens |
| `devices_notifications_request.json` / `devices_notifications_response.json` | `GET`/`PUT /v1/devices/{id}/notifications` | Per-account/device `{chat_done, schedule_reminder, approval_ask}` switches; legacy devices default to all enabled |
| `devices_delete_response.json` | `DELETE /v1/devices/{id}` | Account-isolated removal result |
| `error_device_conflict.json` | `POST /v1/devices` 409 | Device id already registered to another account |
| `error_invalid_input.json` | Any API 400 | Malformed, oversized or unknown-field request body |
| `error_unauthorized.json` / `error_forbidden.json` | Any API | New `{code,message}` error envelope |
| `sse.json` | `GET /api/events` | Byte chunks split inside UTF-8 code points, CRLF, heartbeat, multi-line data |
| `app_open_request.json` / `app_open.json` | `POST /api/apps/open` | Relative controlled app URL plus one-time launch ticket |
| `apps_list_logo.json` | `GET /api/apps` | `AppListPayload` sample: a built-in app with an optional `logo` revision next to its `icon` emoji fallback, an app without `logo`, and a catalog diagnostic for an ignored invalid logo file. Picture bytes come from `GET /api/apps/logo` (see "App logos") |
| `app_ui_state.json` | `GET`/`PUT /apps/release/{id}/host/state`, `/apps/dev/{task_id}/{id}/host/state` | Per-app UI state document kept on the harness host: GET response, PUT request/response, `409 conflict` (carries the current state), empty document, `400`/`413` samples and the limits. See "App UI state" |
| `relay/README.md` and `relay/*.json` | Native relay (`xgrass_relay_v1`) | Control/data WSS message shapes, error codes, allow-list negatives, access-session/admin notes; owned and asserted by `crates/xgrass-relay-protocol` |

## Native relay (`xgrass_relay_v1`) contract

The machine-readable relay contract lives in [`relay/README.md`](relay/README.md)
and `relay/*.json`, with Rust types in `crates/xgrass-relay-protocol`.

- Capability: `/api/meta` advertises `capabilities.xgrass_relay_v1 === true`.
  Control WSS endpoints are `wss://<api-origin>/v1/relay/control` and
  `wss://<api-origin>/v1/relay/data`, negotiated with
  `Sec-WebSocket-Protocol: xgrass-relay.v1` over verified TLS (no redirects,
  no browser `Origin`, no query token).
- Authorization: Server global switch defaults on (`XGRASS_RELAY_ENABLED=1`
  seeds the first persist; Admin `PUT /v1/admin/relay/settings` is the live
  source of truth) with an optional `XGRASS_RELAY_PILOT_NODES` / Admin
  allow-list (empty allows all eligible authorised nodes), node local/env
  opt-in (`PUT /api/node/relay` or Docker `XGRASS_RELAY_ENABLED=1`), bound
  owner, compatible protocol, policy
  template `allow_host_relay`/`allow_remote_access`, no active bans and no
  owner revocation. Explicit state changes use idempotent
  `PUT /v1/harness/relay {enabled, expected_epoch}`; owner revocation/approval
  uses `PUT /v1/harnesses/{id}/relay-policy {action, expected_epoch, reason}`
  with owner interactive session only (never PAT/device key). Owner approval
  never replaces local consent, and sync responses never override a newer close
  or revocation.
- Remote access: business `/api/*` requires both the node key
  `Authorization: Bearer xg_...` and short-lived `X-Xgrass-Relay-Access` issued
  by `POST /v1/relay/sessions` (renew with `POST /v1/relay/sessions/{id}/renew`,
  end with `DELETE /v1/relay/sessions/{id}`); interactive login session and
  registered client installation are required. Server strips the relay access
  header before Host sees the request. `/apps/*` launch tickets and `xg_app_*`
  cookies are bound to the same access session and path prefix.
- Data model: control connects carry only JSON control messages (`hello`,
  `welcome`, `ready`, `check`, `checked`, `active`, `open`, `cancel`, `ping`,
  `pong`, errors); each business request/SSE/Apps WS uses its own one-time-grant
  data WSS. Body chunks are raw binary <= 64 KiB, at most 4 queued per direction.
  Only the existing Harness business API allow-list and protected `/apps/*`
  routes are reachable; `/api/node*`, settings writes, bootstrap/manage
  credentials, `/internal`, `/_xgrass`, `/v1`, `/health` and arbitrary targets
  are denied.
- Privacy: Caddy and Server are trusted data processors and can see request
  content and node API keys; this is **not** end-to-end encryption. Relay never
  persists request bodies, chat content, attachments or Apps content, and never
  logs keys, cookies, tickets, full URLs/query strings or raw messages. Traffic
  accounting records only low-cardinality dimension keys and byte/request
  counters.

## App logos

Apps ship their logo inside the app package; the Harness validates it and serves
it to every client (desktop, iOS, Android). Clients only load it on demand.

- **Manifest**: optional `app.json` field `logo`, a `/`-separated PNG path
  relative to `app/` (for example `"assets/logo.png"`; no leading `/`, empty,
  `.` or `..` segment, `\\`, `:` or NUL; at most 8 segments and 128 bytes; must end
  in `.png`, case-insensitive). A syntactically invalid value makes the manifest
  `invalid_manifest`. `icon` (one emoji) is unchanged and remains the fallback.
- **File checks** (when summaries are built and again on every request): regular
  file, no symlink anywhere on the path, canonical path inside `app/`, at most
  256 KiB, valid PNG signature and `IHDR`, width == height, 128-1024 px. A
  failing logo never blocks install or start: `AppSummary.logo` is omitted and
  one catalog diagnostic (`AppListPayload.diagnostics[]`, e.g. `logo ignored:
  logo must be square (got 256x128); the app keeps its icon`) is recorded.
  Built-in, third-party and dev apps may all declare a logo.
- **Summary**: `AppSummary.logo` (JSON field `logo`, optional; absent or empty
  means no logo) is an opaque revision `[A-Za-z0-9._-]{1,64}` (currently the first
  12 hex digits of the file's SHA-256). It is never a path. Treat it only as a
  cache key; it can be stale until the Harness rescans its catalog.
- **Endpoint**: `GET /api/apps/logo?key=<url-encoded app key>&rev=<optional>`
  with exactly the same credentials, origin rules and relay reachability as
  `GET /api/apps` (`401` invalid/missing credential, `403` insufficient
  permission, unknown API routes stay JSON `404`). `key` is `release:{id}` or
  `dev:{taskId}:{id}` (percent-encode the `:`). Only `key` and `rev` are accepted;
  unknown or duplicated parameters, `rev` longer than 64 characters or outside
  `[A-Za-z0-9._-]` are rejected (`400` on the Harness; the relay policy refuses
  such targets earlier as an unknown route).
- **Success**: `200`, `Content-Type: image/png`, `X-Content-Type-Options:
  nosniff`, `ETag: "<rev>"`. When the request `rev` equals the current revision:
  `Cache-Control: private, max-age=31536000, immutable`; otherwise (absent or
  stale `rev`): `Cache-Control: private, no-cache`. `If-None-Match` matching the
  current ETag (or `*`) answers `304` with the same ETag/Cache-Control headers
  and no body.
- **Errors** (`{ "code", "message" }`, never a filesystem path): `400
  invalid_input` for a malformed query or an app key that is not `release:{id}` /
  `dev:{taskId}:{id}`; `404 not_found` for an unknown app, an app without `logo`,
  or a logo that fails validation.
- **Client rules**: render the `icon` emoji whenever `logo` is absent, not yet
  loaded or failed to load (any non-2xx, decode error, offline); never show a
  broken-image placeholder; never block or delay the app list on logo loading
  (load lazily/asynchronously after the list renders). Request `?key=...&rev=<summary.logo>`
  so the response is immutable, and send the node credential like any other API
  call (an unauthenticated `<img src>` will receive `401`, so fetch with the
  `Authorization` header and render the bytes).
- Sample: [`apps_list_logo.json`](apps_list_logo.json).

## App UI state

Preferences and UI state an app produces (list view mode, image quality,
terminal session aliases and font size, ...) belong to the **harness host**,
not to the browser or device that happens to display the app. The Harness keeps
one small JSON document per app at `data/ui-state.json` under the app's install
root (`XGRASS_APP_DATA`); `data/` is never part of an export zip. Every client
(desktop, iOS, Android, browser) only loads and displays it.

- **Routes** (loopback gateway, reached through the authenticated apps proxy and
  the relay like `host/settings`): `GET` and `PUT`
  `/apps/release/{id}/host/state` and `/apps/dev/{task_id}/{id}/host/state`.
  The app key in the path is the only thing that selects a document; no file
  path is ever accepted. An app can only read and write its own document.
  Unknown apps answer `404 unknown_app`, stopped apps `409 app_stopped` (same as
  `host/settings`); a non-loopback `Host`/`Origin` answers `401 unauthorized`.
  Other methods answer `405`; the relay policy allows only `GET`, `HEAD`, `PUT`
  and `OPTIONS` on the exact path and refuses any query string.
- **Document**: `{"revision": <u64>, "state": {"<key>": <json>, ...}}`. With no
  file the document is `{"revision":0,"state":{}}`. A corrupt or unreadable
  file is treated as empty (and logged on the host); the next successful `PUT`
  starts a fresh file. Responses carry `Cache-Control: no-store` and
  `X-Content-Type-Options: nosniff`.
- **PUT** body `{"expectedRevision": <u64>, "set": {...}, "remove": [...]}`;
  `set` and `remove` are each optional but not both empty, and a key cannot be in
  both. Unknown fields are rejected. `Content-Type` must be `application/json`.
  `expectedRevision` must equal the current revision (**optimistic
  concurrency**), otherwise `409 {"code":"conflict","message":"...",
  "revision":<current>,"state":{<whole current state>}}` so the client can merge
  and retry without another GET. Success is `200` with the new document and
  `revision + 1` (removing an absent key still counts as a write). `set` values
  replace whole keys; there is no deep merge.
- **Limits**: key `^[A-Za-z0-9._-]{1,64}$`; one value at most 4 KiB serialized;
  the whole `state` at most 32 KiB serialized and 128 keys; request body at most
  64 KiB. A malformed request, bad key, wrong `Content-Type`, empty request or
  ambiguous key is `400 invalid_input`; any exceeded limit is `413
  payload_too_large`. Error bodies are `{ "code", "message" }` and never contain
  a filesystem path.
- **Client rules**: treat the host document as the source of truth. Clients
  **must not** persist durable preferences or UI state in browser storage
  (`localStorage`, `sessionStorage`, IndexedDB, cookies). Allowed exceptions are
  a short-lived cache that is refreshed from the host, and the first-paint theme
  cache already used by `theme.js`. Read once on load (`cache: "no-store"`),
  write small deltas with the last seen `revision`, and on `409` re-apply your
  intent on top of the returned `state` and retry.
- Sample: [`app_ui_state.json`](app_ui_state.json).

## Mobile notification protocol

- **Android/iOS session shape**: `POST /v1/auth/login` and `/v1/auth/register`
  accept body `client: "android" | "ios"` or header `X-Xgrass-Client: android | ios` and
  return the same Bearer session JSON as the desktop client (`token`,
  `token_kind: "session"`, no HttpOnly cookies). The regular web login keeps
  issuing cookies plus CSRF. Each successful login also enrols a Server-side
  client installation and enforces login-client policy/quota; iOS logins are
  recorded as `ios` rather than `android` or `desktop`.
- **Devices**: all `/v1/devices*` routes require a user session Bearer (PATs are
  rejected with `403 insufficient_scope`). `POST /v1/devices` accepts exactly
  `{platform:"android"|"ios", device_id, push_provider:"fcm"|"none", push_token?}`;
  unknown fields, wrong platform/provider, missing FCM token, a token with
  `none`, and oversized values return `400 invalid_input`. Device notification
  registrations are separate from login client installations. Lists are
  account-isolated and never include push tokens. `DELETE /v1/devices/{id}` is
  scoped to the current account. `push_provider:"fcm"` is used for both
  platforms: Android registers an FCM registration token, while iOS registers
  the FCM/APNs registration token forwarded through FCM. `GET` and `PUT`
  `/v1/devices/{id}/notifications` read/replace the device-scoped switches
  `{chat_done, schedule_reminder, approval_ask}` (all required booleans, unknown
  fields rejected, response `{preferences:{...}}`); the registration request
  shape is unchanged and legacy devices with no stored switches default to all
  enabled. Switches are applied before fan-out: a disabled kind never counts as
  a recipient and never calls FCM.
- **Harness notify**: `POST /v1/harness/notify` is authenticated only by the
  node device credential (`xgd_`, same as sync). Body is exactly
  `{kind, harness_id, event_id}`; `kind` is closed to `chat_done`,
  `schedule_reminder`, `approval_ask`; unknown fields (including any chat
  content, title, command or attachment), a `harness_id` mismatch (403),
  empty/oversized/invalid `event_id` are rejected. Duplicate deliveries for the
  same `(harness_id, event_id, kind)` return `accepted:false, duplicate:true`
  without re-fanning out.
- **Fan-out authorization**: recipients are Android and iOS devices of accounts that
  own an active (unrevoked) claimed API key for the informing `harness_id`.
  `provider:"none"` devices count as recipients but receive no network push.
  FCM HTTP v1 is an optional replaceable transport configured only from runtime
  environment (`XGRASS_FCM_PROJECT_ID` + `XGRASS_FCM_ACCESS_TOKEN` or
  `XGRASS_FCM_ACCESS_TOKEN_FILE`, optional `XGRASS_FCM_ENDPOINT`); with no
  credentials it is disabled by default and the request still succeeds with
  `pushed:0`. When `XGRASS_FCM_ACCESS_TOKEN_FILE` is configured it takes
  precedence and is re-read on every send so rotated short-lived OAuth tokens
  apply without restarting the Server; a missing/empty file fails only that
  send. Android sends a data-only `{kind,harness_id,event_id}` envelope so the
  client renders the local notification; iOS sends an APNs alert through FCM
  using `apns.payload.aps.alert` (`title-loc-key: XGRASS_CHAT_TITLE` plus
  `loc-key: XGRASS_CHAT_DONE` / `XGRASS_REMINDER_DUE` /
  `XGRASS_APPROVAL_WAITING`, `sound: default`) instead of the generic
  `message.notification` block, with the same closed data envelope, never chat
  content, commands or secrets. The
  iOS client treats a push-delivered event ID as already system-displayed and
  never posts a duplicate local notification. Push failures/timeouts are counted
  in `failed` and never fail the response; permanent invalid tokens
  (`404`/`UNREGISTERED`) remove that stored registration if its ciphertext still
  matches. Google credentials/private keys are never stored in MySQL.
- **Host reporting**: an enrolled node whose runtime `XGRASS_SERVER_URL` matches
  its enrolled server best-effort POSTs `done -> chat_done`,
  `schedule-trigger -> schedule_reminder`, `approval-ask -> approval_ask`
  asynchronously through a bounded queue with a 5s timeout. Unconfigured nodes
  make no outbound requests; failures are only logged.

## Executable checks

- `cargo test -p xgrass-relay-protocol`
- `cargo test -p xgrass-host contract`
- `cargo test -p xgrass-server --test api contract_fixtures_match_server_wire_shapes`
- `pnpm --dir ui test` (includes `src/transport-contract.test.ts`)
- `cd android && ./gradlew :app:testDebugUnitTest` (active Android native client; consumes these fixtures)
- `pnpm run test:builtin-apps`
- `pnpm --dir mobile test` (paused React Native client; kept for history/reference only)

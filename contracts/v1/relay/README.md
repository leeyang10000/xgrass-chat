# Native relay (`xgrass_relay_v1`) contract

This directory is the single machine-readable source for the native
application-layer relay. `crates/xgrass-relay-protocol` owns the Rust types;
the fixtures below are asserted by `cargo test -p xgrass-relay-protocol` and by
Server/Host contract tests. All credentials are obvious placeholders.

## Control plane HTTP

| Endpoint | Auth | Contract |
|---|---|---|
| `POST /v1/harness/sync` | `xgd_` device credential | Existing snapshot sync plus optional `relay: {protocol: "xgrass_relay_v1", local_enabled: bool}`; response adds `relay: {protocol, status, public_origin, policy_epoch, reason_code?}`. Sync never overrides a newer close/revocation. |
| `PUT /v1/harness/relay` | `xgd_` device credential | Body `{enabled: bool, expected_epoch: u64}`; idempotent when current epoch matches `expected_epoch + 1` and state already equals `enabled`; `409 policy_conflict` on stale epoch. Does not clear owner revocation. |
| `PUT /v1/harnesses/{id}/relay-policy` | Owner Web session cookie + CSRF only | Body `{action: "revoke" | "approve", expected_epoch: u64}`. `revoke` sets `owner_revoked`; `approve` clears only the owner revocation and does not replace local consent. Non-owner or PAT/device key rejected. |
| `GET /v1/keys`, `POST /v1/keys/claim` | Account session/PAT per existing rules | `ClaimedKey` adds `relay_status`, `relay_endpoint`; `relay_endpoint` is non-null only when `relay_status == "ready"`. Legacy `frp_endpoint` is always `null`; legacy `frp_status` is omitted/`disabled`. |
| `GET /api/node/relay`, `PUT /api/node/relay` (Host local) | Existing local management auth chain only | Returns `{enabled, effective, status, reason_code?, public_origin?, last_connected_at?, retry_at?, managed_by_env}`; never echoes credentials. PUT body `{enabled: bool}`. |

Status vocabulary: `disabled`, `connecting`, `offline`, `ready`, `revoked`,
`unsupported`. Missing fields on old Servers mean unknown, never enabled.

Public node base: `public_origin` (Welcome/sync), access session `endpoint` and
`relay_endpoint` are all `https://chat-nodes.example.com/n/<label>` (no trailing
slash, exact shared host). Browser-facing Origins (Apps WS `origin`, iframe
`postMessage`, CORS allow-list) are the shared `https://chat-nodes.example.com`; the
Host still sees stripped loopback paths such as `/api/meta` and `/apps/...`.

## WebSocket transport

- Control WSS: `wss://<api-origin>/v1/relay/control`
- Data WSS: `wss://<api-origin>/v1/relay/data`
- Upgrade requires `Sec-WebSocket-Protocol: xgrass-relay.v1`, TLS certificate
  verification and no redirects. Browser `Origin` headers are rejected on both
  device endpoints.
- Control handshake authenticates only `Authorization: Bearer <xgd_...>`;
  data handshake authenticates only `Authorization: Bearer <one-time grant>`.
- Control messages are lowercase-tagged UTF-8 JSON <= 16 KiB
  (`control_*.json`). Sequence:
  `hello -> welcome -> ready -> check {nonce} -> checked {nonce} -> active`.
  Only after `active` is an endpoint publishable.

## Data protocol

Text JSON messages are lowercase-tagged, ordered-header JSON <= 32 KiB; body
chunks are raw binary frames (<= 64 KiB each, at most 4 queued). HTTP request:
`request_head -> binary* -> request_end`; response:
`response_head -> binary* -> response_end`. Errors before response headers use
`error {code}`; after headers the stream is aborted directly.

Apps WebSocket pre-upgrade: `ws_open {path_and_query, origin?, cookie?,
protocols}` -> `ws_accept {subprotocol?}` or `ws_reject {code}`. Only after
`ws_accept` may the Server answer the browser `101`. Data-phase frames are
binary with a one-byte kind: `0` UTF-8 text, `1` binary, `2` close code
(big-endian u16) + UTF-8 reason. Max message 1 MiB. Ping/Pong is hop-local.

## Error codes

`offline`, `revoked`, `busy`, `open_timeout`, `unsupported_protocol`,
`upstream_failed`, `cancelled`, `forbidden`, `bad_request`, `too_large`,
`timeout`, `rate_limited`, `banned`, `remote_denied`, `internal`, `rejected`.

## Policy allow-list

Only the methods/routes from `crates/xgrass-host/src/router.rs`
`tunnel_api_routes` plus protected `/apps/*` routes are reachable. `/api/node*`,
settings writes, bootstrap/manage credentials, `/internal`, `/_xgrass`, `/v1`,
`/health`, unknown paths, absolute URIs and arbitrary Upgrade targets are
denied by `crates/xgrass-relay-protocol/src/policy.rs`.

## Access sessions (R) and accounting (G)

See `contracts/v1/relay/access_*.json`, `admin_*.json` and
`docs/deploy-relay.md`. Every `/api/*` relayed request requires both the node
`Authorization: Bearer <key>` and `X-Xgrass-Relay-Access: <short-lived ticket>`
issued by `POST /v1/relay/sessions`; the ticket is validated at Server and
stripped before Host receives the request. Usage is counted only for delivered
business payload bytes, batched at most every 10 seconds.

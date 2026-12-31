# App Protocol v1 (ADR)

Status: accepted and implemented by `xgrass-app` + `xgrass-core`/`xgrass-harness`.
Applies to packages that declare `"protocolVersion": 1` (omitted = 1).

This protocol is the only boundary between an app package and the host. The
host runtime knows manifests, processes, loopback ports, tokens, capabilities
and generic event/inbox stores; it does not know app business logic, app tool
names, app SQLite schemas or app-specific URLs.

## 1. Manifest additions (backward compatible)

- `protocolVersion` (number, default `1`): versions above `1` are rejected with
  `unsupported`; `0` is invalid.
- `capabilities` (string[], optional): Host API capabilities the app requests
  (lowercase identifiers such as `identity.read`, `settings.read`,
  `messages.deliver`, `events.poll`, `events.ack`). Requests are still
  authorized per app/generation; declaring a capability is necessary but not
  sufficient when the host has no dispatcher/policy for it.
- `services[].port` is now optional. When omitted the runtime allocates a fresh
  `127.0.0.1:0` loopback port for every Start generation; `waitFor` probes that
  allocated port. Fixed declared ports remain supported and validated as before.
- `mcp[]` may declare an in-service Streamable HTTP endpoint:
  `{ "name": "tools", "service": "main", "path": "/mcp" }`.
  `service` must name a declared service, `path` must be a concrete absolute
  path without query/fragment/escapes and must not use host prefixes
  (`/service`, `/apps`, `/api`, `/internal`). Such entries must not also carry
  `command`, `args` or `env`. Existing stdio and `command: "host"` entries are
  unchanged.

## 2. Process model and service discovery

- One app instance has one常驻 Node/Python/command process per declared
  service. It owns the app's UI API and its MCP endpoint in the same memory.
- Service environment adds:
  - `XGRASS_SERVICE_ID`, `XGRASS_SERVICE_PORT`, `PORT`
  - `XGRASS_APP_SERVICE_<SERVICE_ID>_PORT`
  - `XGRASS_HOST_API_URL=http://127.0.0.1:<gateway>/internal/host-api/v1`
  - existing `XGRASS_APP_*` identity/token variables and `XGRASS_AGENT_URL`.
- Services are only started by explicit user/launch or declared autostart
  policy. Chat turns, settings rebuilds, pending outbox events and app UI
  opening an already-stopped app never start a manually stopped service.
- Start allocates a new run generation (`AppManager::run_generation`). Every
  Stop/restart/uninstall/shutdown clears the generation, MCP tokens and host
  access tokens; a crash/exit marks the app error and the next user Start gets
  a fresh generation and fresh dynamic ports.
- The Gateway proxies service HTTP/SSE/WebSocket same-origin:
  - release: `/service/{appId}/{serviceId}/...`
  - dev: `/service/dev/{taskId}/{appId}/{serviceId}/...`
  - legacy per-app routes `/apps/{channel}/.../service/...` remain.
  The proxy resolves `(appKey, serviceId)` from the running service table and
  never accepts a target URL or arbitrary port from a request. Declared MCP
  paths are blocked by the UI proxy with `404 not_found`.

## 3. Co-process HTTP MCP

- The service exposes Streamable HTTP (JSON-RPC over POST, optional SSE GET)
  on its declared port/path.
- Workers receive capabilities from `AppManager::worker_capabilities(taskId)`.
  Each HTTP MCP capability carries a fresh opaque bearer token bound to
  `(appKey, server, taskId, run generation)`.
- The worker connects to the Gateway bridge
  `/internal/mcp/v1/release/{appId}/{server}` or
  `/internal/mcp/v1/dev/{taskId}/{appId}/{server}` with
  `Authorization: Bearer <token>`. The bridge validates the token, server,
  app and current generation, then streams requests/responses to the app
  service on its allocated loopback port. It strips host credentials.
- Any Stop/restart/crash revocation invalidates old tokens (`401 unauthorized`)
  and stops old handles; stopped apps return `app_stopped` (HTTP 409).
- MCP paths are never reachable through `/service/**`, the app UI proxy or the
  relay; only worker MCP transport knows the token.
- Stdio MCP (`command`, `args`) and legacy `command: "host"` providers keep
  working unchanged for apps that have not migrated.

## 4. Host API

Endpoint: `/internal/host-api/v1/{capability}` on the Gateway. Auth is the
app's service token (`Authorization: Bearer $XGRASS_APP_TOKEN`); the token is
looked up only among installed apps and the app must be running in its current
generation. The capability must be listed in the manifest, otherwise `401
unauthorized`. Bodies are JSON, limited to 2 MiB, validated per capability;
generic dispatcher calls time out after 10 s. Errors use the gateway envelope
`{"error":{"code","message"}}`; success is the raw JSON result.

Built-in host capabilities:

| capability | method | request | result |
| --- | --- | --- | --- |
| `identity.read` | GET | – | `{app:{key,id,name,channel,taskId},generation,protocolVersion,capabilities,services:[{id,runtime}]}` |
| `settings.read` | GET | – | public host appearance snapshot (no secrets) |
| `messages.deliver` | POST | `AppMessageInput` `{text,markdown?,metadata?}` | persisted `AppMessageRecord` and app message queued event |
| `events.poll` | GET | `?after=<seq>&limit=<n>` | `{events:[{seq,type,payload,createdAt}],cursor,acked}` |
| `events.ack` | POST | `{cursor:<seq>}` | `{cursor:<new acked cursor>}` (monotonic, idempotent) |

Other declared capabilities are forwarded to the generic `AppHostApi` trait
attached by core (for example app-specific snapshots/native executors). The
host never provides an arbitrary URL/file-path proxy.

### Generic approval capability (`approval.request`)

Declared as `approval.request` and implemented by core's generic `AppHostApi`
dispatcher (not a model-specific host route). It is available only to trusted
bundled built-in release apps; ordinary release, dev and third-party apps are
rejected even when they declare the capability.

- `POST /internal/host-api/v1/approval.request` with the app service bearer
  token. The gateway binds the request to the run generation it started in and
  rejects with `app_stopped` if the app stopped, restarted or changed
  generation before the response is returned.
- Body (unknown fields rejected): `requestId` (1-128 identifier chars),
  `generation` (must equal the current run generation), `action` (lowercase
  identifier), `summary` (plain text <= 512 chars), `details` (optional plain
  text <= 4096 chars) and `operationDigest` (32-128 hex chars). Callers cannot
  supply identity, callbacks, commands, HTML or custom buttons: the host
  attributes the card to the authenticated app key and its real display name.
- The host shows the existing chat approval card (`rememberable: false`, one
  shot) and waits up to 120 s on the app side; the gateway allows 130 s for
  this capability only. Result:
  `{requestId, generation, operationDigest, decision: "allow"|"deny", app:{key,id,name}}`.
  Timeout/stop/cancellation return stable errors (`APPROVAL_TIMEOUT`,
  `app_stopped`, `APPROVAL_DENIED`) and never replay a write.
- Duplicate in-flight or completed requests with the same `requestId` and
  identical content share the original outcome without opening a second card;
  the same id with different content returns `conflict`. New popups are rate
  limited per app (20 per minute). Stopping, cancellation or a dropped HTTP
  request cleans both the approval registry and the live chat card; a late
  decision from an old generation is ignored.
- Apps are expected to preflight an immutable plan, bind it to
  `operationDigest`, and revalidate occupancy/ownership after approval before
  performing the write. MCP and UI writes share the same approval flow.

### Durable event outbox

The host stores events per app key in `release_root/.outbox.db` (SQLite).
Enqueue is durable even while the app is stopped. Delivery is at-least-once in
sequence order; ACK advances a monotonic cursor and deletes acknowledged rows.
Applications deduplicate by event `seq`/idempotency key. Stop does not drop
events; Start resumes from the acknowledged cursor.

## 5. Token audiences and revocation

| token | audience | issuance | revocation |
| --- | --- | --- | --- |
| `XGRASS_APP_TOKEN` (service) | Host API only | per installed app | app not running / generation changes |
| `XGRASS_APP_MESSAGE_TOKEN` | legacy `/messages` gateway | per installed app | app stopped |
| per-run host access tokens | Browser/Library/Tasks/Knowledge/Schedule UI bridges | on every Start | Stop/restart/error/shutdown |
| per-task MCP bearer | internal MCP bridge only | per `worker_capabilities(taskId)` call | Stop/restart or 128-entry cap per app |

Tokens/audiences cannot be substituted: an MCP token is rejected by the Host
API and message gateway; a service token is rejected by the MCP bridge; a
browser/library access token never authorizes another app.

## 6. Lifecycle, outbox and schedules

- UI window close does not stop services; only app Stop / uninstall / host
  shutdown stops processes.
- Stop removes the process tree, run generation, MCP tokens, host access
  tokens and activity stream. A stopped app cannot be restarted implicitly.
- Schedule/reminder delivery is owned by the app: it decides occurrences and
  asks the Host API (`messages.deliver`) with an idempotency key; the host
  records the message once. Host-side pending events use the outbox cursor.

## 7. Errors and compatibility

- Stable error codes are defined in `xgrass_app::codes`; unknown required
  protocol versions return `unsupported`. Unknown optional manifest fields are
  still rejected by `deny_unknown_fields`; new fields always have defaults.
- Wire fixtures live in `contracts/v1/app_protocol_*.json`.
- Reference implementation: `examples/protocol-app/`.
- Migration path: packages without the new fields remain legacy protocol-1
  packages (fixed ports, stdio/host MCP, legacy host bridges). New packages
  must use the versioned service/HTTP-MCP/Host-API path; removing legacy host
  bridges happens only after each app has migrated.
- Platform Host API capabilities (declared, then granted at runtime):

  | capability | method | purpose |
  | --- | --- | --- |
  | `tasks.snapshot` | GET | read-only task board projection |
  | `tasks.events` | GET `?waitMs=` | long-poll `{event}` invalidation |
  | `artifacts.handle` | POST `{method,path,query,body}` | delivered-file catalog |
  | `documents.handle` | POST `{method,path,query,body}` | personal document index |
  | `schedules.handle` | POST `{method,path,query,body}` | reminder store (legacy host copy) |
  | `conversation.deliver` | POST | deliver a reminder into the lead chat |
  | `conversation.draft` | POST `{text}` | fill the composer without sending |
  | `pty.session` | POST `{action,...}` | typed PTY commands |
  | `browser.tabs` | POST `{action,...}` | typed CDP commands |
  | `ui.show` / `ui.focus` | POST | existing panel/focus intents |
  | `approval.request` | POST | generic chat approval card for trusted built-in release apps (130s gateway timeout) |

- `mcp[].aliases` maps public worker tool names onto in-service MCP tools
  (`{"browse_documents":"browse_documents"}`). The host registers the public
  name only when the app is running; it never keeps a second in-process copy.
- `autostart: true` replaces the hardcoded built-in id list. Apps that declare
  `browser.tabs` additionally require worker-browser automation to be enabled.
- Native UI routes (`/pty`, `/browser/stream`) stay on the gateway because they
  are OS executors, but they are granted from declared capabilities rather than
  a closed `HostKind` list. Dedicated `/library|/knowledge|/tasks|/schedule`
  handlers proxy to the app's own service when it is running, and fall back to
  the host bridge only for unmigrated fixtures.
- Knowledge files live at `$XGRASS_HOME/apps/knowledge/data/kb`. First start
  copies `$XGRASS_HOME/kb` once (marker `.migrated`) and never overwrites an
  existing destination. Schedule reminder timing lives in the app service;
  `conversation.deliver` is the only host write path into chat history.

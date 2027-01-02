# P0 · Route / IPC mapping (baseline `84ccd5b`)

Legend: **HTTP** = business HTTP on the Harness data plane (`xgrass-host`,
Bearer node key except preflight), **MGMT** = local node-management HTTP
(short-lived bootstrap token or local CLI), **LOCAL** = Tauri desktop bridge
IPC (window/OS local only, never reaches the node), **REMOVED** = no longer
exposed in the new architecture (returns 403/404 or command deleted).

## 1. `crates/xgrass-web/src/main.rs` -> `crates/xgrass-host`

All routes below are mounted under `/api` with unified Bearer auth (including
`/api/meta`, `/api/events`, attachments and Apps management). Valid CORS
preflight `OPTIONS` on an allowed origin is the only unauthenticated method.
Unknown `/api/*` paths return JSON `404 {code:"not_found",message}`.

| Legacy route | New status | Notes / handler |
|---|---|---|
| `POST /api/chat` | HTTP | Same request/response; `{ok:false,error}` legacy kept |
| `POST /api/steer` | HTTP | same |
| `POST /api/abort` | HTTP | same |
| `POST /api/compact` | HTTP | same |
| `POST /api/approval` | HTTP | same |
| `POST /api/question` | HTTP | same |
| `POST /api/mode` | HTTP | same |
| `POST /api/plan-review` | HTTP | same |
| `GET /api/workspace-entries` | HTTP | same |
| `GET /api/history` (`beforeSeq`) | HTTP | same |
| `GET /api/tasks/{id}/preview` | HTTP | same. `deliveryCount` is the number of files the Library lists for the task; omitted when the artifact catalog is unavailable |
| `POST /api/tasks/new` | HTTP | Body `{"title"?}` (default `新任务`, max 80 chars). Creates a blank task with status `draft` and empty `task` on its own worker instance, or returns the existing untouched draft: `{ok, taskId, reused, task}` where `task` matches a `GET /api/tasks` item; `400 {ok:false,error}`. No worker runs until the first `POST /api/tasks/{id}/message`, which starts it on the same id and derives the title from that message. The start `subagent` event and its `message` events carry the new `title` and `task`. For the life of such a task `summary` is optional: a finished turn completes it with `subagent-settled` only, and `subagent-report` plus the lead reminder happen only when the worker calls `summary` or the lead itself sent work to that run. Its preview rows carry per-round `citations` and `workspaceChanges`. Also allowed through the relay. |
| `GET /api/kb/page` (`docId`, `page`) | HTTP | same |
| `GET /api/attachment` | HTTP | Bearer protected; path confined to uploads/workspace; Range preserved |
| `POST /api/attachment/open` | REMOVED | Local OS action, not exposed remotely; Tauri local-only open uses desktop bridge only for own-machine paths |
| `POST /api/attachment/reveal` | REMOVED | same |
| `GET /api/schedules` | HTTP | same |
| `GET /api/settings` | HTTP | same |
| `POST /api/settings` | HTTP | same |
| `POST /api/browser-profile/clear` | HTTP | same |
| `GET /api/providers` | HTTP | same |
| `POST /api/providers` | HTTP | same |
| `POST /api/providers/select` | HTTP | same |
| `POST /api/providers/worker-models` | HTTP | same |
| `DELETE /api/providers/{id}` | HTTP | same |
| `POST /api/sub-agents/{id}/interrupt` | HTTP | same |
| `POST /api/mcp` | HTTP | same |
| `POST /api/mcp/toggle` | HTTP | same |
| `DELETE /api/mcp/{name}` | HTTP | same |
| `POST /api/skills` | HTTP | same |
| `POST /api/skills/toggle` | HTTP | same |
| `POST /api/skills/open-dir` | REMOVED | Local OS action; not exposed remotely |
| `POST /api/env-status` | HTTP | same |
| `POST /api/models/list` | HTTP | same |
| `POST /api/appearance` | HTTP | same |
| `GET /api/apps` | HTTP | same |
| `POST /api/apps/get|start|stop|close|install-zip|export-zip|uninstall|send-message` | HTTP | same; `install-zip` server-side path form disabled for remote callers (content base64 only) |
| `POST /api/apps/open` | HTTP | Returns controlled relative `url` + one-time `launch_ticket` (P6) |
| `GET /api/events` | HTTP | Bearer-protected fetch SSE; revoke closes streams for that key |
| `GET /api/meta` | HTTP | Existing fields + `harness_id`, `protocol_version`, `capabilities` |
| `GET/POST /api/node/keys`, `PATCH/DELETE /api/node/keys/{id}` | MGMT | List metadata / create raw-once / rename / idempotent revoke |
| `POST /api/node/keys/{id}/reveal` | MGMT | Explicit local-management copy of an active key (bootstrap/manage credential only; never available to business keys) |
| `POST /api/cua/check`, `POST /api/cua/revoke` | HTTP | Replaces Tauri `chat_check_cua` / `chat_revoke_cua` over HTTP |
| `GET /api/node/status` | MGMT | Node identity, revision, sync state, server enrollment status (no secrets) |
| `POST /api/node/enroll` | MGMT | Restricted local input for server URL + enrollment code |
| `POST /api/node/sync-now` | MGMT | Trigger immediate sync check |
| `/apps/...` | HTTP app proxy | Allow-listed proxy to private AppGateway; ticket/cookie session (P6) |
| `ServeDir(ui)` fallback | REMOVED from host default | Optional compatibility SPA only when `--ui-dir` explicitly passed; `/api` errors never swallowed |

New non-legacy endpoints use `{code,message}` errors; legacy handlers keep their
existing `{error}` shapes during migration while clients accept both.

## 2. `src-tauri/src/main.rs` `generate_handler!` and direct `invoke` calls

| Tauri command | New status | Replacement |
|---|---|---|
| `chat_send`, `chat_steer`, `chat_abort`, `chat_compact` | REMOVED | Harness HTTP |
| `chat_answer_approval`, `chat_answer_question`, `chat_cancel_question`, `chat_set_mode`, `chat_answer_plan_review` | REMOVED | Harness HTTP |
| `chat_workspace_entries`, `chat_history`, `chat_history_older`, `chat_task_preview`, `chat_kb_page` | REMOVED | Harness HTTP |
| `chat_meta`, `chat_schedules`, `chat_settings`, `chat_apply_settings` | REMOVED | Harness HTTP |
| `chat_check_cua`, `chat_revoke_cua`, `chat_clear_browser_profile` | REMOVED | Harness HTTP |
| `chat_providers`, `chat_save_provider`, `chat_delete_provider`, `chat_select_model`, `chat_set_worker_models` | REMOVED | Harness HTTP |
| `chat_env_status`, `chat_list_remote_models` | REMOVED | Harness HTTP |
| `chat_interrupt_subagent`, `chat_save_mcp`, `chat_toggle_mcp`, `chat_delete_mcp` | REMOVED | Harness HTTP |
| `chat_create_skill`, `chat_toggle_skill`, `chat_open_skills_dir` | REMOVED | Harness HTTP; open-dir removed remotely |
| `chat_read_file` | LOCAL | Renamed/kept as desktop bridge `desktop_read_local_file` (OS drop picker only, 50 MiB limit) |
| `chat_open_url` | LOCAL | `desktop_open_url` (http/https only) |
| `chat_open_path`, `chat_reveal_path` | LOCAL/REMOVED | Only desktop-local path actions when the selected node is own sidecar; hidden for remote nodes (P2 capability model) |
| `chat_appearance` | REMOVED | Harness HTTP (screenshot shortcut split to local desktop prefs) |
| `chat_preview_bytes` | REMOVED | Authenticated attachment fetch (Blob) |
| `apps_list|get|start|stop|open|close|install_zip|export_zip|uninstall|send_message` | REMOVED | Harness HTTP |
| `chat_autostart_enabled`, `chat_set_autostart` | LOCAL | kept (`autostart_*`) |
| `window_chrome` | LOCAL | kept |
| `screenshot::*` commands | LOCAL | kept; shortcut persisted in desktop prefs, seeded once from old service settings |
| (new) `sidecar_info`, `sidecar_restart`, `desktop_preferences_*`, `desktop_secure_store_*`, `lan_discover` | LOCAL | Sidecar handshake, local prefs, OS secure storage, mDNS (P4/P5) |
| (new) `screenshot-captured` event, `screenshot-ready`, `screenshot-save-error` | LOCAL | kept |

Direct UI calls audited:

- `convertFileSrc` (`transport.attachmentSrc`): removed for node data; remote
  attachments use authenticated fetch -> Blob -> object URL with release on
  switch/unmount.
- Markdown images/doc/PDF preview (`UserRow`, `image-src.ts`, `FilePreview`):
  use the same authenticated attachment loader; external image URLs never
  receive node credentials.
- Drag/drop (`readLocalFile` -> `desktop_read_local_file`): client picks bytes
  and uploads content; a client path is never sent as a node path.
- Screenshot crop: prefetched bytes are posted as normal attachment content.
- ZIP install/export: content base64 / Blob download (no client path on node).
- Window, theme, tray, screenshot overlay commands remain LOCAL.

## 3. `src-tauri/src/screenshot.rs`

| Legacy dependency | Replacement |
|---|---|
| Reads `ChatService::settings()["screenshotShortcut"]` in `stored_shortcut` | Local desktop preferences file; one-time seed from Harness `GET /api/settings` on first upgraded launch |
| `persist_shortcut` calls `service.save_appearance(...)` | Writes local preferences only; never mutates the node's settings/hotkey when connected to a remote node |
| Overlay frame protocol/provider | Unchanged (screenshot:// protocol, frozen BMP) |

## 4. Setup / exit lifecycle in `src-tauri`

| Legacy | Replacement |
|---|---|
| Setup creates `ChatService`, starts scheduler, forwards `chat-event` to webview | Spawns own `xgrass-harness --port 0 --ensure-key` sidecar, verifies ready + `/api/meta`, UI uses HTTP/SSE; activity notification consumes one authenticated SSE chain |
| `AppState.service.data_dir` used by tray log | Local app data pref dir for tray log |
| `allow_asset_root` extends asset scope from settings | Removed with asset protocol preview; CSP restricts remote content |
| `RunEvent::Exit` calls `service.shutdown_capabilities()` | Writes shutdown line to child stdin, waits with timeout, then kills only own child tree |

## 5. UI transport surface (`ui/src/transport.ts`)

Every method keeps its existing call signature while delegating to:

- `serverClient.ts`: accounts, sessions, PAT, claim, claimed keys, logout.
- `harnessClient.ts`: configured node origin + Bearer + fetch SSE + timelines.
- `desktopBridge.ts`: Tauri-only OS/window/secure-store/sidecar presence.
- `connection.ts`: selected connection, generation, capability derivation,
  candidate ordering, cached attachment blob URLs.

Defaults: no connection configured -> requests are same-origin relative (used
only by legacy tests); the app shows the connection gate before issuing
history/settings requests. Switching node increments the generation, cancels
all in-flight requests/subscriptions, clears history/approvals/drafts/Apps and
revokes object URLs; stale results are dropped. Write requests are never
auto-replayed after a disconnect.

## 6. Android native client (`android/`, mainline)

> `android/` (`com.xgrass.chat`, Kotlin + Jetpack Compose) is the active Android
> mainline; CI and `publish-android.yml` run Gradle from `android/` and
> publish `android-v<versionName>`. The native iOS client in `ios/`
> (`com.xgrass.chat.ios`, SwiftUI, iPhone, iOS 17+) is a fourth remote shell
> over the same contracts. The two native packages do not read or migrate
> each other's data.

The Android module is a third remote shell over the same two contracts:

- `ServerApi` (`/v1/auth/*`, `/v1/keys`, `/v1/keys/claim`, `/v1/devices`)
  mirrors `ui/src/serverClient.ts`, logs in with `client: "android"` to get a
  revocable Bearer session (never cookies), and registers `push_provider:
  "none"` when no Google configuration is present.
- `HarnessApi` mirrors `ui/src/harnessClient.ts` / `ui/src/transport.ts`:
  relative `/api/*` paths only, redirects rejected, single origin Bearer,
  `/api/meta` protocol/identity checks, `/api/events` SSE with the shared
  `contracts/v1/sse.json` parser semantics, `/api/attachment` with Range
  streaming for media and a 64 MiB document limit, and generation-scoped
  cancellation (`NodeSessionManager`).
- `domain/ChatReducer` mirrors `ui/src/history.ts` + `ui/src/turns.ts`
  (single transcript, live snapshot hydration, approvals/questions/plans,
  task cards/reports, schedule reminders). `domain/OfficeParsers` provides
  secure local OOXML parsing for non-executing docx/xlsx/pptx previews.
- `ConnectionController` keeps three independent connection classes:
  Android-only remembered LAN devices (Android Keystore-encrypted, bound to
  `harness_id + host + port + trust`), manual direct HTTPS nodes, and Server
  accounts whose claimed nodes prefer verified LAN discovery and fall back to
  the Server-advertised, strictly validated native relay endpoint (`relay_endpoint`).
- Settings pages call the existing `/api/settings`, `/api/appearance`,
  `/api/providers*`, `/api/models/list`, `/api/env-status`, `/api/skills*`,
  `/api/mcp*`, `/api/browser-profile/clear`, `/api/cua/*` routes without
  reimplementing node logic. Task detail is read-only through
  `GET /api/tasks/{id}/preview?view=outline` (with `view=meta` only when no card
  hint exists, and `view=turn&seq=` loaded on process-row expansion) plus
  filtered deltas from the single SSE stream. Chat card/code-block rendering
  and per-turn usage align with `ui/src/components/AssistantView.tsx`,
  `ProcessParts.tsx`, `CodeBlock.tsx`, `TurnUsagePanel.tsx` and
  `ui/src/metrics.ts`.
- Notifications: local channels + optional foreground `dataSync` service; SSE
  and push share local fixed-text templates and event dedupe. Server-side
  `/v1/devices` + `/v1/harness/notify` fan out only `{kind, harness_id,
  event_id}` to authorized account devices; FCM sender is optional and disabled
  without runtime credentials (no Google keys in MySQL).

## 7. iOS native client (`ios/`)

`ios/` (`com.xgrass.chat.ios`, Swift + SwiftUI, iPhone, iOS 17+) is a fourth
remote shell over the same two contracts. It does not run `xgrass-harness`,
Apps, Skills, MCP, PTY, Browser/CUA, or a workspace on the phone.

- `ServerAPI` logs in with `client: "ios"` / `X-Xgrass-Client: ios` to get a
  revocable Bearer session, persists `client_credential` in Keychain, and
  reuses `X-Xgrass-Client-Install` on later logins. Device registration uses
  `platform: "ios"` and an FCM registration token when Firebase is configured,
  otherwise `push_provider: "none"`.
- `HarnessAPI` mirrors the Android data-plane client: relative `/api/*` only,
  redirects rejected, leaf-certificate pinning after explicit per-origin
  trust, `/api/events` SSE with `contracts/v1/sse.json` semantics, and
  generation-scoped cancellation via `NodeSessionManager`.
- Connection classes match Android: remembered LAN devices (Bonjour
  `_xgrass-harness._tcp`, Keychain-encrypted, bound to
  `harness_id + host + port + trust`), manual HTTPS nodes, and Server claimed
  nodes (LAN first, then the strictly validated native relay endpoint).
- Chat, settings, task preview, file preview, and Apps launch-ticket /
  WKWebView behaviour align with the Android native mainline. The Tasks
  native bridge validates main-frame `securityOrigin`, document path,
  activity, and `(generation, openId)` on every message.
- Notifications: APNs through FCM with localized `aps.alert` keys; local SSE
  banners are suppressed for claimed nodes that already have remote push.
  Device switches live on `GET`/`PUT /v1/devices/{id}/notifications`.
  CI builds unsigned simulator binaries; TestFlight publish is the separate
  protected `publish-ios.yml` workflow.

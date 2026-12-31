# Built-in app protocol baseline (M0)

Inventory of the six bundled apps **before** remaining host-owned UI/MCP
bridges are removed. Frozen for compatibility: worker tool names, HTTP
shapes, focus/postMessage contracts, and native PTY/CDP policy. Visual
redesign docs are out of scope.

## Shared host surface (keep as platform APIs)

| Surface | Owner today | After decoupling |
| --- | --- | --- |
| Tasks/classes/sessions | `xgrass.db` + `ClassStore` | Host `tasks.snapshot` / `tasks.events` (chat facts) |
| Delivered artifacts | `artifacts.db` | Host `artifacts.handle` |
| Knowledge files/index | `$XGRASS_HOME/kb/` | Host `documents.handle`; data root migrates to app `data/kb` |
| Schedules | `schedules` / `schedule_deliveries` | App JSON/SQLite in `apps/schedule/data`; Host `conversation.deliver` |
| PTY | `PtyManager` | Host `pty.*` native executor |
| Browser CDP | `BrowserHost` | Host `browser.*` native executor |
| Focus long-poll | `GET …/focus` | Unchanged generic intent bus |
| Theme | `GET …/host/settings` | Unchanged |

## Per-app inventory

### tasks (`release:tasks`, v0.6.1)

- UI: static `ui/index.html`; `GET /tasks/board`, `GET /tasks/events` (SSE), `GET /focus`; header `x-tasks-access`.
- MCP: `mcp__app-tasks-tasks__focus` `{taskId?}`.
- Data: none; read-only projection of host tasks.
- Stop: revoke access token; no private store.

### library (`release:library`, v0.6.2)

- UI: `GET /library/artifacts`, `/preview`, `/download`, `POST …/reveal`.
- MCP: `mcp__app-library-library__focus` `{artifactId?, taskId?}`.
- Data: host artifact catalog (workspace files stay in the workspace).

### knowledge (`release:knowledge`, v0.4.9)

- UI: collections/documents/search/uploads/from-artifact/schema/pages.
- MCP: `mcp__app-knowledge-knowledge__focus`.
- Worker tools (unprefixed): `browse_documents`, `search_documents`, `get_metadata_schema`, `set_metadata_schema`, `get_document`, `get_document_structure`, `get_page_content`, `index_document`, `remove_document`.
- Data: `$XGRASS_HOME/kb/` (`docs/`, `manifest.json`, `index.db`).
- Also: `/api/kb/page` for citation chips; compaction archiver writes into the same KB.

### schedule (`release:schedule`, v0.1.5)

- UI: `GET/POST /schedule`, `PATCH/DELETE /schedule/{id}`, `POST …/run`, `POST …/ask`, `POST …/clear-ended`, `GET …/deliveries`, SSE `/events`.
- MCP: `mcp__app-schedule-schedule__focus`.
- Worker tools: `schedule_create`, `schedule_list`, `schedule_view`, `schedule_edit`.
- Host ticker: 1s `due_before` → `fire_schedule` → chat user message with `<schedule-reminder>`.
- Data: `xgrass.db` tables `schedules`, `schedule_deliveries`.

### browser (`release:browser`, v0.6.9)

- UI: `/browser/tabs`, `/browser/stream` (WS), access `#browserAccess`.
- MCP (in-process): `mcp__app-browser-browser__{create,list,navigate,snapshot,click,type,close,screenshot}`.
- Policy: worker class `browser` tool, `settings.browser_enabled`, per-origin consent, URL allowlist, generation lock.

### terminal (`release:terminal`, v0.6.10)

- UI: `/pty`, `/pty/sessions` WS, `ptyAccess` query.
- MCP (in-process): `mcp__app-terminal-pty__{create,list,read,write,close}`.
- Policy: user vs worker session owner; worker cannot touch user sessions.

## Callers that must not keep app-id branches

- `catalog.rs` `autostart_builtins` hardcoded id list
- `apps.rs` `command: "host"` providers and `release("browser")` autostart flag
- `gateway.rs` dedicated `/library|/knowledge|/tasks|/schedule` handlers
- `chat.rs` `register_kb_tools` / `Schedule*Tool` / `start_scheduler`
- `ui/src/apps.ts` `TASKS_APP_KEY` and AppPane preview postMessage filters
- `relay-protocol` path literals for those apps (keep `/service/` and `{id}/{id}/` convention)

## Migration mapping

| Source | Destination | Notes |
| --- | --- | --- |
| `$XGRASS_HOME/kb/` | `$XGRASS_HOME/apps/knowledge/data/kb/` | Copy then switch KbShared root; marker `.migrated` |
| `schedules` + `schedule_deliveries` | `apps/schedule/data/schedules.json` | Export once; host ticker stops when app is running |
| artifacts / tasks tables | stay in host | Apps query via Host API only |

## Negative tests (must keep failing)

- Cross-app token, expired generation, cross-task MCP token
- `/service/**` cannot reach `/mcp`
- Worker PTY against a user session
- Browser tool without class opt-in / without origin consent
- Arbitrary Host API URL/path proxy
- Stopped app cannot be started by chat, settings rebuild, or outbox

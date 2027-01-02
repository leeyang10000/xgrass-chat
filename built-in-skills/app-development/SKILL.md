---
name: app-development
description: When the user wants to develop, modify, package, debug, or operate an xgrass-chat app, or to connect chat-driven worker actions to a live app UI with MCP tools, shared state, and SSE feedback, read this skill first. Every app UI must ship zh/en i18n and re-render when the host language changes. For visual UI work (layout, restyle, theme, interaction), also load the built-in ui-ux-pro-max skill and follow its xgrass.md overlay. Use the app tool for lifecycle actions; never write $XGRASS_HOME/apps or the release root by hand.
---

# xgrass-chat app development handbook

This skill explains how to develop, install, run, debug, and persist an
xgrass-chat app, and how conversation-driven app control works end to end.
Read it before you start. Use the `app` tool for every lifecycle action. Do not
write `$XGRASS_HOME/apps` or a release root from the shell.

When the work changes how an app **looks, feels, or is interacted with**, also
load the built-in `ui-ux-pro-max` skill and **read `xgrass.md` in that skill
directory first**. Host tokens, live `/host/settings`, and the visual language
in that overlay override catalog palettes, Google Fonts, CDNs, and generated
design tokens. `ui-ux-pro-max` still applies for hierarchy, density, motion,
accessibility, icons, and anti-patterns.

When the work is to **design, redesign, critique, or export an app's logo, mark,
wordmark, app icon, or favicon**, also load the built-in `logo-design` skill and
follow its `SKILL.md` workflow (brief, concepts, audit, checkpoint, kit). Pair it
with `ui-ux-pro-max` and its `xgrass.md` overlay when the logo is shown inside
the app UI:

- Keep deliverables inside the app's `app/` tree (for example `app/ui/assets/`),
  never in `data/` and never inside the `logo-design` skill directory. The skill
  directory is read-only host content.
- `app.json` `icon` stays a short emoji or glyph. Use the SVG/PNG/favicon output
  for the app's own UI assets only.
- For in-UI marks, prefer a one-colour SVG using `currentColor` or host tokens
  (`var(--text)`, `var(--blue)`) so it follows theme and palette. Keep brand
  colours only for the standalone icon and brand-kit files.
- Only the upstream lite layout is bundled: `assets/library/` holds catalog
  metadata (`catalog.json`, `classifications.json`, `stats.json`) and no logo SVG
  files. Catalog search (`search_library.py`), `svg_audit.py` and plain
  `preview_sheet.py` work, but `search_library.py --format paths`, the listed
  file paths, and `preview_sheet.py --refs-industry` point at library SVGs that
  do not exist (the latter fails with FileNotFoundError); for a shelf test pass
  your own competitor SVGs with `--refs` instead. The catalog describes trademarked brand marks;
  use it to study category conventions, never to copy, trace, or imitate a mark.
- Its Python tools (`scripts/*.py`) are standard-library only and write to paths
  you choose, so point their output at the task workspace or the app's `app/`
  tree, not at the skill directory.

## 1. What the platform is

- **Chat opens and operates apps.** The user talks to the lead agent. The lead
  does not have `app`, `skill`, MCP, shell or file tools itself; it dispatches
  workers, and workers use the `app` tool and real MCP tools. Opening an app
  asks the host UI to show it; it does not pretend the iframe rendered. Worker
  actions for an app appear as lightweight progress in the app's host bar, and
  the app UI re-reads authoritative state when it receives the activity SSE
  notification.
- **Two channels, stable keys**: `release:{id}` and `dev:{taskId}:{id}`.
  - `release`: visible to every task, installed at `$XGRASS_HOME/apps/{id}/`.
  - `dev`: visible only inside its own task, installed at
    `tasks/{taskId}/apps/{id}/` under the workspace.
- **Two kinds of app UI**:
  - `ui.type: "static"`: files served by the gateway under
    `/apps/<key-path>/ui/...`. The iframe origin is the gateway loopback port;
    static pages derive their gateway base from that path prefix.
  - `ui.type: "url"`: the gateway redirects to the manifest's validated
    `http://127.0.0.1:{port}/...` entry. That page runs on a different port and
    must not assume it shares the gateway origin.
- **Business capabilities come from MCP.** A running app can declare stdio MCP
  servers. There is no hidden protocol and no automatic UI clicking by the
  host. A pure static app without MCP can display and call its own backend, but
  workers cannot perform its business actions until it declares real MCP
  tools. The built-in Terminal app is the one app with a host-provided PTY MCP.
- **Inbox is app-to-lead.** A running app can POST messages into the host
  inbox. The lead merges them into the next idle turn; they render as
  `AppMessageCard`s on an assistant row.
- **Host settings are read-only.** An app UI may read locale, theme, palette,
  fontSize, workdir and colorScheme. It cannot write host settings. Locale is
  live: every user-visible string inside the app must have zh and en copy and
  must re-render when the host language changes (see "Follow the host locale").
- **App data lives on the host.** An app's logo, description, files and every
  piece of data it produces (including UI preferences) are stored on the machine
  that runs the harness, under the app's install root; clients only load and
  display them. Business data goes in `XGRASS_APP_DATA`; UI preferences and UI
  state go through `GET`/`PUT .../host/state` (see "Persist UI state on the
  host"). Do not keep durable preferences in `localStorage`, `sessionStorage`,
  IndexedDB or cookies.
- **Built-in apps are protected.** Seeded built-ins such as Terminal cannot be
  uninstalled, exported, or replaced.

## 2. Project layout

The install root has two top-level directories:

```text
<install-root>/
  app/                 # app code; included in export zip
    app.json           # manifest
    ui/...             # static UI or page assets
    ...
  data/                # persisted data; never in zip; gitignored as /data/
```

- `app/` is packed into an export zip. `data/` is never packed. Dev-channel
  install roots get `git init` and a `.gitignore` containing `/data/`. An
  existing `.git` is kept on `replace`.
- Release root: `$XGRASS_HOME/apps/{id}`. Dev root:
  `<workdir>/tasks/{taskId}/apps/{id}`.
- `scaffold` creates the dev app at `tasks/{taskId}/apps/{id}` (`app/`,
  `data/`, `.git`, `.gitignore`).
- Process cwd is the install root's `app/` directory. Relative paths in the
  manifest are relative to `app/`.
- Worker `install.source` is resolved relative to the **task directory**
  (`tasks/{taskId}/`), so a scaffolded app's source is `apps/{id}` (never
  `tasks/{taskId}/apps/{id}`).

## 3. `app.json` fields

JSON is camelCase. Unknown fields are rejected (`deny_unknown_fields`).
Required: `id`, `name`, `version`, `channel`, `ui`.

```json
{
  "id": "hello-app",
  "name": "Hello App",
  "version": "0.1.0",
  "description": "Example app",
  "i18n": { "zh": { "name": "示例应用", "description": "示例应用" } },
  "icon": "👋",
  "category": "tools",
  "channel": "dev",
  "ui": { "type": "static", "entry": "ui/index.html" },
  "multiInstance": true,
  "services": [],
  "mcp": [],
  "skills": [],
  "xgrassChatVersionRequirement": ">=0.1.0",
  "platforms": ["windows", "macos", "linux"],
  "hardware": {
    "arch": ["x86_64", "aarch64"],
    "minMemoryMb": 512,
    "description": "Optional note, for example a camera is required"
  }
}
```

- `id`: starts with a letter or digit, then `a-z0-9_-`, max 64 characters;
  must match the install directory name.
- `name`: non-empty display name.
- `version`: **the app's own version** (for example `0.1.0`). Built-in seed
  upgrades compare this string and replace `app/` only when the bundled
  version is newer.
- `channel`: `dev` or `release`. Install/import targets must match. Legacy
  packages missing the field may infer it from the install path (recorded as a
  diagnostic). New apps must set it explicitly.
- `description`, `icon`, `category`: optional. Prefer a short emoji/glyph for
  `icon`. `category` is a host category key: the UI translates known keys via
  `apps.category.{key}` (for example, `system` displays as `System` in English)
  and displays an unknown key verbatim.
- `logo`: optional. A `/`-separated PNG path relative to `app/` (for example
  `assets/logo.png`): no leading `/`, empty, `.` or `..` segment, backslash or
  `:`; at most 8 segments and 128 bytes; must end in `.png`. The file must be
  a regular file inside `app/` (symlinks are rejected), at most 256 KiB, a real
  PNG, square, 128-1024 px per side (256 or 512 recommended). The host serves
  it to every client through `GET /api/apps/logo` and exposes only an opaque
  revision in `AppSummary.logo` (never a path). A missing or invalid logo never
  blocks install or start: the host records a catalog diagnostic and clients
  fall back to `icon`, so keep a short emoji `icon` as the fallback. Built-in,
  third-party and dev apps may all declare one. It lives inside `app/`, so zip
  export/import and built-in seeding carry `assets/logo.png` automatically.
  See `contracts/v1/README.md` (App logos).
- `i18n`: per-locale **Launchpad** display overrides only (`name` /
  `description`). For example `{ "zh": { "name": "<Chinese name>", "description": "<Chinese description>" } }`.
  Top-level `name` / `description` remain the default (English) fallback. The
  host UI reads `i18n[locale]` per field and falls back to the top-level text
  when the locale or field is missing; Launchpad search matches both. Each
  locale entry accepts only `name` and `description` (non-empty when present);
  unknown keys are rejected. Bundled apps must include `zh`. This field does
  **not** translate the iframe UI — in-app copy is a separate required
  dictionary; see "Follow the host locale".
- `ui`:
  - `{ "type": "static", "entry": "ui/index.html" }`: `entry` is a path inside
    `app/`; the host serves it from the gateway.
  - `{ "type": "url", "entry": "http://127.0.0.1:8765/" }`: loopback only.
    Explicit `http://127.0.0.1[:port]/...`. `localhost`, public hosts, `@`,
    and fragments are rejected.
- `multiInstance`: default `true`. When `false`, Launchpad focuses the existing
  host app tab instead of opening another. Worker opens focus an existing
  same-key instance (or create one) without touching other open instances;
  Launchpad clicks still follow `multiInstance`.
- `services`: process list:
  - `id`: unique in the manifest (letter/digit start, `_`/`-` allowed, max 64).
  - `runtime`: `python` | `node` | `command`.
  - `script`: relative path inside `app/` for `python`/`node`; program name or
    relative path for `command`.
  - `args`: optional argument array.
  - `port`: optional listen port (not `0`, unique in the manifest). `waitFor`
    requires `port`.
  - `waitFor`: optional readiness probe
    `{ "type": "tcp" | "http", "path": "/health", "timeoutMs": 10000 }`. `tcp`
    connects to `127.0.0.1:port`. `http` GETs `path` and treats 2xx/3xx as
    ready. `path` must start with `/`. Default `timeoutMs` is 10000.
  - `dependsOn`: other service ids; started in topological order. Unknown ids,
    self-deps, and cycles fail.
- `host`: `{ "pty": true }`, `{ "browser": true }`, `{ "library": true }`,
  `{ "tasks": true }`, `{ "knowledge": true }`, `{ "schedule": true }` are
  reserved for bundled built-in release apps (found in `built-in-apps/`).
  Ordinary directory install, ZIP import, replace, dev apps and rescans can
  never gain host permissions: public `host.pty` / `host.browser` /
  `host.library` / `host.tasks` / `host.knowledge` / `host.schedule` or
  `command: "host"` is rejected. `command: "host"` MCP servers must be named
  exactly `pty`, `browser`, `library`, `tasks`, `knowledge` or `schedule` and
  match the declared `host.<kind>=true`. At runtime the host also verifies the trusted bundled id
  list, release key, `.builtin` marker and declaration; a same-name ordinary
  app (including one whose string id is `tasks`) never gets host permissions
  and is reported only as a diagnostic.
- `mcp`: stdio MCP servers the running app exposes:
  - `{ "name": "tools", "command": "node", "args": ["mcp/server.js"], "env": {}, "managed": true }`
  - `name` unique and non-empty; `command` non-empty; `managed` defaults to
    `true` (`false` is rejected); `env` is extra environment.
- `skills`: paths inside `app/` (file or directory containing `SKILL.md`).
  Frontmatter needs kebab-case `name` and a non-empty `description`.
- `scripts`: optional `{ "install": "scripts/install.js", "init": "scripts/init.js" }`
  relative paths. Include a script field only when you actually ship that file.
- `xgrassChatVersionRequirement`: optional **host** semver `VersionReq`
  (for example `">=0.1.0"`, `"^0.1"`). Invalid strings fail parse with
  `invalid_manifest`. Install/import/replace refuses the package when the
  running host version does not match.
- `platforms`: optional lowercase `"windows"` | `"macos"` | `"linux"`. Empty or
  omitted means every platform. Install/import/replace refuses the package when
  the current OS is not listed.
- `hardware`: optional:
  - `arch`: architecture whitelist against `std::env::consts::ARCH` (commonly
    `x86_64`, `aarch64`). Empty/omitted means no restriction.
  - `minMemoryMb`: suggested minimum RAM in MB; **display only, not enforced**.
  - `description`: hardware note (for example a camera); **display only**.
- Catalog scans of already-installed apps do not re-check host version,
  platform, or arch, so a host upgrade cannot hide old apps. Those checks run
  only on install, zip import, and replace.

`version` is the **app** version. `xgrassChatVersionRequirement` is the
**minimum host** version.

## 4. What xgrass-chat provides

- **UI hosting**: static entry files served from the gateway, or a 302 to a
  validated `url` entry. Static pages live under the gateway origin; `url`
  pages live on their own loopback service port.
- **Process hosting**: `python` / `node` / `command` services start in
  dependency order, with port checks and `waitFor`. Failure rolls back the
  whole process tree. Logs go to `data/logs/{serviceId}.log`.
- **Worker app lifecycle**: `app` actions `scaffold`, `install`, `list`, `get`,
  `start`, `open`, `stop`, `export`, `uninstall`. `open` starts an app if
  needed and asks the host UI to show it; it only confirms that the UI was
  requested, never that the iframe finished rendering.
- **Worker MCP and skills**: a running app's stdio MCP servers and skills are
  injected on the **next** worker turn, not the current one. Opening or
  starting an app follows the same next-turn rule. Stdio MCP servers expose
  `mcp__{server}__load_tools` first; call it before using the server's tools.
- **Live activity feedback**: the host pins a bounded activity stream to each
  app run generation. The worker-side proxy publishes only phase metadata:
  `started`, `succeeded`, `failed`, `cancelled`. AppPane shows lightweight
  progress in the host bar, and the app UI can subscribe to the same public
  activity SSE to re-read its authoritative business state.
- **Inbox**: the app POSTs authenticated HTTP messages to the lead. The host
  persists them and delivers them when the lead is idle.
- **Read-only host settings**: GET a snapshot and subscribe over SSE. Write
  methods return 405.
- **Built-in host capabilities**: only bundled built-in apps may declare
  `host.pty` / `host.browser` / `host.library` / `host.tasks` /
  `host.knowledge` / `host.schedule` and `command: "host"`. The built-in
  Browser app (`release:browser`) exposes a task-scoped host Browser MCP
  (local Edge/Chrome, never a downloaded Chromium); the built-in Library app
  (`release:library`) exposes shared KB documents/artifacts plus a focus-only
  host MCP; the built-in Knowledge app (`release:knowledge`) exposes personal
  collections and managed copies; the built-in Tasks app (`release:tasks`) is
  a read-only cross-session task board/mind map whose host MCP
  `mcp__app-tasks-tasks__focus({taskId?: integer})` only brings Tasks forward
  and optionally focuses an existing task id in the host `TaskPreview` (it
  never returns or writes task text, checklists, history, tokens or URLs);
  and the built-in Schedules app (`release:schedule`) manages the shared
  reminder store through `/apps/release/schedule/schedule/...` whose host MCP
  `mcp__app-schedule-schedule__focus({scheduleId?: string})` only brings
  Schedules forward and optionally focuses one schedule id (it never returns
  or writes titles, instructions, RRULE text, delivery records, tokens or
  URLs). Ordinary apps must use real stdio MCP servers.
- There is no other hidden protocol. Do not invent settings writes, arbitrary
  filesystem APIs, wildcard CORS, token forwarding to pages, or host-control
  endpoints. Tasks snapshot scope is read-only across sessions: all tasks plus
  only referenced classes/sub-agents and each child session's latest non-empty
  `todo_write` checklist (unknown todo statuses never count as completed); no
  task CRUD, no writes, no standalone detail page. The Tasks iframe consumes
  `xgrass.tasksActive` and sends `xgrass.openTaskPreview {taskId, focusSeq?}`
  to its parent; only the selected trusted iframe from the matching origin
  may do so.

### Adding a new built-in host capability

Ordinary directory install, ZIP import, replace, and dev apps cannot gain
host capabilities. This section is only for a new bundled builtin under
`built-in-apps/` that needs a host-owned HTTP API (like Browser, Library, or
Tasks). Do not add a per-app relay header allow-list: the relay forwards
`x-{id}-access` from the path convention below.

Use the same string for the builtin app id and the capability name. Then do
all of the following:

1. **Id equals capability.** Manifest `id`, `host.<id>=true`, and the
   `command: "host"` MCP server `name` are the same token (for example
   `notes` → key `release:notes`). Reserved path segments `ui`, `pty`,
   `host`, `messages`, and `focus` cannot be a capability id. PTY is the
   exception: it keeps the `ptyAccess` query parameter and does not use
   `x-*-access`.
2. **Gateway routes.** Register `/apps/release/{id}/{id}/{*path}` before
   `/ui/{*path}` so the API cannot fall through to static files or service
   proxies. Reuse the shared `GET /apps/release/{id}/focus` long-poll. Do
   not register host-capability routes under `/apps/dev/...`.
3. **Issue the per-run token.** Add `HostKind` / `AccessKind` variants for
   `{id}`. On a successful run the host issues `#{id}Access=<token>` (never
   put the token in the query string, logs, errors, worker results, or
   persistence). The matching request header is `x-{id}-access`.
4. **App UI.** Read the fragment with `parseAccessHash(hash, "{id}Access")`.
   Call `hostCapabilityBase(pathname, "{id}")` for API URLs and
   `hostFocusPath(pathname)` for focus. Send header `x-{id}-access` on those
   requests (`Cache-Control: no-store`). Do not send the header to `ui`,
   `pty`, `host`, or `messages` paths.

Existing follow-throughs of this convention: Browser
(`/apps/release/browser/browser/...`, `#browserAccess`, `x-browser-access`),
Library (`/apps/release/library/library/...`, `#libraryAccess`,
`x-library-access`), Tasks (`/apps/release/tasks/tasks/{board,events}`,
`#tasksAccess`, `x-tasks-access`), Knowledge
(`/apps/release/knowledge/knowledge/...`, `#knowledgeAccess`,
`x-knowledge-access`), Schedule (`/apps/release/schedule/schedule/...` and
`/apps/release/schedule/schedule/events`, `#scheduleAccess`,
`x-schedule-access`). Tokens never fall through to static files or service
proxies. Host still validates the token for that app run.

## 5. How the app talks to the host

### UI URL and same-origin rules

Let `<key-path>` be `release/{id}` or `dev/{taskId}/{id}`:

```text
http://127.0.0.1:{gateway}/apps/<key-path>/ui/...
```

`{gateway}` is stored in `$XGRASS_HOME/apps/.gateway-port`. Process env
`XGRASS_AGENT_URL` is `http://127.0.0.1:{gateway}`.

- A static UI page knows its gateway base from its own path: for
  `/apps/release/hello-app/ui/index.html` the base is `/apps/release/hello-app`;
  for `/apps/dev/7/hello-app/ui/index.html` it is `/apps/dev/7/hello-app`.
  Build API/SSE URLs from that base (or relative URLs), not from a hard-coded
  port.
- A `ui.type: "url"` page lives on its app service's port. Its origin is
  different from the gateway origin, so it cannot fetch `/apps/.../host/...`
  directly without CORS. Do not enable wildcard CORS and do not pass tokens to
  the page. Serve the page and its API/SSE from the same service origin, and
  if the page needs host events, forward them from the service to the fixed
  upstream `XGRASS_AGENT_URL` + its own `XGRASS_APP_KEY`.
- **Fixed-upstream SSE forwarder (runnable example)**. The complete runnable
  service is in `examples/tasks-app/app/server.js`; its core pattern is:

```js
// XGRASS_AGENT_URL and XGRASS_APP_KEY come from the host process env.
// Never accept a target URL from query/body/headers.
function keyPath() {
  const key = process.env.XGRASS_APP_KEY || "";
  const parts = key.split(":");
  if (parts[0] === "release" && parts.length === 2) {
    return "release/" + encodeURIComponent(parts[1]);
  }
  if (parts[0] === "dev" && parts.length === 3) {
    return "dev/" + encodeURIComponent(parts[1]) + "/" + encodeURIComponent(parts[2]);
  }
  throw new Error("unexpected XGRASS_APP_KEY");
}
function forwardHostSse(req, res, suffix) {
  const base = process.env.XGRASS_AGENT_URL;
  if (!/^http:\/\/127\.0\.0\.1:\d+$/.test(base || "")) {
    res.writeHead(502); res.end(); return;
  }
  const target = new URL("/apps/" + keyPath() + "/host/" + suffix, base);
  const headers = { Accept: "text/event-stream" };
  // Preserve the reconnect cursor for the gateway's Last-Event-ID replay.
  if (req.headers["last-event-id"]) {
    headers["Last-Event-ID"] = String(req.headers["last-event-id"]);
  }
  const upstream = http.get(target, { headers }, (response) => {
    res.writeHead(response.statusCode || 502, {
      "Content-Type": response.headers["content-type"] || "text/event-stream",
      "Cache-Control": "no-cache, no-transform",
      Connection: "keep-alive",
    });
    response.pipe(res);
  });
  req.on("close", () => upstream.destroy());
}
// GET /host/activity/events -> forwardHostSse(req, res, "activity/events")
// GET /host/settings/events -> forwardHostSse(req, res, "settings/events")
```

  The page on the service origin subscribes to `/host/activity/events` over
  the same origin. The service forwards SSE events and the reconnect cursor
  only to the app's own gateway route. A forwarded request accepts no arbitrary
  target URL, and the service sends no wildcard CORS headers.

### Activity SSE (worker operation feedback)

```text
GET /apps/<key-path>/host/activity/events   -> text/event-stream (GET only)
```

- Available only while the app is running. Unknown apps return `unknown_app`;
  stopped apps return `409 app_stopped`. Write methods are rejected.
- The stream is bounded per full app key and run generation. Stopping or
  uninstalling clears the stream and ends subscriptions; old calls from a
  previous generation are never mixed into a new run.
- First connection (or a reconnect without a usable cursor) sends
  `event: snapshot` with `data`:

```json
{
  "generation": 3,
  "seq": 12,
  "events": [
    {
      "seq": 11,
      "callId": "call-1",
      "source": "worker",
      "server": "app-tasks-app-tasks",
      "tool": "create_task",
      "phase": "started",
      "ts": 1760000000000
    },
    {
      "seq": 12,
      "callId": "call-1",
      "source": "worker",
      "server": "app-tasks-app-tasks",
      "tool": "create_task",
      "phase": "succeeded",
      "ts": 1760000000020
    }
  ]
}
```

  The snapshot contains in-progress calls and recent completed records, at most
  64 entries total. Each entry carries its `seq`. Its SSE `id` is
  `<generation>:<seq>` for the latest sequence.
- After the snapshot, incremental events use `event: activity`, `id:
  <generation>:<seq>`, and JSON exactly shaped as:

```json
{
  "callId": "call-1",
  "source": "worker",
  "server": "app-tasks-app-tasks",
  "tool": "create_task",
  "phase": "succeeded",
  "ts": 1760000000020,
  "detail": { "code": "optional stable code" }
}
```

  `phase` is `started`, `succeeded`, `failed` or `cancelled`. One call uses the
  same `callId` and has one terminal event. `ts` is milliseconds.
- Reconnect with the SSE `Last-Event-ID` header (or `lastEventId` query
  fallback). If the cursor is in the same generation and still inside the
  bounded log, the gateway replays only missing increments. If the log
  overflowed or the generation changed, it sends a fresh `snapshot`. Clients
  deduplicate by sequence id; replay restores display only and never executes
  a command or repeatedly steals focus.
- `detail` is allow-listed public data only. For ordinary apps it is omitted
  (operation metadata only) or carries stable error `code`. Built-in Terminal
  may include verified worker `sessionId`, `submitted`, `alive`,
  `lineBegin`, `lineEnd`, `totalLines`, `truncated`. Tokens, command text,
  output, arbitrary tool arguments/results, absolute paths and private user
  session ids never enter the activity stream, history or logs.

### Post to the inbox

```http
POST /apps/<key-path>/messages
Authorization: Bearer $XGRASS_APP_MESSAGE_TOKEN
Content-Type: application/json

{ "text": "required text", "markdown": "**optional markdown**", "metadata": { "source": "button" } }
```

- Body fields: `text` (required, non-empty), `markdown` (optional), `metadata`
  (optional JSON object). Unknown fields are rejected.
- Limits: combined body at most 256 KiB (`text` <= 64 KiB, `markdown` <=
  256 KiB, `metadata` <= 16 KiB); at most 20 messages per 10 seconds
  (`rate_limited` when exceeded).
- Only a running app may send. Success is `202 {"ok": true, "id": "..."}`.
- Tokens live in process environment only. They are not injected into static
  HTML. A static UI that needs to send a message must call its own backend; the
  backend reads `XGRASS_APP_MESSAGE_TOKEN` and forwards to the gateway. Never
  hard-code tokens into static pages or send the process token to the iframe.
- The inbox is **app to lead** only. It is not a business data API, not a
  command queue, and not a way to change host settings.

### Read host appearance (read-only)

```text
GET /apps/<key-path>/host/settings           -> HostSettingsView JSON
GET /apps/<key-path>/host/settings/events    -> text/event-stream
```

`HostSettingsView`:

```json
{
  "locale": "zh",
  "theme": "system",
  "palette": "ocean",
  "fontSize": 16,
  "workdir": "D:\\workspace",
  "colorScheme": "light"
}
```

- `locale` is `zh` or `en`. `theme` is `light` / `dark` / `system`. `palette`
  is the live host canvas id: `neutral` (Orca default) or `warm` / `forest` /
  `ocean` / `dusk` / `graphite`. `fontSize` is the host transcript size in px
  (default 13). `colorScheme` is the resolved light/dark value.
- The SSE stream first sends the current snapshot as `event: settings`, then
  the same event whenever appearance, workdir, or locale changes. `data` is a
  full JSON snapshot.
- POST/PUT/PATCH/DELETE on `/host/settings` return 405. Host settings stay
  authoritative. Do not ask the lead (via inbox) to change them.

### Persist UI state on the host (`host/state`)

Use this for preferences and UI state that should follow the user to every
client (list/grid view mode, image quality, session aliases, font size, last
opened tab, ...). It is a small per-app JSON document stored on the harness
host at `data/ui-state.json` (in `XGRASS_APP_DATA`), isolated per app key,
never included in an export zip. It is **not** for business data (use your own
files or database in `data/`) and **not** for host settings (read-only above).

```text
GET /apps/<key-path>/host/state   -> {"revision": 3, "state": {...}}
PUT /apps/<key-path>/host/state   -> same document, revision + 1
```

No file yet: `{"revision":0,"state":{}}`. PUT body (`Content-Type:
application/json`, at most 64 KiB):

```json
{ "expectedRevision": 3, "set": { "view.mode": "grid" }, "remove": ["old.key"] }
```

- `set` and `remove` are optional but not both empty; a key may not be in both.
  `set` replaces the whole value of a key (no deep merge).
- `expectedRevision` must equal the current revision. If not, the answer is
  `409 { "code": "conflict", "message", "revision", "state" }` with the current
  whole state: merge your change into it and retry.
- Limits: key `^[A-Za-z0-9._-]{1,64}$`; value at most 4 KiB serialized; whole
  state at most 32 KiB and 128 keys. Bad input is `400 invalid_input`, a limit
  breach `413 payload_too_large`. Errors are `{ "code", "message" }` and never
  contain a path.
- Only your own document is reachable (the app key in the path decides). The
  app must be running. Do not put secrets or large blobs here.
- Do not mirror this state into `localStorage`/`sessionStorage`/IndexedDB/cookies.
  A short-lived cache refreshed from the host and the first-paint theme cache
  are the only exceptions.

```js
const base = location.pathname.split("/ui/")[0];
let doc = { revision: 0, state: {} };
async function loadState() {
  const r = await fetch(base + "/host/state", { cache: "no-store" });
  if (r.ok) doc = await r.json();
  return doc.state;
}
async function saveState(set, remove) {
  for (let attempt = 0; attempt < 3; attempt++) {
    const r = await fetch(base + "/host/state", {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ expectedRevision: doc.revision, set, remove }),
    });
    if (r.ok) { doc = await r.json(); return doc.state; }
    if (r.status !== 409) throw new Error("host/state " + r.status);
    const current = await r.json(); // re-apply the intent on top of it
    doc = { revision: current.revision, state: current.state };
  }
  throw new Error("host/state conflict");
}
```

`url` UIs forward this route through their own same-origin server route like
the settings routes (fixed gateway upstream, methods `GET` and `PUT` only).

### Follow the host locale (required i18n)

Every app UI **must** ship Chinese and English copy for **every user-visible
string inside the app**, and **must** follow the host language while it is
open. This applies to bundled built-ins, third-party apps, and scaffolded
dev apps. `app.json` `i18n` only localizes Launchpad name/description; it
does not translate toolbars, empty states, toasts, menus, or errors.

The host language is Settings → language (`locale` is `zh` or `en`). The user
can switch it while apps are open. An app that freezes `navigator.language`,
hard-codes English (or Chinese), or only reads locale once on load is not
acceptable.

Requirements:

1. **Two dictionaries, host locale is the source of truth.** Keep `zh` and
   `en` maps (`ui/i18n.js`, `ui/text.js`, or an inline `COPY` / `TEXT`
   object). `t(key)` looks up the current host locale, then falls back to
   `zh`, then the key. After `GET .../host/settings` (or the first SSE
   `settings` frame) arrives, do not use `navigator.language` as the live
   source. Unknown/missing locale values are `zh` (the app source language).
2. **Cover every surface.** Toolbar, tabs, buttons, placeholders,
   `aria-label` / `title`, empty / loading / error states, toasts, menus,
   status, and strings built in JS. Do not leave user-visible literals in
   only one language. Map backend error tokens or stable codes to dictionary
   keys instead of toasting raw English (for example
   `Start mili-tts in Local Models first` → `t("tts.needModel")`). Worker-facing
   MCP tool names/descriptions may stay English.
3. **Re-render when the host language changes, without reload.** On load
   `GET .../host/settings`, then keep an `EventSource` on
   `.../host/settings/events` and re-apply every `settings` frame. Built-in
   apps use `XgrassTheme.start()` + `XgrassTheme.onChange` (that callback
   fires when `locale` changes). In the handler, set `html.lang` to `zh-CN`
   or `en`, update `[data-i18n]` / `[data-i18n-aria]` / `[data-i18n-ph]`
   nodes, and re-render any dynamic rows. Close the EventSource on
   `pagehide` / `beforeunload`. Static UI: derive the base from
   `location.pathname.split("/ui/")[0]`. `url` UI: forward both settings
   routes through your same-origin server (see `examples/tasks-app`).
4. **Manifest `i18n` as well.** Include `i18n.zh` for Launchpad
   name/description. That is in addition to in-app dictionaries, not a
   substitute.

Minimal in-app pattern (static UI):

```js
const COPY = {
  zh: { title: "示例", empty: "还没有内容", needModel: "请先在本地模型中启动 mili-tts，再使用朗读" },
  en: { title: "Example", empty: "Nothing here yet", needModel: "Start mili-tts in Local Models first, then try speaking again" },
};
let locale = "zh";
function t(key) {
  const table = COPY[locale] || COPY.zh;
  return table[key] || COPY.zh[key] || key;
}
function applyLocale(next) {
  locale = next === "en" ? "en" : "zh";
  document.documentElement.lang = locale === "en" ? "en" : "zh-CN";
  document.querySelectorAll("[data-i18n]").forEach((node) => {
    node.textContent = t(node.getAttribute("data-i18n"));
  });
  render(); // dynamic lists, toasts, empty states
}
const base = location.pathname.split("/ui/")[0];
fetch(base + "/host/settings", { cache: "no-store" })
  .then((r) => (r.ok ? r.json() : null))
  .then((s) => s && applyLocale(s.locale));
const source = new EventSource(base + "/host/settings/events");
source.addEventListener("settings", (e) => applyLocale(JSON.parse(e.data).locale));
addEventListener("pagehide", () => source.close());
```

Built-ins that already load `theme.js` should still keep zh/en dictionaries
and call the same `applyLocale` / `render` from `XgrassTheme.onChange` —
`theme.js` only sets `html.lang`; it does not translate your strings.

Acceptance: switch zh/en in Settings while the app is open; chrome, empty
states, toasts, menus, and dynamically built rows all change immediately,
with no leftover strings from the previous language and no reload.

### Follow the host theme (required for every app)

Visual UI work also loads `ui-ux-pro-max` (see that skill's `xgrass.md`). The
rules below are the xgrass contract; catalog palettes and fonts never replace
them.

Every app UI **must** follow the host appearance and keep following it while it
is open. This applies to bundled built-ins and to third-party apps alike. An app
that only reads `prefers-color-scheme`, or reads the settings once on load, is
not acceptable: the user changes theme, palette, font size and language from
Settings while apps are open, and the app must change with them, without reload.

Requirements:

1. **Subscribe, don't poll.** On load `GET .../host/settings`, then keep an
   `EventSource` on `.../host/settings/events` and re-apply every `settings`
   frame. Close it on `pagehide`/`beforeunload`. Static UI: derive the base from
   the page path (`location.pathname.split("/ui/")[0]`). `url` UI: forward both
   routes through your own same-origin server route with the fixed gateway
   upstream (see `examples/tasks-app/app/server.js`).
2. **Apply all five fields live.** `theme`/`colorScheme` (light or dark),
   `palette`, `fontSize` and `locale`. Set `html.dataset.palette` for
   `warm`/`forest`/`ocean`/`dusk`/`graphite` and remove `data-palette` for
   `neutral`. When `theme` is `system`, also listen to
   `prefers-color-scheme` changes and re-resolve. Never write settings back.
3. **Use the xgrass design tokens, not your own colours.** Use the same token
   names and values as the host canvas (`ui/src/styles.css`: the Orca
   light/dark canvas plus the five tinted palette overlays): `--bg`,
   `--bg-soft`, `--surface`, `--surface-strong`, `--text`, `--secondary`,
   `--tertiary`, `--caption`, `--border`, `--border-strong`, `--hover`,
   `--primary`, `--primary-foreground`, `--blue` (links, selection, unread),
   `--blue-soft`, `--blue-border`, `--green`, `--red`, `--amber`,
   `--on-danger`, `--code-bg`. Switch light/dark with `html.dark` and follow
   the host palette with `html[data-palette="warm|forest|ocean|dusk|graphite"]`
   (`neutral` is the default and has no attribute block). Palette overlays
   only change the canvas and `--blue` tokens; `--primary` stays Orca. Style
   with `var(--token)`; no hard-coded hex colours in component styles.
4. **Match the xgrass look.** Quiet Orca desktop chrome, not a marketing
   landing page: canvas `--bg` with `--surface` cards, hairline `0.5px`
   `--border` outlines on chrome and 1px on inputs, 8px radii on controls and
   10px on cards/code blocks, pill chips, `--card-shadow` is none at rest and
   only shows on hover/focus-within, floating menus use `--menu-shadow` at 12px
   radius, host font stack (`--sans` locally bundled Geist / system UI for chat
   body and `--mono`), body size follows host `fontSize` (host default 13px
   renders at 13px app body), primary buttons use `--primary` with
   `--primary-foreground` (not blue fill), compact 28px controls (44px on
   coarse/narrow), 150ms ease transitions, `cursor: pointer` on clickable
   controls, inline SVG icons (not emoji) for chrome, centred empty states
   (icon + title + hint, no dashed boxes), and a visible `:focus-visible` ring
   via `--focus-ring`. Load `ui-ux-pro-max` and follow `xgrass.md` when
   designing or restyling.
5. **Re-render localized copy** when `locale` changes; do not freeze the
   language at startup. In-app zh/en dictionaries are required; see
   "Follow the host locale".

Reference implementation: all five built-in apps (Knowledge, Library, Tasks,
Browser, Terminal) ship
`theme.css` (Orca light/dark tokens + tinted palette overlays) and `theme.js`
(settings fetch + SSE + system-scheme listener + cached first paint +
`XgrassTheme.onChange`) under `built-in-apps/<id>/app/ui/`. All copies
must stay byte-identical: edit `knowledge`'s and run
`node scripts/sync-builtin-theme.mjs`; `npm run test:builtin-apps` fails when
they drift or when an app style uses raw hex colours. The sync script also
bundles `Geist-Variable.woff2` and `Geist-OFL.txt` locally for each iframe.
Third-party apps may copy the theme files together with these font assets
into their own `app/ui/`, load `theme.css` then `style.css` and
`theme.js` from `<head>`, and call `XgrassTheme.start()` once. Minimal
standalone version:

```js
const base = location.pathname.split("/ui/")[0];
const dark = matchMedia("(prefers-color-scheme: dark)");
let last = null;
function apply(s) {
  last = s;
  const isDark = s.theme === "system" ? dark.matches : s.theme === "dark";
  const html = document.documentElement;
  html.classList.toggle("dark", isDark);
  if (s.palette && s.palette !== "neutral") html.dataset.palette = s.palette;
  else html.removeAttribute("data-palette");
  html.style.colorScheme = isDark ? "dark" : "light";
  html.style.setProperty("--app-font-size", s.fontSize + "px");
  html.lang = s.locale === "en" ? "en" : "zh-CN";
  renderCopy(s.locale); // re-render zh/en strings
}
fetch(base + "/host/settings", { cache: "no-store" })
  .then((r) => (r.ok ? r.json() : null))
  .then((s) => s && apply(s));
const source = new EventSource(base + "/host/settings/events");
source.addEventListener("settings", (e) => apply(JSON.parse(e.data)));
dark.addEventListener("change", () => last && last.theme === "system" && apply(last));
addEventListener("pagehide", () => source.close());
```

Acceptance: switch light/dark/system, each palette, font size and zh/en in
Settings while the app is open; every surface, border, chip, chart/SVG stroke
and empty/error state must change immediately, with no leftover white or black
panels and body text at least 4.5:1 against its background.

### Process environment

Every service, optional script, and MCP server process receives:

- `XGRASS_APP_ID`: manifest `id`
- `XGRASS_APP_KEY`: `release:{id}` or `dev:{taskId}:{id}`
- `XGRASS_APP_DIR`: absolute path of the install root's `app/`
- `XGRASS_APP_DATA`: absolute path of the install root's `data/`
- `XGRASS_APP_CHANNEL`: `dev` or `release`
- `XGRASS_APP_TOKEN`: service token
- `XGRASS_APP_MESSAGE_TOKEN`: inbox bearer token
- `XGRASS_APP_MCP_TOKEN`: MCP token
- `XGRASS_AGENT_URL`: loopback gateway `http://127.0.0.1:{gateway}`

MCP servers also receive extras from `mcp[].env`. Never write tokens to logs,
history, UI events, or persisted files, and never return `XGRASS_APP_DATA` or
other absolute paths to the page.

## 6. Chat-driven app contract and UI guidance

### One business layer, durable shared state

- Put business operations in one module under `app/` (for example
  `app/lib/store.js`) and call it from both the stdio MCP server and the HTTP
  service that serves UI clicks. The UI and worker MCP must go through the same
  validation, persistence and error path.
- Store authoritative state under `XGRASS_APP_DATA` (`data/`). Services, MCP
  servers and separate app instances are different processes; in-memory state
  cannot be shared across them. Use files or SQLite in `data/`, with an atomic
  write (temp file + rename) and a cross-process lock when reads and writes can
  race.
- Give every entity a stable ID (client-supplied or UUID). Return structured
  JSON state and a monotonically increasing revision/version when concurrent
  writers are possible. Return structured errors with stable codes such as
  `INVALID_ARGUMENTS`, `NOT_FOUND` and `CONFLICT`.
- Make writes idempotent where retries are possible: accepting a client-chosen
  `id` on create returns the existing entity instead of duplicating it; an
  update that changes nothing returns the current entity. Commit the write
  before reporting success; on failure roll back any optimistic UI state and
  return the error. Never fabricate success from a failed write.
- **Developer-provided capability.** An app that supports real business actions
  must expose them as discoverable MCP tools: document each tool's parameters,
  stable entity IDs, return shape, stable failure codes, and the exact read or
  verification call that proves the committed state. UI clicks and MCP calls
  must go through the same business validation and persistence module.
  Retryable writes must be idempotent on a client-supplied ID or request key,
  and failures must return structured codes instead of optimistic success.
  Pure static display pages must not claim business operation support.
  Activity SSE tells the UI to re-read authoritative state; it is a
  notification stream and focus/detail surface, never a command queue or proof
  that a write succeeded.
- Example business actions for an ordinary task list app:

| Action | MCP tool | Input | Success result | Stable errors |
| --- | --- | --- | --- | --- |
| List | `list_tasks` | `{}` | `{ "revision": 4, "tasks": [{ "id": "task-1", "title": "Write docs", "done": false }] }` | none |
| Get | `get_task` | `{ "id": "task-1" }` | `{ "revision": 4, "task": {...} }` | `INVALID_ARGUMENTS`, `NOT_FOUND` |
| Create | `create_task` | `{ "title": "Write docs", "id": "client-id-1" }` | `{ "revision": 5, "task": {...}, "created": true }` (retry returns `created: false`) | `INVALID_ARGUMENTS` |
| Update | `update_task` | `{ "id": "task-1", "done": true, "expectedRevision": 5 }` | `{ "revision": 6, "task": {...}, "changed": true }` | `INVALID_ARGUMENTS`, `NOT_FOUND`, `CONFLICT` |

- A pure static UI without an MCP server is display-only: workers cannot
  operate its business state. To add capability, write a real stdio MCP server
  (newline-delimited JSON-RPC with `initialize`, `tools/list`, `tools/call`),
  declare it under manifest `mcp`, restart the app, and have workers call
  `mcp__{server}__load_tools` on the next worker turn before the tool calls.
- Activity is **feedback notification only**: it tells the UI that something
  changed, and the UI re-reads authoritative state from its business layer. Do
  not treat the SSE stream as a database or a command queue, and do not put
  business data in the inbox or settings.

### Flexible layout, visible bounds and visual acceptance

**Start from a three-row shell.** Toolbar, content and status should share one
flow so a status change never floats over the content. Copy this CSS shell
(use the equivalent flex form when the rest of the app already uses flex):

```css
.app-shell {
  display: grid;
  grid-template-rows: auto minmax(0, 1fr) auto;
  width: 100%;
  height: 100%;
  min-width: 0;
  min-height: 0;
  box-sizing: border-box;
}
.app-toolbar,
.app-status {
  min-width: 0;
}
.app-content {
  min-width: 0;
  min-height: 0;
  overflow: auto; /* the one local scroll owner */
}
```

The flex equivalent is a column shell with `flex: 0 0 auto` on the toolbar and
status, and `flex: 1 1 auto; min-width: 0; min-height: 0` on the content.
Every shrinkable node on the chain needs `min-width: 0` and `min-height: 0` or
its content will force overflow. Let only the content (or an inner list/canvas)
own scrolling; keep a hidden status (`display: none` or `[hidden]`) out of
layout so it takes no height when absent and deducts height naturally when
shown. In an embedded app iframe the container is the size authority; a top-level
WebView page uses a dynamic viewport height with a fallback (`height: 100%;
height: 100dvh`), while safe-area `env(safe-area-inset-*)` padding is applied
once at the outermost shell and never repeated on inner panes.

**List/form vs terminal/canvas.** They need different measurement strategies:

- **Lists and forms** use local scrolling. Keep the primary action reachable,
  call `scrollIntoView({ block: "nearest", inline: "nearest" })` on a focused
  control after layout or soft-keyboard changes, and preserve the scroll
  position across re-renders. Never cover fields or actions with fixed headers,
  floating banners or hover-only tooltips.
- **Terminals and canvases** must measure the real drawing box. A visual gutter
  is not part of the measured content area: in the built-in Terminal, padding on
  the element measured by FitAddon was counted as grid space, so the last row
  extended up to 14 CSS px past the content box at some heights; a floating
  status card then covered the bottom-right cells. The fix is a zero-padding
  inner fit element (the outer element owns visual whitespace) plus an in-flow
  status bar, not a hard-coded 14 px subtraction, a permanently reserved empty
  row, a smaller font, or hidden overflow. Re-measure and refit after first
  paint, font loading or host `fontSize` changes, split-pane drags, hidden
  terminal tab or AppPane restore, soft-keyboard/visualViewport resize, and
  status-bar show/hide. Coalesce size work in animation frames, only fit a
  visible non-zero active pane, sync the new cols/rows to the PTY, and cancel
  frames/observers when a session is disposed. If even one row cannot fit, show
  a recoverable "not enough space" message instead of sending an invalid size,
  and refit automatically when space returns without destroying the session.
  When at the bottom follow the last line; when the user scrolled up, keep
  their reading position instead of forcing a jump to the bottom.

**Visual acceptance checklist.** Check these item by item on a real page, not
only by matching CSS text:

- Hierarchy: body/terminal content is primary, secondary/status metadata stays
  readable but quieter, and the main recovery action (for example Reconnect or
  Retry) is obvious even with a long detail string. Prefer background plus
  border for selection rather than color alone; avoid heavy card shadows.
- Spacing and shape: reuse a small spacing/radius scale and thin separators;
  controls align consistently and the final content line is not clipped.
- Host appearance stays live: read `GET .../host/settings` on load, subscribe to
  `/host/settings/events`, and update `locale`, `theme`, `colorScheme`,
  `palette` and `fontSize` immediately without reload, including zh/en copy
  for every user-visible string, palette changes and system light/dark changes.
- Normal text contrast should be at least 4.5:1 against its actual rendered
  background (including opacity and layered surfaces). Do not encode the
  shared-Agent-tab boundary with color alone; keep localized text such as
  "shared input and output" visible when it changes.
- Keyboard and touch: `:focus-visible` rings are not clipped by scrolling
  containers; every interactive control is keyboard reachable; coarse-pointer
  and narrow layouts keep primary tap targets at least 44 CSS px. Long status
  or detail text has a focusable, touch-scrollable local region and never relies
  on hover alone.
- States: loading, empty, failure and retry states must not cover existing
  content or controls; long localized strings may wrap or scroll locally but
  must not crush buttons. Keep the last item, last terminal row and rightmost
  cursor visible after the final layout settles.

### UI guidance

- On load, read `GET .../host/settings` and subscribe to
  `GET .../host/settings/events`. On each `event: settings`, update locale,
  theme, palette and font size immediately.
- For live business updates, subscribe to the app activity SSE from the base
  path (static UI: gateway base; `url` UI: your fixed-upstream forwarder).
- Parse `snapshot` and `activity` frames with the exact fields above. Merge
  concurrent calls by `callId` (a `started` call is active until its matching
  terminal phase); deduplicate by SSE sequence id. A `snapshot` replaces the
  displayed activity state; replay only restores status, it never re-runs UI
  mutations or steals focus.
- On any relevant activity change, re-read the authoritative business API
  instead of patching business rows from activity detail. Use a request
  sequence and/or revision guard so a slower older response cannot overwrite a
  newer state. On reconnect, re-read the authoritative state as well so missed
  changes are picked up. Roll back optimistic UI changes when the write fails.
- Example client pattern (used by `examples/tasks-app/app/ui/app.js`):

```js
let requestSeq = 0;
let appliedSeq = 0;
let calls = {};
let lastActivity = null;

function fetchTasks() {
  const seq = ++requestSeq;
  return fetch("/api/tasks", { cache: "no-store" })
    .then((response) => response.json())
    .then((payload) => {
      if (seq < appliedSeq) return; // stale response guard
      appliedSeq = seq;
      render(payload.revision, payload.tasks);
    });
}

function onActivityEvent(event) {
  if (event.phase === "started") calls[event.callId] = event;
  else {
    delete calls[event.callId];
    lastActivity = event;
  }
  renderActivityStatus(calls, lastActivity);
  scheduleRefetch(); // business data is fetched from /api/tasks
}

const source = new EventSource("/host/activity/events");
source.addEventListener("snapshot", (frame) => {
  const data = JSON.parse(frame.data);
  calls = {};
  for (const item of data.events || []) {
    if (item.phase === "started") calls[item.callId] = item;
    else lastActivity = item;
  }
  renderActivityStatus(calls, lastActivity);
});
source.addEventListener("activity", (frame) => {
  onActivityEvent(JSON.parse(frame.data));
});
window.addEventListener("beforeunload", () => source.close());
```

- For a static page served from the gateway, the SSE URL is
  `${base}/host/activity/events` where `base` is derived from `/apps/<key-path>/ui/`.
  For a `url` page, use your own same-origin route that forwards to the fixed
  gateway upstream with `XGRASS_AGENT_URL` + `XGRASS_APP_KEY` and preserves
  `Last-Event-ID`; never accept a target URL and never add wildcard CORS.
- Follow host `locale` (zh/en copy for every user-visible string, live),
  `theme`/`colorScheme` (light/dark), `palette`, and `fontSize`, without
  reload. In-app i18n is required for every app, built-in or third-party;
  see "Follow the host locale" and "Follow the host theme". When `theme` is
  `system`, the host pushes resolved `colorScheme` changes. Visual design
  and restyles also load `ui-ux-pro-max` and apply `xgrass.md` so hierarchy
  and a11y come from that skill while colours/type stay on host tokens.
- Static pages must not load public CDNs, webfonts, remote scripts, or remote
  images. Keep assets under `app/ui/` and use relative URLs. Body
  `<script src>` tags should use `defer` so the browser fetches them in
  parallel and still runs them in document order. Keep `theme.js` in
  `<head>` without `defer` so host tokens apply before first paint.
- Switching AppPane tabs hides the iframe; it is not torn down (keep-alive). Do
  not rely on `beforeunload` to persist state. Each host instance tab has its
  own iframe and memory, but all instances share the same `data/` business
  state and app key; a change from one instance or from worker MCP updates the
  shared data, and every open instance re-reads on the activity notification.
- Closing a host tab closes UI only; the runtime keeps running. Persist
  anything that must survive a reopen in `data/` or in the app itself.
- Destroy resources when a page/tab is torn down: close `EventSource` and WebSocket
  connections, clear timers, and dispose UI/terminal objects.

### Lead initiates, workers execute and verify

- **Developers expose operable capability.** A display-only static page cannot
  claim to support business operations. An operable app must ship discoverable
  MCP tools for its core actions, with parameters, stable ids, structured
  success/error payloads and a way to re-read the result. UI clicks and worker
  tools share the same validation and persistence path; writes become visible
  only after they commit, and retries stay idempotent. Activity SSE is a hint
  to re-read, not a command queue and not proof of success.
- **The lead delegates proactively.** When the user's goal needs app work, the
  lead identifies the app, action, input limits and completion condition and
  dispatches a worker; the user does not need to direct every step. Reuse the
  original task only while it is unfinished or when the user explicitly asks
  to reopen it; revisions of a completed result create a related new task
  under the existing task-handoff rules. The lead has no `app`, MCP, shell or
  file tools and never claims to have clicked or typed in the app itself.
- **Workers confirm the key and use only available tools.** Call `app`
  `list`/`get` to confirm the exact key, then `app open` when display is
  needed, then only tools actually available in this worker turn. Ordinary
  stdio MCP servers require `mcp__{server}__load_tools` first; built-in
  Terminal host tools (`mcp__app-terminal-pty__*`) are provided directly. If
  a new app's tools appear only on the next worker turn, report the remaining
  actions explicitly. The lead may continue that same unfinished `task_id` via
  `send_subagent` at most once; the worker must not repeat completed writes.
- **Contrasting authorization cases.** For an open-only request ("open
  Terminal"), confirm the key and stop after `open`; do not run commands and do
  not claim the iframe rendered. For a shared Agent-tab request, create or
  select an `owner=worker` session under the Terminal skill's authorization,
  write, read, and report the actual returned line range and truncation; when
  the user specifies `submit: false`, do not append Enter. Never guess, read,
  write, close or probe `owner=user` private sessions, and never try to create a
  user tab for a missing worker session.
- **Result boundaries.** Distinguish requested display, written input,
  submitted input, actually read output, and still-unknown outcomes. `alive`
  proves only that the shell process is alive; it does not prove a command
  finished, and an unknown exit code must be reported as unknown. Missing
  tools, permission denial or an insufficient read leave the task unfinished;
  never replace verification with a UI activity hint or a tool-call attempt.
  Development, modification, fixes and packaging still load this
  `app-development` skill first and use the `app` tool.

#### Mobile / WebView

- Every static `index.html` viewport must include `viewport-fit=cover` on the
  existing tag (do not duplicate the tag or disable user zoom). Use `dvh` with a
  `100%`/`vh` fallback for full-height shells, `min-height: 0` on flex/grid
  children, `env(safe-area-inset-*)` only where the WebView reaches an edge
  (avoid double padding with native insets), and local scrolling containers
  instead of horizontal page overflow. Keep primary touch targets at least 44
  CSS px and never make an action hover-only.
- Test at 320/360/390/640 CSS px, landscape and desktop widths. Use `touch-action`
  only on the specific region that owns the gesture (for example a pan/zoom map
  or canvas), keep IME/visualViewport resize handling coalesced in animation
  frames, and dispose global listeners when the page is torn down.
- Node paths and platform boundaries: the phone never runs node runtimes,
  workspace tools, PTY, Chrome/Edge or CUA. Import/path inputs accept only
  workspace-relative node paths (no absolute paths, URLs, drive prefixes, `..`
  or backslashes). Do not add a mobile-only platform or local proxy; reuse the
  host gateway and capability headers.
- Embedding: desktop/Web iframes must use `event.source === window.parent`,
  lock the exact non-opaque parent origin after the `xgrass.tasksActive`
  handshake, reject later origin changes, and never use `targetOrigin="*"`. A
  top-level Android WebView page has no iframe parent (`window.parent ===
  window`); do not post messages to itself. The trusted native message bridge
  (`window.xgrassTasksNative`) exists only for the built-in `release:tasks`
  app; ordinary apps must not assume it.
- URL parameters: a launch URL's capability fragment (for example
  `#tasksAccess=...` or `#libraryAccess=...`) is separate from the app's own
  existing API/WebSocket query parameters (for example Terminal's
  `ptyAccess`/`session` query parameters). Preserve both when building URLs,
  never put the node API key or one-time launch ticket into any page URL, and
  do not delete existing PTY/WebSocket request parameters while adapting for
  mobile or WebView.

#### Delivery self-check

Before reporting a UI as complete, verify the following on the built page in
addition to the mobile and safety constraints above:

- The last item in lists/forms and every primary button are reachable without
  horizontal page scrolling; long localized copy cannot push recovery actions
  off screen.
- Terminal/canvas pages show the complete last line and rightmost cursor after
  the final size change, and the status bar never covers the grid.
- The page has no unexpected horizontal scrollbar, and no permanent empty row is
  reserved just to avoid clipping.
- Hiding and re-showing the App tab or iframe and switching internal tabs require
  no manual refresh, keep the session alive, and refit to the current size.
- Short viewports still expose reconnect/retry and the shared-tab explanation,
  or show a recoverable space message without destroying the session.

## 7. Persistence and migrations

- Write user/runtime state only under `XGRASS_APP_DATA` (`data/`). Do not
  write into `app/`. `app/` is the code package; `replace` swaps it wholesale.
- `replace` keeps the previous `data/`. `uninstall` deletes `app/` and keeps
  `data/` by default (reinstall restores data). Only `purgeData=true` deletes
  the whole install root, including `data/`. That is irreversible; the user
  must choose it explicitly.
- Use atomic file writes (write a temp file in the same directory, then rename)
  and version your stored document so a later app version can migrate old
  data in place. Never store secrets or tokens in `data/` logs or exported
  state.
- Optional scripts: `scripts.install` runs on every install/import/replace
  before the atomic commit; failure rolls back. `scripts.init` is optional: on
  each `start`, if `data/.initialized` is missing, the host runs it once and
  writes `data/.initialized` after success. The init script must be idempotent
  (a crash can happen after side effects and before the marker). Only declare
  a script in the manifest when the file actually exists in `app/`.
- Service logs live at `data/logs/{serviceId}.log`. The host redacts tokens
  there.

## 8. Lifecycle

Workers drive this with the `app` tool:

1. `scaffold`: `{"action":"scaffold","id":"hello-app"}` creates a dev static
   app at `tasks/{taskId}/apps/hello-app` and `git init`s (`.gitignore` ignores
   `/data/`). It is immediately visible as `dev:{taskId}:{id}`.
2. Edit `app/` (`app.json`, `ui/`, services, MCP, skills). To reuse the runnable
   example, copy `examples/tasks-app` into the task workspace as
   `tasks/{taskId}/apps/tasks-app`.
3. `install` / `replace`:
   `{"action":"install","source":"apps/hello-app","replace":true}`.
   `source` is resolved relative to the current **task directory**
   (`tasks/{taskId}/`) and must contain `app/app.json`. Manifest `channel`
   selects the target. An existing app needs explicit `replace: true` (stop old
   processes, atomically replace `app/`, keep `data/` and `.git`). Static-only
   edits can take effect on restart/refresh; manifest/service/skill/MCP edits
   need `replace` so the host rescan.
4. `start` / `open` / `stop`: `start` runs init once, checks ports, starts
   services in dependency order, and waits for `waitFor`. Failure rolls back
   started processes and marks error. `open` starts the app if stopped, builds
   the gateway UI record and emits `app-open {source:"worker"}` so the host can
   show/focus the app; it only confirms the app is running and display was
   requested, not that the UI rendered. `stop` kills the process tree
   (dev/host exit also cleans up). Starting, opening or stopping an app affects
   MCP/skills on the **next** worker turn only.
5. `export`:
   `{"action":"export","key":"dev:{taskId}:{id}","target":"exports/hello-app.zip"}`
   packs `app/` only. `target` must be inside the workspace and must not sit
   inside that app's own `app/` or `data/`. Symlinks in the tree refuse the
   export. Built-in apps cannot be exported.
6. `uninstall`: `{"action":"uninstall","key":"...","purgeData":false}` keeps
   `data/` by default. `purgeData: true` permanently deletes `data/`; only when
   the user explicitly asks.

`list` / `get` return apps visible to this task: every `release` app plus this
task's own `dev` apps.

**Opening vs operating vs developing**

- The lead initiates delegated app work from the user's goal; the user should
  not have to direct each tool call. Reuse the original task only when it is
  still unfinished or the user explicitly asks to reopen it; revisions of an
  already completed result create a related new task under the existing
  handoff rules.
- If the user only asks to open/show an app, confirm the key and call `open`
  (or rely on the app already being displayed), then stop. Do not run commands
  or mutate app state, and do not claim the iframe finished rendering.
- To operate an existing app, confirm its exact key with `list`/`get`, call
  `app open`, and then use only tools actually available in this worker turn.
  Ordinary stdio MCP servers need `mcp__{server}__load_tools` first; built-in
  Terminal host tools are provided directly. If the app was stopped and its
  tools only appear on the next worker turn, report the explicit unfinished
  action; the lead may continue the same `task_id` via `send_subagent` at most
  once, and the worker must not repeat completed writes. Never retry in a loop
  or claim the operation was done.
- For shared Agent-tab work, only create/select `owner=worker` sessions under
  the Terminal skill; obey `submit: false` by not pressing Enter, and report
  the actual line range and truncation returned by `read`. Never guess, touch
  or probe `owner=user` private sessions. Report display requested, written,
  submitted, read and unknown outcomes separately; `alive` and a UI activity
  hint are not proof that a command succeeded, and a missing tool, permission
  refusal or insufficient read means the operation remains incomplete.
- To develop, modify, fix, or package an app, load this `app-development` skill
  first and use the `app` tool; never write a release root with shell commands.

## 9. Constraints

- Dev apps are visible only inside their task. Other tasks cannot list/get/
  start/open/stop them or export them across tasks. Release apps are visible to
  every task.
- A zip may contain only files under `app/`. `..`, absolute paths, drive
  prefixes, symlinks, and files outside `app/` are rejected. Importing a dev zip
  without task context returns `task_required`.
- `ui.url` allows only explicit `http://127.0.0.1` loopback. Do not use
  `localhost` or public hosts. Static and URL UIs are not necessarily same
  origin; never add wildcard CORS and never expose process tokens or the data
  directory to pages.
- Inbox limits: 256 KiB body, 20 messages / 10 seconds. The lead merges
  messages; do not flood in a loop. Inbox is not for business data or commands.
- Activity streams are read-only, bounded and per run generation. Only
  allow-listed public detail fields are published; business state must be
  fetched from the app's own authoritative API.
- The built-in Terminal's **user tabs** (`owner=user`) are private. Workers must
  not read, write, or close them; their session ids are never listed and every
  worker attempt fails with `TERMINAL_FORBIDDEN`. Worker **Agent tabs**
  (`owner=worker`) created through Terminal MCP are shared and visible in the
  Terminal UI: the user can view, type into, or close them, and Agent tabs show
  a localized shared-input hint. Close/attach/PTY routes check the owner and
  app binding from the host plus the host-issued per-run `ptyAccess` capability
  delivered only to that app instance's UI URL (not a process token); never
  guess ids or create a user tab for a missing worker session. `alive` only
  proves the shell process is alive; it does not prove a command completed and
  an unconfirmed exit code is unknown.
- Host capabilities (`host.pty`, `host.browser`, `host.library`, `host.tasks`,
  `command: "host"`, `/pty` routes) are reserved for bundled built-in apps.
  Ordinary apps must use real stdio MCP servers. The built-in Library app
  reuses the same knowledge base and exposes only focus to workers; the
  built-in Tasks app exposes only a read-only snapshot/events/focus surface
  and a focus-only host MCP (no task writes or CRUD); the built-in Browser app
  is the one host CDP automation surface (local engine only). Never add these
  permissions to a normal app.
- Built-in apps (`.builtin` marker, for example Terminal, Library, Tasks,
  Browser) cannot be uninstalled, exported, or replaced by a directory/zip
  install.
- Do not write `$XGRASS_HOME/apps`, release roots, or `.xgrass-chat` skills
  from the shell. Use the `app` tool and the task workspace.
- Install/import/replace checks `xgrassChatVersionRequirement` (host version),
  `platforms` (current OS), and `hardware.arch` (current arch). Mismatch
  returns `invalid_manifest`. `minMemoryMb` and `description` are display-only.
- App MCP/skills apply while the app is running, and only on the next worker
  turn. Stdio MCP tools need `mcp__{server}__load_tools`; built-in Terminal
  tools (`mcp__app-terminal-pty__*`) are provided directly without a loader. On
  name conflicts, class skills win over built-in and app skills.

## 10. End-to-end example: the Tasks app

The runnable source lives in `examples/tasks-app/app/`; copy the whole
`examples/tasks-app` directory into `tasks/{taskId}/apps/tasks-app` in a task
workspace, then install and start it. It is an ordinary non-Terminal stdio MCP
app with two instances, a same-origin URL UI, shared durable state and SSE
feedback.

### 10.1 Valid manifest and files

```json
{
  "id": "tasks-app",
  "name": "Tasks Example",
  "version": "0.1.0",
  "description": "Ordinary stdio MCP app with a shared task list, live updates and a same-origin URL UI.",
  "icon": "✅",
  "category": "tools",
  "channel": "dev",
  "ui": { "type": "url", "entry": "http://127.0.0.1:18765/" },
  "multiInstance": true,
  "services": [
    {
      "id": "web",
      "runtime": "node",
      "script": "server.js",
      "args": ["18765"],
      "port": 18765,
      "waitFor": { "type": "http", "path": "/health", "timeoutMs": 10000 }
    }
  ],
  "mcp": [
    { "name": "tasks", "command": "node", "args": ["mcp/server.js"], "env": {} }
  ],
  "skills": [],
  "xgrassChatVersionRequirement": ">=0.1.0",
  "platforms": ["windows", "macos", "linux"]
}
```

Files:

```text
examples/tasks-app/app/
  app.json                # manifest above
  lib/store.js            # shared business layer + XGRASS_APP_DATA/tasks.json
  mcp/server.js           # stdio MCP: list_tasks/get_task/create_task/update_task
  server.js               # same-origin UI service + fixed-upstream host SSE forwarder
  ui/index.html           # URL-mode page served by the service
  ui/app.js               # fetch, optimistic rollback, activity SSE client
  ui/style.css
```

- Both `server.js` and `mcp/server.js` require `lib/store.js`; state is in
  `data/tasks.json` with `{ revision, tasks }`, atomic rename writes and a
  cross-process lock file. UI clicks (`POST /api/tasks`, `PATCH
  /api/tasks/{id}`) and MCP tools call the exact same functions.
- `mcp/server.js` implements line-delimited JSON-RPC `initialize`,
  `tools/list` and `tools/call`. Tool failures return MCP `isError: true` with
  a structured error payload instead of faking success.
- `server.js` hosts the page and `/api/tasks` on the same origin, and forwards
  `/host/settings` and `/host/activity/events` to
  `${XGRASS_AGENT_URL}/apps/${keyPath}/host/...` with `XGRASS_APP_KEY`. It
  forwards `Last-Event-ID`, accepts no target URL from the request, and does
  not emit wildcard CORS headers.
- The page fetches `/api/tasks` with a request sequence guard, toggles a task
  optimistically and rolls back on failure, re-reads after writes and reconnects,
  merges activity by `callId` from `snapshot`/`activity` frames, and closes its
  `EventSource` and timers on `beforeunload`.

### 10.2 A concrete conversation and expected tool calls

Assume the app was copied to this task as `tasks/{taskId}/apps/tasks-app` and
installed as key `dev:{taskId}:tasks-app`.

1. User: "Open the Tasks example and add two tasks: 'Write docs' and 'Ship it'."
2. Lead dispatches a worker (same task if the app is already being worked on)
   with the app key and only the requested operations; it does not claim to
   have clicked anything itself.
3. Worker first confirms the key with `app` `list`/`get`, then calls
   `{"action":"open","key":"dev:{taskId}:tasks-app"}`. The tool starts the app
   (if needed), emits `app-open` with source `worker`, and reports that the app
   is running and display was requested; it does not claim the iframe rendered.
4. If this was the first start, the new MCP server is not in this worker turn's
   snapshot. The worker reports the unfinished create operations; the lead uses
   `send_subagent` with the same instance and `task_id` once to continue.
5. Next turn, worker calls `mcp__app-tasks-app-tasks__load_tools` (server
   prefix `app-tasks-app-tasks`), then `mcp__app-tasks-app-tasks__create_task`
   with
   `{"title":"Write docs","id":"client-1"}` and
   `{"title":"Ship it","id":"client-2"}`. Each call emits `started` then
   `succeeded` activity for that app key; AppPane shows the host-bar progress.
6. The open Tasks iframe receives the activity SSE (directly from the gateway if
   static, or through `server.js` when URL mode), re-reads `/api/tasks`, and
   displays both tasks without a refresh. A second open Tasks instance also
   re-reads and shows both tasks. The worker reports only the returned task ids
   and does not invent UI confirmation beyond `displayRequested`.
7. User clicks one task in the UI to mark it done. The page PATCHes
   `/api/tasks/{id}`, and a later worker `list_tasks`/`get_task` call reads the
   same committed state from `data/tasks.json`. If a worker updates a task, the
   activity notification makes both UI instances re-read the new revision.
8. If the worker calls `create_task({"title":""})`, the tool returns
   `INVALID_ARGUMENTS` and no task is added; if an update uses a stale
   `expectedRevision`, it returns `CONFLICT` and the UI rolls back the
   optimistic toggle and re-reads the latest state. Other apps never receive
   this app's activity because streams are keyed by the full app key.

### 10.3 Minimal steps for a new static or URL app

After `scaffold` creates:

```text
tasks/{taskId}/apps/hello-app/
  .git/
  .gitignore                 # /data/
  app/
    app.json                 # dev manifest; ui points at ui/index.html
    README.md                # points at the app-development skill
    ui/index.html            # placeholder static page
  data/                      # runtime data (never packed)
```

1. Edit `app/` and keep durable state under `XGRASS_APP_DATA`. Ship zh/en
   in-app copy and `app.json` `i18n.zh`; subscribe to `/host/settings/events`
   so chrome and toasts follow the host language without reload.
2. For a service, declare it in `app.json` with `runtime`, `script`, `port` and
   `waitFor`; the service binds `127.0.0.1`. A URL-mode UI can serve its page
   and same-origin API/SSE directly; a separate service for a static UI must
   expose only its business API (no wildcard CORS, no tokens or data paths in
   responses) and the static page calls it from its gateway origin.
3. For worker capability, ship a real stdio MCP server under `app/` and list
   it in `mcp`. Do not use `command: "host"` or `host.pty` / `host.browser` /
   `host.library` / `host.tasks` in an ordinary app; host capabilities are
   reserved for bundled built-ins.
4. Reinstall with
   `{"action":"install","source":"apps/hello-app","replace":true}` and start
   with `{"action":"start","key":"dev:{taskId}:hello-app"}`. Use `open` to show
   it to the user. Remember the next-worker-turn rule for new MCP/skills.
5. To export:
   `{"action":"export","key":"dev:{taskId}:hello-app","target":"exports/hello-app.zip"}`.
   Export packs only `app/`; `data/` is never included. Built-in apps cannot
   be exported, uninstalled, or replaced.

### 10.4 Operation boundary contrast: open-only, shared Agent tabs and failures

These examples reuse the delegation rules above; they do not need another
service implementation.

- **Open-only.** User: "Open Terminal." The worker confirms
  `release:terminal` with `app` `list`/`get` and calls
  `{"action":"open","key":"release:terminal"}`. It reports that the app is
  running and display was requested, then stops. It does not call PTY tools and
  does not say the UI finished rendering.
- **Shared Agent-tab write/read.** User: "In a shared Agent tab named `build`,
  type `npm run dev` without pressing Enter, then read lines 10-20 and tell me
  whether the output was truncated." The lead dispatches one worker with the
  tab name, `submit: false` and the exact line range. The worker confirms the
  key, opens Terminal if needed, and only uses tools available in that turn. If
  the app had to be started/opened and the tools appear next turn, it reports
  the remaining actions; the lead resumes the same `task_id` with
  `send_subagent` at most once. On the executing turn it calls
  `mcp__app-terminal-pty__create {"name":"build"}`, then
  `mcp__app-terminal-pty__write {"sessionId":"<id>","text":"npm run dev","submit":false}`
  and reports that input was written but not submitted. It calls
  `mcp__app-terminal-pty__read {"sessionId":"<id>","fromLine":10,"toLine":20}`
  and reports the returned `lineBegin`/`lineEnd`/`totalLines`/`truncated`
  values exactly, noting `alive` only means the shell process is alive and
  `exitCode: null` means unknown. It never guesses IDs or reads, writes, closes
  or probes an `owner=user` private tab.
- **Failure and incomplete reads.** If the requested lines exceed the returned
  range, or the result has `truncated: true`, report the actual returned range
  and truncation rather than the requested window. If a required tool is
  absent, permission is denied, or the read is insufficient, report exactly
  what remains unfinished; do not report the operation as successful or cite a
  UI activity hint as proof. A UI write that fails must roll back its optimistic
  display and return the stable failure code from the same business layer.
- **Completed-task revision.** If the user asks to add another action after the
  original task already finished, create a related new task under the existing
  handoff rules. Reuse the original task only while it is incomplete or when the
  user explicitly asks to reopen it. The same rule applies to development,
  modification, fixing and packaging requests.

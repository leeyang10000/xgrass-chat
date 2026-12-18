---
name: app-development
description: When the user wants to develop, modify, package, or debug an xgrass-chat app, read this skill first, then use the app tool to scaffold/install; never write $XGRASS_HOME/apps or the release root by hand.
---

# xgrass-chat app development handbook

This skill explains how to develop, install, run, debug, and persist an
xgrass-chat app. Read it before you start. Use the `app` tool for every
lifecycle action. Do not write `$XGRASS_HOME/apps` or a release root from
the shell.

## 1. What the platform is

- Apps have two channels, with stable keys `release:{id}` and
  `dev:{taskId}:{id}`.
  - `release`: visible to every task, installed at `$XGRASS_HOME/apps/{id}/`.
  - `dev`: visible only inside its own task, installed at
    `tasks/{taskId}/apps/{id}/` under the workspace.
- The user opens an app from Launchpad. The host loads an instance tab in
  the right-hand `AppPane` and keeps an iframe for that instance.
- The user talks to the lead. The lead does not operate apps. Workers use
  the `app` tool (`scaffold`, `install`, `list`, `get`, `start`, `stop`,
  `export`, `uninstall`).
- A running app can post messages into the host inbox. The lead merges them
  into the next idle turn; they render as `AppMessageCard`s on an assistant
  row.
- App UI may read host appearance settings (locale, theme, palette,
  fontSize). It cannot write host settings.

## 2. Project layout

The install root has two top-level directories:

```text
<install-root>/
  app/                 # app code; included in export zip
    app.json           # manifest
    ui/...             # static UI or app sources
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

## 3. `app.json` fields

JSON is camelCase. Unknown fields are rejected (`deny_unknown_fields`).
Required: `id`, `name`, `version`, `channel`, `ui`.

```json
{
  "id": "hello-app",
  "name": "Hello App",
  "version": "0.1.0",
  "description": "Example app",
  "icon": "👋",
  "category": "tools",
  "channel": "dev",
  "ui": { "type": "static", "entry": "ui/index.html" },
  "multiInstance": true,
  "services": [],
  "mcp": [],
  "skills": [],
  "scripts": { "install": "scripts/install.js", "init": "scripts/init.js" },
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
  packages missing the field may infer it from the install path (recorded
  as a diagnostic). New apps must set it explicitly.
- `description`, `icon`, `category`: optional. Prefer a short emoji/glyph
  for `icon`.
- `ui`:
  - `{ "type": "static", "entry": "ui/index.html" }`: `entry` is a path
    inside `app/`; the host serves it.
  - `{ "type": "url", "entry": "http://127.0.0.1:8765/" }`: loopback only.
    Explicit `http://127.0.0.1[:port]/...`. `localhost`, public hosts,
    `@`, and fragments are rejected.
- `multiInstance`: default `true`. When `false`, Launchpad focuses the
  existing host app tab instead of opening another.
- `services`: process list:
  - `id`: unique in the manifest (letter/digit start, `_`/`-` allowed,
    max 64).
  - `runtime`: `python` | `node` | `command`.
  - `script`: relative path inside `app/` for `python`/`node`; program
    name or relative path for `command`.
  - `args`: optional argument array.
  - `port`: optional listen port (not `0`, unique in the manifest).
    `waitFor` requires `port`.
  - `waitFor`: optional readiness probe
    `{ "type": "tcp" | "http", "path": "/health", "timeoutMs": 10000 }`.
    `tcp` connects to `127.0.0.1:port`. `http` GETs `path` and treats
    2xx/3xx as ready. `path` must start with `/`. Default `timeoutMs` is
    10000.
  - `dependsOn`: other service ids; started in topological order. Unknown
    ids, self-deps, and cycles fail.
- `host`: `{ "pty": true }` is reserved for built-in apps. Ordinary
  install/import/replace that declares `host.pty` or `command: "host"` is
  rejected.
- `mcp`: stdio MCP servers the running app exposes:
  - `{ "name": "tools", "command": "node", "args": ["mcp/server.js"], "env": {}, "managed": true }`
  - `name` unique and non-empty; `command` non-empty; `managed` defaults
    to `true` (`false` is rejected); `env` is extra environment.
- `skills`: paths inside `app/` (file or directory containing `SKILL.md`).
  Frontmatter needs kebab-case `name` and a non-empty `description`.
- `scripts`: `{ "install": "scripts/install.js", "init": "scripts/init.js" }`,
  both optional relative paths.
- `xgrassChatVersionRequirement`: optional **host** semver `VersionReq`
  (for example `">=0.1.0"`, `"^0.1"`). Invalid strings fail parse with
  `invalid_manifest`. Install/import/replace refuses the package when the
  running host version does not match.
- `platforms`: optional lowercase `"windows"` | `"macos"` | `"linux"`.
  Empty or omitted means every platform. Install/import/replace refuses
  the package when the current OS is not listed.
- `hardware`: optional:
  - `arch`: architecture whitelist against `std::env::consts::ARCH`
    (commonly `x86_64`, `aarch64`). Empty/omitted means no restriction.
  - `minMemoryMb`: suggested minimum RAM in MB; **display only, not
    enforced**.
  - `description`: hardware note (for example a camera); **display only**.
- Catalog scans of already-installed apps do not re-check host version,
  platform, or arch, so a host upgrade cannot hide old apps. Those checks
  run only on install, zip import, and replace.

`version` is the **app** version. `xgrassChatVersionRequirement` is the
**minimum host** version.

## 4. What xgrass-chat provides

- UI hosting: static entry files or a 302 to a `url` entry, on the
  loopback AppGateway.
- Process hosting: `python` / `node` / `command` services start in
  dependency order, with port checks and `waitFor`. Failure rolls back the
  whole process tree. Logs go to `data/logs/{serviceId}.log`.
- Inbox: the app POSTs authenticated HTTP messages to the lead. The host
  persists them and delivers them when the lead is idle.
- Read-only host settings: GET a snapshot and subscribe over SSE.
  Write methods return 405.
- Running-app MCP and skills: injected on the **next** worker turn, not
  the current one.
- There is no other hidden protocol. Do not invent settings writes,
  arbitrary filesystem APIs, or host-control endpoints.

## 5. How the app talks to the host

### UI URL

Let `<key-path>` be `release/{id}` or `dev/{taskId}/{id}`:

```text
http://127.0.0.1:{gateway}/apps/<key-path>/ui/...
```

`{gateway}` is stored in `$XGRASS_HOME/apps/.gateway-port`. Process env
`XGRASS_AGENT_URL` is `http://127.0.0.1:{gateway}`. UI pages live on that
same origin; load static assets with relative paths. Do not hotlink public
CDNs.

### Post to the inbox

```http
POST /apps/<key-path>/messages
Authorization: Bearer $XGRASS_APP_MESSAGE_TOKEN
Content-Type: application/json

{ "text": "required text", "markdown": "**optional markdown**", "metadata": { "source": "button" } }
```

- Body fields: `text` (required, non-empty), `markdown` (optional),
  `metadata` (optional JSON object). Unknown fields are rejected.
- Limits: combined body at most 256 KiB (`text` ≤ 64 KiB, `markdown` ≤
  256 KiB, `metadata` ≤ 16 KiB); at most 20 messages per 10 seconds
  (`rate_limited` when exceeded).
- Only a running app may send. Success is `202 {"ok": true, "id": "..."}`.
- Tokens live in process environment only. They are not injected into
  static HTML. A static UI that needs to send a message must call its own
  backend; the backend reads `XGRASS_APP_MESSAGE_TOKEN` and forwards to
  the gateway. Never hard-code tokens into static pages.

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
  "palette": "neutral",
  "fontSize": 16,
  "workdir": "D:\\workspace",
  "colorScheme": "light"
}
```

- `locale` is `zh` or `en`. `theme` is `light` / `dark` / `system`.
  `palette` is for example `neutral` / `warm` / `forest` / `ocean` /
  `dusk` / `graphite`. `fontSize` is the host transcript size in px.
  `colorScheme` is the resolved light/dark value.
- The SSE stream first sends the current snapshot as `event: settings`,
  then the same event whenever appearance, workdir, or locale changes.
  `data` is a full JSON snapshot.
- POST/PUT/PATCH/DELETE on `/host/settings` return 405. Host settings
  stay authoritative. Do not ask the lead (via inbox) to change them.

### Process environment

Every service, `scripts.install` / `scripts.init`, and MCP server process
receives:

- `XGRASS_APP_ID`: manifest `id`
- `XGRASS_APP_KEY`: `release:{id}` or `dev:{taskId}:{id}`
- `XGRASS_APP_DIR`: absolute path of the install root's `app/`
- `XGRASS_APP_DATA`: absolute path of the install root's `data/`
- `XGRASS_APP_CHANNEL`: `dev` or `release`
- `XGRASS_APP_TOKEN`: service token
- `XGRASS_APP_MESSAGE_TOKEN`: inbox bearer token
- `XGRASS_APP_MCP_TOKEN`: MCP token
- `XGRASS_AGENT_URL`: loopback gateway `http://127.0.0.1:{gateway}`

MCP servers also receive extras from `mcp[].env`. Never write tokens to
logs, history, UI events, or persisted files.

## 6. UI guidance

- On load, `GET /apps/<key-path>/host/settings` and subscribe to
  `GET .../host/settings/events`. On each `event: settings`, update
  locale, theme, palette, and font size immediately. Do not ask the user
  to refresh the iframe.
- Follow host `locale` (zh/en copy), `theme`/`colorScheme` (light/dark),
  `palette`, and `fontSize`. When `theme` is `system`, the host pushes
  resolved `colorScheme` changes.
- Static pages must not load public CDNs, webfonts, remote scripts, or
  remote images. Keep assets under `app/ui/` and use relative URLs.
- Switching AppPane tabs hides the iframe; it is not torn down
  (keep-alive). Do not rely on `beforeunload` to persist state. Each host
  instance tab has its own iframe and memory.
- `multiInstance` defaults to `true`: every Launchpad click opens a new
  host instance tab. Set `false` to focus the existing tab. Extra tabs
  inside the app (for example terminal sessions) belong in the iframe,
  not the host tab strip.
- Closing a host tab closes UI only; the runtime keeps running. Persist
  anything that must survive a reopen in `data/` or in the app itself.

## 7. Persistence

- Write user/runtime state only under `XGRASS_APP_DATA` (`data/`). Do not
  write into `app/`. `app/` is the code package; `replace` swaps it
  wholesale.
- `replace` keeps the previous `data/`. `uninstall` deletes `app/` and
  keeps `data/` by default (reinstall restores data). Only
  `purgeData=true` deletes the whole install root, including `data/`.
  That is irreversible; the user must choose it explicitly.
- `scripts.init`: on each `start`, if `data/.initialized` is missing, the
  host runs `scripts.init`. On success it atomically writes
  `data/.initialized` and then starts services. The script must be
  idempotent (a crash can happen after side effects and before the
  marker). Failure or timeout aborts start.
- `scripts.install`: runs on every install/import/replace, before the
  atomic commit. Failure rolls back; no half-installed directory remains.
  Do not put one-shot data setup in `install`; use `init` plus the
  `.initialized` latch.
- Service logs live at `data/logs/{serviceId}.log`. The host redacts
  tokens there.

## 8. Lifecycle

Workers drive this with the `app` tool:

1. `scaffold`: `{"action":"scaffold","id":"hello-app"}` creates a dev
   static app at `tasks/{taskId}/apps/hello-app` and `git init`s
   (`.gitignore` ignores `/data/`). It is immediately visible as
   `dev:{taskId}:{id}`.
2. Edit `app/` (`app.json`, `ui/`, scripts, skills, MCP).
3. `install` / `replace`:
   `{"action":"install","source":"tasks/{taskId}/apps/hello-app","replace":true}`.
   `source` must be a directory inside the current task workspace with
   `app/app.json`. Manifest `channel` selects the target. An existing app
   needs explicit `replace: true` (stop old processes, atomically replace
   `app/`, keep `data/` and `.git`). Static-only edits can take effect on
   restart/refresh; manifest/service/skill/MCP edits need `replace` so
   the host rescan.
4. `start` / `stop`: `start` runs init once, checks ports, starts
   services in dependency order, and waits for `waitFor`. Failure rolls
   back started processes and marks error. `stop` kills the process tree
   (dev/host exit also cleans up). `start`/`stop` affect MCP/skills on
   the **next** worker turn only.
5. `export`:
   `{"action":"export","key":"dev:{taskId}:{id}","target":"exports/hello-app.zip"}`
   packs `app/` only. `target` must be inside the workspace and must not
   sit inside that app's own `app/` or `data/`. Symlinks in the tree
   refuse the export. Built-in apps cannot be exported.
6. `uninstall`: `{"action":"uninstall","key":"...","purgeData":false}`
   keeps `data/` by default. `purgeData: true` permanently deletes
   `data/`; only when the user explicitly asks.

`list` / `get` return apps visible to this task: every `release` app plus
this task's own `dev` apps.

## 9. Constraints

- Dev apps are visible only inside their task. Other tasks cannot
  list/get/start/stop them or export them across tasks. Release apps are
  visible to every task.
- A zip may contain only files under `app/`. `..`, absolute paths, drive
  prefixes, symlinks, and files outside `app/` are rejected. Importing a
  dev zip without task context returns `task_required`.
- `ui.url` allows only explicit `http://127.0.0.1` loopback. Do not use
  `localhost` or public hosts.
- Inbox limits: 256 KiB body, 20 messages / 10 seconds. The lead merges
  messages; do not flood in a loop.
- The user's own Terminal sessions/tabs are private. Workers must not
  read, write, or close them. For a worker shell, use
  `mcp__app-terminal-pty__*` on worker-owned sessions (`owner=worker`).
- Built-in apps (`.builtin` marker, for example Terminal) cannot be
  uninstalled, exported, or replaced by a directory/zip install.
  `host.pty` and `command: "host"` are reserved for built-ins.
- Do not write `$XGRASS_HOME/apps`, release roots, or `.xgrass-chat`
  skills from the shell. Use the `app` tool and the task workspace.
- Install/import/replace checks `xgrassChatVersionRequirement` (host
  version), `platforms` (current OS), and `hardware.arch` (current arch).
  Mismatch returns `invalid_manifest`. `minMemoryMb` and `description`
  are display-only.
- App MCP/skills apply while the app is running, and only on the next
  worker turn. On name conflicts, class skills win over built-in and app
  skills.

## 10. Minimal steps

### 10.1 Files after `app scaffold`

`{"action":"scaffold","id":"hello-app"}` creates:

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

### 10.2 Add a Python service with `waitFor`

Write a loopback server in `app/server.py`:

```python
from http.server import BaseHTTPRequestHandler, HTTPServer
import json, os

class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/health":
            body = b"ok"
        elif self.path == "/api/info":
            body = json.dumps({
                "appId": os.environ.get("XGRASS_APP_ID"),
                "dataDir": os.environ.get("XGRASS_APP_DATA"),
            }).encode()
        else:
            self.send_response(404); self.end_headers(); return
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Access-Control-Allow-Origin", "*")
        self.end_headers()
        self.wfile.write(body)

HTTPServer(("127.0.0.1", 8765), Handler).serve_forever()
```

Declare it in `app/app.json`:

```json
{
  "id": "hello-app",
  "name": "Hello App",
  "version": "0.1.0",
  "channel": "dev",
  "ui": { "type": "static", "entry": "ui/index.html" },
  "services": [
    {
      "id": "api",
      "runtime": "python",
      "script": "server.py",
      "args": [],
      "port": 8765,
      "waitFor": { "type": "http", "path": "/health", "timeoutMs": 10000 }
    }
  ],
  "scripts": {
    "init": "scripts/init.py"
  }
}
```

Node is the same pattern. `app/server.js`:

```js
const http = require("http");
http.createServer((req, res) => {
  if (req.url === "/health") { res.writeHead(200); res.end("ok"); return; }
  res.writeHead(200, { "Content-Type": "application/json" });
  res.end(JSON.stringify({ appId: process.env.XGRASS_APP_ID }));
}).listen(8766, "127.0.0.1");
```

Add to `services`:

```json
{
  "id": "web",
  "runtime": "node",
  "script": "server.js",
  "args": [],
  "port": 8766,
  "waitFor": { "type": "http", "path": "/health", "timeoutMs": 10000 }
}
```

`waitFor` may also be `{ "type": "tcp", "timeoutMs": 10000 }` to only
check that the port accepts connections. `scripts/init.py` should write
initial files under `data/` on first start; after success the host writes
`data/.initialized` and will not run init again.

After editing the manifest, reinstall and start:

```json
{"action":"install","source":"tasks/{taskId}/apps/hello-app","replace":true}
{"action":"start","key":"dev:{taskId}:hello-app"}
```

A `ui.type: "static"` page is a different origin from the service on
8765, so the service must send CORS headers (as above). Alternatively
the service can host the page and set
`{ "type": "url", "entry": "http://127.0.0.1:8765/" }`.

### 10.3 Send one inbox message

From a service process, read `XGRASS_APP_MESSAGE_TOKEN` and
`XGRASS_AGENT_URL`, then POST to this app's messages route (Node
example, called from a backend endpoint the UI invokes):

```js
async function sendToLead(text) {
  const keyPath = process.env.XGRASS_APP_KEY.startsWith("dev:")
    ? `dev/${process.env.XGRASS_APP_KEY.split(":")[1]}/${process.env.XGRASS_APP_KEY.split(":")[2]}`
    : `release/${process.env.XGRASS_APP_KEY.split(":")[1]}`;
  const res = await fetch(`${process.env.XGRASS_AGENT_URL}/apps/${keyPath}/messages`, {
    method: "POST",
    headers: {
      "Authorization": `Bearer ${process.env.XGRASS_APP_MESSAGE_TOKEN}`,
      "Content-Type": "application/json",
    },
    body: JSON.stringify({
      text,
      markdown: "**Message from the app**",
      metadata: { app: "hello-app" },
    }),
  });
  if (!res.ok) throw new Error(`send failed: ${res.status} ${await res.text()}`);
  return res.json(); // { ok: true, id }
}
```

### 10.4 Declare a skill and an MCP server

- Skill: create `app/skills/helper/SKILL.md`:

```markdown
---
name: helper
description: Use this app when the user needs the hello helper workflow.
---

# Helper

Steps the worker should follow when using this app skill.
```

Add `"skills": ["skills/helper/SKILL.md"]` to the manifest. After the app
is running, the next worker turn lists `helper` in `<available_skills>`.
The worker loads it with the `skill` tool by name. A class skill of the
same name wins.

- MCP: write a stdio MCP server (for example `app/mcp/server.js`) and
  add:

```json
"mcp": [
  { "name": "tools", "command": "node", "args": ["mcp/server.js"], "env": {} }
]
```

On the next worker turn after the app is running, that server appears
with prefix `app-{id}-tools`. The worker first calls
`mcp__app-{id}-tools__load_tools`, then `mcp__app-{id}-tools__*`. Ordinary
apps must not use `command: "host"` (built-in apps only).

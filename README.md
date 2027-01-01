<h1 align="center">
  <img src="src-tauri/icons/128x128.png" alt="Xgrass Chat" width="64" valign="middle" /> Xgrass Chat
</h1>

<p align="center">
  <a href="https://github.com/leeyang10000/xgrass-chat"><img src="https://img.shields.io/github/stars/leeyang10000/xgrass-chat?style=flat&amp;label=%E2%98%85&amp;color=08C" alt="GitHub stars" /></a>
  <img src="https://img.shields.io/badge/license-Apache%202.0-08C?style=flat" alt="License: Apache-2.0" />
  <img src="https://img.shields.io/badge/macOS%20%7C%20Windows%20%7C%20Linux%20%7C%20iOS%20%7C%20Android-4493F8?style=flat-square" alt="Supported platforms: macOS, Windows, Linux, iOS, and Android" />
</p>

<p align="center">
  <sub><strong>English</strong> &nbsp;|&nbsp; <a href="docs/readme/README.zh-CN.md">中文</a></sub>
</p>

<h2 align="center">Your agent, on your machine</h2>

<p align="center">
  Open source. Run the agent on a Mac, a Windows PC, or a Linux Docker node.
  Talk to it from desktop, browser, or iPhone. Tools stay on the node.
  Model calls use the provider you configure.
</p>

<h3 align="center"><a href="#install"><ins>Install</ins></a> &nbsp;·&nbsp; <a href="docs/showcase.en.md"><ins>Showcase →</ins></a></h3>

<p align="center">
  <img src="docs/images/hero.png" alt="Xgrass Chat on macOS desktop, in the browser, and on iPhone" width="960" />
</p>

The hero shows the **macOS** desktop app, the **web** client, and **iPhone**. Android, Windows, and Linux are supported; those shots are not shown here. Scene scripts and pending recordings: [showcase](docs/showcase.en.md).

## Features

<table>
<tr>
<td width="50%" valign="top">

### Co-drive the same page

The built-in browser uses local Edge or Chrome. Your tabs stay private. Agent tabs are shared with the current task. Take control, change a filter, hand it back.

[Showcase →](docs/showcase.en.md#1-take-turns-with-the-agent-on-the-same-page)

</td>
<td width="50%" valign="top">

### See what needs you first

Tasks is a read-only board: needs you, running, failed, done today, plus a local mind map centred on the selected task. Approvals and questions live in chat.

[Showcase →](docs/showcase.en.md#2-many-jobs-running-see-what-needs-you-first)

</td>
</tr>
<tr>
<td width="50%">
  <img src="docs/images/macos-chat.png" alt="macOS chat: task list, delivered audio and video, usage footer" width="100%" />
</td>
<td width="50%">
  <img src="docs/images/macos-apps.png" alt="macOS Apps launchpad: Browser, Knowledge, Library, Tasks, Terminal, Schedule" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="top">

### Start on a Mac, follow on iPhone

The same node can be open in the browser and on iPhone at once. Approve from your pocket. Open the delivered brief without sitting down. The phone is a view; execution stays on the node.

[Showcase →](docs/showcase.en.md#3-start-on-a-mac-follow-on-iphone)

</td>
<td width="50%" valign="top">

### Same thread in the browser

Open `chat.example.com` on the same node. Tools still run on the machine.

</td>
</tr>
<tr>
<td width="50%">
  <img src="docs/images/web-chat.png" alt="Web client: task list and a delivered SVG chart in a macOS browser" width="100%" />
</td>
<td width="50%">
  <img src="docs/images/ios-chat.png" alt="iPhone chat: audio and video attachments on the same node over LAN" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="top">

### Library

Gallery of files this workspace delivered, with source task and same-path timeline (provenance, not version restore).

[Showcase →](docs/showcase.en.md#4-library-delivered-files-and-source-tasks)

</td>
<td width="50%" valign="top">

### Knowledge

Import those files so you can search hits and open citations later.

[Showcase →](docs/showcase.en.md#5-knowledge-import-search-open-citations)

</td>
</tr>
<tr>
<td width="50%" valign="top">

### Rich previews

Open PDF, Office, Markdown, SVG, audio, and video next to the chat that produced them. Preview stays on the node.

</td>
<td width="50%" valign="top">

Charts and other files open the same way.

</td>
</tr>
<tr>
<td width="50%">
  <img src="docs/images/macos-preview.png" alt="macOS chat with an in-app video preview of a delivered MP4" width="100%" />
</td>
<td width="50%">
  <img src="docs/images/macos-svg.png" alt="macOS chat with an in-app SVG chart preview" width="100%" />
</td>
</tr>
</table>

**Also in the box:**

- **Skills & MCP**: load `SKILL.md` and stdio / HTTP MCP servers on the node.
- **Terminal**: private user sessions vs shared agent sessions, with an activity timeline.
- **Schedules**: RRULE reminders and delivery records.
- **Rich previews**: PDF, Office, Markdown, SVG, audio, and video on Mac and iPhone (see above).
- **Computer Use**: optional CUA on desktop nodes (not in the Docker image); on Android phones, a timed phone-holder-granted accessibility session can control selected apps after the embedded node is started.
- **Local models**: Windows x64 CUDA or Vulkan only.

## Surfaces

| Surface | Role | Notes |
|---|---|---|
| macOS / Windows / Linux desktop | Client, optional node | Tauri 2. Windows needs WebView2. No cross-compile. |
| Browser Web | Client | Talks to an existing node. Production SPA is a static image. |
| iPhone (iOS 17+) | Client | Native SwiftUI, `com.xgrass.chat.ios`. |
| Android 8.0+ | Client and optional phone node | Native Kotlin, `com.xgrass.chat`, with embedded real Rust node (`libxgrass_android.so`, arm64-v8a/x86_64). Local loopback, LAN HTTPS, or Server relay; phone control requires explicit timed grant + accessibility. |
| `xgrass-harness` node | Execution | Local binary or Docker (`linux/amd64`). Owns `ChatService`. |
| `xgrass-server` | Optional control plane | Accounts, devices, claim, relay. MySQL 8.4. Does not run chat. |
| Admin UI | Optional | Invites, users, devices, relay, quotas. |

Without Server, local desktop and manual direct connect still work.

## Install

### Desktop — macOS, Windows, Linux

From source (no Server, MySQL, or admin required):

```bash
npm install
pnpm --dir ui install
npm run tauri dev
```

Success: the window opens and you do not paste a local key. Add a provider in Settings, then send a test message.

Local browser UI (two terminals): `pnpm dev` then `pnpm ui:dev`. Connect to `http://127.0.0.1:3000` with `xgrass-harness keys copy`.

### Docker node — linux/amd64

Keep `xgrass-harness` on a Linux x86-64 server. The node image does **not** need Server, MySQL, or admin on the same host. The Rust crate [`xgrass-harness`](crates/xgrass-harness/README.md) is the agent engine. The command and image `xgrass-harness` come from [`xgrass-host`](crates/xgrass-host/README.md).

```bash
cp deploy/docker/env.node.example deploy/docker/.env.node
chmod 600 deploy/docker/.env.node
# Set IMAGE_PREFIX, pinned IMAGE_TAG, XGRASS_ALLOWED_ORIGINS.
# For remote join also set XGRASS_SERVER_URL / XGRASS_LOGIN_EMAIL / XGRASS_LOGIN_PASSWORD.
cd deploy/docker
docker compose --env-file .env.node -f compose.node.yaml config -q
docker compose --env-file .env.node -f compose.node.yaml up -d
docker compose --env-file .env.node -f compose.node.yaml ps
```

Success: service `harness` is running. Data is in volume `harness_data`. Default Compose **publishes no host ports**. A running container is not a reachable client. Remote access also needs `XGRASS_RELAY_ENABLED=1` and Server policy. The image includes Chromium, Node.js, and Python 3. It does not include a desktop session or CUA.

Details: [Docker](docs/docker-deploy.md) · [relay](docs/deploy-relay.md)

### Mobile — iOS, Android

iOS is a remote client. Android is both a remote client and an installable standalone node: start **本机节点** in the connection panel to configure a model, chat, and receive SSE on the phone without a PC, Root, ADB, or Server. Other clients can reach the same phone node locally, over LAN HTTPS, or through the existing Server relay. Phone automation is opt-in per timed session from the phone itself (selected apps only; no remote enable). See the architecture, privacy boundaries, and unverified device matrix in [android/README.md](android/README.md).

- **iOS:** [ios/README.md](ios/README.md) (iOS 17+)
- **Android:** [android/README.md](android/README.md) (Android 8.0+; bundled native node ABIs arm64-v8a/x86_64)

## Developing

Crate READMEs are English. These packages are not on crates.io — depend with `path` or `git`.

| Goal | Crate |
|---|---|
| Embed an agent loop | [xgrass-harness](crates/xgrass-harness/README.md) |
| Official `ChatService` | [xgrass-core](crates/xgrass-core/README.md) |
| Embed the Apps runtime | [xgrass-app](crates/xgrass-app/README.md) |
| File/process sandbox | [xgrass-sandbox](crates/xgrass-sandbox/README.md) |
| Relay wire protocol | [xgrass-relay-protocol](crates/xgrass-relay-protocol/README.md) |
| Run or embed the HTTP node | [xgrass-host](crates/xgrass-host/README.md) |
| Accounts and relay control plane | [xgrass-server](crates/xgrass-server/README.md) |
| Legacy `pnpm dev:web` entry | [xgrass-web](crates/xgrass-web/README.md) |
| Official desktop shell | [xgrass-chat](src-tauri/README.md) |

Env vars, packaging, and the Apps platform: [technical guide](docs/technical-guide.md) (Chinese).

## Credits

In the spirit of [DeepSeek Harness](https://github.com/deepseek-ai/deepseek-harness) (dsh), [Codex](https://github.com/openai/codex), and [OpenCode](https://github.com/anomalyco/opencode).

The agent loop, tool discipline, session layout, sandbox modes, and parts of browser/CUA policy were informed by DeepSeek Harness (MIT). The runtime here is Rust. It does not use Node and does not copy a Cordis plugin marketplace or a `cua_run_code` REPL. Third-party notices: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## License

Xgrass Chat is free and open source under the [Apache License 2.0](LICENSE). Copyright: [NOTICE](NOTICE).

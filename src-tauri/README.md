# xgrass-chat (desktop shell)

Tauri 2 desktop client. Cargo package name: `xgrass-chat`. Window, tray, screenshot, secure storage, and LAN discovery use IPC. Chat always goes to the local sidecar `xgrass-harness` built from [`xgrass-host`](../crates/xgrass-host/README.md).

- **License:** Apache-2.0
- **Frontend:** shared [`ui/`](../ui/package.json). Dev uses `devUrl` `http://127.0.0.1:1420`. Release embeds `ui/dist`.

## When to use it

- Run the official client on Windows, macOS, or Linux.
- A third-party window shell should reuse Host HTTP/SSE instead of copying this crate's sidecar handshake. This package is bound to `com.xgrass.chat` and the official sidecar protocol.

## Develop

From the repository root:

```bash
npm install
pnpm --dir ui install
npm run tauri dev
```

`beforeDevCommand` fetches the CUA sidecar and starts Vite. The desktop process launches its own `xgrass-harness --ensure-key`, reads one [`ready.json`](../contracts/v1/ready.json) line from stdout, then checks `/api/meta`. Success: the window opens and you do not paste a local key.

Closing the window hides to the tray. On macOS the Dock icon is removed until the tray shows the window again. Windows uses the GUI subsystem (no console).

## Package

Do not cross-compile. Bump [`tauri.conf.json`](tauri.conf.json) `version` before a release.

```bash
npm run tauri:build          # Windows → NSIS
npm run tauri:build:mac      # macOS only → unsigned DMG
npm run tauri:build:linux    # Linux only → deb (linked on Ubuntu 24.04 glibc)
```

Artifacts land under workspace `target/release/bundle/`. Windows is per-machine, needs Administrator, default path `C:\Program Files\xgrass-chat`.

## Reuse Host from a third-party desktop shell

1. Start or embed `xgrass-harness` (or a Docker node).
2. Call `/api/meta` and `GET /api/events` with a node Bearer token. Contract: [`contracts/v1/README.md`](../contracts/v1/README.md).
3. Do not parse this crate's private IPC. `--ensure-key` is for the official parent only: one JSON line on stdout, logs on stderr.
4. Implement your own window/tray/screenshot/secure storage. Computer Use (CUA) and the local Edge/Chrome engine run on the **node** machine.

## Limits

- `tauri-plugin-single-instance`: a second launch focuses the existing window.
- CUA needs per-platform permissions. Native Wayland on Linux is often limited. Container nodes have no CUA.
- This crate does not run `ChatService` directly. Business HTTP always goes through the sidecar.

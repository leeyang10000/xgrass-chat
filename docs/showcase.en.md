# Showcase

[简体中文](showcase.md) | **English**

Back to the [home page](../README.md). This page shows **macOS desktop**, the **web client in a browser**, and **iOS**. Android screenshots are not included.

Accounts, emails, and keys are never committed; if a shot includes an account chip, it is painted out first.

## Captured

Emails, device names, LAN addresses, and keys are never committed. If a shot includes an account chip, it is painted out before check-in.

### Desktop, browser, and iPhone

![All three clients](images/hero.png)

The same node: the macOS desktop app, `chat.example.com` in a browser, and the native iPhone client.

### Same thread in the browser

![Web chat](images/web-chat.png)

`chat.example.com` in a macOS browser shows the same node’s task list, with a delivered BTC chart (`btc_trend.svg`). Local home paths in the sidebar title and the assistant reply are redacted.

### macOS chat and task list

![macOS chat](images/macos-chat.png)

The sidebar is tasks on this node. The main pane is the lead chat with delivered audio and video cards. The account chip and local home path are redacted.

### macOS Apps launchpad

![macOS Apps](images/macos-apps.png)

Built-in apps: Browser, Knowledge, Library, local models, Schedule, Tasks, Terminal.

### macOS video preview

![macOS video preview](images/macos-preview.png)

A delivered `movie.mp4` opens beside the chat. The account chip and local home path are redacted.

### macOS SVG preview

![macOS SVG preview](images/macos-svg.png)

A delivered `btc_trend.svg` chart opens beside the chat. The account chip and local home path are redacted.

### iPhone drawer: chat, apps, and tasks

![iPhone drawer](images/ios-drawer.png)

The native drawer switches current chat, connection, and the app center, and lists tasks on the node. The account chip at the bottom is redacted. The phone does not run Harness.

### iPhone chat and attachments

![iPhone chat](images/ios-chat.png)

The same node’s chat: send audio and video from iPhone; the node confirms. The title is the connection name “macos”; status is LAN. The phone does not run Harness.

Try: start a node with `npm run tauri dev` on a Mac, then connect from iPhone with a manual URL (Debug Server default is loopback `http://127.0.0.1:3100`; a direct node needs the Harness origin and key).

## Scene scripts (recordings pending)

These match the five home-page scenes plus extras. GIFs and the cross-device MP4 need an isolated demo profile. Do not capture the desktop session you are currently using. Planned files live under [`media/`](media/).

### 1. Take turns with the agent on the same page

1. Open the built-in browser. Confirm user tabs vs agent tabs.
2. Let the agent change filters on a demo site.
3. Take control, change one filter, hand control back.

Pending: `media/browser-handoff.gif` (~8–12 s).

### 2. Many jobs running: see what needs you first

1. Open Tasks. Filter “needs you”.
2. Select a task. Switch to the local mind map.

Pending: `media/tasks-mindmap.gif` (~6–10 s). Tasks is read-only.

### 3. Start on a Mac, follow on iPhone

1. On the Mac, send a “write a research brief” job.
2. On iPhone, open the same node and native task detail.
3. Approve in chat.
4. Preview the delivered brief.

Pending: `media/mac-iphone-collab.mp4` (~30–45 s, H.264, short captions, no audio).

### 4. Library: delivered files and source tasks

Open the gallery, Quick Look, inspector with source task and same-path delivery timeline. The timeline is not version restore.

### 5. Knowledge: import, search, open citations

Import from a deliverable, search with highlighted hits, open the source page from a citation.

### Extra

- Terminal: private “my terminals” vs shared agent sessions, activity timeline.
- Schedules: recurrence and delivery records.
- Preview: PDF / sheets / decks / audio-video on Mac and iPhone.
- Local models: Windows x64 only; no screenshot here.

## Capture rules

- Desktop: real macOS Tauri window, not a standalone web page.
- Phone: SwiftUI client on iPhone simulator or device.
- GIF target ≤ 4 MiB each; MP4 target ≤ 15 MiB. Commit only compressed files in `docs/media/`.
- Captions name the device and the result. No accounts, emails, keys, device names, LAN addresses, or personal paths.

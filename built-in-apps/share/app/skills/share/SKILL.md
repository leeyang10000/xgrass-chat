---
name: share
description: Use the built-in Share app (release:share) for the node-local shared notepad and shared file drop. Every client connected to this node sees the same pad and files. Prefer share_read / share_write / share_list / share_get / share_put / share_delete over shell or host filesystem paths.
---

# Share

The built-in Share app is installed as `release:share` and autostarts with
the other built-ins. Data lives in the app's `XGRASS_APP_DATA` on the node
(`pad.json` and `files/`). It is not the chat transcript, not Library
artifacts, and not the workspace.

## Before calling tools

1. Confirm the app key with the `app` tool: `list` / `get` should show
   `release:share`. Do not write `$XGRASS_HOME/apps` by hand.
2. `app open` only displays the UI. Use the MCP tools for reads and writes.
3. Discover the injected tool names for this turn. They normally look like
   `mcp__app-share-share__pad_read` or the unprefixed aliases `share_read`,
   `share_write`, `share_list`, `share_get`, `share_put`, `share_delete`.
4. Do not use shell, curl, or host filesystem commands to replace these tools.
   Do not print host tokens, MCP credentials, service ports, or `XGRASS_*`
   paths.

## Pad

- `share_read` / `pad_read` — return the current shared notepad (`text`, `rev`,
  `updatedAt`).
- `share_write` / `pad_write` `{ text }` — replace the whole pad. Last write
  wins; other clients receive the new text over SSE.

Keep pad writes to what the user asked to share. Do not dump a long chat
transcript into the pad unless they asked.

## Files

- `share_list` / `files_list` — names, ids, sizes. No file bytes.
- `share_get` / `files_get` `{ id }` — UTF-8 text under 200 KiB is inlined;
  larger or binary files return metadata only (`encoding: "binary"`). Tell
  the user to open Share to download those.
- `share_put` / `files_put` `{ name, text? contentBase64?, mime? }` — create
  or replace a file of the same name. Names are file names only, no paths.
- `share_delete` / `files_delete` `{ id }` — remove one shared file.

## Focus

`mcp__app-share-share__focus` shows the Share panel. It never returns pad
text, file contents, tokens or URLs.

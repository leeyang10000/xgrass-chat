---
name: terminal
description: Use the built-in Terminal app's worker terminal sessions and shared Agent tabs for shell state that must persist across tool calls. Never touch the user's private Terminal tabs.
---

# Terminal

The built-in Terminal app is installed as `release:terminal` and is normally
already running (it autostarts with the app). Its manifest declares an
in-process host MCP server named `pty`, exposed to workers as
`app-terminal-pty`, and this skill. Its own UI provides the human a terminal
window whose session sidebar lists private "My terminals" and shared "Agent sessions", with a worker activity timeline at the bottom.

## Tools

Use only the `mcp__app-terminal-pty__*` tools for terminal sessions. They are
provided directly to workers; no `load_tools` step is needed:

- `mcp__app-terminal-pty__create` — create a worker-owned Agent session
  (`name` optional). Returns `sessionId`, `name`, `alive`, `cwd` and
  `createdAt`. Successful creation asks the host to show/focus Terminal and
  the new Agent tab appears in the UI.
- `mcp__app-terminal-pty__list` — list this app's worker-created sessions only
  (`sessionId`, `name`, `alive`, `cwd`, `totalLines`, `exitCode`). User tabs
  are never listed. `alive` only proves the shell process is alive; it does
  not prove a command finished, and `exitCode: null` means unknown.
- `mcp__app-terminal-pty__read` — read output from one worker session:
  - `sessionId` plus `fromLine` / `toLine` for an absolute 1-based inclusive
    line range (for example lines 10–20: `fromLine: 10, toLine: 20`);
  - or `offset` / `count` counted back from the newest line (`offset: 0` is the
    newest, default tail `count` 500).
  - Out-of-range values clamp. The result has `text`, `lineBegin`, `lineEnd`,
    `totalLines`, `truncated`; report the actual returned range and truncation
    flag from the tool result, not the requested lines.
- `mcp__app-terminal-pty__write` — write text to a worker session. Enter is
  appended by default (`submit: true`); set `submit: false` to type input
  without submitting Enter. Successful writes ask the host to focus the target
  Agent tab.
- `mcp__app-terminal-pty__close` — end one worker session and its process
  tree. The closed session is removed from the registry and syncs to the UI.

## Shared boundary and next turn

- **Agent tabs are shared.** Sessions created through Terminal MCP are
  `owner=worker` Agent tabs. The user can view them, type into them, and close
  them from the Terminal UI, and the UI lists them under "Agent sessions (shared)" with a shared badge and the note "Shared: input and output are visible to the worker". Anything written
  to a shared Agent tab's input or printed by its shell is visible to workers
  through `read`, and the activity timeline shows each create/write/read/close, whether a write was submitted, and the returned line range and truncation flag (never terminal content).
- **User tabs are private.** `owner=user` tabs belong to the user only. Their
  ids are never listed and every worker attempt to read, write, or close one
  fails with `TERMINAL_FORBIDDEN`. Never guess or probe user session ids, and
  never try to create a user tab for a missing worker session.
- **Open and start follow the next-worker-turn rule.** If `release:terminal`
  is not running, call `app` with `{"action":"open","key":"release:terminal"}`
  (or `start`) and report it. Its MCP tools become available on the next
  worker turn, not the current one; if more operations remain, say exactly
  which ones are unfinished so the lead can continue the same task once on
  the next turn. If the user only asked to open Terminal, do not run commands
  in it.
- **Report only confirmed results.** `alive` does not prove command completion
  or an exit code; state unknown as unknown. Do not describe output you have
  not read from the tool result.

## Example conversation flow

User: "Open Terminal, create two Agent tabs named build and logs, type
`npm run dev` into build without pressing Enter, then press Enter, list
sessions, read lines 10–20 of build and its tail, and close logs."

Expected worker flow on a turn where Terminal tools are available:

1. Confirm `release:terminal` with `app` action `list`/`get`; if it is stopped,
   call `app` action `open` (key `release:terminal`) and stop there because the
   Terminal tools appear next turn.
2. `mcp__app-terminal-pty__create` with `{"name":"build"}`, then
   `mcp__app-terminal-pty__create` with `{"name":"logs"}`. The Terminal UI
   shows/focuses the two named Agent tabs and marks them as shared.
3. `mcp__app-terminal-pty__write` with
   `{"sessionId":"<build-id>","text":"npm run dev","submit":false}` to type
   only, then `{"sessionId":"<build-id>","text":"","submit":true}` (or the
   same text with `submit: true`) to submit Enter.
4. `mcp__app-terminal-pty__list` to confirm `alive: true`, `totalLines` and
   the started directories. Remember `alive` and `exitCode: null` do not mean
   the command finished.
5. `mcp__app-terminal-pty__read` with
   `{"sessionId":"<build-id>","fromLine":10,"toLine":20}` returns the actual
   `text`, `lineBegin`, `lineEnd`, `totalLines` and `truncated`; then read the
   tail with `{"sessionId":"<build-id>","offset":0,"count":50}`. Report the
   returned line range and truncation exactly.
6. `mcp__app-terminal-pty__close` with `{"sessionId":"<logs-id>"}` closes the
   specified Agent tab and it disappears from the shared UI; if it was the
   last tab the UI leaves one private user tab.

## Rules

- Prefer `fromLine` / `toLine` when you only need a slice of long output, and
  `offset` / `count` for the latest tail.
- Close sessions you no longer need with `mcp__app-terminal-pty__close`.
- Do not write MCP input or `read` results into the terminal screen yourself;
  the Terminal UI renders only the PTY snapshot and live raw stream, and shows
  operation status separately. If terminal echo is disabled, report the tool
  result rather than expecting typed input to appear in the xterm output.

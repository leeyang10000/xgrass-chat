---
name: terminal
description: Use the built-in Terminal app's worker terminal sessions for shell state that must persist across tool calls. Never touch the user's own Terminal tab.
---

# Terminal

The built-in Terminal app is installed as `release:terminal` and is normally
already running (it autostarts with the app). Its manifest declares an
in-process host MCP server named `pty`, exposed to workers as
`app-terminal-pty`, and this skill.

## Tools

Use only the `mcp__app-terminal-pty__*` tools for terminal sessions:

- `mcp__app-terminal-pty__create` — create a worker-owned session (`name`
  optional). Returns `sessionId`. Start a session for a command/REPL that needs
  state across calls.
- `mcp__app-terminal-pty__list` — list worker-created sessions only (`sessionId`,
  `name`, `alive`, `cwd`, `totalLines`).
- `mcp__app-terminal-pty__read` — read output from one worker session:
  - `sessionId` plus `fromLine` / `toLine` for an absolute 1-based inclusive
    line range (for example `fromLine: 10, toLine: 40`);
  - or `offset` / `count` counted back from the newest line (`offset: 0` is the
    newest, default tail `count` 500).
  - Out-of-range values clamp. The result has `text`, `lineBegin`, `lineEnd`,
    `totalLines`, `truncated`.
- `mcp__app-terminal-pty__write` — write text to a worker session. Enter is
  appended by default (`submit: true`); set `submit: false` for control
  characters or incomplete input.
- `mcp__app-terminal-pty__close` — end one worker session and its process tree.

## Rules

- If `release:terminal` is not running, start it with the `app` tool
  (`action: "start"`, `key: "release:terminal"`). Its tools become available on
  the next worker turn.
- The user's own Terminal tab is private. Its session id is never listed and
  every worker attempt to read, write or close it fails with
  `TERMINAL_FORBIDDEN`. Never guess or probe user session ids.
- Prefer `fromLine` / `toLine` when you only need a slice of long output, and
  `offset` / `count` for the latest tail.
- Close sessions you no longer need with `mcp__app-terminal-pty__close`.

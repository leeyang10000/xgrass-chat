---
name: library
description: Use the built-in Library app to browse read-only delivered files for the current workspace and jump to their source task or save them to the Knowledge app.
---

# Library

The built-in Library app (`release:library`) is the workspace's delivered-file
center. It is read-only: it lists files delivered by successful tasks in the
current workspace, newest first, with type, purpose note, source task and
delivery time. It never scans workspaces or includes attachments, temporary
files or code changes.

Search matches file names, descriptions and task text; filters cover type,
time and source task. Selecting a file shows path, size, source task,
delivery batch, current-file preview and delivery history for the same path.
Text/Markdown and images preview inline; other formats offer open/download.
"View source task" opens the task detail; "Save to knowledge" sends the
artifact id to the Knowledge app, where it is revalidated and copied.

Knowledge-base documents live in the separate built-in Knowledge app
(`release:knowledge`), which owns collections and uploads. Keep using the
existing knowledge-base tools for document operations.

## Library host MCP: focus only

`mcp__app-library-library__focus` accepts `{ artifactId?, taskId? }` and only
asks the host UI to show the Library panel at that selection. It never returns
file contents or access tokens.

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

The UI is a delivered-file gallery. Search matches file names, descriptions
and task text; type facet chips (with counts) sit on top, while time and
source task live in a "More filters" popover. Files show as a grid or a
compact table, grouped by today / yesterday / this week / earlier, and load
incrementally as you scroll. Space opens Quick Look (left/right switch files,
Esc closes); Enter opens the right-hand inspector with path, size, source
task, delivery batch, current-file preview and the delivery timeline of the
same path. Ctrl/Cmd+K opens a command palette and `?` lists every shortcut.
Text/code, images (PNG/JPEG/WebP/GIF/BMP/SVG/AVIF/ICO), audio, video, PDF, HTML
(sandboxed preview with a source toggle), Office (DOCX/XLSX/PPTX) and zip/tar/tgz
listings preview inline in Quick Look and the inspector; other formats offer download.
"View source task" opens the task detail; "Save to knowledge" sends the
artifact id to the Knowledge app, where it is revalidated and copied.

Knowledge-base documents live in the separate built-in Knowledge app
(`release:knowledge`), which owns collections and uploads. Keep using the
existing knowledge-base tools for document operations.

## Library host MCP: focus only

`mcp__app-library-library__focus` accepts `{ artifactId?, taskId? }` and only
asks the host UI to show the Library panel at that selection. It never returns
file contents or access tokens.

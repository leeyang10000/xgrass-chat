---
name: library
description: Use the built-in Library app's shared knowledge base and delivered-artifact catalog. Manage KB documents with the existing knowledge-base tools; the library host MCP only focuses the Library panel.
---

# Library

The built-in Library app is installed as `release:library` and normally
autostarts. Its UI has two views: **Knowledge Base** (documents in the single
shared `$XGRASS_HOME/kb`) and **Task Artifacts** (files delivered by successful
worker tasks across all tasks in the current workspace).

## Knowledge base tools (existing, unchanged)

The nine knowledge-base tools remain the worker interface. Do not look for new
KB tools on the Library host MCP server:

- `browse_documents`, `search_documents`, `get_metadata_schema`,
  `set_metadata_schema`, `get_document`, `get_document_structure`,
  `get_page_content`, `index_document`, `remove_document`.

Every worker, compaction archive and the user's Library UI shares one on-disk
knowledge base under `$XGRASS_HOME/kb`. Documents indexed from the UI are
immediately visible to workers and vice versa. Import from the UI only accepts
workspace-relative paths; use `index_document` in workers as before.

Document records now include a stable opaque `id` in listings, search hits and
details. Prefer that id when discussing one record; same-name documents are
distinct records.

## Library host MCP: focus only

The manifest declares `mcp: [{ "name": "library", "command": "host" }]`,
exposed as `app-library-library`. It provides exactly one tool:

- `mcp__app-library-library__focus` (`{ "documentId"?: string }`) — asks the
  host UI to bring Library forward and optionally select a document by id. It
  returns only a focus acknowledgement; it never returns document contents,
  artifact listings, cross-task files or access tokens. A missing document id
  fails with `NOT_FOUND` and nothing is focused.

## Task artifacts

When a worker task completes successfully, the host records the merged
`summary.files` + `present` deliverables once. The user can browse them in the
**Task Artifacts** tab across tasks (filter by task id) and preview text,
Markdown and raster images. Artifacts are references to workspace files, not
copies: a moved or deleted file shows as missing, and `workspace_changes`,
diffs and ordinary attachments are never part of the catalog. Only tasks
completed after this feature ships are recorded; old history is not scanned.

## Boundaries

- Never claim to have read an artifact or document through the focus tool.
- The Library UI never exposes raw absolute paths or tokens in tool results.
- Do not write directly to `$XGRASS_HOME/kb`; use the KB tools.

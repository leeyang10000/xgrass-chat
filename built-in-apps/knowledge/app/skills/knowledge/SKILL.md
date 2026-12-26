---
name: knowledge
description: Use the built-in Knowledge app to manage personal multi-collection knowledge bases. Continue using the existing knowledge-base tools for document work; the knowledge host MCP only focuses the Knowledge panel.
---

# Knowledge

The built-in Knowledge app (`release:knowledge`) owns the shared
`$XGRASS_HOME/kb` store. It manages collections, files, managed copies and
chunked uploads, and searches within one collection or across all of them.

## Worker tools

The existing nine knowledge-base tools remain the worker interface:
`browse_documents`, `search_documents`, `get_metadata_schema`,
`set_metadata_schema`, `get_document`, `get_document_structure`,
`get_page_content`, `index_document`, `remove_document`.

They accept an optional `collectionId` where relevant. Legacy calls without it
still work; when the same document name exists in multiple collections,
`remove_document` reports `ambiguous` instead of deleting the wrong record.
Pass `collectionId` to disambiguate. Legacy documents belong to the stable
default collection.

## Knowledge host MCP: focus only

`mcp__app-knowledge-knowledge__focus` accepts `{ collectionId?, documentId? }`
and only asks the host UI to open the Knowledge app at that location. It never
returns document contents or tokens.

## Files

Uploads are stored as managed copies under `files/` inside the KB root;
deleting a document never touches original workspace/artifact files. Search
results keep `docId` and `pageNo` so citations can locate the original page.

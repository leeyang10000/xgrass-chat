---
name: office
description: Create or edit Word (.docx), Excel (.xlsx), or PowerPoint (.pptx) files with the bundled python-docx, openpyxl, or python-pptx packages. Load only when producing or revising those Office files. Skip for ordinary Q&A, read-only attachment extraction, PDFs, or non-Office work.
---

# Office files

Use the bundled Python packages (`python-docx`, `openpyxl`, `python-pptx`) from bash or pwsh. Do not install extra packages. This environment does **not** provide `document_render`, `document_convert`, or `document_recalculate`; never call or advertise those tools.

Read attachments with `read` (it extracts DOCX/XLSX/PPTX text). Load this skill only when you are creating or revising an Office file.

- python-docx, python-pptx, and openpyxl cannot open legacy `.doc`, `.ppt`, or `.xls` files. If conversion is required and no local tool can do it, report that limitation instead of inventing a converter.
- Word: change text inside runs. Assigning `paragraph.text` drops the paragraph's run formatting. Chinese, Japanese, and Korean text needs a `w:eastAsia` font in addition to `run.font.name`.
- Excel: openpyxl writes formulas without calculated values; a written formula is not a computed result. Writing a pandas DataFrame (or replacing a whole workbook) over an existing file can drop its other sheets, formulas, and formatting.
- PowerPoint: python-pptx cannot measure whether text fits its box or overlaps. Do not claim visual verification unless you actually rendered the changed slides. This environment has no slide renderer, so do not claim overflow or overlap checks are complete.
- When the task names an existing deliverable, edit it in place at its own path and `present` that path. Do not create a copy or a renamed version.

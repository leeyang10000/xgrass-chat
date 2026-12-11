"""Extract page text and an outline for knowledge-base indexing.

Invoked as ``python kb_extract.py <path>`` by ``index_document``. The JSON
result is ``{"pages": [text, ...], "outline": [{"title", "page", "children"}]}``.
The packages come from the app-managed venv; this script never installs
anything.
"""

import json
import os
import sys


def pdf(path):
    from pypdf import PdfReader

    reader = PdfReader(path)
    pages = []
    for page in reader.pages:
        try:
            pages.append(page.extract_text() or "")
        except Exception:
            pages.append("")

    def page_of(destination):
        try:
            return int(reader.get_destination_page_number(destination)) + 1
        except Exception:
            return None

    def walk(items, depth=0):
        nodes = []
        if depth > 32:
            return nodes
        for item in items or []:
            if isinstance(item, list):
                if nodes:
                    nodes[-1]["children"].extend(walk(item, depth + 1))
                else:
                    nodes.extend(walk(item, depth + 1))
                continue
            title = getattr(item, "title", None) or ""
            nodes.append({
                "title": str(title).strip(),
                "page": page_of(item),
                "children": [],
            })
        return nodes

    try:
        outline = walk(reader.outline)
    except Exception:
        outline = []
    return {"pages": pages, "outline": outline}


def docx(path):
    import docx

    document = docx.Document(path)
    pages = []
    for paragraph in document.paragraphs:
        text = paragraph.text.strip()
        if text:
            pages.append(text)
    for table in document.tables:
        rows = []
        for row in table.rows:
            values = [cell.text.strip() for cell in row.cells]
            if any(values):
                rows.append("\t".join(values))
        if rows:
            pages.append("\n".join(rows))
    return {"pages": pages, "outline": []}


def pptx(path):
    from pptx import Presentation

    presentation = Presentation(path)
    pages = []
    for index, slide in enumerate(presentation.slides, 1):
        parts = []
        for shape in slide.shapes:
            text = getattr(shape, "text", "")
            if text and text.strip():
                parts.append(text.strip())
        if not parts:
            parts.append("Slide %d" % index)
        pages.append("\n".join(parts))
    return {"pages": pages, "outline": []}


HANDLERS = {".pdf": pdf, ".docx": docx, ".pptx": pptx}


def main():
    if len(sys.argv) != 2:
        sys.stderr.write("usage: kb_extract.py <path>\n")
        return 2
    path = sys.argv[1]
    extension = os.path.splitext(path)[1].lower()
    handler = HANDLERS.get(extension)
    if handler is None:
        sys.stderr.write("unsupported document extension: %s\n" % extension)
        return 2
    try:
        result = handler(path)
    except Exception as error:  # noqa: BLE001 - report any extractor failure
        sys.stderr.write("%s: %s\n" % (type(error).__name__, error))
        return 1
    json.dump(result, sys.stdout, ensure_ascii=False)
    return 0


if __name__ == "__main__":
    sys.exit(main())

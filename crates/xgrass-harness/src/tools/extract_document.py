"""Extract readable text from a PDF, DOCX, XLSX or PPTX file.

Invoked as ``python extract_document.py <path>`` by the ``read`` tool. The
packages come from the app-managed venv (pypdf, python-docx, openpyxl,
python-pptx); this script never installs anything.
"""

import os
import sys


def pdf(path):
    from pypdf import PdfReader

    reader = PdfReader(path)
    pages = []
    for page in reader.pages:
        pages.append(page.extract_text() or "")
    return "\n\n".join(pages)


def docx(path):
    import docx

    document = docx.Document(path)
    parts = [paragraph.text for paragraph in document.paragraphs]
    for table in document.tables:
        for row in table.rows:
            parts.append("\t".join(cell.text for cell in row.cells))
    return "\n".join(parts)


def xlsx(path):
    from openpyxl import load_workbook

    workbook = load_workbook(path, read_only=True, data_only=True)
    try:
        parts = []
        for sheet in workbook.worksheets:
            parts.append("# Sheet: " + sheet.title)
            for row in sheet.iter_rows(values_only=True):
                values = [str(value) for value in row if value is not None]
                if values:
                    parts.append("\t".join(values))
        return "\n".join(parts)
    finally:
        workbook.close()


def pptx(path):
    from pptx import Presentation

    presentation = Presentation(path)
    parts = []
    for index, slide in enumerate(presentation.slides, 1):
        parts.append("# Slide %d" % index)
        for shape in slide.shapes:
            text = getattr(shape, "text", "")
            if text:
                parts.append(text)
    return "\n".join(parts)


HANDLERS = {".pdf": pdf, ".docx": docx, ".xlsx": xlsx, ".pptx": pptx}


def main():
    if len(sys.argv) != 2:
        sys.stderr.write("usage: extract_document.py <path>\n")
        return 2
    path = sys.argv[1]
    extension = os.path.splitext(path)[1].lower()
    handler = HANDLERS.get(extension)
    if handler is None:
        sys.stderr.write("unsupported document extension: %s\n" % extension)
        return 2
    try:
        sys.stdout.write(handler(path))
    except Exception as error:  # noqa: BLE001 - report any extractor failure
        sys.stderr.write("%s: %s\n" % (type(error).__name__, error))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

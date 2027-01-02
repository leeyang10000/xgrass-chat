import { useEffect, useState } from "react";
import { useLocale } from "../../lib/locale";
import { PreviewSkeleton } from "../../lib/skeleton";

/** Row/column caps keep a huge workbook inside one responsive preview. */
const MAX_ROWS = 200;
const MAX_COLUMNS = 80;

interface CellLike {
  text?: unknown;
  value?: unknown;
}

interface WorksheetLike {
  name?: string;
  rowCount?: number;
  columnCount?: number;
  getRow: (index: number) => { getCell: (index: number) => CellLike } | undefined;
}

interface WorkbookLike {
  xlsx: { load: (data: ArrayBuffer) => Promise<unknown> };
  worksheets: WorksheetLike[];
}

interface ExcelModule {
  Workbook: new () => WorkbookLike;
  default?: ExcelModule;
}

interface SheetView {
  name: string;
  rows: string[][];
}

function nestedText(value: unknown): string {
  if (value === null || value === undefined) return "";
  if (value instanceof Date) return value.toLocaleString();
  if (typeof value !== "object") return String(value);
  const record = value as Record<string, unknown>;
  if (Array.isArray(record.richText)) {
    return record.richText
      .map((run) =>
        run && typeof run === "object"
          ? String((run as { text?: unknown }).text ?? "")
          : "",
      )
      .join("");
  }
  if ("result" in record) return nestedText(record.result);
  if ("text" in record) return String(record.text ?? "");
  if ("error" in record) return String(record.error ?? "");
  return "";
}

function cellText(cell: CellLike): string {
  if (typeof cell.text === "string" && cell.text.length > 0) return cell.text;
  return nestedText(cell.value);
}

function sheetView(sheet: WorksheetLike, index: number): SheetView {
  const rowCount = Math.min(
    Math.max(0, Math.floor(sheet.rowCount ?? 0)),
    MAX_ROWS,
  );
  const columnCount = Math.min(
    Math.max(0, Math.floor(sheet.columnCount ?? 0)),
    MAX_COLUMNS,
  );
  const rows: string[][] = [];
  for (let rowIndex = 1; rowIndex <= rowCount; rowIndex += 1) {
    const row = sheet.getRow(rowIndex);
    if (!row) continue;
    const cells: string[] = [];
    for (let columnIndex = 1; columnIndex <= columnCount; columnIndex += 1) {
      cells.push(cellText(row.getCell(columnIndex)));
    }
    // Drop trailing blanks so sparse sheets do not render a wall of empties.
    while (cells.length > 0 && cells[cells.length - 1] === "") cells.pop();
    rows.push(cells);
  }
  return { name: sheet.name?.trim() || `Sheet ${index + 1}`, rows };
}

/** XLSX workbooks via ExcelJS, one table per sheet with a tab switcher. */
export function SpreadsheetPreview({ bytes }: { bytes: ArrayBuffer }) {
  const { t } = useLocale();
  const [sheets, setSheets] = useState<SheetView[]>([]);
  const [active, setActive] = useState(0);
  const [error, setError] = useState("");

  useEffect(() => {
    let cancelled = false;
    setSheets([]);
    setActive(0);
    setError("");
    void (async () => {
      try {
        const module = (await import("exceljs")) as unknown as ExcelModule;
        const Excel = module.default ?? module;
        const workbook = new Excel.Workbook();
        await workbook.xlsx.load(bytes);
        const next = workbook.worksheets.map(sheetView);
        if (!cancelled) setSheets(next);
      } catch (reason) {
        if (!cancelled) setError((reason as Error)?.message || String(reason));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [bytes]);

  if (error) return <div className="attachment-preview-note">{error}</div>;
  if (sheets.length === 0) {
    return <PreviewSkeleton label={t("attachment.loading")} />;
  }
  const sheet = sheets[Math.min(active, sheets.length - 1)];
  return (
    <div className="attachment-preview-sheet">
      {sheets.length > 1 ? (
        <div className="attachment-preview-sheet-tabs" role="tablist">
          {sheets.map((entry, index) => (
            <button
              key={`${entry.name}-${index}`}
              type="button"
              role="tab"
              aria-selected={index === active}
              className={`attachment-preview-sheet-tab${index === active ? " is-active" : ""}`}
              onClick={() => setActive(index)}
            >
              {entry.name}
            </button>
          ))}
        </div>
      ) : null}
      <div className="attachment-preview-sheet-scroll">
        <table className="attachment-preview-sheet-table">
          <tbody>
            {sheet.rows.map((row, rowIndex) => (
              <tr key={rowIndex}>
                {row.map((cell, columnIndex) => (
                  <td key={columnIndex}>{cell}</td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {sheet.rows.length >= MAX_ROWS ? (
        <div className="attachment-preview-sheet-note">
          {t("attachment.sheetCapped", { rows: MAX_ROWS })}
        </div>
      ) : null}
    </div>
  );
}

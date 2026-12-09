import { useState } from "react";
import { ChevronDown, ChevronUp, FileText } from "lucide-react";
import type { PresentedFile } from "../types";
import { useLocale } from "../lib/locale";
import { fileBasename, presentedTypeLabel } from "../present";
import { FilePreview } from "./FilePreview";

/** DSH collapses a turn's delivery list past this many files. */
const COLLAPSED_PRESENTED_COUNT = 4;

/** Drop a trailing parenthetical note; the card itself supplies the type. */
function cardDescription(description: string | undefined, fallback: string): string {
  const trimmed = description
    ?.replace(/\s*(?:\([^()]*\)|（[^（）]*）)\s*$/u, "")
    .trim();
  return trimmed ? trimmed : fallback;
}

/**
 * The turn-tail file cards for `present`. One file spans the reply column;
 * several form a two-column grid on wide screens. A card opens the existing
 * preview overlay instead of a bespoke viewer.
 */
export function PresentedFiles({ files }: { files: PresentedFile[] }) {
  const { t } = useLocale();
  const [openPath, setOpenPath] = useState<string | null>(null);
  const [expanded, setExpanded] = useState(false);
  const collapsible = files.length > COLLAPSED_PRESENTED_COUNT;
  const visible =
    collapsible && !expanded ? files.slice(0, COLLAPSED_PRESENTED_COUNT) : files;

  return (
    <>
      <div className="presented-files">
        <div
          className="presented-files-grid"
          data-single={files.length === 1 || undefined}
        >
          {visible.map((file, index) => {
            const name = fileBasename(file.path);
            const meta = cardDescription(
              file.description,
              presentedTypeLabel(name, t("common.file")),
            );
            return (
              <button
                key={`${file.path}-${index}`}
                type="button"
                className="plan-file-card presented-file-card"
                title={file.path}
                onClick={() => setOpenPath(file.path)}
              >
                <span className="plan-file-icon" aria-hidden="true">
                  <FileText size={20} strokeWidth={1.7} />
                </span>
                <span className="plan-file-body">
                  <span className="plan-file-title">{name}</span>
                  <span className="plan-file-meta">{meta}</span>
                </span>
                <span className="plan-file-open">{t("plan.open")}</span>
              </button>
            );
          })}
        </div>
        {collapsible ? (
          <button
            type="button"
            className="presented-files-toggle"
            aria-expanded={expanded}
            onClick={() => setExpanded((value) => !value)}
          >
            <span>
              {expanded
                ? t("presented.collapse")
                : t("presented.all", { count: files.length })}
            </span>
            {expanded ? (
              <ChevronUp size={14} strokeWidth={1.8} aria-hidden="true" />
            ) : (
              <ChevronDown size={14} strokeWidth={1.8} aria-hidden="true" />
            )}
          </button>
        ) : null}
      </div>
      {openPath ? (
        <FilePreview
          name={fileBasename(openPath)}
          path={openPath}
          onClose={() => setOpenPath(null)}
        />
      ) : null}
    </>
  );
}

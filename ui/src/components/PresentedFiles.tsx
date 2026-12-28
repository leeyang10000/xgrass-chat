import { useState } from "react";
import { ChevronDown, ChevronUp, FileText } from "lucide-react";
import type { PresentedFile } from "../types";
import type { TaskMentionRef } from "../lib/taskMentions";
import { useLocale } from "../lib/locale";
import { fileBasename, presentedTypeLabel } from "../present";
import { FilePreview } from "./FilePreview";
import { TaskMention } from "./TaskMention";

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
function mentionForFile(
  file: PresentedFile,
  tasks: readonly TaskMentionRef[],
): TaskMentionRef | undefined {
  if (file.taskId == null) return undefined;
  return (
    tasks.find((task) => task.taskId === file.taskId) ?? {
      taskId: file.taskId,
      subAgentName: "",
      task: "",
      status: "",
      subAgentId: 0,
    }
  );
}

export function PresentedFiles({
  files,
  tasks = [],
}: {
  files: PresentedFile[];
  tasks?: readonly TaskMentionRef[];
}) {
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
            const task = mentionForFile(file, tasks);
            const openFile = () => setOpenPath(file.path);
            return (
              <div
                key={`${file.path}-${index}`}
                className="plan-file-card presented-file-card"
                data-has-task={task ? true : undefined}
                onClick={openFile}
              >
                <span className="plan-file-icon" aria-hidden="true">
                  <FileText size={20} strokeWidth={1.7} />
                </span>
                <span className="plan-file-body">
                  <span className="plan-file-title">{name}</span>
                  <span className="presented-file-meta-row">
                    {task ? (
                      <span
                        className="presented-file-task"
                        onClick={(event) => event.stopPropagation()}
                      >
                        <TaskMention task={task} quiet />
                      </span>
                    ) : null}
                    <span className="plan-file-meta">{meta}</span>
                  </span>
                </span>
                <button
                  type="button"
                  className="plan-file-open"
                  title={file.path}
                  onClick={(event) => {
                    event.stopPropagation();
                    openFile();
                  }}
                >
                  {t("plan.open")}
                </button>
              </div>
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

import { useState } from "react";
import { ChevronDown, ChevronUp, ExternalLink, FileText, FolderOpen } from "lucide-react";
import type { PresentedFile } from "../types";
import type { TaskMentionRef } from "../lib/taskMentions";
import { HarnessError } from "../harnessClient";
import { useLocale } from "../lib/locale";
import { toast } from "../lib/toast";
import {
  fileBasename,
  mergePresentedFiles,
  presentedTypeLabel,
} from "../present";
import { transport } from "../transport";
import { useOpenPreview } from "../lib/previewPaneContext";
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
 * The turn-tail file cards for `present`. Each file is its own row in the
 * reply column. Clicking the card opens a right-pane preview tab; the
 * folder control reveals the file in the OS file manager.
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
  files: rawFiles,
  tasks = [],
}: {
  files: PresentedFile[];
  tasks?: readonly TaskMentionRef[];
}) {
  const { t } = useLocale();
  const openPane = useOpenPreview();
  const [openPath, setOpenPath] = useState<string | null>(null);
  const [expanded, setExpanded] = useState(false);
  const files = mergePresentedFiles(rawFiles, []);
  const collapsible = files.length > COLLAPSED_PRESENTED_COUNT;
  const visible =
    collapsible && !expanded ? files.slice(0, COLLAPSED_PRESENTED_COUNT) : files;
  const canReveal = transport.capabilities().revealLocalPath;

  return (
    <>
      <div className="presented-files">
        <div className="presented-files-grid">
          {visible.map((file, index) => {
            const name = fileBasename(file.path);
            const meta = cardDescription(
              file.description,
              presentedTypeLabel(name, t("common.file")),
            );
            const task = mentionForFile(file, tasks);
            const openPreview = () => {
              if (openPane) {
                openPane({ name, path: file.path });
                return;
              }
              setOpenPath(file.path);
            };
            const openTab = () => {
              void transport.openInNewTab({ path: file.path, name }).catch((error: unknown) => {
                const blocked =
                  error instanceof HarnessError && error.code === "popup_blocked";
                toast.error(
                  blocked
                    ? t("attachment.popupBlocked")
                    : error instanceof Error
                      ? error.message
                      : t("attachment.unreadable"),
                );
              });
            };
            return (
              <div
                key={`${file.path}-${index}`}
                className="plan-file-card presented-file-card"
                data-has-task={task ? true : undefined}
                title={file.path}
                role="button"
                tabIndex={0}
                aria-label={t("presented.preview", { name })}
                onClick={(event) => {
                  if (event.metaKey || event.ctrlKey) {
                    event.preventDefault();
                    openTab();
                    return;
                  }
                  openPreview();
                }}
                onAuxClick={(event) => {
                  if (event.button === 1) {
                    event.preventDefault();
                    openTab();
                  }
                }}
                onKeyDown={(event) => {
                  if (event.key === "Enter" || event.key === " ") {
                    event.preventDefault();
                    if (event.metaKey || event.ctrlKey) openTab();
                    else openPreview();
                  }
                }}
              >
                <span className="presented-file-main">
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
                </span>
                <span className="presented-file-actions">
                  <button
                    type="button"
                    className="presented-file-reveal"
                    title={
                      transport.capabilities().openExternalUrl
                        ? t("attachment.openExternal")
                        : t("presented.openTab")
                    }
                    aria-label={
                      transport.capabilities().openExternalUrl
                        ? t("attachment.openExternal")
                        : t("presented.openTab")
                    }
                    onClick={(event) => {
                      event.stopPropagation();
                      openTab();
                    }}
                  >
                    <ExternalLink size={15} strokeWidth={1.8} aria-hidden="true" />
                  </button>
                  {canReveal ? (
                    <button
                      type="button"
                      className="presented-file-reveal"
                      title={t("presented.reveal")}
                      aria-label={t("presented.reveal")}
                      onClick={(event) => {
                        event.stopPropagation();
                        void transport.revealPath(file.path).catch(() => {});
                      }}
                    >
                      <FolderOpen size={15} strokeWidth={1.8} aria-hidden="true" />
                    </button>
                  ) : null}
                </span>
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

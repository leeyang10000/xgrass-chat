import { createContext, useContext, type ReactNode } from "react";
import type { TaskMentionRef } from "../lib/taskMentions";
import { useLocale } from "../lib/locale";
import css from "./TaskMention.module.css";

const OpenTaskMention = createContext<(task: TaskMentionRef) => void>(() => {});

export function useOpenTaskMention() {
  return useContext(OpenTaskMention);
}

export function TaskMentionScope({
  onOpen,
  children,
}: {
  onOpen: (task: TaskMentionRef) => void;
  children: ReactNode;
}) {
  return <OpenTaskMention.Provider value={onOpen}>{children}</OpenTaskMention.Provider>;
}

/** Inline highlighted task ref in the main-agent reply; click opens the overlay. */
export function TaskMention({
  task,
  quiet,
}: {
  task: TaskMentionRef;
  /** File-card source mark: slight wash, not the reply chip. */
  quiet?: boolean;
}) {
  const { t } = useLocale();
  const onOpen = useContext(OpenTaskMention);
  const label = task.subAgentName
    ? t("task.mention", { id: task.taskId, name: task.subAgentName })
    : t("task.mentionId", { id: task.taskId });
  return (
    <button
      type="button"
      className={quiet ? css.quiet : css.mention}
      title={task.task || label}
      aria-label={t("task.mentionOpen", { label })}
      onClick={() => onOpen(task)}
    >
      {label}
    </button>
  );
}

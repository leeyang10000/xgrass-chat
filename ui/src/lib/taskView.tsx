import { createContext, useContext, useMemo, type ReactNode } from "react";
import type { TaskPreviewHint } from "./taskPreview";

export type TaskViewHint = TaskPreviewHint;

export type TaskViewOpen = {
  taskId: number;
  hint?: TaskViewHint;
};

type TaskViewApi = {
  active: TaskViewOpen | null;
  openTask: (taskId: number, hint?: TaskViewHint) => void;
  closeTask: () => void;
};

const TaskViewContext = createContext<TaskViewApi>({
  active: null,
  openTask: () => {},
  closeTask: () => {},
});

/** Host-level task conversation: sidebar, cards, and mentions share one pane. */
export function TaskViewProvider({
  active,
  onOpen,
  onClose,
  children,
}: {
  active: TaskViewOpen | null;
  onOpen: (taskId: number, hint?: TaskViewHint) => void;
  onClose: () => void;
  children: ReactNode;
}) {
  const value = useMemo(
    () => ({ active, openTask: onOpen, closeTask: onClose }),
    [active, onOpen, onClose],
  );
  return <TaskViewContext.Provider value={value}>{children}</TaskViewContext.Provider>;
}

export function useTaskView() {
  return useContext(TaskViewContext);
}

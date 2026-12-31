import { type ReactNode } from "react";
import { useTaskView } from "../lib/taskView";
import { TaskMentionScope } from "./TaskMention";

/** Routes markdown task chips into the host chat pane. */
export function TaskMentionHost({ children }: { children: ReactNode }) {
  const { openTask } = useTaskView();
  return (
    <TaskMentionScope
      onOpen={(preview) =>
        openTask(preview.taskId, {
          task: preview.task,
          title: preview.title,
          status: preview.status,
          subAgentId: preview.subAgentId,
          subAgentName: preview.subAgentName,
          classId: preview.classId,
          className: preview.className,
          sessionId: preview.sessionId,
        })
      }
    >
      {children}
    </TaskMentionScope>
  );
}

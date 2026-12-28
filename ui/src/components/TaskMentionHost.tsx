import { useState, type ReactNode } from "react";
import type { TaskMentionRef } from "../lib/taskMentions";
import { TaskMentionScope } from "./TaskMention";
import { TaskPreview } from "./TaskPreview";

/** Owns the task overlay so markdown chips can open it without a render cycle. */
export function TaskMentionHost({ children }: { children: ReactNode }) {
  const [preview, setPreview] = useState<TaskMentionRef | null>(null);
  return (
    <TaskMentionScope onOpen={setPreview}>
      {children}
      {preview ? (
        <TaskPreview
          key={preview.taskId}
          taskId={preview.taskId}
          hint={{
            task: preview.task,
            status: preview.status,
            subAgentId: preview.subAgentId,
            subAgentName: preview.subAgentName,
            classId: preview.classId,
            className: preview.className,
            sessionId: preview.sessionId,
          }}
          onClose={() => setPreview(null)}
        />
      ) : null}
    </TaskMentionScope>
  );
}

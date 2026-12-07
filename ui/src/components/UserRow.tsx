import { Paperclip } from "lucide-react";
import type { ReminderEntry, UserEntry } from "../types";
import { formatTime } from "../format";
import { Icon } from "../icons";
import { copyText } from "../clipboard";
import { ScheduleCard } from "./ScheduleCard";

export function UserRow({
  entry,
  toast,
}: {
  entry: UserEntry;
  toast: (message: string) => void;
}) {
  const attachments = entry.attachments || [];
  return (
    <div className="user-row">
      <div className="user-stack">
        {attachments.length > 0 ? (
          <div className="user-attachments">
            {attachments.map((attachment, index) => (
              <span
                className="user-attachment"
                key={`${attachment.name}-${index}`}
                title={attachment.path || attachment.name}
              >
                <Paperclip size={12} strokeWidth={1.75} aria-hidden="true" />
                <span>{attachment.name}</span>
              </span>
            ))}
          </div>
        ) : null}
        {entry.text.trim() ? <div className="user-bubble">{entry.text}</div> : null}
        <div className="user-meta">
          <span className="user-meta-time">{formatTime(entry.timestamp)}</span>
          {entry.queued ? <span className="user-queued">已排队</span> : null}
          {entry.text.trim() ? (
            <button
              type="button"
              className="action-button"
              onClick={() => void copyText(entry.text, toast)}
            >
              <Icon name="copy" size={13} />
              <span>复制</span>
            </button>
          ) : null}
        </div>
      </div>
    </div>
  );
}

export function ReminderRow({ entry }: { entry: ReminderEntry }) {
  return (
    <div className="reminder-row">
      <ScheduleCard
        schedule={entry.schedule}
        tone="reminder"
        occurrenceAt={entry.occurrenceAt}
      />
    </div>
  );
}

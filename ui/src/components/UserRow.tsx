import { FileCode2, FileImage, FileText } from "lucide-react";
import type { ReminderEntry, UserEntry } from "../types";
import { formatTime } from "../format";
import { Icon } from "../icons";
import { copyText } from "../clipboard";
import { ScheduleCard } from "./ScheduleCard";

const IMAGE_EXTENSIONS = new Set(["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "avif"]);
const CODE_EXTENSIONS = new Set([
  "ts", "tsx", "js", "jsx", "rs", "py", "go", "java", "c", "cc", "cpp", "h", "hpp",
  "cs", "rb", "php", "swift", "kt", "sh", "ps1", "css", "scss", "html", "json",
  "toml", "yaml", "yml", "md",
]);

function extensionOf(name: string): string {
  const index = name.lastIndexOf(".");
  if (index <= 0 || index === name.length - 1) return "";
  return name.slice(index + 1).toLowerCase();
}

function AttachmentIcon({ name }: { name: string }) {
  const extension = extensionOf(name);
  if (IMAGE_EXTENSIONS.has(extension)) return <FileImage size={22} strokeWidth={1.6} />;
  if (CODE_EXTENSIONS.has(extension)) return <FileCode2 size={22} strokeWidth={1.6} />;
  return <FileText size={22} strokeWidth={1.6} />;
}

export function UserRow({
  entry,
  latest,
}: {
  entry: UserEntry;
  latest?: boolean;
}) {
  const attachments = entry.attachments || [];
  return (
    <div className="user-row">
      <div className="user-stack">
        {attachments.length > 0 ? (
          <div className="user-attachments">
            {attachments.map((attachment, index) => {
              const key = `${attachment.name}-${index}`;
              if (attachment.previewUrl) {
                return (
                  <span className="user-image" key={key} title={attachment.name}>
                    <img src={attachment.previewUrl} alt={attachment.name} />
                  </span>
                );
              }
              const extension = extensionOf(attachment.name);
              return (
                <span
                  className="user-file"
                  key={key}
                  title={attachment.path || attachment.name}
                >
                  <span className="user-file-icon">
                    <AttachmentIcon name={attachment.name} />
                  </span>
                  <span className="user-file-body">
                    <span className="user-file-name">{attachment.name}</span>
                    <span className="user-file-meta">
                      {extension ? extension.toUpperCase() : "文件"}
                    </span>
                  </span>
                </span>
              );
            })}
          </div>
        ) : null}
        {entry.text.trim() ? <div className="user-bubble">{entry.text}</div> : null}
        <div className={`user-meta ${latest ? "is-latest" : ""}`}>
          <span className="user-meta-time">{formatTime(entry.timestamp)}</span>
          {entry.queued ? <span className="user-queued">已排队</span> : null}
          {entry.text.trim() ? (
            <button
              type="button"
              className="action-button action-icon"
              aria-label="复制"
              title="复制"
              onClick={() => void copyText(entry.text)}
            >
              <Icon name="copy" size={16} />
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

import { useState } from "react";
import { FileCode2, FileImage, FileText } from "lucide-react";
import type { AttachmentRef, ReminderEntry, UserEntry } from "../types";
import { formatTime } from "../format";
import { Icon } from "../icons";
import { useClipboardCopy } from "../lib/useClipboardCopy";
import { useLocale } from "../lib/locale";
import { transport } from "../transport";
import { ImageLightbox } from "./ImageLightbox";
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

/**
 * One transcript attachment. Images resolve a preview URL from the live blob
 * or, after a reload, from the historical path; a load failure falls back to
 * the file card so a stale path never leaves an empty thumb.
 */
function AttachmentTile({
  attachment,
  onPreview,
}: {
  attachment: AttachmentRef;
  onPreview: (src: string, alt: string) => void;
}) {
  const { t } = useLocale();
  const [failed, setFailed] = useState(false);
  const extension = extensionOf(attachment.name);
  const src =
    attachment.previewUrl ||
    (attachment.path ? transport.attachmentSrc(attachment.path) : "");
  if (IMAGE_EXTENSIONS.has(extension) && src && !failed) {
    return (
      <button
        type="button"
        className="user-image"
        title={attachment.name}
        onClick={() => onPreview(src, attachment.name)}
      >
        <img src={src} alt={attachment.name} onError={() => setFailed(true)} />
      </button>
    );
  }
  return (
    <span className="user-file" title={attachment.path || attachment.name}>
      <span className="user-file-icon">
        <AttachmentIcon name={attachment.name} />
      </span>
      <span className="user-file-body">
        <span className="user-file-name">{attachment.name}</span>
        <span className="user-file-meta">
          {extension ? extension.toUpperCase() : t("common.file")}
        </span>
      </span>
    </span>
  );
}

export function UserRow({
  entry,
  latest,
}: {
  entry: UserEntry;
  latest?: boolean;
}) {
  const { t } = useLocale();
  const { copied, onCopy } = useClipboardCopy(entry.text);
  const [lightbox, setLightbox] = useState<{ src: string; alt: string } | null>(null);
  const attachments = entry.attachments || [];
  return (
    <>
    <div className="user-row">
      <div className="user-stack">
        {attachments.length > 0 ? (
          <div className="user-attachments">
            {attachments.map((attachment, index) => (
              <AttachmentTile
                key={`${attachment.name}-${index}`}
                attachment={attachment}
                onPreview={(src, alt) => setLightbox({ src, alt })}
              />
            ))}
          </div>
        ) : null}
        {entry.text.trim() ? <div className="user-bubble">{entry.text}</div> : null}
        <div className={`user-meta ${latest ? "is-latest" : ""}`}>
          <span className="user-meta-time">{formatTime(entry.timestamp)}</span>
          {entry.text.trim() ? (
            <button
              type="button"
              className="action-button action-icon"
              aria-label={copied ? t("common.copied") : t("common.copy")}
              title={copied ? t("common.copied") : t("common.copy")}
              onClick={onCopy}
            >
              <Icon name={copied ? "check" : "copy"} size={16} />
            </button>
          ) : null}
        </div>
      </div>
    </div>
    {lightbox ? (
      <ImageLightbox
        src={lightbox.src}
        alt={lightbox.alt}
        onClose={() => setLightbox(null)}
      />
    ) : null}
    </>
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

import { useState } from "react";
import { FileCode2, FileImage, FileText, ListTodo } from "lucide-react";
import type { AttachmentRef, CompactEntry, ReminderEntry, UserEntry } from "../types";
import { TimestampToggle } from "./TimestampToggle";
import { Chevron, Icon } from "../icons";
import { useClipboardCopy } from "../lib/useClipboardCopy";
import { useLocale } from "../lib/locale";
import { transport } from "../transport";
import { useAttachmentUrl } from "../lib/useAttachmentUrl";
import { extensionOf, hasImageExtension, isStreamMediaName } from "../preview";
import { useOpenPreview } from "../lib/previewPaneContext";
import { FilePreview, formatBytes } from "./FilePreview";
import { Markdown } from "./Markdown";
import { QuotePreview } from "./QuotePreview";
import { ScheduleCard } from "./ScheduleCard";
import { parseQuotedMessage } from "../quotes";

const CODE_EXTENSIONS = new Set([
  "ts", "tsx", "js", "jsx", "rs", "py", "go", "java", "c", "cc", "cpp", "h", "hpp",
  "cs", "rb", "php", "swift", "kt", "sh", "ps1", "css", "scss", "html", "json",
  "toml", "yaml", "yml", "md",
]);

function AttachmentIcon({ name }: { name: string }) {
  if (hasImageExtension(name)) return <FileImage size={22} strokeWidth={1.6} />;
  if (CODE_EXTENSIONS.has(extensionOf(name))) return <FileCode2 size={22} strokeWidth={1.6} />;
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
  onPreviewFile,
}: {
  attachment: AttachmentRef;
  onPreview: (src: string, alt: string) => void;
  onPreviewFile: (src: string) => void;
}) {
  const { t } = useLocale();
  const [failed, setFailed] = useState(false);
  const extension = extensionOf(attachment.name);
  const resolved = useAttachmentUrl(
    hasImageExtension(attachment.name) ? attachment.path : undefined,
  );
  const src = attachment.previewUrl || resolved;
  if (hasImageExtension(attachment.name) && src && !failed) {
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
    <button
      type="button"
      className="user-file"
      title={attachment.path || attachment.name}
      aria-label={t("attachment.previewName", { name: attachment.name })}
      onClick={() => onPreviewFile(src)}
    >
      <span className="user-file-icon">
        <AttachmentIcon name={attachment.name} />
      </span>
      <span className="user-file-body">
        <span className="user-file-name">{attachment.name}</span>
        <span className="user-file-meta">
          {extension ? extension.toUpperCase() : t("common.file")}
          {attachment.size ? ` · ${formatBytes(attachment.size)}` : ""}
        </span>
      </span>
    </button>
  );
}

export function UserRow({
  entry,
  latest,
  history,
}: {
  entry: UserEntry;
  latest?: boolean;
  history?: boolean;
}) {
  const { t } = useLocale();
  const { copied, onCopy } = useClipboardCopy(entry.text);
  const openPane = useOpenPreview();
  const [filePreview, setFilePreview] = useState<{
    attachment: AttachmentRef;
    src: string;
  } | null>(null);
  const attachments = entry.attachments || [];
  const quoted = parseQuotedMessage(entry.text);
  return (
    <>
    <div
      className="user-row"
      data-entry-id={entry.id}
      data-history={history || undefined}
    >
      <div className="user-stack">
        {attachments.length > 0 ? (
          <div className="user-attachments">
            {attachments.map((attachment, index) => (
              <AttachmentTile
                key={`${attachment.name}-${index}`}
                attachment={attachment}
                onPreview={(src, alt) => {
                  if (openPane) {
                    openPane({
                      name: alt || attachment.name,
                      src: isStreamMediaName(attachment.name) ? undefined : src,
                      path: attachment.path,
                      size: attachment.size,
                    });
                    return;
                  }
                  setFilePreview({ attachment, src });
                }}
                onPreviewFile={(src) => {
                  if (openPane) {
                    openPane({
                      name: attachment.name,
                      src: isStreamMediaName(attachment.name) ? undefined : src,
                      path: attachment.path,
                      size: attachment.size,
                    });
                    return;
                  }
                  setFilePreview({ attachment, src });
                }}
              />
            ))}
          </div>
        ) : null}
        {entry.text.trim() || entry.plan ? (
          <div
            className={`user-bubble${entry.plan ? " user-bubble-plan" : ""}${
              quoted.quotes.length > 0 ? " user-bubble-quoted" : ""
            }`}
          >
            {entry.plan ? (
              <span className="composer-chip composer-chip-plan user-plan-chip">
                <ListTodo size={12} strokeWidth={1.9} aria-hidden="true" />
                <span className="composer-chip-name">{t("plan.modeChip")}</span>
              </span>
            ) : null}
            {quoted.quotes.map((quote, index) => (
              <QuotePreview key={`quote-${index}`} text={quote} />
            ))}
            {quoted.body.trim() ? (
              <span className="user-bubble-text" data-text-interaction-source="">
                {quoted.body}
              </span>
            ) : null}
          </div>
        ) : null}
        <div className={`user-meta ${latest ? "is-latest" : ""}`}>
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
          <TimestampToggle value={entry.timestamp} className="action-time user-meta-time" />
        </div>
      </div>
    </div>
    {filePreview ? (
      <FilePreview
        name={filePreview.attachment.name}
        size={filePreview.attachment.size}
        src={
          isStreamMediaName(filePreview.attachment.name)
            ? undefined
            : filePreview.src || undefined
        }
        path={filePreview.attachment.path}
        onClose={() => setFilePreview(null)}
      />
    ) : null}
    </>
  );
}

function CompactLabel({
  label,
  live,
  chevron,
}: {
  label: string;
  live?: boolean;
  chevron?: boolean;
}) {
  const { t } = useLocale();
  return (
    <>
      <Icon name="context" size={14} />
      <span>{label}</span>
      {live ? <span className="compact-live">{t("process.live.compact")}</span> : null}
      {chevron ? <Chevron className="compact-chevron" /> : null}
    </>
  );
}

/** One folded checkpoint row; the summary body stays behind the disclosure. */
export function CompactRow({ entry }: { entry: CompactEntry }) {
  const { t } = useLocale();
  if (entry.error) {
    return (
      <div className="compact-row compact-error">
        <span className="compact-error-text">
          <Icon name="context" size={14} />
          <span>{entry.error}</span>
        </span>
      </div>
    );
  }
  const label =
    entry.count > 0
      ? t("history.compacted", { count: entry.count })
      : entry.live
        ? t("composer.compactSubmitted")
        : t("history.compactedEmpty");
  const body = entry.summary.trim();
  if (!body) {
    return (
      <div className="compact-row">
        <div className="compact-label">
          <CompactLabel label={label} live={entry.live} />
        </div>
      </div>
    );
  }
  return (
    <div className="compact-row">
      <details>
        <summary>
          <CompactLabel label={label} live={entry.live} chevron />
        </summary>
        <div className="compact-summary">
          <Markdown text={body} />
        </div>
      </details>
    </div>
  );
}

export function ReminderRow({
  entry,
  history,
}: {
  entry: ReminderEntry;
  history?: boolean;
}) {
  return (
    <div className="reminder-row" data-history={history || undefined}>
      <ScheduleCard
        schedule={entry.schedule}
        tone="reminder"
        occurrenceAt={entry.occurrenceAt}
      />
    </div>
  );
}

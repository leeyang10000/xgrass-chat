import { useEffect, useRef, useState } from "react";
import {
  ArrowUp,
  Check,
  ChevronDown,
  ListChecks,
  Paperclip,
  SquarePen,
  Trash2,
  X,
} from "lucide-react";
import { useLocale } from "../lib/locale";
import type { WorkspaceMention } from "../types";

export interface QueuedMessage {
  id: string;
  text: string;
  files: File[];
  mentions: WorkspaceMention[];
  /** Composed with the `/计划` chip. */
  plan?: boolean;
  createdAt: number;
}

/**
 * The composer's follow-up queue: one collapsible list of messages waiting for
 * the live turn to finish. Rows can be edited in place, removed, or moved up.
 */
export function QueuePanel({
  messages,
  onEdit,
  onRemove,
  onSend,
}: {
  messages: QueuedMessage[];
  onEdit: (id: string, text: string) => void;
  onRemove: (id: string) => void;
  onSend: (id: string) => void;
}) {
  const { t } = useLocale();
  const [open, setOpen] = useState(true);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!editingId) return;
    const timer = window.setTimeout(() => {
      input.current?.focus();
      input.current?.select();
    }, 0);
    return () => window.clearTimeout(timer);
  }, [editingId]);

  // A row removed elsewhere must not leave the inline editor behind.
  useEffect(() => {
    if (editingId && !messages.some((message) => message.id === editingId)) {
      setEditingId(null);
    }
  }, [editingId, messages]);

  const startEdit = (message: QueuedMessage) => {
    setEditingId(message.id);
    setDraft(message.text);
  };

  const commitEdit = () => {
    if (!editingId) return;
    onEdit(editingId, draft.trim());
    setEditingId(null);
    setDraft("");
  };

  const cancelEdit = () => {
    setEditingId(null);
    setDraft("");
  };

  return (
    <section className="queue-panel" aria-label={t("queue.title", { count: messages.length })}>
      <button
        type="button"
        className="queue-head"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        <ListChecks
          size={14}
          strokeWidth={1.75}
          aria-hidden="true"
          className="queue-head-icon"
        />
        <span className="queue-title">
          {t("queue.title", { count: messages.length })}
        </span>
        <ChevronDown
          size={14}
          strokeWidth={1.75}
          aria-hidden="true"
          className={`queue-chevron${open ? " queue-chevron-open" : ""}`}
        />
      </button>

      {open ? (
        <ol className="queue-list">
          {messages.map((message) => {
            const editing = editingId === message.id;
            return (
              <li className="queue-row" key={message.id}>
                {editing ? (
                  <input
                    ref={input}
                    className="queue-edit"
                    value={draft}
                    aria-label={t("queue.edit")}
                    autoComplete="off"
                    spellCheck={false}
                    onChange={(event) => setDraft(event.target.value)}
                    onKeyDown={(event) => {
                      if (event.key === "Enter" && !event.nativeEvent.isComposing) {
                        event.preventDefault();
                        commitEdit();
                      } else if (event.key === "Escape") {
                        event.preventDefault();
                        cancelEdit();
                      }
                    }}
                  />
                ) : (
                  <div className="queue-row-body" title={message.text || undefined}>
                    {message.text.trim() ? (
                      <span className="queue-row-text">{message.text}</span>
                    ) : null}
                    {message.files.length > 0 ? (
                      <span className="queue-row-files">
                        <Paperclip size={11} strokeWidth={1.75} aria-hidden="true" />
                        <span>{message.files.map((file) => file.name).join(", ")}</span>
                      </span>
                    ) : null}
                  </div>
                )}

                <div className="queue-row-actions">
                  {editing ? (
                    <button
                      type="button"
                      className="queue-action"
                      aria-label={t("common.save")}
                      title={t("common.save")}
                      onClick={commitEdit}
                    >
                      <Check size={13} strokeWidth={2} aria-hidden="true" />
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="queue-action"
                      aria-label={t("queue.edit")}
                      title={t("queue.edit")}
                      onClick={() => startEdit(message)}
                    >
                      <SquarePen size={13} strokeWidth={1.75} aria-hidden="true" />
                    </button>
                  )}
                  <button
                    type="button"
                    className="queue-action queue-action-delete"
                    aria-label={t("queue.delete")}
                    title={t("queue.delete")}
                    onClick={() => onRemove(message.id)}
                  >
                    <Trash2 size={13} strokeWidth={1.75} aria-hidden="true" />
                  </button>
                  {editing ? (
                    <button
                      type="button"
                      className="queue-action"
                      aria-label={t("common.cancel")}
                      title={t("common.cancel")}
                      onClick={cancelEdit}
                    >
                      <X size={13} strokeWidth={2} aria-hidden="true" />
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="queue-action queue-action-send"
                      aria-label={t("queue.send")}
                      title={t("queue.send")}
                      onClick={() => onSend(message.id)}
                    >
                      <ArrowUp size={13} strokeWidth={1.75} aria-hidden="true" />
                    </button>
                  )}
                </div>
              </li>
            );
          })}
        </ol>
      ) : null}
    </section>
  );
}

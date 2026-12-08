import { File, Folder } from "lucide-react";
import type { WorkspaceEntry } from "../../types";
import { useLocale } from "../../lib/locale";

/** The composer's `@` picker: workspace files and folders, fuzzy filtered. */
export function MentionMenu({
  items,
  activeIndex,
  onPick,
}: {
  items: WorkspaceEntry[];
  activeIndex: number;
  onPick: (entry: WorkspaceEntry) => void;
}) {
  const { t } = useLocale();
  return (
    <div
      className="slash-menu mention-menu"
      role="listbox"
      aria-label={t("composer.mentionMenu")}
    >
      <div className="slash-menu-head">{t("composer.references")}</div>
      {items.length === 0 ? (
        <div className="slash-empty">{t("composer.mentionNoMatch")}</div>
      ) : (
        items.map((entry, index) => (
          <button
            key={`${entry.kind}:${entry.path}`}
            type="button"
            role="option"
            aria-selected={index === activeIndex}
            className={`slash-item mention-item${index === activeIndex ? " slash-item-active" : ""}`}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => onPick(entry)}
          >
            <span className="mention-path">
              {entry.kind === "dir" ? (
                <Folder size={13} strokeWidth={1.75} aria-hidden="true" />
              ) : (
                <File size={13} strokeWidth={1.75} aria-hidden="true" />
              )}
              <span>
                {entry.kind === "dir" ? `${entry.path}/` : entry.path}
              </span>
            </span>
          </button>
        ))
      )}
    </div>
  );
}

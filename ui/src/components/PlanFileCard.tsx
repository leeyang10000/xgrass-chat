import { useState } from "react";
import { FileText } from "lucide-react";
import type { PlanCard } from "../types";
import { useLocale } from "../lib/locale";
import { useOpenPreview } from "../lib/previewPaneContext";
import { FilePreview } from "./FilePreview";

/**
 * One persisted `exit_plan_mode` markdown file in the transcript. The card
 * stays a compact file row; the full plan opens as a right-pane preview tab.
 */
export function PlanFileCard({
  card,
  actionLabel,
}: {
  card: PlanCard;
  /** Defaults to "打开"; the review card asks for "查看全文". */
  actionLabel?: string;
}) {
  const { t } = useLocale();
  const openPane = useOpenPreview();
  const [open, setOpen] = useState(false);
  const title = card.title.trim() || t("plan.titleFallback");
  return (
    <>
      <button
        type="button"
        className="plan-file-card"
        title={card.path || title}
        onClick={() => {
          if (openPane) {
            openPane({
              name: `${title}.md`,
              path: card.path,
              content: card.plan,
            });
            return;
          }
          setOpen(true);
        }}
      >
        <span className="plan-file-icon" aria-hidden="true">
          <FileText size={20} strokeWidth={1.7} />
        </span>
        <span className="plan-file-body">
          <span className="plan-file-title">{title}</span>
          <span className="plan-file-meta">{t("plan.cardMeta")}</span>
        </span>
        <span className="plan-file-open">{actionLabel ?? t("plan.open")}</span>
      </button>
      {open ? (
        <FilePreview
          name={`${title}.md`}
          path={card.path}
          content={card.plan}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </>
  );
}

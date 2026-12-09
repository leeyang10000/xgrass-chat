import { X } from "lucide-react";
import type { PlanReviewAsk } from "../../types";
import { useLocale } from "../../lib/locale";
import { PlanFileCard } from "../PlanFileCard";

/**
 * Plan review card emitted by `exit_plan_mode`. Approving ends Plan mode and
 * starts execution; requesting changes returns the turn to the user, whose next
 * composer message becomes the revision note; closing also returns the turn.
 */
export function PlanReviewCard({
  ask,
  onAnswer,
}: {
  ask: PlanReviewAsk;
  onAnswer: (approved: boolean, feedback?: string) => void;
}) {
  const { t } = useLocale();
  return (
    <div className="plan-review-card" role="dialog" aria-label={ask.title}>
      <div className="plan-review-head">
        <span className="plan-review-eyebrow">Plan</span>
        <span className="plan-review-title">{ask.title}</span>
        <button
          type="button"
          className="question-close"
          aria-label="Close plan review"
          onClick={() => onAnswer(false)}
        >
          <X size={14} strokeWidth={1.75} aria-hidden="true" />
        </button>
      </div>
      <PlanFileCard
        card={{ id: "review", title: ask.title, path: ask.path, plan: ask.plan }}
        actionLabel={t("plan.viewFull")}
      />
      <div className="plan-review-actions">
        <button type="button" className="plan-review-revise" onClick={() => onAnswer(false, "")}>
          {t("plan.revise")}
        </button>
        <button type="button" className="plan-review-approve" onClick={() => onAnswer(true)}>
          {t("plan.approve")}
        </button>
      </div>
    </div>
  );
}

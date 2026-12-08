import { useState } from "react";
import { X } from "lucide-react";
import type { PlanReviewAsk } from "../../types";
import { Markdown } from "../Markdown";

/**
 * Plan review card emitted by `exit_plan_mode`. Approving ends Plan mode and
 * starts execution; requesting changes returns feedback to the model; closing
 * returns the turn to the user without another model call.
 */
export function PlanReviewCard({
  ask,
  onAnswer,
}: {
  ask: PlanReviewAsk;
  onAnswer: (approved: boolean, feedback?: string) => void;
}) {
  const [feedback, setFeedback] = useState("");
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
      <div className="plan-review-body">
        <Markdown text={ask.plan} />
      </div>
      <textarea
        className="plan-review-feedback"
        rows={2}
        value={feedback}
        placeholder="Optional feedback for the next planning round"
        onChange={(event) => setFeedback(event.target.value)}
      />
      <div className="plan-review-actions">
        <button type="button" className="plan-review-revise" onClick={() => onAnswer(false, feedback)}>
          Keep planning
        </button>
        <button type="button" className="plan-review-approve" onClick={() => onAnswer(true)}>
          Approve &amp; execute
        </button>
      </div>
    </div>
  );
}

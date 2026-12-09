import type { QuestionResult } from "../types";
import { formatTime } from "../format";
import { Icon } from "../icons";
import { useLocale } from "../lib/locale";

/**
 * One settled `ask_user_question`: the heading, every question, the chosen
 * option or `已跳过`, and the time. It replaces the old right-aligned user
 * bubble, so a reload can rebuild the same card from the tool record.
 */
export function QuestionResultCard({ result }: { result: QuestionResult }) {
  const { t } = useLocale();
  return (
    <div className="question-result-card">
      <div className="question-result-row">
        <span className="question-result-icon">
          <Icon name="help" size={18} />
        </span>
        <div className="question-result-body">
          <div className="question-result-title">
            {result.title || t("question.resultTitle")}
          </div>
          <ul className="question-result-list">
            {result.questions.map((question) => {
              const selected =
                result.answers.find((answer) => answer.id === question.id)?.selected ?? [];
              return (
                <li key={question.id} className="question-result-item">
                  <div className="question-result-question">{question.question}</div>
                  <div
                    className="question-result-answer"
                    data-skipped={selected.length === 0 || undefined}
                  >
                    {selected.length > 0
                      ? selected.join(" · ")
                      : t("question.resultSkipped")}
                  </div>
                </li>
              );
            })}
          </ul>
        </div>
        <span className="question-result-time">{formatTime(result.timestamp)}</span>
      </div>
    </div>
  );
}

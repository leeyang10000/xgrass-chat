import type { QuestionResult } from "../types";
import { useLocale } from "../lib/locale";

/**
 * One settled `ask_user_question` inside its process tool row: the heading,
 * every question, and the chosen option or `已跳过`. It carries no outer card,
 * so the row itself is the only frame.
 */
export function QuestionResultBody({ result }: { result: QuestionResult }) {
  const { t } = useLocale();
  return (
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
  );
}

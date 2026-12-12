import { useEffect, useRef, useState } from "react";
import { Check, ChevronDown, ChevronLeft, ChevronRight, X } from "lucide-react";
import {
  answersFor,
  emptyDrafts,
  parseRecommendedLabel,
  type QuestionDraft,
} from "../../question";
import type { QuestionAnswer, QuestionAsk, QuestionSpec } from "../../types";
import { useLocale } from "../../lib/locale";

function optionsOf(question: QuestionSpec) {
  return question.options ?? [];
}

/**
 * The composer question overlay: one numbered question at a time, option
 * buttons plus a free-text answer, skip and submit. It replaces the input
 * row while `ask_user_question` is blocked; closing cancels the tool call.
 */
export function QuestionCard({
  ask,
  onAnswer,
  onCancel,
}: {
  ask: QuestionAsk;
  onAnswer: (answers: QuestionAnswer[]) => void;
  onCancel: () => void;
}) {
  const { t } = useLocale();
  const card = useRef<HTMLDivElement>(null);
  const answerInput = useRef<HTMLInputElement>(null);
  const [index, setIndex] = useState(0);
  const [drafts, setDrafts] = useState(() => emptyDrafts(ask.questions));
  const [minimized, setMinimized] = useState(false);

  useEffect(() => {
    setIndex(0);
    setDrafts(emptyDrafts(ask.questions));
    setMinimized(false);
    card.current?.focus({ preventScroll: true });
  }, [ask.requestId]);

  useEffect(() => {
    if (!minimized) answerInput.current?.focus({ preventScroll: true });
  }, [index, minimized]);

  const questions = ask.questions;
  const current = questions[Math.min(index, questions.length - 1)];
  if (!current) return null;

  const draft = drafts[current.id] ?? { selected: [], custom: "" };
  const last = index >= questions.length - 1;
  const hasAnswer = draft.selected.length > 0 || draft.custom.trim() !== "";
  const options = optionsOf(current);
  const eyebrow = current.header?.trim() || t("question.eyebrow");

  const update = (next: QuestionDraft) => {
    setDrafts((previous) => ({ ...previous, [current.id]: next }));
  };

  const toggleOption = (label: string) => {
    const chosen = draft.selected.includes(label);
    if (current.multi_select) {
      update({
        ...draft,
        selected: chosen
          ? draft.selected.filter((value) => value !== label)
          : [...draft.selected, label],
      });
      return;
    }
    update({ ...draft, selected: chosen ? [] : [label] });
    if (!chosen && !last) setIndex((value) => value + 1);
  };

  const submit = () => {
    if (!last) {
      setIndex((value) => value + 1);
      return;
    }
    onAnswer(answersFor(questions, drafts));
  };

  const skip = () => {
    const next = { ...drafts, [current.id]: { selected: [], custom: "" } };
    setDrafts(next);
    if (!last) {
      setIndex((value) => value + 1);
      return;
    }
    onAnswer(answersFor(questions, next));
  };

  return (
    <div
      ref={card}
      className="question-card"
      data-minimized={minimized || undefined}
      role="group"
      aria-label={t("question.waiting")}
      tabIndex={0}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          onCancel();
        }
      }}
    >
      <div className="question-head">
        <span className="question-header" title={eyebrow}>
          {eyebrow}
        </span>
        {questions.length > 1 && minimized ? (
          <span className="question-progress">
            {index + 1}/{questions.length}
          </span>
        ) : null}
        <button
          type="button"
          className="question-minimize"
          aria-label={minimized ? t("question.expand") : t("question.collapse")}
          title={minimized ? t("question.expandShort") : t("question.collapseShort")}
          aria-expanded={!minimized}
          onClick={() => setMinimized((value) => !value)}
        >
          <ChevronDown
            size={14}
            strokeWidth={1.75}
            aria-hidden="true"
            style={{ transform: minimized ? "none" : "rotate(180deg)" }}
          />
        </button>
        <button
          type="button"
          className="question-close"
          aria-label={t("question.close")}
          title={t("common.close")}
          onClick={onCancel}
        >
          <X size={14} strokeWidth={1.75} aria-hidden="true" />
        </button>
      </div>

      {minimized ? null : (
        <>
          <div className="question-body">
            <div className="question-text">{current.question}</div>
            {options.length > 0 ? (
              <div className="question-options" role="group" aria-label={t("question.options")}>
                {options.map((option, optionIndex) => {
                  const selected = draft.selected.includes(option.label);
                  const parsed = parseRecommendedLabel(option.label);
                  return (
                    <button
                      key={`${option.label}-${optionIndex}`}
                      type="button"
                      className="question-option"
                      data-selected={selected || undefined}
                      aria-pressed={selected}
                      onClick={() => toggleOption(option.label)}
                    >
                      <span className="question-option-index">{optionIndex + 1}</span>
                      <span className="question-option-copy">
                        <span className="question-option-label">
                          {parsed.label}
                          {parsed.recommended ? (
                            <span className="question-option-recommended">{t("question.recommended")}</span>
                          ) : null}
                        </span>
                        {option.description ? (
                          <span className="question-option-description">
                            {option.description}
                          </span>
                        ) : null}
                      </span>
                      <span className="question-option-check" aria-hidden="true">
                        {selected ? <Check size={13} strokeWidth={2} /> : null}
                      </span>
                    </button>
                  );
                })}
              </div>
            ) : null}
            <input
              ref={answerInput}
              className="question-input"
              type="text"
              value={draft.custom}
              placeholder={t("question.answerPlaceholder")}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => update({ ...draft, custom: event.target.value })}
              onKeyDown={(event) => {
                if (event.key === "Enter" && !event.nativeEvent.isComposing) {
                  event.preventDefault();
                  submit();
                }
              }}
            />
          </div>

          <div className="question-actions">
            {questions.length > 1 ? (
              <span className="question-pager">
                <button
                  type="button"
                  className="question-page"
                  aria-label={t("question.prev")}
                  disabled={index === 0}
                  onClick={() => setIndex((value) => Math.max(0, value - 1))}
                >
                  <ChevronLeft size={14} strokeWidth={1.75} aria-hidden="true" />
                </button>
                <span>
                  {index + 1}/{questions.length}
                </span>
                <button
                  type="button"
                  className="question-page"
                  aria-label={t("question.next")}
                  disabled={last}
                  onClick={() => setIndex((value) => value + 1)}
                >
                  <ChevronRight size={14} strokeWidth={1.75} aria-hidden="true" />
                </button>
              </span>
            ) : null}
            <span className="question-actions-end">
              <button type="button" className="question-skip" onClick={skip}>
                {t("question.skip")}
              </button>
              <button
                type="button"
                className="question-submit"
                disabled={!last && !hasAnswer}
                onClick={submit}
              >
                {last ? t("question.submit") : t("question.next")}
              </button>
            </span>
          </div>
        </>
      )}
    </div>
  );
}

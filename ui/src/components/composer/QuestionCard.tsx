import { useEffect, useRef, useState } from "react";
import { Check, ChevronDown, ChevronLeft, ChevronRight, X } from "lucide-react";
import {
  answersFor,
  emptyDrafts,
  parseRecommendedLabel,
  type QuestionDraft,
} from "../../question";
import type { QuestionAnswer, QuestionAsk, QuestionSpec } from "../../types";

function optionsOf(question: QuestionSpec) {
  return question.options ?? [];
}

/**
 * The composer's question card: one numbered question at a time, option
 * buttons plus a free-text answer, skip and submit. Closing cancels the
 * blocked `ask_user_question` tool call.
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
  const eyebrow = current.header?.trim() || "提问";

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
      role="dialog"
      aria-modal="true"
      aria-label="等待你的回答"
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
          aria-label={minimized ? "展开问题卡片" : "收起问题卡片"}
          title={minimized ? "展开" : "收起"}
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
          aria-label="关闭提问"
          title="关闭"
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
              <div className="question-options" role="group" aria-label="选项">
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
                            <span className="question-option-recommended">推荐</span>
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
              placeholder="输入你的答案"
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
                  aria-label="上一题"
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
                  aria-label="下一题"
                  disabled={last}
                  onClick={() => setIndex((value) => value + 1)}
                >
                  <ChevronRight size={14} strokeWidth={1.75} aria-hidden="true" />
                </button>
              </span>
            ) : null}
            <span className="question-actions-end">
              <button type="button" className="question-skip" onClick={skip}>
                跳过
              </button>
              <button
                type="button"
                className="question-submit"
                disabled={!last && !hasAnswer}
                onClick={submit}
              >
                {last ? "提交" : "下一题"}
              </button>
            </span>
          </div>
        </>
      )}
    </div>
  );
}

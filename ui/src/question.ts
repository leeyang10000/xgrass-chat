import type {
  QuestionAnswer,
  QuestionAsk,
  QuestionResult,
  QuestionSpec,
} from "./types";

export type QuestionDraft = { selected: string[]; custom: string };

/** The tool fields `questionFromTool` reads, shared by live rows and history. */
export interface QuestionToolRecord {
  id: string;
  name: string;
  args: Record<string, unknown>;
  content?: string;
  isError?: boolean;
  running?: boolean;
  ask?: QuestionAsk;
}

/** Live overlay vs settled Q&A for an `ask_user_question` step. */
export type AskUserQuestionView =
  | { kind: "pending"; ask: QuestionAsk }
  | { kind: "result"; result: QuestionResult }
  | { kind: "none" };

/** `(Recommended)` / `（推荐）` is a display hint, not part of the answer. */
export function parseRecommendedLabel(label: string): {
  label: string;
  recommended: boolean;
} {
  const suffix = /\s*[（(]\s*(?:recommended|推荐)\s*[)）]\s*$/i;
  return suffix.test(label)
    ? { label: label.replace(suffix, "").trim(), recommended: true }
    : { label, recommended: false };
}

export function emptyDrafts(questions: QuestionSpec[]): Record<string, QuestionDraft> {
  return Object.fromEntries(
    questions.map((question) => [question.id, { selected: [], custom: "" }]),
  );
}

/** The card heading is the first question's short `header`, when it has one. */
export function questionTitle(questions: QuestionSpec[]): string {
  return questions[0]?.header?.trim() || "";
}

/** A result counts as skipped when no question carries any selected answer. */
export function answersSkipped(answers: QuestionAnswer[]): boolean {
  return answers.every((answer) => answer.selected.length === 0);
}

/** Turn one card's drafts into the payload the blocked tool call expects. */
export function answersFor(
  questions: QuestionSpec[],
  drafts: Record<string, QuestionDraft>,
): QuestionAnswer[] {
  return questions.map((question) => {
    const draft = drafts[question.id] ?? { selected: [], custom: "" };
    const selected = draft.selected.map(
      (label) => parseRecommendedLabel(label).label,
    );
    const custom = draft.custom.trim();
    return {
      id: question.id,
      selected: custom ? [...selected, custom] : selected,
    };
  });
}

function questionSpecs(value: unknown): QuestionSpec[] {
  if (!Array.isArray(value)) return [];
  const specs: QuestionSpec[] = [];
  value.forEach((raw, index) => {
    if (!raw || typeof raw !== "object") return;
    const record = raw as Record<string, unknown>;
    if (typeof record.question !== "string") return;
    const options = Array.isArray(record.options)
      ? record.options.flatMap((option) => {
          if (!option || typeof option !== "object") return [];
          const entry = option as Record<string, unknown>;
          if (typeof entry.label !== "string") return [];
          return [
            {
              label: entry.label,
              description:
                typeof entry.description === "string" ? entry.description : undefined,
            },
          ];
        })
      : [];
    specs.push({
      id:
        typeof record.id === "string" && record.id.trim()
          ? record.id
          : `q${index + 1}`,
      question: record.question,
      header: typeof record.header === "string" ? record.header : "",
      options,
      multi_select: Boolean(record.multi_select),
    });
  });
  return specs;
}

function questionAnswers(value: unknown): QuestionAnswer[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap((raw) => {
    if (!raw || typeof raw !== "object") return [];
    const record = raw as Record<string, unknown>;
    if (typeof record.id !== "string") return [];
    const selected = Array.isArray(record.selected)
      ? record.selected.filter((item): item is string => typeof item === "string")
      : [];
    return [{ id: record.id, selected }];
  });
}

/**
 * Rebuild an answered or skipped `ask_user_question` from its tool record:
 * the call args carry the questions and the pretty-JSON result carries the
 * answers. A cancellation that had already shown a card still says skipped;
 * other failures never opened a card, so they stay plain tool steps.
 */
export function questionFromTool(
  tool: QuestionToolRecord,
  timestamp: number,
): QuestionResult | null {
  if (tool.name !== "ask_user_question") return null;
  const questions = questionSpecs(tool.args?.questions);
  if (questions.length === 0) return null;
  let answers: QuestionAnswer[] = [];
  let hasResult = false;
  if (tool.content) {
    try {
      const parsed = JSON.parse(tool.content) as { answers?: unknown } | null;
      if (parsed && typeof parsed === "object" && "answers" in parsed) {
        answers = questionAnswers(parsed.answers);
        hasResult = true;
      }
    } catch {
      // A cancelled call reports plain text; the card still says skipped.
    }
  }
  if (tool.isError && !hasResult && tool.content !== "question was cancelled") {
    return null;
  }
  return {
    id: tool.id,
    title: questionTitle(questions),
    questions,
    answers,
    skipped: answersSkipped(answers),
    timestamp,
  };
}

/**
 * The composer overlay owns the live card while that call is blocked; the
 * process row shows the settled Q&A. Other failures stay a plain tool step.
 */
export function askUserQuestionView(
  step: QuestionToolRecord,
  pendingQuestion?: QuestionAsk | null,
): AskUserQuestionView {
  if (step.name !== "ask_user_question") return { kind: "none" };
  if (
    step.running &&
    step.ask &&
    pendingQuestion?.requestId === step.ask.requestId
  ) {
    return { kind: "pending", ask: pendingQuestion };
  }
  if (!step.running) {
    const result = questionFromTool(step, 0);
    if (result) return { kind: "result", result };
  }
  return { kind: "none" };
}

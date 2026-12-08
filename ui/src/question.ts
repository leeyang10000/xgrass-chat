import type { QuestionAnswer, QuestionSpec } from "./types";

export type QuestionDraft = { selected: string[]; custom: string };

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

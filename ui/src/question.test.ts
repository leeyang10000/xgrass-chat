import test from "node:test";
import assert from "node:assert/strict";
import {
  answersFor,
  askUserQuestionView,
  emptyDrafts,
  parseRecommendedLabel,
  questionFromTool,
} from "./question.ts";
import type { QuestionSpec } from "./types.ts";

const city: QuestionSpec = {
  id: "city",
  question: "你想查哪个城市？",
  header: "确认城市",
  options: [
    { label: "北京", description: "按北京查询" },
    { label: "上海 (Recommended)", description: "按上海查询" },
  ],
  multi_select: false,
};

test("recommended suffixes are display-only", () => {
  assert.deepEqual(parseRecommendedLabel("上海 (Recommended)"), {
    label: "上海",
    recommended: true,
  });
  assert.deepEqual(parseRecommendedLabel("广州（推荐）"), {
    label: "广州",
    recommended: true,
  });
  assert.deepEqual(parseRecommendedLabel("北京"), {
    label: "北京",
    recommended: false,
  });
});

test("a picked option is submitted without the recommendation suffix", () => {
  const drafts = emptyDrafts([city]);
  drafts.city = { selected: ["上海 (Recommended)"], custom: "" };
  assert.deepEqual(answersFor([city], drafts), [
    { id: "city", selected: ["上海"] },
  ]);
});

test("typed custom text is appended to selected", () => {
  const drafts = emptyDrafts([city]);
  drafts.city = { selected: ["北京"], custom: "杭州" };
  assert.deepEqual(answersFor([city], drafts), [
    { id: "city", selected: ["北京", "杭州"] },
  ]);
});

test("a skipped question comes back with an empty selected list", () => {
  assert.deepEqual(answersFor([city], emptyDrafts([city])), [
    { id: "city", selected: [] },
  ]);
});

const ask = {
  requestId: "request-1",
  questions: [city],
};

test("a running bound row shows the pending question card", () => {
  const view = askUserQuestionView(
    {
      id: "q1",
      name: "ask_user_question",
      args: { questions: [city] },
      running: true,
      ask,
    },
    ask,
  );
  assert.equal(view.kind, "pending");
  if (view.kind !== "pending") return;
  assert.equal(view.ask.requestId, "request-1");
});

test("a settled row shows the question and answers", () => {
  const view = askUserQuestionView({
    id: "q1",
    name: "ask_user_question",
    args: { questions: [city] },
    content: JSON.stringify({ answers: [{ id: "city", selected: ["深圳"] }] }),
    running: false,
  });
  assert.equal(view.kind, "result");
  if (view.kind !== "result") return;
  assert.equal(view.result.questions[0]?.question, "你想查哪个城市？");
  assert.deepEqual(view.result.answers, [{ id: "city", selected: ["深圳"] }]);
  assert.equal(view.result.skipped, false);
});

test("a failed ask that never opened stays a plain tool step", () => {
  assert.equal(
    askUserQuestionView({
      id: "q1",
      name: "ask_user_question",
      args: { questions: [city] },
      content: "NO_SUBAGENT_QUESTION",
      isError: true,
      running: false,
    }).kind,
    "none",
  );
  assert.equal(questionFromTool({
    id: "q1",
    name: "ask_user_question",
    args: { questions: [city] },
    content: "NO_SUBAGENT_QUESTION",
    isError: true,
  }, 0), null);
});

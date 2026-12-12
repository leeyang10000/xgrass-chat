import test from "node:test";
import assert from "node:assert/strict";
import { translate } from "../../locale/translate.ts";
import {
  INITIAL_REASONING_LEVELS,
  THINKING_LEVELS,
  validateReasoningEfforts,
} from "./reasoningEfforts.ts";

const t = (key: string) => translate("en", key);

function model(reasoningEfforts: unknown) {
  return { id: "m", name: "M", reasoningEfforts } as never;
}

test("a custom model offers off, low, medium and high", () => {
  assert.deepEqual([...THINKING_LEVELS], ["off", "low", "medium", "high"]);
  assert.deepEqual([...INITIAL_REASONING_LEVELS], ["off", "low", "medium", "high"]);
});

test("an absent or false declaration needs no levels", () => {
  assert.equal(validateReasoningEfforts(model(undefined), "openai-completions", t), "");
  assert.equal(validateReasoningEfforts(model(false), "openai-completions", t), "");
});

test("a declaration must offer a thinking level beyond off", () => {
  assert.equal(
    validateReasoningEfforts(model({ off: null }), "openai-completions", t),
    "Declare at least one level besides Off, or turn reasoning off.",
  );
  assert.equal(
    validateReasoningEfforts(model({}), "openai-completions", t),
    "Declare at least one level besides Off, or turn reasoning off.",
  );
});

test("every non-off level needs a wire value", () => {
  assert.equal(
    validateReasoningEfforts(
      model({ low: "low", high: "" }),
      "openai-completions",
      t,
    ),
    "Every level except Off needs a non-empty wire value.",
  );
  assert.equal(
    validateReasoningEfforts(
      model({ off: null, low: "low" }),
      "openai-completions",
      t,
    ),
    "",
  );
});

test("google protocols accept only their own level names", () => {
  assert.equal(
    validateReasoningEfforts(
      model({ high: "ultra" }),
      "google-generative-ai",
      t,
    ),
    "This protocol accepts only minimal / low / medium / high / xhigh, each sent under its own name.",
  );
  assert.equal(
    validateReasoningEfforts(model({ high: "high" }), "google-vertex", t),
    "",
  );
});

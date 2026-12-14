import test from "node:test";
import assert from "node:assert/strict";
import { translate } from "../../locale/translate.ts";
import {
  INITIAL_REASONING_LEVELS,
  THINKING_LEVELS,
  catalogReasoningEntries,
  isReasoningDisabled,
  modelEffortOptions,
  validateReasoningEfforts,
} from "./reasoningEfforts.ts";

const t = (key: string) => translate("en", key);

function model(reasoningEfforts: unknown) {
  return { id: "m", name: "M", reasoningEfforts } as never;
}

test("a custom model offers DSH's seven levels and seeds low through high", () => {
  assert.deepEqual(
    [...THINKING_LEVELS],
    ["off", "minimal", "low", "medium", "high", "xhigh", "max"],
  );
  assert.deepEqual([...INITIAL_REASONING_LEVELS], ["low", "medium", "high"]);
});

test("catalog reasoning converts to editor entries without a stored override", () => {
  assert.deepEqual(catalogReasoningEntries("opencode-go", "beam-contributor"), [
    ["low", "low"],
    ["medium", "medium"],
    ["high", "high"],
    ["xhigh", "xhigh"],
    ["max", "max"],
  ]);
  assert.equal(catalogReasoningEntries("opencode-go", "no-such-model"), undefined);
});

test("a catalog off level keeps the wire spelling the catalog names", () => {
  assert.deepEqual(catalogReasoningEntries("azure", "gpt-6-luna"), [
    ["off", "none"],
    ["low", "low"],
    ["medium", "medium"],
    ["high", "high"],
    ["xhigh", "xhigh"],
    ["max", "max"],
  ]);
});

test("only false force-disables reasoning", () => {
  assert.equal(isReasoningDisabled(false), true);
  assert.equal(isReasoningDisabled(undefined), false);
  assert.equal(isReasoningDisabled({ high: "high" }), false);
});

test("a worker row offers its stored levels or the catalog's", () => {
  assert.deepEqual(
    modelEffortOptions("opencode-go", {
      id: "beam-contributor",
      name: "Beam",
    }),
    [
      { id: "low", name: "Low" },
      { id: "medium", name: "Medium" },
      { id: "high", name: "High" },
      { id: "xhigh", name: "XHigh" },
      { id: "max", name: "Max" },
    ],
  );
  assert.deepEqual(
    modelEffortOptions("opencode-go", model({ low: "low", ultra: "ultra" })),
    [
      { id: "low", name: "Low" },
      { id: "ultra", name: "ultra" },
    ],
  );
  assert.deepEqual(modelEffortOptions("opencode-go", model(false)), []);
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

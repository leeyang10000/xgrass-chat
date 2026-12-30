import test from "node:test";
import assert from "node:assert/strict";
import {
  presentationPolicyFor,
  normalizeCodeBlockCollapsed,
  normalizeTranscriptView,
  normalizeCollapseTiming,
  normalizeFoldedReplies,
} from "./presentation.ts";

test("presentation policy matches the DSH capability table", () => {
  const compact = presentationPolicyFor("compact");
  assert.equal(compact.foldCompletedTurns, true);
  assert.equal(compact.stepGrouping, "collapsed");
  assert.equal(compact.liveProcessDetail, false);
  assert.equal(compact.settledReasoningPreview, false);
  assert.equal(compact.programCallsOpen, false);

  const standard = presentationPolicyFor("standard");
  assert.equal(standard.foldCompletedTurns, true);
  assert.equal(standard.stepGrouping, "collapsed");
  assert.equal(standard.liveProcessDetail, true);
  assert.equal(standard.settledReasoningPreview, true);
  assert.equal(standard.programCallsOpen, false);

  const detailed = presentationPolicyFor("detailed");
  assert.equal(detailed.foldCompletedTurns, true);
  assert.equal(detailed.stepGrouping, "history");
  assert.equal(detailed.liveProcessDetail, true);
  assert.equal(detailed.settledReasoningPreview, true);
  assert.equal(detailed.programCallsOpen, false);

  const verbose = presentationPolicyFor("verbose");
  assert.equal(verbose.foldCompletedTurns, false);
  assert.equal(verbose.stepGrouping, "none");
  assert.equal(verbose.liveProcessDetail, false);
  assert.equal(verbose.settledReasoningPreview, true);
  assert.equal(verbose.programCallsOpen, true);
});

test("presentation policy carries timing and folded replies", () => {
  const completed = presentationPolicyFor("detailed");
  assert.equal(completed.collapseTiming, "completion");
  assert.equal(completed.foldedReplies, "final");

  const nextInput = presentationPolicyFor("standard", "next-input", "final");
  assert.equal(nextInput.mode, "standard");
  assert.equal(nextInput.collapseTiming, "next-input");
  assert.equal(nextInput.foldedReplies, "final");
  // The same choices resolve to the same object for cheap memo comparisons.
  assert.equal(
    presentationPolicyFor("standard", "next-input", "final"),
    nextInput,
  );
});

test("unknown persisted preferences fall back to the product defaults", () => {
  assert.equal(normalizeTranscriptView("verbose"), "verbose");
  assert.equal(normalizeTranscriptView("detailed"), "detailed");
  assert.equal(normalizeTranscriptView("normal"), "detailed");
  assert.equal(normalizeTranscriptView("nonsense"), "compact");
  assert.equal(normalizeTranscriptView(undefined), "compact");
  assert.equal(normalizeCollapseTiming("next-input"), "next-input");
  assert.equal(normalizeCollapseTiming("later"), "completion");
  assert.equal(normalizeFoldedReplies("all"), "all");
  assert.equal(normalizeFoldedReplies("final"), "final");
  assert.equal(normalizeFoldedReplies("none"), "final");
});

test("code blocks collapse unless explicitly expanded", () => {
  assert.equal(normalizeCodeBlockCollapsed(false), false);
  assert.equal(normalizeCodeBlockCollapsed(true), true);
  assert.equal(normalizeCodeBlockCollapsed(undefined), true);
  assert.equal(normalizeCodeBlockCollapsed(null), true);
  assert.equal(normalizeCodeBlockCollapsed("false"), true);
});

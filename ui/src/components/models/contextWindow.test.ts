import assert from "node:assert/strict";
import test from "node:test";
import type { ProviderModel } from "../../types";
import {
  adoptModelWindow,
  clampContextSizeK,
  formatTokenWindow,
} from "./contextWindow.ts";

function model(patch: Partial<ProviderModel>): ProviderModel {
  return { id: "m", name: "M", ...patch };
}

test("context size k clamps to the settings range", () => {
  assert.equal(clampContextSizeK(1), 8);
  assert.equal(clampContextSizeK(12.9), 12);
  assert.equal(clampContextSizeK(262), 262);
  assert.equal(clampContextSizeK(5000), 1024);
});

test("a blank row adopts the probe result as its declared window", () => {
  const window = adoptModelWindow(
    undefined,
    model({ detectedContextWindow: 262_144 }),
  );
  assert.deepEqual(window, {
    contextWindow: 262_144,
    detectedContextWindow: 262_144,
  });
});

test("a user-declared window is never overwritten by a later probe", () => {
  const window = adoptModelWindow(
    model({ contextWindow: 131_072, detectedContextWindow: 131_072 }),
    model({ detectedContextWindow: 262_144 }),
  );
  assert.equal(window.contextWindow, 131_072);
  assert.equal(window.detectedContextWindow, 262_144);
});

test("a failed probe keeps the previous values", () => {
  const prior = model({
    contextWindow: 262_144,
    detectedContextWindow: 262_144,
  });
  assert.deepEqual(adoptModelWindow(prior, model({})), {
    contextWindow: 262_144,
    detectedContextWindow: 262_144,
  });
  assert.deepEqual(adoptModelWindow(undefined, model({})), {});
});

test("windows render compactly", () => {
  assert.equal(formatTokenWindow(262_144), "262K");
  assert.equal(formatTokenWindow(128_000), "128K");
  assert.equal(formatTokenWindow(1_000_000), "1M");
});

test("a catalog candidate fills the declared window from its detected value", () => {
  const window = adoptModelWindow(
    undefined,
    model({ detectedContextWindow: 128_000 }),
  );
  assert.deepEqual(window, {
    contextWindow: 128_000,
    detectedContextWindow: 128_000,
  });
});

import test from "node:test";
import assert from "node:assert/strict";
import {
  quoteBarMoved,
  quoteBarPlacement,
  sameQuoteSelection,
  QUOTE_BAR_FLIP_SLACK,
  QUOTE_BAR_MOVE_PX,
} from "./quoteBar.ts";

test("quote bar sits above the first line when there is room", () => {
  const placed = quoteBarPlacement({
    anchor: { left: 100, right: 300, top: 200, bottom: 220 },
    barWidth: 84,
    barHeight: 28,
    viewportWidth: 800,
    viewportHeight: 600,
    side: "above",
  });
  assert.equal(placed.side, "above");
  assert.equal(placed.pos.top, 200 - 28 - 8);
  assert.equal(placed.pos.left, 200 - 42);
});

test("quote bar stays above through slack instead of flipping", () => {
  const top = 8 + 28 + 8 - (QUOTE_BAR_FLIP_SLACK - 1);
  const placed = quoteBarPlacement({
    anchor: { left: 40, right: 120, top, bottom: top + 16 },
    barWidth: 84,
    barHeight: 28,
    viewportWidth: 800,
    viewportHeight: 600,
    side: "above",
  });
  assert.equal(placed.side, "above");
});

test("quote bar flips below only when the top is actually clipped", () => {
  const placed = quoteBarPlacement({
    anchor: { left: 40, right: 120, top: 10, bottom: 28 },
    barWidth: 84,
    barHeight: 28,
    viewportWidth: 800,
    viewportHeight: 600,
    side: "above",
  });
  assert.equal(placed.side, "below");
  assert.equal(placed.pos.top, 28 + 8);
});

test("sub-pixel jitter does not count as movement", () => {
  assert.equal(
    quoteBarMoved({ left: 100, top: 40 }, { left: 101, top: 42 }, QUOTE_BAR_MOVE_PX),
    false,
  );
  assert.equal(quoteBarMoved({ left: 100, top: 40 }, { left: 108, top: 40 }), true);
  assert.equal(quoteBarMoved(null, { left: 100, top: 40 }), true);
});

test("same quote selection ignores a new object with the same source and text", () => {
  const source = { id: 1 };
  assert.equal(
    sameQuoteSelection({ source, text: "hello" }, { source, text: "hello" }),
    true,
  );
  assert.equal(
    sameQuoteSelection({ source, text: "hello" }, { source, text: "hello!" }),
    false,
  );
  assert.equal(sameQuoteSelection(null, { source, text: "hello" }), false);
});

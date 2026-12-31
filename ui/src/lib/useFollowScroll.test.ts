import test from "node:test";
import assert from "node:assert/strict";
import {
  applyUserScroll,
  distanceFromBottom,
  FOLLOW_BOTTOM_PX,
  hasScrollbar,
  maxScrollTop,
  shouldPreventEdgeWheel,
  shouldShowBack,
  SHOW_BACK_VIEWPORT_FRACTION,
} from "./useFollowScroll.ts";

test("distanceFromBottom is the slack under the fold", () => {
  assert.equal(
    distanceFromBottom({ scrollHeight: 2000, scrollTop: 1400, clientHeight: 600 }),
    0,
  );
  assert.equal(
    distanceFromBottom({ scrollHeight: 2000, scrollTop: 0, clientHeight: 600 }),
    1400,
  );
});

test("back control needs overflow and about half a viewport of slack", () => {
  assert.equal(SHOW_BACK_VIEWPORT_FRACTION, 0.5);
  assert.equal(
    hasScrollbar({ scrollHeight: 600, clientHeight: 600 }),
    false,
  );
  assert.equal(
    shouldShowBack({ scrollHeight: 600, scrollTop: 0, clientHeight: 600 }),
    false,
  );
  assert.equal(
    shouldShowBack({ scrollHeight: 2000, scrollTop: 1400, clientHeight: 600 }),
    false,
  );
  assert.equal(
    shouldShowBack({ scrollHeight: 2000, scrollTop: 200, clientHeight: 600 }),
    true,
  );
  assert.equal(
    shouldShowBack({ scrollHeight: 2000, scrollTop: 1200, clientHeight: 600 }),
    false,
  );
  assert.equal(
    shouldShowBack({ scrollHeight: 2000, scrollTop: 1099, clientHeight: 600 }),
    true,
  );
});

test("landing on the latest row keeps follow even after a restore jump", () => {
  const atBottom = applyUserScroll({
    following: true,
    scrollTop: 1400,
    previousTop: 400,
    distance: FOLLOW_BOTTOM_PX,
    overflow: true,
    viewportHeight: 600,
  });
  assert.deepEqual(atBottom, { following: true, showBack: false });
});

test("scrolling up away from the latest row unfollows when content overflows", () => {
  const up = applyUserScroll({
    following: true,
    scrollTop: 200,
    previousTop: 1400,
    distance: 400,
    overflow: true,
    viewportHeight: 600,
  });
  assert.equal(up.following, false);
  assert.equal(up.showBack, true);
});

test("scrolling up less than half a viewport does not show the back control", () => {
  const up = applyUserScroll({
    following: true,
    scrollTop: 1200,
    previousTop: 1400,
    distance: 200,
    overflow: true,
    viewportHeight: 600,
  });
  assert.equal(up.following, false);
  assert.equal(up.showBack, false);
});

test("scrolling up with no scrollbar never shows the back control", () => {
  const up = applyUserScroll({
    following: true,
    scrollTop: 0,
    previousTop: 2,
    distance: 8,
    overflow: false,
    viewportHeight: 600,
  });
  assert.equal(up.showBack, false);
});

test("maxScrollTop is the clamped bottom, not scrollHeight", () => {
  assert.equal(maxScrollTop({ scrollHeight: 2000, clientHeight: 600 }), 1400);
  assert.equal(maxScrollTop({ scrollHeight: 400, clientHeight: 600 }), 0);
});

test("further wheel at the bottom is leftover overscroll", () => {
  const atBottom = {
    scrollHeight: 2000,
    scrollTop: 1400,
    clientHeight: 600,
  };
  assert.equal(shouldPreventEdgeWheel(atBottom, 40), true);
  assert.equal(shouldPreventEdgeWheel(atBottom, -40), false);
});

test("further wheel at the top is leftover overscroll", () => {
  const atTop = { scrollHeight: 2000, scrollTop: 0, clientHeight: 600 };
  assert.equal(shouldPreventEdgeWheel(atTop, -40), true);
  assert.equal(shouldPreventEdgeWheel(atTop, 40), false);
});

test("a short transcript cannot consume any vertical wheel", () => {
  const short = { scrollHeight: 400, scrollTop: 0, clientHeight: 600 };
  assert.equal(shouldPreventEdgeWheel(short, 40), true);
  assert.equal(shouldPreventEdgeWheel(short, -40), true);
  assert.equal(shouldPreventEdgeWheel(short, 0), false);
});

test("once shown, the back control stays until the latest row", () => {
  const down = applyUserScroll({
    following: false,
    scrollTop: 1100,
    previousTop: 1000,
    distance: 200,
    overflow: true,
    viewportHeight: 600,
    showBack: true,
  });
  assert.equal(down.following, false);
  assert.equal(down.showBack, true);
});

test("content growth while following does not look like a user scroll-up", () => {
  const grew = applyUserScroll({
    following: true,
    scrollTop: 1800,
    previousTop: 1400,
    distance: 80,
    overflow: true,
    viewportHeight: 600,
  });
  assert.deepEqual(grew, { following: true, showBack: false });
});

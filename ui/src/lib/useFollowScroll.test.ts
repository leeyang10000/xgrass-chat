import test from "node:test";
import assert from "node:assert/strict";
import {
  applyUserScroll,
  distanceFromBottom,
  FOLLOW_BOTTOM_PX,
  hasScrollbar,
  shouldShowBack,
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

test("back control needs both overflow and distance from the latest row", () => {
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
});

test("landing on the latest row keeps follow even after a restore jump", () => {
  const atBottom = applyUserScroll({
    following: true,
    scrollTop: 1400,
    previousTop: 400,
    distance: FOLLOW_BOTTOM_PX,
    overflow: true,
  });
  assert.deepEqual(atBottom, { following: true, showBack: false });
});

test("scrolling up away from the latest row unfollows when content overflows", () => {
  const up = applyUserScroll({
    following: true,
    scrollTop: 200,
    previousTop: 1400,
    distance: 200,
    overflow: true,
  });
  assert.equal(up.following, false);
  assert.equal(up.showBack, true);
});

test("scrolling up with no scrollbar never shows the back control", () => {
  const up = applyUserScroll({
    following: true,
    scrollTop: 0,
    previousTop: 2,
    distance: 8,
    overflow: false,
  });
  assert.equal(up.showBack, false);
});

test("content growth while following does not look like a user scroll-up", () => {
  const grew = applyUserScroll({
    following: true,
    scrollTop: 1800,
    previousTop: 1400,
    distance: 80,
    overflow: true,
  });
  assert.deepEqual(grew, { following: true, showBack: false });
});

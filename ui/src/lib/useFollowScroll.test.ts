import test from "node:test";
import assert from "node:assert/strict";
import {
  applyUserScroll,
  distanceFromBottom,
  FOLLOW_BOTTOM_PX,
  SHOW_BACK_PX,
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

test("landing on the latest row keeps follow even after a restore jump", () => {
  const atBottom = applyUserScroll({
    following: true,
    scrollTop: 1400,
    previousTop: 400,
    distance: FOLLOW_BOTTOM_PX,
  });
  assert.deepEqual(atBottom, { following: true, showBack: false });
});

test("scrolling up away from the latest row unfollows", () => {
  const up = applyUserScroll({
    following: true,
    scrollTop: 200,
    previousTop: 1400,
    distance: SHOW_BACK_PX,
  });
  assert.equal(up.following, false);
  assert.equal(up.showBack, true);
});

test("content growth while following does not look like a user scroll-up", () => {
  const grew = applyUserScroll({
    following: true,
    scrollTop: 1800,
    previousTop: 1400,
    distance: 80,
  });
  assert.deepEqual(grew, { following: true, showBack: false });
});

import test from "node:test";
import assert from "node:assert/strict";
import {
  createPlayerClickGate,
  PLAYER_CLICK_DELAY_MS,
  playbackClickAction,
} from "./playerClick.ts";

test("a lone click fires after the delay", () => {
  const queued: Array<() => void> = [];
  let clicks = 0;
  let dbl = 0;
  const gate = createPlayerClickGate({
    onClick: () => {
      clicks += 1;
    },
    onDblClick: () => {
      dbl += 1;
    },
    schedule: (fn) => {
      queued.push(fn);
      return queued.length;
    },
    cancel: () => {
      queued.length = 0;
    },
  });
  gate.handleClick(1);
  assert.equal(clicks, 0);
  queued[0]?.();
  assert.equal(clicks, 1);
  assert.equal(dbl, 0);
  assert.equal(PLAYER_CLICK_DELAY_MS, 250);
  gate.dispose();
});

test("double-click cancels the pending play toggle", () => {
  const queued: Array<() => void> = [];
  let clicks = 0;
  let dbl = 0;
  const gate = createPlayerClickGate({
    onClick: () => {
      clicks += 1;
    },
    onDblClick: () => {
      dbl += 1;
    },
    schedule: (fn) => {
      queued.push(fn);
      return queued.length;
    },
    cancel: () => {
      queued.length = 0;
    },
  });
  gate.handleClick(1);
  gate.handleClick(2);
  gate.handleDblClick();
  assert.equal(queued.length, 0);
  assert.equal(clicks, 0);
  assert.equal(dbl, 1);
  gate.dispose();
});

test("an open overlay swallows the picture click", () => {
  assert.equal(playbackClickAction(true), "dismiss");
  assert.equal(playbackClickAction(false), "toggle");
});

test("dispose clears a pending click", () => {
  let clicks = 0;
  let canceled = 0;
  const gate = createPlayerClickGate({
    onClick: () => {
      clicks += 1;
    },
    onDblClick: () => {},
    schedule: (fn) => {
      void fn;
      return 7;
    },
    cancel: () => {
      canceled += 1;
    },
  });
  gate.handleClick();
  gate.dispose();
  assert.equal(canceled, 1);
  assert.equal(clicks, 0);
});

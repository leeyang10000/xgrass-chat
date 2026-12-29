import test from "node:test";
import assert from "node:assert/strict";
import {
  activeTranscriptRound,
  flyoutNeedsOlder,
  lastRoundOffscreen,
  lastTranscriptRoundId,
  transcriptRoundMarkers,
  TURN_RAIL_VISIBLE,
} from "./transcriptRounds.ts";
import type { Entry, UserEntry } from "../types.ts";

function user(id: string, text: string): UserEntry {
  return {
    kind: "user",
    id,
    text,
    timestamp: 1,
    attachments: [],
  };
}

test("transcript rounds skip assistant rows and keep user prompt order", () => {
  const entries: Entry[] = [
    user("u1", "查江门明天天气"),
    {
      kind: "assistant",
      id: "a1",
      blocks: [],
      cards: [],
      planCards: [],
      taskCards: [],
      taskReports: [],
      presented: [],
      citations: [],
      live: false,
      startedAt: 1,
      finalized: true,
    },
    user("u2", "  改成后天  \n再看湿度  "),
  ];
  assert.deepEqual(transcriptRoundMarkers(entries), [
    { id: "u1", label: "查江门明天天气" },
    { id: "u2", label: "改成后天 再看湿度" },
  ]);
  assert.equal(lastTranscriptRoundId(entries), "u2");
});

test("turn rail flyout shows at most ten rows before scrolling", () => {
  assert.equal(TURN_RAIL_VISIBLE, 10);
});

test("flyout loads older rounds when the list cannot scroll yet", () => {
  assert.equal(
    flyoutNeedsOlder({ scrollTop: 0, scrollHeight: 220, clientHeight: 220 }),
    true,
  );
});

test("flyout loads older rounds near the top of a long list", () => {
  assert.equal(
    flyoutNeedsOlder({ scrollTop: 8, scrollHeight: 800, clientHeight: 220 }),
    true,
  );
  assert.equal(
    flyoutNeedsOlder({ scrollTop: 80, scrollHeight: 800, clientHeight: 220 }),
    false,
  );
});

test("a transcript pinned at the bottom keeps the latest round", () => {
  const rounds = [
    { id: "u1", label: "first" },
    { id: "u2", label: "second" },
    { id: "u3", label: "third" },
  ];
  const root = {
    scrollHeight: 2000,
    scrollTop: 1600,
    clientHeight: 400,
    getBoundingClientRect() {
      return { top: 0 };
    },
    querySelector() {
      return null;
    },
  } as unknown as HTMLElement;
  assert.equal(activeTranscriptRound(root, rounds), "u3");
});

test("a mid-scroll transcript stays on the round at the probe line", () => {
  const rounds = [
    { id: "u1", label: "first" },
    { id: "u2", label: "second" },
    { id: "u3", label: "third" },
  ];
  const tops = new Map([
    ["u1", 10],
    ["u2", 40],
    ["u3", 400],
  ]);
  const root = {
    scrollHeight: 2000,
    scrollTop: 200,
    clientHeight: 400,
    getBoundingClientRect() {
      return { top: 0 };
    },
    querySelector(selector: string) {
      const id = /data-entry-id="([^"]+)"/.exec(selector)?.[1];
      if (!id) return null;
      return {
        getBoundingClientRect() {
          return { top: tops.get(id) ?? 999 };
        },
      };
    },
  } as unknown as HTMLElement;
  assert.equal(activeTranscriptRound(root, rounds), "u2");
});

test("back-to-bottom waits until the last round's prompt is below the fold", () => {
  const makeRoot = (top: number) =>
    ({
      getBoundingClientRect() {
        return { top: 0, bottom: 400 };
      },
      querySelectorAll() {
        return [{ getBoundingClientRect: () => ({ top, bottom: top + 40 }) }];
      },
      querySelector() {
        return { getBoundingClientRect: () => ({ top, bottom: top + 40 }) };
      },
    }) as unknown as HTMLElement;
  assert.equal(lastRoundOffscreen(makeRoot(120), "u2"), false);
  assert.equal(lastRoundOffscreen(makeRoot(395), "u2"), false);
  assert.equal(lastRoundOffscreen(makeRoot(400), "u2"), true);
});

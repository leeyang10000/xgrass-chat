import test from "node:test";
import assert from "node:assert/strict";
import { transcriptRoundMarkers, TURN_RAIL_VISIBLE } from "./transcriptRounds.ts";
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
});

test("turn rail flyout shows at most ten rows before scrolling", () => {
  assert.equal(TURN_RAIL_VISIBLE, 10);
});

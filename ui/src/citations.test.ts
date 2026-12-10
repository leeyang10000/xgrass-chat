import assert from "node:assert/strict";
import test from "node:test";
import {
  citationHost,
  citationIndices,
  citationUrlKey,
  citationsFromDetails,
  citationsFromTools,
  hasCitationMarks,
  mergeCitations,
  sanitizeStreamingCitations,
  stripCitationLinks,
} from "./citations.ts";
import type { Citation, HistoryTool } from "./types.ts";

function citation(index: number, url: string, host = ""): Citation {
  return { index, kind: "web", title: `T${index}`, url, host };
}

test("citationIndices parses write-only numbers", () => {
  assert.deepEqual(citationIndices("cite:1"), [1]);
  assert.deepEqual(citationIndices(" cite:1, 3,3 "), [1, 3]);
  assert.equal(citationIndices("cite:0"), null);
  assert.equal(citationIndices("https://example.com"), null);
  assert.equal(citationIndices(undefined), null);
});

test("citation marks and copy projections", () => {
  const text = "第一条[来源](cite:1)，第二条[来源](cite:1,2)。";
  assert.equal(hasCitationMarks(text), true);
  assert.equal(stripCitationLinks(text), "第一条来源，第二条来源。");
  assert.equal(sanitizeStreamingCitations("正文[正在写](cite:1,", true), "正文正在写");
  assert.equal(sanitizeStreamingCitations(text, false), text);
});

test("details citations are deduped by index and sorted", () => {
  const citations = citationsFromDetails({
    citations: [
      { index: 2, kind: "web", url: "https://b.test" },
      { index: 1, kind: "web", url: "https://a.test" },
      { index: 2, kind: "web", url: "https://b.test" },
      { index: 0, kind: "web", url: "https://bad.test" },
      { index: 3, url: "https://c.test" },
    ],
  });
  assert.deepEqual(citations.map((entry) => entry.index), [1, 2, 3]);
  assert.equal(citations[2].kind, "web");
});

test("mergeCitations keeps the first number for a repeated URL", () => {
  const first = [citation(1, "https://a.test", "a.test")];
  const merged = mergeCitations(first, [
    citation(2, "https://b.test", "b.test"),
    citation(3, "https://a.test", "a.test"),
    citation(4, "https://A.test#frag", "a.test"),
  ]);
  assert.deepEqual(merged.map((entry) => entry.index), [1, 2]);
  assert.equal(merged[0].url, "https://a.test");
});

test("history tools rebuild the turn catalogue", () => {
  const tools: HistoryTool[] = [
    {
      id: "1",
      name: "web_search",
      args: {},
      details: {
        citations: [{ index: 1, kind: "web", url: "https://a.test" }],
      },
    },
    {
      id: "2",
      name: "web_fetch",
      args: {},
      details: {
        citations: [{ index: 2, kind: "web", url: "https://b.test" }],
      },
    },
  ];
  assert.deepEqual(
    citationsFromTools(tools).map((entry) => entry.index),
    [1, 2],
  );
});

test("citationHost prefers the stored host and strips www", () => {
  assert.equal(citationHost(citation(1, "https://www.a.test/x", "www.a.test")), "a.test");
  assert.equal(citationHost(citation(2, "https://www.b.test/x")), "b.test");
});

test("citationUrlKey ignores fragment and letter case", () => {
  assert.equal(citationUrlKey("https://A.test/x#frag"), "https://a.test/x");
});

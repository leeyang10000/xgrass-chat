import assert from "node:assert/strict";
import test from "node:test";
import {
  buildAnswerCitations,
  citationFaviconSrcs,
  citationHost,
  citationIconStack,
  citationIndices,
  citationLabel,
  citationNumberIndices,
  citationTitle,
  citationUrlKey,
  citationsFromDetails,
  citationsFromTools,
  groupCitationsByHost,
  mergeCitations,
  sanitizeStreamingCitations,
  snippetRange,
  splitCitationText,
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

test("citationNumberIndices parses bare reference labels", () => {
  assert.deepEqual(citationNumberIndices("1"), [1]);
  assert.deepEqual(citationNumberIndices("1,3"), [1, 3]);
  assert.deepEqual(citationNumberIndices("1, 3,3"), [1, 3]);
  assert.equal(citationNumberIndices("coin gecko"), null);
  assert.equal(citationNumberIndices("0"), null);
  assert.equal(citationNumberIndices(undefined), null);
});

test("copy projections drop cite links and bare markers", () => {
  const text = "第一条[来源](cite:1)，第二条[来源](cite:1,2)。";
  assert.equal(stripCitationLinks(text), "第一条来源，第二条来源。");
  assert.equal(stripCitationLinks("市值 $47,602 [1]。"), "市值 $47,602 。");
  assert.equal(stripCitationLinks("两个来源 [1,3] 支持。"), "两个来源  支持。");
  assert.equal(
    stripCitationLinks("见[官网](https://example.com/a)与[CoinGecko][2]。"),
    "见[官网](https://example.com/a)与CoinGecko。",
  );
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

test("details citations carry site name and image metadata", () => {
  const [first] = citationsFromDetails({
    citations: [
      {
        index: 1,
        kind: "web",
        url: "https://a.test",
        siteName: "Example Site",
        image: "https://a.test/cover.png",
      },
    ],
  });
  assert.equal(first.siteName, "Example Site");
  assert.equal(first.image, "https://a.test/cover.png");

  // Older turns have neither field; they still parse as plain web sources.
  const [legacy] = citationsFromDetails({
    citations: [{ index: 2, kind: "web", url: "https://b.test", snippet: "old" }],
  });
  assert.equal(legacy.siteName, undefined);
  assert.equal(legacy.image, undefined);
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

test("mergeCitations fills metadata a later fetch adds", () => {
  const first = [
    {
      index: 1,
      kind: "web",
      title: "",
      url: "https://a.test",
      host: "a.test",
      snippet: "",
    },
  ];
  const merged = mergeCitations(first, [
    {
      index: 1,
      kind: "web",
      title: "Fetched page",
      url: "https://a.test",
      host: "a.test",
      snippet: "Fetched snippet",
      image: "https://a.test/cover.png",
      siteName: "Example Site",
    },
  ]);
  assert.equal(merged[0].index, 1);
  assert.equal(merged[0].title, "Fetched page");
  assert.equal(merged[0].snippet, "Fetched snippet");
  assert.equal(merged[0].image, "https://a.test/cover.png");
  assert.equal(merged[0].siteName, "Example Site");

  // A same-URL entry under another index keeps the first number but still
  // picks up the later metadata.
  const sameUrl = mergeCitations(first, [
    {
      index: 9,
      kind: "web",
      url: "https://A.test#section",
      snippet: "Second snippet",
    },
  ]);
  assert.equal(sameUrl[0].index, 1);
  assert.equal(sameUrl[0].snippet, "Second snippet");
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

test("citationLabel prefers the site name and falls back to the host", () => {
  assert.equal(citationLabel(citation(1, "https://www.a.test/x", "www.a.test")), "a.test");
  assert.equal(
    citationLabel({ index: 2, kind: "web", url: "https://b.test/page", host: "b.test" }),
    "b.test",
  );
  assert.equal(
    citationLabel({ index: 3, kind: "web", url: "", host: "c.test" }),
    "c.test",
  );
  assert.equal(
    citationLabel({
      index: 4,
      kind: "web",
      title: "Bitcoin Price | CoinGecko",
      url: "https://www.coingecko.com/btc",
    }),
    "coingecko.com",
  );
  assert.equal(
    citationLabel({
      index: 5,
      kind: "web",
      title: "https://api.binance.com/api/v3/ticker",
      url: "https://api.binance.com/api/v3/ticker",
    }),
    "api.binance.com",
  );
  assert.equal(
    citationLabel({
      index: 6,
      kind: "web",
      title: "维基百科",
      siteName: "维基百科",
      url: "https://zh.wikipedia.org/wiki/Example",
      host: "zh.wikipedia.org",
    }),
    "维基百科",
  );
  assert.equal(
    citationLabel({
      index: 7,
      kind: "kb",
      filename: "manual.pdf",
      title: "Overview",
      titlePath: ["Chapter 1", "Overview"],
    }),
    "manual.pdf",
  );
});

test("citationTitle never shows a URL", () => {
  assert.equal(
    citationTitle({
      index: 1,
      kind: "web",
      title: "Bitcoin Price | CoinGecko",
      url: "https://www.coingecko.com/btc",
    }),
    "Bitcoin Price | CoinGecko",
  );
  assert.equal(
    citationTitle({
      index: 2,
      kind: "web",
      title: "https://api.binance.com/api/v3/ticker",
      url: "https://api.binance.com/api/v3/ticker",
      host: "api.binance.com",
    }),
    "api.binance.com",
  );
  assert.equal(
    citationTitle({
      index: 3,
      kind: "web",
      url: "https://api.binance.com/api/v3/ticker",
      host: "api.binance.com",
    }),
    "api.binance.com",
  );
  assert.equal(
    citationTitle({
      index: 4,
      kind: "kb",
      title: "https://kb.test/manual.pdf",
      filename: "manual.pdf",
      titlePath: [],
    }),
    "manual.pdf",
  );
});

test("groupCitationsByHost merges one host and counts other sites", () => {
  const entries = [
    citation(1, "https://api.binance.com/api/v3/ticker", "api.binance.com"),
    citation(2, "https://api.binance.com/api/v3/klines", "api.binance.com"),
    citation(3, "https://api.coingecko.com/api/v3/coins", "api.coingecko.com"),
  ];
  const groups = groupCitationsByHost(entries);
  assert.deepEqual(
    groups.map((group) => group.map((entry) => entry.index)),
    [[1, 2], [3]],
  );
  assert.equal(groups.length - 1, 1);
});

test("citationIconStack keeps four unique hosts in first-seen order", () => {
  const entries = [
    citation(1, "https://api.open-meteo.com/v1", "api.open-meteo.com"),
    citation(2, "https://air-quality-api.open-meteo.com/v1", "air-quality-api.open-meteo.com"),
    citation(3, "https://www.weather.com.cn/weather1d", "weather.com.cn"),
    citation(4, "https://www.nmc.cn/", "nmc.cn"),
    citation(5, "https://www.weather.com.cn/weather7d", "weather.com.cn"),
    citation(6, "https://api.open-meteo.com/v1/forecast", "api.open-meteo.com"),
  ];
  assert.deepEqual(
    citationIconStack(entries).map((entry) => entry.index),
    [1, 2, 3, 4],
  );
  assert.deepEqual(
    citationIconStack(entries, 2).map((entry) => entry.index),
    [1, 2],
  );
});

test("citationFaviconSrcs prefers the page origin then public resolvers", () => {
  const srcs = citationFaviconSrcs(
    citation(1, "https://www.weather.com.cn/weather1d", "www.weather.com.cn"),
  );
  assert.equal(srcs[0], "https://www.weather.com.cn/favicon.ico");
  assert.ok(srcs.includes("https://weather.com.cn/favicon.ico"));
  assert.ok(
    srcs.includes("https://www.google.com/s2/favicons?sz=64&domain=weather.com.cn"),
  );
  assert.deepEqual(citationFaviconSrcs({ index: 2, kind: "kb", filename: "doc.pdf" }), []);
});

test("splitCitationText turns bare [n] marks into chips", () => {
  const catalog = [
    citation(1, "https://a.test"),
    citation(3, "https://c.test"),
  ];
  assert.deepEqual(splitCitationText("市值 $47,602 [1]。", catalog), [
    { kind: "text", value: "市值 $47,602 " },
    { kind: "cite", indices: [1] },
    { kind: "text", value: "。" },
  ]);
  assert.deepEqual(splitCitationText("两者 [1,3] 一致。", catalog), [
    { kind: "text", value: "两者 " },
    { kind: "cite", indices: [1, 3] },
    { kind: "text", value: " 一致。" },
  ]);
  assert.deepEqual(splitCitationText("见[CoinGecko][1]即可。", catalog), [
    { kind: "text", value: "见" },
    { kind: "cite", indices: [1], label: "CoinGecko" },
    { kind: "text", value: "即可。" },
  ]);
  assert.deepEqual(splitCitationText("arr[1] stays", catalog), [
    { kind: "text", value: "arr[1] stays" },
  ]);
  assert.deepEqual(splitCitationText("未知 [9]。", catalog), [
    { kind: "text", value: "未知 [9]。" },
  ]);
});

test("citationUrlKey ignores fragment and letter case", () => {
  assert.equal(citationUrlKey("https://A.test/x#frag"), "https://a.test/x");
});

function kbCitation(
  index: number,
  docId: string,
  pageNo: number,
  titlePath: string[],
): Citation {
  return {
    index,
    kind: "kb",
    title: "manual.pdf",
    filename: "manual.pdf",
    docId,
    pageNo,
    titlePath,
    snippet: "page text",
  };
}

test("knowledge-base citations keep their fields and label by filename", () => {
  const citations = citationsFromDetails({
    citations: [
      {
        index: 2,
        kind: "kb",
        title: "manual.pdf",
        filename: "manual.pdf",
        docId: "kb-1",
        pageNo: 3,
        titlePath: ["Chapter 1", "Overview"],
        snippet: "page text",
      },
    ],
  });
  assert.equal(citations.length, 1);
  assert.equal(citations[0].docId, "kb-1");
  assert.equal(citations[0].pageNo, 3);
  assert.deepEqual(citations[0].titlePath, ["Chapter 1", "Overview"]);
  assert.equal(citationLabel(citations[0]), "manual.pdf");
  assert.equal(citationTitle(citations[0]), "Overview");
  assert.equal(citationHost(citations[0]), "");
});

test("mergeCitations dedupes KB pages by document and page", () => {
  const first = [kbCitation(1, "kb-1", 3, ["One"])];
  const merged = mergeCitations(first, [
    kbCitation(2, "kb-1", 4, ["Two"]),
    kbCitation(3, "kb-1", 3, ["One"]),
    kbCitation(4, "kb-2", 3, ["Other"]),
  ]);
  assert.deepEqual(merged.map((entry) => entry.index), [1, 2, 4]);
});

test("groupCitationsByHost groups KB chips by document", () => {
  const groups = groupCitationsByHost([
    kbCitation(1, "kb-1", 3, ["One"]),
    kbCitation(2, "kb-1", 4, ["Two"]),
    kbCitation(3, "kb-2", 1, ["Other"]),
  ]);
  assert.deepEqual(
    groups.map((group) => group.map((entry) => entry.index)),
    [[1, 2], [3]],
  );
});

test("snippetRange finds a page run with flexible whitespace", () => {
  const text = "First line\nInstall  the   agent before use.";
  const range = snippetRange(text, "…Install the agent…");
  assert.ok(range);
  assert.equal(text.slice(range.start, range.end), "Install  the   agent");
  assert.equal(snippetRange(text, "missing text that is not there"), null);
});

test("buildAnswerCitations keeps single-task numbers and aliases duplicate sources", () => {
  const scope = buildAnswerCitations({
    taskReports: [
      {
        taskId: 17,
        citations: [
          citation(1, "https://a.test/x"),
          citation(2, "https://a.test/x#frag"),
          kbCitation(3, "kb-1", 2, ["One"]),
          kbCitation(4, "kb-1", 3, ["Two"]),
        ],
      },
    ],
  });
  assert.equal(scope.citations.length, 3);
  assert.equal(scope.resolveTask(17, 1), 1);
  assert.equal(scope.resolveTask(17, 2), 1);
  assert.equal(scope.resolveLegacy(2), 1);
  assert.deepEqual(
    scope.web.map((entry) => entry.index),
    [1],
  );
  assert.deepEqual(
    scope.kb.map((entry) => entry.index),
    [3, 4],
  );
  // Panel lists contain every deduped source of the answer, not only cited ones.
  const all = buildAnswerCitations({
    taskReports: [
      {
        taskId: 7,
        citations: Array.from({ length: 18 }, (_, index) =>
          citation(index + 1, `https://site${index}.test/page`),
        ),
      },
    ],
  });
  assert.equal(all.web.length, 18);
  assert.equal(all.resolveTask(7, 7), 7);
});

test("buildAnswerCitations renumbers later conflicting tasks after the max original", () => {
  const task17 = {
    taskId: 17,
    citations: [citation(1, "https://a.test/1"), citation(2, "https://a.test/2")],
  };
  const task24 = {
    taskId: 24,
    citations: [citation(1, "https://b.test/1"), citation(3, "https://b.test/3")],
  };
  const forward = buildAnswerCitations({ taskReports: [task17, task24] });
  const reverse = buildAnswerCitations({ taskReports: [task24, task17] });
  for (const scope of [forward, reverse]) {
    assert.equal(scope.resolveTask(17, 1), 1);
    assert.equal(scope.resolveTask(17, 2), 2);
    assert.equal(scope.resolveTask(24, 3), 3);
    assert.equal(scope.resolveTask(24, 1), 4);
    assert.equal(scope.byNumber.get(4)?.url, "https://b.test/1");
    assert.equal(scope.resolveLegacy(1), null);
    assert.equal(scope.resolveLegacy(2), 2);
  }
});

test("buildAnswerCitations requires an unambiguous legacy scope", () => {
  const direct = buildAnswerCitations({ citations: [citation(1, "https://a.test")] });
  assert.equal(direct.resolveLegacy(1), 1);
  assert.equal(direct.resolveTask(99, 1), null);
  const shared = buildAnswerCitations({
    taskReports: [
      { taskId: 1, citations: [citation(1, "https://a.test")] },
      { taskId: 2, citations: [citation(1, "https://A.test#x")] },
    ],
  });
  assert.equal(shared.citations.length, 1);
  assert.equal(shared.resolveLegacy(1), 1);
  assert.equal(shared.resolveTask(2, 1), 1);
});

test("new task-scoped streaming fragments never leak internal ids or labels", () => {
  assert.equal(
    sanitizeStreamingCitations("正文[](cite:t17:1,3;t24:", true),
    "正文",
  );
  assert.equal(
    sanitizeStreamingCitations("正文[结论](cite:t17:1,", true),
    "正文结论",
  );
  assert.equal(
    sanitizeStreamingCitations("正文 [](cite:t17:1,3;t24:1)。", false),
    "正文 [](cite:t17:1,3;t24:1)。",
  );
});

test("stripCitationLinks removes task markers and keeps non-citation syntax", () => {
  const text = [
    "- 结论 [](cite:t17:2,3) 与 [claim](cite:t24:1)。",
    "- 代码 `arr[1]` 和数组 arr[1] 与 $x[1]$。",
    "- 普通链接 [官网](https://example.com/a) 与 [1][3]。",
  ].join("\n");
  const stripped = stripCitationLinks(text);
  assert.ok(stripped.includes("- 结论  与 claim。"));
  assert.ok(stripped.includes("`arr[1]` 和数组 arr[1] 与 $x[1]$"));
  assert.ok(stripped.includes("[官网](https://example.com/a)"));
  assert.ok(!stripped.includes("cite:"));
  assert.ok(!stripped.includes("[1][3]"));
});
